//! Session editor draft state: field updates, section selection, folder choice
//! and persistence.

use crate::{
    error::AppError,
    error::AppResult,
    session_runtime::{SessionRuntime, SessionSource},
};
use yshell_config::{
    AuthMethod as ConfigAuthMethod, Encoding, FolderProfile, LoggingProfile, LoginScriptProfile,
    LoginStep, LoginStepAction, ProxyProfile, QuickConnectTarget, ResolvedSessionProfile,
    SerialConnectionProfile, SerialFlowControl, SerialNewline, SerialParity, SerialProfile,
    SerialStopBits, SessionExplicitPages, SessionProfile, SessionType, SshAuthenticationProfile,
    SshConnectionProfile, TelnetConnectionProfile, TelnetLocalEcho, TelnetProfile, TerminalProfile,
    ThemeCatalog, TunnelForward, TunnelForwardKind, TunnelProfile, LOGIN_STEP_MAX_WAIT_MILLIS,
};
use yshell_core::SessionState;
use yshell_ssh::{
    supported_algorithm_catalog, SshAlgorithmCatalog, SshAlgorithmCategory, SshAlgorithmPolicy,
};

use super::panels::{
    SETTINGS_SCROLLBACK_LINES_MAX, SETTINGS_SCROLLBACK_LINES_MIN,
    SETTINGS_SCROLLBACK_MAX_CELLS_MAX, SETTINGS_SCROLLBACK_MAX_CELLS_MIN,
};
use super::session_icon::{
    session_icon_id_for_index, session_icon_index_for_id, CUSTOM_SESSION_ICON_INDEX,
};
use super::theme::{
    appearance_font_preset_labels, color_scheme_id_at, parse_scrollback, resolve_palette,
    scheme_display_name, theme_field_rows, ThemeDraft, ThemeFieldAction, ThemeFieldDraft,
    ThemeFieldError, ThemeSources, TriStateFieldData, KEY_SCROLLBACK_LINES,
    KEY_SCROLLBACK_MAX_CELLS,
};

use super::*;

impl AppRuntime {
    /// Resets draft/modal state for a brand-new session editor.
    ///
    /// The caller commits `editor_baseline` only after every protocol prefill
    /// has been applied, so a prefilled editor opens clean (not dirty).
    fn begin_new_session_editor_draft(&mut self) {
        self.editor = SessionEditorDraft::default();
        self.new_folder_name.clear();
        self.editor_discard_dialog_visible = false;
        self.editor_modal_visible = true;
        self.editor_section = EditorSection::General;
        self.editor_auth_test_status = EditorAuthTestStatus::Hint;
        self.editor_clear_sub_dialogs();
        // 普通新建：目标文件夹链对当前类型定义了 Connection 默认值则继承并
        // 回填显示值，否则 Custom + 内置默认（SSH 空 host/22、Telnet 空 host/23、
        // Serial 默认、Local 无连接）。预填入口会在之后强制改为显式。
        self.editor_apply_new_draft_connection_inheritance();
        if self.editor.inherit_auth {
            // Inherit 页面显示父级生效值（用户名 / 认证 / 算法）。
            self.editor_mirror_parent_auth();
        }
        self.editor_set_theme_baseline(None);
    }

    pub fn start_new_saved_session_editor(&mut self) -> AppProjection {
        self.begin_new_session_editor_draft();
        self.editor_baseline = Some(self.editor.clone());
        self.set_status_kind(
            "editor-started",
            "Session editor cleared. Fill in the fields to create a saved session.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// Opens the new-session editor prefilled from an unsaved `SessionProfile`
    /// template, routed by `prefill.session_type`.
    ///
    /// Only the draft/modal state changes: nothing is written to config, the
    /// active tab and live connections are untouched, and Cancel/discard
    /// leaves nothing behind. The template id is ignored; saving assigns a
    /// fresh id. `name` falls back to the host/serial port when empty, and the
    /// SSH algorithm policy uses the modern defaults when absent.
    pub fn open_new_session_editor_prefilled(&mut self, prefill: &SessionProfile) -> AppProjection {
        self.begin_new_session_editor_draft();
        self.editor.session_type = prefill.session_type;
        self.editor.encoding = prefill.encoding;
        match prefill.session_type {
            SessionType::Ssh => {
                self.editor.name = if prefill.name.trim().is_empty() {
                    prefill.host.clone()
                } else {
                    prefill.name.clone()
                };
                self.editor.host = prefill.host.clone();
                self.editor.port_text = prefill.port.to_string();
                self.editor.username = prefill.username.clone().unwrap_or_default();
                self.editor.ssh_algorithms = prefill.effective_algorithms();
            }
            SessionType::Telnet => {
                self.editor.name = if prefill.name.trim().is_empty() {
                    prefill.host.clone()
                } else {
                    prefill.name.clone()
                };
                self.editor.telnet_host = prefill.host.clone();
                self.editor.telnet_port_text = prefill.port.to_string();
                self.editor.telnet = prefill.effective_telnet();
            }
            SessionType::Serial => {
                let serial = prefill.effective_serial();
                let fallback = if serial.port.trim().is_empty() {
                    "Serial".to_owned()
                } else {
                    serial.port.trim().to_owned()
                };
                self.editor.name = if prefill.name.trim().is_empty() {
                    fallback
                } else {
                    prefill.name.clone()
                };
                self.editor.serial = serial;
            }
            SessionType::Local => {
                self.editor.name = if prefill.name.trim().is_empty() {
                    "Local terminal".to_owned()
                } else {
                    prefill.name.clone()
                };
                self.editor.host.clear();
                self.editor.port_text.clear();
                self.editor.telnet_host.clear();
                self.editor.telnet_port_text.clear();
                self.editor.encoding = Encoding::Utf8;
            }
        }
        // 预填（命令行 / 快速连接 / 模板）是显式目标：Connection 不继承，
        // 带 SSH 认证内容的预填也视为显式 Authentication。
        self.editor.inherit_connection = false;
        if prefill.username.is_some()
            || prefill.auth.is_some()
            || prefill.auth_profile_id.is_some()
            || prefill.algorithms.is_some()
        {
            self.editor.inherit_auth = false;
        }
        if prefill.session_type == SessionType::Local {
            self.editor_clear_connection_display();
        }
        self.editor_baseline = Some(self.editor.clone());
        let title = self.editor.name.clone();
        self.set_status_kind(
            "editor-prefilled",
            "Review the connection details before saving.".to_owned(),
            title,
            String::new(),
        );
        self.projection()
    }

    /// Opens the new-session editor prefilled from a manual SSH Quick Connect
    /// target (Host toolbar "save current manual connection").
    ///
    /// This only prepares a draft: it writes no config, does not touch the live
    /// connection, and Cancel/discard leaves nothing behind. A `None` algorithm
    /// policy means the modern defaults; a new SSH session saves that policy
    /// explicitly.
    pub fn open_new_session_editor_prefilled_ssh(
        &mut self,
        target: &QuickConnectTarget,
        encoding: Encoding,
        algorithms: Option<SshAlgorithmPolicy>,
    ) -> AppProjection {
        let mut prefill = target.clone().into_session_profile("");
        prefill.encoding = encoding;
        prefill.algorithms = algorithms;
        self.open_new_session_editor_prefilled(&prefill)
    }

    /// Host toolbar entry: opens the prefilled new-session editor for the
    /// current manual SSH target with UTF-8 and the modern default algorithms.
    /// Nothing is persisted until the user saves the editor.
    pub fn open_new_session_editor_from_quick_connect(
        &mut self,
        target: &QuickConnectTarget,
    ) -> AppProjection {
        self.open_new_session_editor_prefilled_ssh(target, Encoding::default(), None)
    }

    /// Opens the new-session editor prefilled for a Telnet target. Only the
    /// draft/modal state changes; nothing is saved or connected.
    pub fn open_new_session_editor_prefilled_telnet(
        &mut self,
        host: &str,
        port: u16,
        encoding: Encoding,
        local_echo: TelnetLocalEcho,
    ) -> AppProjection {
        let mut prefill = SessionProfile::new_telnet("", host, host, port);
        prefill.encoding = encoding;
        prefill.telnet = Some(TelnetProfile { local_echo });
        self.open_new_session_editor_prefilled(&prefill)
    }

    /// Opens the new-session editor prefilled for a serial-port target. Only
    /// the draft/modal state changes; nothing is saved or connected.
    pub fn open_new_session_editor_prefilled_serial(
        &mut self,
        profile: SerialProfile,
        encoding: Encoding,
    ) -> AppProjection {
        let title = if profile.port.trim().is_empty() {
            "Serial".to_owned()
        } else {
            profile.port.trim().to_owned()
        };
        let mut prefill = SessionProfile::new_serial("", title, profile);
        prefill.encoding = encoding;
        self.open_new_session_editor_prefilled(&prefill)
    }

    /// Tunnels dock panel `+`: load the selected saved session into the editor,
    /// switch to Tunnels, and open the tunnel-editor add flow.
    pub fn add_tunnel_from_dock_panel(&mut self) -> AppProjection {
        let Some(profile_id) = self.selected_saved_session_id.clone() else {
            self.set_status_kind(
                "tunnel-add-no-selection",
                "Select a saved session before adding a tunnel.".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        };
        if self.config_document.find_session(&profile_id).is_none() {
            self.set_status_kind(
                "tunnel-add-missing",
                format!("Saved session `{profile_id}` was not found."),
                profile_id,
                String::new(),
            );
            return self.projection();
        }
        if let Err(error) = self.load_selected_saved_session_into_editor() {
            self.set_status_kind(
                "tunnel-add-load-failed",
                error.to_string(),
                profile_id,
                String::new(),
            );
            return self.projection();
        }
        self.editor_section = EditorSection::Tunnels;
        self.begin_add_editor_tunnel()
    }

    pub fn load_selected_saved_session_into_editor(&mut self) -> AppResult<AppProjection> {
        let profile_id = self
            .selected_saved_session_id
            .clone()
            .ok_or_else(|| AppError::new("no saved session is currently selected"))?;
        let resolved = self
            .config_document
            .resolve_session(&profile_id)
            .ok_or_else(|| AppError::new(format!("saved session `{profile_id}` was not found")))?;
        self.editor = self.editor_from_resolved_session(&resolved);
        let explicit_pages = self
            .config_document
            .find_session(&profile_id)
            .map(|profile| profile.explicit_pages_or_inferred())
            .unwrap_or_default();
        // --- session-editor：icon / notes / 页级 Inherit / login script 步骤 ----
        // `editor_from_resolved_session` 在 `ssh_config.rs`（不在本波改写范围），
        // 基础层新增的字段在这里补齐，避免两处快照漂移。
        self.editor_apply_resolved_session(&resolved);
        self.editor.inherit_connection =
            !explicit_pages.connection && resolved.session.session_type != SessionType::Local;
        self.editor.inherit_auth = !explicit_pages.authentication;
        self.editor_baseline = Some(self.editor.clone());
        self.editor_discard_dialog_visible = false;
        self.editor_modal_visible = true;
        self.editor_section = EditorSection::General;
        self.editor_auth_test_status = EditorAuthTestStatus::LoadedHint;
        self.editor_clear_sub_dialogs();
        self.set_status_kind(
            "editor-loaded",
            format!("Loaded saved session `{profile_id}` into the editor."),
            profile_id,
            String::new(),
        );
        Ok(self.projection())
    }

    /// Cancel / Esc / scrim: prompt Discard Changes when the draft is dirty.
    pub fn request_close_session_editor_modal(&mut self) -> AppProjection {
        if self.editor_is_dirty() {
            self.editor_discard_dialog_visible = true;
            self.set_status_kind(
                "editor-discard-confirm",
                "Discard unsaved session editor changes?".to_owned(),
                String::new(),
                String::new(),
            );
            return self.projection();
        }
        self.close_session_editor_modal()
    }

    pub fn confirm_discard_session_editor(&mut self) -> AppProjection {
        self.editor_discard_dialog_visible = false;
        self.close_session_editor_modal()
    }

    pub fn cancel_discard_session_editor(&mut self) -> AppProjection {
        self.editor_discard_dialog_visible = false;
        self.set_status_kind(
            "editor-continued",
            "Continued editing the session.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    pub fn close_session_editor_modal(&mut self) -> AppProjection {
        let folder_defaults = self.editor.folder_defaults.clone();
        self.editor_modal_visible = false;
        self.editor_discard_dialog_visible = false;
        self.editor_baseline = None;
        self.editor_clear_sub_dialogs();
        if let Some(target) = folder_defaults {
            self.editor.folder_defaults = None;
            // 返回文件夹编辑器：保留其草稿（不重新 open_folder_editor 重载）。
            self.folder_editor.visible = true;
            let folder_name = self
                .config_document
                .find_folder(&target.folder_id)
                .map(|folder| folder.name.clone())
                .unwrap_or_default();
            self.set_status_kind(
                "folder-defaults-opened",
                format!("Opened folder defaults for `{folder_name}`."),
                folder_name,
                String::new(),
            );
            return self.projection();
        }
        self.set_status_kind(
            "editor-closed",
            "Closed Session Editor.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// 关闭编辑器/切换目标时清掉子窗与清单选中态，避免下次打开立刻弹出旧子窗。
    fn editor_clear_sub_dialogs(&mut self) {
        self.editor_login_step_dialog = None;
        self.editor_tunnel_dialog = None;
        self.editor_selected_login_step = None;
        self.editor_selected_tunnel = None;
    }

    pub(crate) fn editor_is_dirty(&self) -> bool {
        match &self.editor_baseline {
            Some(baseline) => &self.editor != baseline,
            None => false,
        }
    }

    pub fn select_session_editor_general(&mut self) -> AppProjection {
        self.editor_section = EditorSection::General;
        self.projection()
    }

    pub fn select_session_editor_connection(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Connection;
        self.projection()
    }

    pub fn select_session_editor_authentication(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Authentication;
        self.projection()
    }

    pub fn select_session_editor_terminal(&mut self) -> AppProjection {
        // Scrollback / terminal limits live in global Settings; session editor
        // no longer exposes a Terminal section — keep the callback but land on General.
        self.editor_section = EditorSection::General;
        self.projection()
    }

    pub fn select_session_editor_sftp(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Sftp;
        self.projection()
    }

    pub fn select_session_editor_tunnels(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Tunnels;
        self.projection()
    }

    pub fn select_session_editor_proxy(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Proxy;
        self.projection()
    }

    pub fn select_session_editor_logging(&mut self) -> AppProjection {
        // Logging is started from the session/terminal context menu, not the editor.
        self.editor_section = EditorSection::General;
        self.projection()
    }

    pub fn select_session_editor_advanced(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Advanced;
        self.projection()
    }

    pub fn select_session_editor_appearance(&mut self) -> AppProjection {
        self.editor_section = EditorSection::Appearance;
        self.projection()
    }

    pub fn update_new_folder_name(&mut self, value: &str) -> AppProjection {
        self.new_folder_name = value.to_owned();
        self.projection()
    }

    pub fn select_next_editor_folder(&mut self) -> AppProjection {
        if self.editor.folder_defaults.is_some() {
            return self.projection();
        }
        let previous_inherit = self.editor.inherit_connection;
        self.rotate_editor_folder(true);
        self.editor_on_target_folder_changed(previous_inherit);
        self.editor_refresh_theme_for_folder();
        let folder_text = self.editor_folder_legacy_text();
        self.set_status_kind(
            "editor-folder-target",
            format!("Editor target folder: {folder_text}"),
            folder_text,
            String::new(),
        );
        self.projection()
    }

    pub fn select_previous_editor_folder(&mut self) -> AppProjection {
        if self.editor.folder_defaults.is_some() {
            return self.projection();
        }
        let previous_inherit = self.editor.inherit_connection;
        self.rotate_editor_folder(false);
        self.editor_on_target_folder_changed(previous_inherit);
        self.editor_refresh_theme_for_folder();
        let folder_text = self.editor_folder_legacy_text();
        self.set_status_kind(
            "editor-folder-target",
            format!("Editor target folder: {folder_text}"),
            folder_text,
            String::new(),
        );
        self.projection()
    }

    pub fn update_editor_name(&mut self, value: &str) -> AppProjection {
        self.editor.name = value.to_owned();
        self.projection()
    }

    pub fn update_editor_host(&mut self, value: &str) -> AppProjection {
        match self.editor.session_type {
            SessionType::Ssh => {
                self.detach_editor_inherit_connection();
                self.editor.host = value.to_owned();
            }
            SessionType::Telnet => {
                self.detach_editor_inherit_connection();
                self.editor.telnet_host = value.to_owned();
            }
            SessionType::Serial => {
                self.detach_editor_inherit_connection();
                self.editor.serial.port = value.to_owned();
            }
            SessionType::Local => {}
        }
        self.projection()
    }

    pub fn update_editor_port(&mut self, value: &str) -> AppProjection {
        match self.editor.session_type {
            SessionType::Ssh => {
                self.detach_editor_inherit_connection();
                self.editor.port_text = value.to_owned();
            }
            SessionType::Telnet => {
                self.detach_editor_inherit_connection();
                self.editor.telnet_port_text = value.to_owned();
            }
            SessionType::Serial => {}
            SessionType::Local => {}
        }
        self.projection()
    }

    // --- Session type / encoding -------------------------------------------

    /// Switches a new-session draft to another protocol. Existing saved
    /// sessions keep their fixed type and reject a different one.
    pub fn set_editor_session_type(
        &mut self,
        session_type: SessionType,
    ) -> AppResult<AppProjection> {
        if self.editor_session_type_locked() && self.editor.session_type != session_type {
            return Err(AppError::new(format!(
                "session type is fixed once saved: this session is {} and cannot be changed to {}",
                self.editor.session_type, session_type
            )));
        }
        if self.editor.session_type == session_type {
            return Ok(self.projection());
        }
        let previous_inherit = self.editor.inherit_connection;
        self.editor.session_type = session_type;
        if self.editor.target_session_id.is_none() && self.editor.folder_defaults.is_none() {
            // 切换类型重新判断：新类型有父级 Connection 默认值则继承并回填，
            // 否则显式 + 内置默认（不覆盖该类型此前已经手动编辑的值）。
            self.editor_recompute_new_draft_connection_inheritance(previous_inherit);
        }
        if session_type == SessionType::Local {
            self.editor.inherit_connection = false;
            self.editor_clear_connection_display();
        }
        Ok(self.projection())
    }

    /// Stable-id variant of [`Self::set_editor_session_type`] (`ssh` /
    /// `telnet` / `serial` / `local`).
    pub fn set_editor_session_type_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let session_type = match id.trim().to_ascii_lowercase().as_str() {
            "ssh" => SessionType::Ssh,
            "telnet" => SessionType::Telnet,
            "serial" => SessionType::Serial,
            "local" => SessionType::Local,
            other => {
                return Err(AppError::new(format!(
                    "unknown session type `{other}` (expected ssh, telnet, serial, or local)"
                )));
            }
        };
        self.set_editor_session_type(session_type)
    }

    /// Index into [`SESSION_EDITOR_TYPE_ORDER`] (`0` SSH, `1` Telnet,
    /// `2` serial, `3` local).
    pub fn select_editor_session_type_index(&mut self, index: i32) -> AppResult<AppProjection> {
        let session_type = option_at(&SESSION_EDITOR_TYPE_ORDER, index)
            .ok_or_else(|| AppError::new("session type index is out of range"))?;
        self.set_editor_session_type(session_type)
    }

    pub(crate) fn editor_session_type_id(&self) -> &'static str {
        self.editor.session_type.as_str()
    }

    pub(crate) fn editor_session_type_index(&self) -> i32 {
        option_index(&SESSION_EDITOR_TYPE_ORDER, &self.editor.session_type)
    }

    /// `true` when the draft edits an existing saved session (type is fixed).
    pub(crate) fn editor_session_type_locked(&self) -> bool {
        self.editor.target_session_id.is_some() || self.editor.folder_defaults.is_some()
    }

    pub(crate) fn editor_session_type_options(&self) -> Vec<EditorSessionTypeOptionData> {
        SESSION_EDITOR_TYPE_ORDER
            .iter()
            .map(|session_type| EditorSessionTypeOptionData {
                id: session_type.as_str().to_owned(),
                label: session_type_label(*session_type).to_owned(),
            })
            .collect()
    }

    /// Character encoding currently selected in the draft.
    pub(crate) fn editor_encoding_id(&self) -> &'static str {
        self.editor.encoding.id()
    }

    pub(crate) fn editor_encoding_index(&self) -> i32 {
        option_index(Encoding::ALL, &self.editor.encoding)
    }

    pub(crate) fn editor_encoding_options(&self) -> Vec<EditorEncodingOptionData> {
        Encoding::ALL
            .iter()
            .map(|encoding| EditorEncodingOptionData {
                id: encoding.id().to_owned(),
                label: encoding.label().to_owned(),
                group: encoding.group().label().to_owned(),
            })
            .collect()
    }

    /// Index into `Encoding::ALL` (same order as the projected options).
    pub fn select_editor_encoding_index(&mut self, index: i32) -> AppProjection {
        if let Some(encoding) = usize::try_from(index)
            .ok()
            .and_then(|index| Encoding::ALL.get(index))
            .copied()
        {
            self.detach_editor_inherit_connection();
            self.editor.encoding = encoding;
        }
        self.projection()
    }

    pub fn set_editor_encoding(&mut self, encoding: Encoding) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.encoding = encoding;
        self.projection()
    }

    /// Stable-id variant (accepts the same ids/aliases as
    /// `Encoding::from_id`); unknown values are rejected, never coerced.
    pub fn set_editor_encoding_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let encoding = Encoding::from_id(id)
            .ok_or_else(|| AppError::new(format!("unknown character encoding `{id}`")))?;
        self.detach_editor_inherit_connection();
        self.editor.encoding = encoding;
        Ok(self.projection())
    }

    // --- Telnet fields -----------------------------------------------------

    pub fn update_editor_telnet_host(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.telnet_host = value.to_owned();
        self.projection()
    }

    pub fn update_editor_telnet_port(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.telnet_port_text = value.to_owned();
        self.projection()
    }

    pub fn set_editor_telnet_local_echo(&mut self, local_echo: TelnetLocalEcho) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.telnet.local_echo = local_echo;
        self.projection()
    }

    pub fn set_editor_telnet_local_echo_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let normalized = id.trim().to_ascii_lowercase().replace('-', "_");
        let local_echo = match normalized.as_str() {
            "auto" => TelnetLocalEcho::Auto,
            "force_local" => TelnetLocalEcho::ForceLocal,
            "disabled" | "none" | "off" => TelnetLocalEcho::Disabled,
            other => {
                return Err(AppError::new(format!(
                    "unknown Telnet local echo mode `{other}` (expected auto, force_local, or disabled)"
                )));
            }
        };
        self.detach_editor_inherit_connection();
        self.editor.telnet.local_echo = local_echo;
        Ok(self.projection())
    }

    /// Index into [`TELNET_LOCAL_ECHO_ORDER`] (`0` auto, `1` force local,
    /// `2` disabled).
    pub fn select_editor_telnet_local_echo_index(&mut self, index: i32) -> AppProjection {
        if let Some(local_echo) = option_at(&TELNET_LOCAL_ECHO_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.telnet.local_echo = local_echo;
        }
        self.projection()
    }

    pub(crate) fn editor_telnet_local_echo_index(&self) -> i32 {
        option_index(&TELNET_LOCAL_ECHO_ORDER, &self.editor.telnet.local_echo)
    }

    // --- Serial fields -----------------------------------------------------

    pub fn update_editor_serial_port(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.port = value.to_owned();
        self.projection()
    }

    pub fn set_editor_serial_port(&mut self, port: &str) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.port = port.to_owned();
        self.projection()
    }

    /// Parses whole-number text into `SerialProfile.baud_rate`. A zero rate is
    /// kept in the draft and rejected when saving.
    pub fn update_editor_serial_baud_rate(&mut self, value: &str) -> AppResult<AppProjection> {
        let baud_rate = value
            .trim()
            .parse::<u32>()
            .map_err(|_| AppError::new("editor serial baud rate must be a valid whole number"))?;
        self.detach_editor_inherit_connection();
        self.editor.serial.baud_rate = baud_rate;
        Ok(self.projection())
    }

    pub fn set_editor_serial_baud_rate(&mut self, baud_rate: u32) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.baud_rate = baud_rate;
        self.projection()
    }

    /// Parses whole-number text into `SerialProfile.data_bits`. Out-of-range
    /// values stay in the draft and are rejected when saving.
    pub fn update_editor_serial_data_bits(&mut self, value: &str) -> AppResult<AppProjection> {
        let data_bits = value.trim().parse::<u8>().map_err(|_| {
            AppError::new("editor serial data bits must be a whole number between 0 and 255")
        })?;
        self.detach_editor_inherit_connection();
        self.editor.serial.data_bits = data_bits;
        Ok(self.projection())
    }

    pub fn set_editor_serial_data_bits(&mut self, data_bits: u8) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.data_bits = data_bits;
        self.projection()
    }

    pub fn set_editor_serial_parity(&mut self, parity: SerialParity) -> AppProjection {
        if matches!(parity, SerialParity::Mark | SerialParity::Space) {
            // Mark/Space parity is not supported by the serial transport; do
            // not stage it in the draft.
            self.set_status_kind(
                "editor-serial-parity-unsupported",
                format!(
                    "Serial parity `{}` is not supported; choose none, odd, or even.",
                    serial_parity_label(parity)
                ),
                serial_parity_label(parity).to_owned(),
                String::new(),
            );
            return self.projection();
        }
        self.detach_editor_inherit_connection();
        self.editor.serial.parity = parity;
        self.projection()
    }

    pub fn set_editor_serial_parity_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let normalized = id.trim().to_ascii_lowercase();
        let parity = match normalized.as_str() {
            "none" => SerialParity::None,
            "odd" => SerialParity::Odd,
            "even" => SerialParity::Even,
            "mark" | "space" => {
                return Err(AppError::new(format!(
                    "serial parity `{normalized}` is not supported (expected none, odd, or even)"
                )));
            }
            other => {
                return Err(AppError::new(format!(
                    "unknown serial parity `{other}` (expected none, odd, or even)"
                )));
            }
        };
        self.detach_editor_inherit_connection();
        self.editor.serial.parity = parity;
        Ok(self.projection())
    }

    /// Index into [`SERIAL_PARITY_ORDER`] (`none`, `odd`, `even`).
    pub fn select_editor_serial_parity_index(&mut self, index: i32) -> AppProjection {
        if let Some(parity) = option_at(&SERIAL_PARITY_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.serial.parity = parity;
        }
        self.projection()
    }

    pub(crate) fn editor_serial_parity_index(&self) -> i32 {
        option_index(&SERIAL_PARITY_ORDER, &self.editor.serial.parity)
    }

    pub fn set_editor_serial_stop_bits(&mut self, stop_bits: SerialStopBits) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.stop_bits = stop_bits;
        self.projection()
    }

    pub fn set_editor_serial_stop_bits_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let stop_bits = match id.trim().to_ascii_lowercase().as_str() {
            "one" => SerialStopBits::One,
            "two" => SerialStopBits::Two,
            other => {
                return Err(AppError::new(format!(
                    "unknown serial stop bits `{other}` (expected one or two)"
                )));
            }
        };
        self.detach_editor_inherit_connection();
        self.editor.serial.stop_bits = stop_bits;
        Ok(self.projection())
    }

    /// Index into [`SERIAL_STOP_BITS_ORDER`] (`one`, `two`).
    pub fn select_editor_serial_stop_bits_index(&mut self, index: i32) -> AppProjection {
        if let Some(stop_bits) = option_at(&SERIAL_STOP_BITS_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.serial.stop_bits = stop_bits;
        }
        self.projection()
    }

    pub(crate) fn editor_serial_stop_bits_index(&self) -> i32 {
        option_index(&SERIAL_STOP_BITS_ORDER, &self.editor.serial.stop_bits)
    }

    pub fn set_editor_serial_flow_control(
        &mut self,
        flow_control: SerialFlowControl,
    ) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.flow_control = flow_control;
        self.projection()
    }

    pub fn set_editor_serial_flow_control_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let flow_control = match id.trim().to_ascii_lowercase().as_str() {
            "none" => SerialFlowControl::None,
            "software" => SerialFlowControl::Software,
            "hardware" => SerialFlowControl::Hardware,
            other => {
                return Err(AppError::new(format!(
                    "unknown serial flow control `{other}` (expected none, software, or hardware)"
                )));
            }
        };
        self.detach_editor_inherit_connection();
        self.editor.serial.flow_control = flow_control;
        Ok(self.projection())
    }

    /// Index into [`SERIAL_FLOW_CONTROL_ORDER`] (`none`, `software`,
    /// `hardware`).
    pub fn select_editor_serial_flow_control_index(&mut self, index: i32) -> AppProjection {
        if let Some(flow_control) = option_at(&SERIAL_FLOW_CONTROL_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.serial.flow_control = flow_control;
        }
        self.projection()
    }

    pub(crate) fn editor_serial_flow_control_index(&self) -> i32 {
        option_index(&SERIAL_FLOW_CONTROL_ORDER, &self.editor.serial.flow_control)
    }

    pub fn set_editor_serial_local_echo(&mut self, enabled: bool) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.local_echo = enabled;
        self.projection()
    }

    pub fn set_editor_serial_newline(&mut self, newline: SerialNewline) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.newline = newline;
        self.projection()
    }

    pub fn set_editor_serial_newline_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let newline = serial_newline_from_id(id).ok_or_else(|| {
            AppError::new(format!(
                "unknown serial newline `{id}` (expected cr, lf, or cr_lf)"
            ))
        })?;
        self.detach_editor_inherit_connection();
        self.editor.serial.newline = newline;
        Ok(self.projection())
    }

    /// Index into [`SERIAL_NEWLINE_ORDER`] (`cr`, `lf`, `cr_lf`).
    pub fn select_editor_serial_newline_index(&mut self, index: i32) -> AppProjection {
        if let Some(newline) = option_at(&SERIAL_NEWLINE_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.serial.newline = newline;
        }
        self.projection()
    }

    pub(crate) fn editor_serial_newline_index(&self) -> i32 {
        option_index(&SERIAL_NEWLINE_ORDER, &self.editor.serial.newline)
    }

    pub fn set_editor_serial_hex_send_newline(&mut self, newline: SerialNewline) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.hex_send_newline = newline;
        self.projection()
    }

    pub fn set_editor_serial_hex_send_newline_id(&mut self, id: &str) -> AppResult<AppProjection> {
        let newline = serial_newline_from_id(id).ok_or_else(|| {
            AppError::new(format!(
                "unknown serial hex send newline `{id}` (expected cr, lf, or cr_lf)"
            ))
        })?;
        self.detach_editor_inherit_connection();
        self.editor.serial.hex_send_newline = newline;
        Ok(self.projection())
    }

    /// Index into [`SERIAL_NEWLINE_ORDER`] for `hex_send_newline`.
    pub fn select_editor_serial_hex_send_newline_index(&mut self, index: i32) -> AppProjection {
        if let Some(newline) = option_at(&SERIAL_NEWLINE_ORDER, index) {
            self.detach_editor_inherit_connection();
            self.editor.serial.hex_send_newline = newline;
        }
        self.projection()
    }

    pub(crate) fn editor_serial_hex_send_newline_index(&self) -> i32 {
        option_index(&SERIAL_NEWLINE_ORDER, &self.editor.serial.hex_send_newline)
    }

    pub fn set_editor_serial_dtr(&mut self, enabled: bool) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.dtr = enabled;
        self.projection()
    }

    pub fn set_editor_serial_rts(&mut self, enabled: bool) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.rts = enabled;
        self.projection()
    }

    pub fn set_editor_serial_hex_display(&mut self, enabled: bool) -> AppProjection {
        self.detach_editor_inherit_connection();
        self.editor.serial.hex_display = enabled;
        self.projection()
    }

    // --- Active protocol host/port accessors -------------------------------

    /// Host-like text of the active protocol: SSH host, Telnet host, or serial
    /// port name. Serial sessions have no TCP port (`editor_active_port_text`
    /// returns an empty string for them).
    pub(crate) fn editor_active_host(&self) -> &str {
        match self.editor.session_type {
            SessionType::Ssh => self.editor.host.as_str(),
            SessionType::Telnet => self.editor.telnet_host.as_str(),
            SessionType::Serial => self.editor.serial.port.as_str(),
            SessionType::Local => "",
        }
    }

    pub(crate) fn editor_active_port_text(&self) -> &str {
        match self.editor.session_type {
            SessionType::Ssh => self.editor.port_text.as_str(),
            SessionType::Telnet => self.editor.telnet_port_text.as_str(),
            SessionType::Serial => "",
            SessionType::Local => "",
        }
    }

    // --- SSH algorithm allowlist editing -----------------------------------

    /// Validates the draft SSH algorithm policy against `catalog`. Empty
    /// lists, empty names, duplicates, and names outside the catalog are
    /// errors; nothing is filtered, replaced, or filled with defaults.
    pub(crate) fn validate_editor_ssh_algorithms(
        &self,
        catalog: &SshAlgorithmCatalog,
    ) -> AppResult<()> {
        self.editor
            .ssh_algorithms
            .validate_against(catalog)
            .map_err(|error| AppError::new(format!("invalid SSH algorithms: {error}")))
    }

    /// Enables/disables one algorithm in a category list (`kex`, `host_key`,
    /// `cipher`, `mac`, `compression`).
    ///
    /// Enabling a name outside the build catalog is rejected; already-enabled
    /// names (including unknown names preserved from older saved sessions) are
    /// left untouched. Enabling appends to the end of the user's order;
    /// disabling removes the name. Disabling the last entry is allowed in the
    /// draft and rejected when saving.
    pub fn set_editor_ssh_algorithm_enabled(
        &mut self,
        category: &str,
        name: &str,
        enabled: bool,
    ) -> AppResult<AppProjection> {
        let category = SshAlgorithmCategory::from_name(category).ok_or_else(|| {
            AppError::new(format!(
                "unknown SSH algorithm category `{category}` (expected kex, host_key, cipher, mac, or compression)"
            ))
        })?;
        let name = name.trim();
        if name.is_empty() {
            return Err(AppError::new("SSH algorithm name must not be empty"));
        }
        if enabled {
            if self
                .editor
                .ssh_algorithms
                .algorithms(category)
                .iter()
                .any(|existing| existing.as_str() == name)
            {
                return Ok(self.projection());
            }
            let catalog = supported_algorithm_catalog();
            if !catalog.contains(category, name) {
                return Err(AppError::new(format!(
                    "SSH {} algorithm `{name}` is not supported by this build",
                    category.label()
                )));
            }
            self.detach_editor_inherit_auth();
            self.editor
                .ssh_algorithms
                .algorithms_mut(category)
                .push(name.to_owned());
        } else {
            if !self
                .editor
                .ssh_algorithms
                .algorithms(category)
                .iter()
                .any(|existing| existing.as_str() == name)
            {
                return Ok(self.projection());
            }
            self.detach_editor_inherit_auth();
            self.editor
                .ssh_algorithms
                .algorithms_mut(category)
                .retain(|existing| existing.as_str() != name);
        }
        Ok(self.projection())
    }

    /// Moves an enabled algorithm one slot toward the front of its category
    /// list (higher preference).
    pub fn move_editor_ssh_algorithm_up(&mut self, category: &str, name: &str) -> AppProjection {
        self.move_editor_ssh_algorithm_by(category, name, -1);
        self.projection()
    }

    /// Moves an enabled algorithm one slot toward the back of its category
    /// list (lower preference).
    pub fn move_editor_ssh_algorithm_down(&mut self, category: &str, name: &str) -> AppProjection {
        self.move_editor_ssh_algorithm_by(category, name, 1);
        self.projection()
    }

    fn move_editor_ssh_algorithm_by(&mut self, category: &str, name: &str, delta: i32) {
        let Some(category) = SshAlgorithmCategory::from_name(category) else {
            return;
        };
        let (from, to) = {
            let list = self.editor.ssh_algorithms.algorithms(category);
            let Some(from) = list
                .iter()
                .position(|existing| existing.as_str() == name.trim())
            else {
                return;
            };
            let Some(to) = from.checked_add_signed(delta as isize) else {
                return;
            };
            if to >= list.len() || from == to {
                return;
            }
            (from, to)
        };
        self.detach_editor_inherit_auth();
        self.editor
            .ssh_algorithms
            .algorithms_mut(category)
            .swap(from, to);
    }

    /// Enabled algorithm rows in projection order: categories in
    /// `SshAlgorithmCategory::ALL` order, entries in the user's allowlist
    /// order. Unknown names preserved from older configs are flagged
    /// `supported = false` (and `legacy = false`).
    pub(crate) fn editor_ssh_algorithm_enabled_rows(&self) -> Vec<EditorSshAlgorithmRowData> {
        let catalog = supported_algorithm_catalog();
        let mut rows = Vec::new();
        for category in SshAlgorithmCategory::ALL {
            let list = self.editor.ssh_algorithms.algorithms(category);
            let last = list.len().saturating_sub(1);
            for (index, name) in list.iter().enumerate() {
                let info = catalog.info(category, name.as_str());
                rows.push(EditorSshAlgorithmRowData {
                    category: category.name().to_owned(),
                    category_label: category.label().to_owned(),
                    name: name.clone(),
                    supported: info.is_some(),
                    legacy: info.is_some_and(|info| info.legacy),
                    can_move_up: index > 0,
                    can_move_down: index < last,
                });
            }
        }
        rows
    }

    /// Full picker catalog for all five categories: what this build supports,
    /// whether each entry is compatibility-only (`legacy`), and whether it is
    /// currently enabled in the draft.
    pub(crate) fn editor_ssh_algorithm_options(&self) -> Vec<EditorSshAlgorithmOptionData> {
        let catalog = supported_algorithm_catalog();
        let mut options = Vec::new();
        for category in SshAlgorithmCategory::ALL {
            let selected = self.editor.ssh_algorithms.algorithms(category);
            for info in catalog.all(category) {
                options.push(EditorSshAlgorithmOptionData {
                    category: category.name().to_owned(),
                    category_label: category.label().to_owned(),
                    name: info.name.to_owned(),
                    legacy: info.legacy,
                    enabled: selected.iter().any(|name| name.as_str() == info.name),
                });
            }
        }
        options
    }

    fn detach_editor_inherit_auth(&mut self) {
        if self.editor.inherit_auth {
            self.editor.inherit_auth = false;
            self.editor_mirror_parent_auth();
        }
    }

    pub fn update_editor_username(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.username = value.to_owned();
        self.projection()
    }

    pub fn set_editor_auth_method_agent(&mut self) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.auth_method = EditorAuthMethod::Agent;
        self.projection()
    }

    pub fn set_editor_auth_method_password(&mut self) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.auth_method = EditorAuthMethod::Password;
        self.projection()
    }

    pub fn set_editor_auth_method_keyboard_interactive(&mut self) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.auth_method = EditorAuthMethod::KeyboardInteractive;
        self.projection()
    }

    pub fn set_editor_auth_method_private_key(&mut self) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.auth_method = EditorAuthMethod::PrivateKey;
        self.projection()
    }

    pub fn update_editor_password(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.password = value.to_owned();
        self.projection()
    }

    /// SSH-1：Key 认证改为从托管密钥清单选择（`label + algorithm/fingerprint`）。
    ///
    /// 选择即视为迁移：草稿里的 legacy path 标记被清除，保存时只写 `key_id`。
    pub fn select_editor_key(&mut self, index: i32) -> AppProjection {
        let options = self.editor_key_options();
        let Some(option) = usize::try_from(index)
            .ok()
            .and_then(|index| options.get(index))
        else {
            return self.projection();
        };
        self.detach_editor_inherit_auth();
        self.editor.key_id = Some(option.id.clone());
        self.editor.legacy_key_path.clear();
        self.editor.legacy_key_has_passphrase = false;
        if super::plugins::parse_plugin_key_ref(&option.id).is_some() {
            self.set_status_kind(
                "editor-plugin-key-selected",
                format!("Selected plugin key `{}` for this session.", option.label),
                option.label.clone(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "editor-key-selected",
                format!("Selected managed key `{}` for this session.", option.label),
                option.label.clone(),
                String::new(),
            );
        }
        self.projection()
    }

    pub fn set_editor_proxy_mode_none(&mut self) -> AppProjection {
        self.editor.proxy_mode = EditorProxyMode::None;
        self.editor.proxy_profile_id = None;
        self.editor.inherit_proxy = false;
        self.projection()
    }

    /// NET-1：从托管代理清单选择一条（选择即迁移，保存只写 `proxy_profile_id`）。
    pub fn select_editor_proxy(&mut self, index: i32) -> AppProjection {
        let options = self.managed_proxy_options();
        let Some(option) = usize::try_from(index)
            .ok()
            .and_then(|index| options.get(index))
        else {
            return self.projection();
        };
        self.editor.proxy_mode = EditorProxyMode::Managed;
        self.editor.proxy_profile_id = Some(option.id.clone());
        self.editor.inherit_proxy = false;
        self.set_status_kind(
            "editor-proxy-selected",
            format!(
                "Selected managed proxy `{}` for this session.",
                option.label
            ),
            option.label.clone(),
            String::new(),
        );
        self.projection()
    }

    pub fn set_editor_tunnel_kind_local(&mut self) -> AppProjection {
        self.editor.tunnel_kind = TunnelForwardKind::Local;
        self.projection()
    }

    pub fn set_editor_tunnel_kind_remote(&mut self) -> AppProjection {
        self.editor.tunnel_kind = TunnelForwardKind::Remote;
        self.projection()
    }

    pub fn set_editor_tunnel_kind_dynamic(&mut self) -> AppProjection {
        self.editor.tunnel_kind = TunnelForwardKind::Dynamic;
        self.projection()
    }

    pub fn update_editor_tunnel_bind_host(&mut self, value: &str) -> AppProjection {
        self.editor.tunnel_bind_host = value.to_owned();
        self.projection()
    }

    pub fn update_editor_tunnel_bind_port(&mut self, value: &str) -> AppProjection {
        self.editor.tunnel_bind_port_text = value.to_owned();
        self.projection()
    }

    pub fn update_editor_tunnel_target_host(&mut self, value: &str) -> AppProjection {
        self.editor.tunnel_target_host = value.to_owned();
        self.projection()
    }

    pub fn update_editor_tunnel_target_port(&mut self, value: &str) -> AppProjection {
        self.editor.tunnel_target_port_text = value.to_owned();
        self.projection()
    }

    pub fn add_editor_tunnel_forward(&mut self) -> AppResult<AppProjection> {
        let forward = self.build_editor_tunnel_forward()?;
        self.editor.tunnels.push(forward.clone());
        self.editor.inherit_tunnels = false;
        self.editor.tunnel_bind_port_text.clear();
        self.editor.tunnel_target_host.clear();
        self.editor.tunnel_target_port_text.clear();
        let kind_text = tunnel_kind_label(forward.kind);
        let summary = super::ssh_config::tunnel_forward_summary_body(&forward);
        self.set_status_kind(
            "editor-tunnel-added",
            format!(
                "Added {} tunnel {}.",
                tunnel_kind_label(forward.kind),
                tunnel_forward_summary(&forward)
            ),
            kind_text.to_owned(),
            summary,
        );
        Ok(self.projection())
    }

    pub fn clear_editor_tunnels(&mut self) -> AppProjection {
        self.editor.tunnels.clear();
        self.editor.inherit_tunnels = false;
        self.editor_selected_tunnel = None;
        self.set_status_kind(
            "editor-tunnels-cleared",
            "Cleared all editor tunnel forwards.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    pub fn test_editor_auth(&mut self) -> AppProjection {
        let status = match self.run_editor_auth_test() {
            Ok(status) => status,
            Err(error) => EditorAuthTestStatus::Failed {
                error: error.to_string(),
            },
        };
        let (kind, param_1, param_2) = match &status {
            EditorAuthTestStatus::Hint => ("editor-auth-test-hint", String::new(), String::new()),
            EditorAuthTestStatus::LoadedHint => {
                ("editor-auth-test-loaded", String::new(), String::new())
            }
            EditorAuthTestStatus::Success {
                host_label,
                startup_snippet,
            } => (
                "editor-auth-test-succeeded",
                host_label.clone(),
                startup_snippet.clone(),
            ),
            EditorAuthTestStatus::Failed { error } => {
                ("editor-auth-test-failed", error.clone(), String::new())
            }
        };
        let text = status.legacy_text();
        self.set_status_kind(kind, text, param_1, param_2);
        self.editor_auth_test_status = status;
        self.projection()
    }

    pub fn save_editor_to_saved_session(&mut self) -> AppResult<AppProjection> {
        if self.editor.folder_defaults.is_some() {
            let _ = self.persist_editor_to_saved_session()?;
            return Ok(self.projection());
        }
        let session_id = self.persist_editor_to_saved_session()?;
        self.editor_modal_visible = false;
        self.set_status_kind(
            "editor-saved",
            format!("Saved session editor changes into `{session_id}`."),
            session_id,
            String::new(),
        );
        Ok(self.projection())
    }

    pub fn save_editor_and_connect(&mut self) -> AppResult<AppProjection> {
        if self.editor.folder_defaults.is_some() {
            let _ = self.persist_editor_to_saved_session()?;
            return Ok(self.projection());
        }
        let session_id = self.persist_editor_to_saved_session()?;
        self.editor_modal_visible = false;
        let projection = self.open_saved_session(&session_id)?;
        Ok(projection)
    }

    pub(crate) fn persist_editor_to_saved_session(&mut self) -> AppResult<String> {
        if let Some(target) = self.editor.folder_defaults.clone() {
            return self.persist_folder_defaults_editor(&target);
        }
        let session_type = self.editor.session_type;
        if self.editor.name.trim().is_empty() {
            return Err(AppError::new("editor session name must not be empty"));
        }

        // 已有会话类型固定：草稿只能写回同一种协议，绝不把旧 SSH 会话转成其它类型。
        let existing_profile = self
            .editor
            .target_session_id
            .as_deref()
            .and_then(|existing_id| self.config_document.find_session(existing_id))
            .cloned();
        if let Some(existing) = &existing_profile {
            if existing.session_type != session_type {
                return Err(AppError::new(format!(
                    "session type is fixed once saved: `{}` is {} and cannot be changed to {}",
                    existing.name, existing.session_type, session_type
                )));
            }
        }
        // 校验按生效值：Connection 继承时用 resolve_session_draft 的父级解析值
        // 校验 host/port/serial；Custom 时校验草稿本身。
        let connection_inherited =
            session_type != SessionType::Local && self.editor.inherit_connection;
        let effective_connection = if connection_inherited {
            Some(self.editor_resolved_draft_connection())
        } else {
            None
        };
        // 按协议分别校验：Telnet/Serial 不进入 SSH 端口或认证字段校验。
        let ssh_port = if session_type == SessionType::Ssh {
            let (host, port) = if let Some(resolved) = effective_connection.as_ref() {
                (
                    resolved.session.host.trim().to_owned(),
                    resolved.session.port,
                )
            } else {
                let port = self.editor.port_text.trim().parse::<u16>().map_err(|_| {
                    AppError::new("editor port must be a valid integer between 1 and 65535")
                })?;
                (self.editor.host.trim().to_owned(), port)
            };
            if port == 0 {
                return Err(AppError::new("editor port must be greater than zero"));
            }
            if host.is_empty() {
                return Err(AppError::new("editor host must not be empty"));
            }
            self.validate_editor_ssh_algorithms(&supported_algorithm_catalog())?;
            let draft_port = self
                .editor
                .port_text
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0);
            Some(if connection_inherited {
                draft_port.unwrap_or(port)
            } else {
                port
            })
        } else {
            None
        };
        let telnet_port = if session_type == SessionType::Telnet {
            let (host, port) = if let Some(resolved) = effective_connection.as_ref() {
                (
                    resolved.session.host.trim().to_owned(),
                    resolved.session.port,
                )
            } else {
                let port = self
                    .editor
                    .telnet_port_text
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| {
                        AppError::new(
                            "editor Telnet port must be a valid integer between 1 and 65535",
                        )
                    })?;
                (self.editor.telnet_host.trim().to_owned(), port)
            };
            if port == 0 {
                return Err(AppError::new(
                    "editor Telnet port must be greater than zero",
                ));
            }
            if host.is_empty() {
                return Err(AppError::new("editor Telnet host must not be empty"));
            }
            let draft_port = self
                .editor
                .telnet_port_text
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0);
            Some(if connection_inherited {
                draft_port.unwrap_or(port)
            } else {
                port
            })
        } else {
            None
        };
        if session_type == SessionType::Serial {
            let serial = if let Some(resolved) = effective_connection.as_ref() {
                resolved.session.effective_serial()
            } else {
                self.editor.serial.clone()
            };
            serial
                .validate()
                .map_err(|error| AppError::new(format!("invalid serial settings: {error}")))?;
        }

        let active_host = self.editor_active_host().trim().to_owned();
        let session_id = self
            .editor
            .target_session_id
            .clone()
            .unwrap_or_else(|| self.next_saved_profile_id(&active_host));
        let mut inline_auth: Option<yshell_config::AuthProfile> = None;
        let mut auth_profile_id: Option<String> = None;
        let mut previous_proxy_id: Option<String> = None;
        let mut proxy_profile_id: Option<String> = None;
        if session_type == SessionType::Ssh {
            // --- session-editor：页级 Inherit + auth profile 归属 -------------------
            // Inherit = 会话不写本级 auth 引用（父级链路负责解析）；Custom = 写成
            // 会话自己的 auth profile；父级已有 profile 时先复制（口令/密钥引用原样
            // 保留，用户不必重填）。
            if !self.editor.inherit_auth {
                let own_id = self
                    .config_document
                    .find_session(&session_id)
                    .and_then(|profile| self.config_document.resolve_session_own_auth(profile))
                    .map(|auth| auth.id.clone())
                    .unwrap_or_else(|| yshell_config::generate_opaque_id("auth"));
                self.editor.auth_profile_id = Some(own_id.clone());
                let mut auth_profile = self.build_auth_profile_for_editor(&own_id)?;
                // Private Key 口令：填写即保存（无 Remember）；留空 = 需要时再问。
                self.editor_store_key_passphrase(&mut auth_profile)?;
                auth_profile_id = Some(own_id);
                inline_auth = Some(auth_profile);
            }
            // NET-1：saving a session only writes `proxy_profile_id`; it never creates
            // or overwrites a proxy profile. Legacy per-session references are kept
            // until the user picks a managed profile (or No Proxy) explicitly.
            previous_proxy_id = self
                .config_document
                .find_session(&session_id)
                .and_then(|profile| profile.proxy_profile_id.clone());
            proxy_profile_id = if self.editor.inherit_proxy {
                // 页级 Inherit：不写本级 proxy 引用，解析回落到父级链路。
                None
            } else {
                match self.editor.proxy_mode {
                    EditorProxyMode::None => None,
                    EditorProxyMode::Managed => {
                        let proxy_id = self.editor.proxy_profile_id.clone().ok_or_else(|| {
                            AppError::new("select a managed proxy profile or choose No Proxy")
                        })?;
                        if !self.config_document.proxy_profiles.contains_key(&proxy_id) {
                            return Err(AppError::new(format!(
                                "the selected managed proxy `{proxy_id}` is no longer available; choose another proxy"
                            )));
                        }
                        Some(proxy_id)
                    }
                    EditorProxyMode::Legacy => self.editor.proxy_profile_id.clone(),
                }
            };
        }
        let target_folder_id = self.editor.target_folder_id.trim().to_owned();
        if target_folder_id.is_empty() {
            return Err(AppError::new("editor target folder must not be empty"));
        }

        let session_name = self.allocate_unique_session_name(
            &target_folder_id,
            self.editor.name.trim(),
            self.editor.target_session_id.as_deref(),
        )?;
        let mut profile = match session_type {
            SessionType::Ssh => {
                let mut profile = SessionProfile::new(
                    session_id.clone(),
                    session_name,
                    self.editor.host.trim().to_owned(),
                );
                // 端口与算法已在进入本分支前校验；Ssh 分支必有 Some。
                profile.port = ssh_port.unwrap_or(0);
                profile.username =
                    if self.editor.inherit_auth || self.editor.username.trim().is_empty() {
                        None
                    } else {
                        Some(self.editor.username.trim().to_owned())
                    };
                // 主机密钥策略不属于编辑器状态：保存时保持 `SessionProfile::host_key_policy`
                // 为 None，运行时解析回退到 Strict（known_hosts 严格校验）。
                // 兼容性：旧配置/导入的会话仍可带 `host_key_policy`（见 `yshell_config`），
                // 但用编辑器再保存会清掉该字段——这是有意的，Accept Any 不再是用户可选项；
                // 测试/自动化需要 accept-any 时走 `host_key_policy_override`。
                profile.auth = inline_auth;
                profile.auth_profile_id = None;
                profile.proxy_profile_id = proxy_profile_id.clone();
                // Authentication 页级 Custom：全部写入（username/auth/auth_profile_id/algorithms）；
                // Inherit：四字段全部清空（见上方 auth 构建分支与显示镜像）。
                profile.algorithms = if self.editor.inherit_auth {
                    None
                } else {
                    Some(self.editor.ssh_algorithms.clone())
                };
                profile
            }
            SessionType::Telnet => {
                // Telnet 分支必有 Some（已在进入本分支前校验）。
                let port = telnet_port.unwrap_or(0);
                SessionProfile::new_telnet(
                    session_id.clone(),
                    session_name,
                    self.editor.telnet_host.trim().to_owned(),
                    port,
                )
            }
            SessionType::Serial => {
                let mut serial = self.editor.serial.clone();
                serial.port = serial.port.trim().to_owned();
                SessionProfile::new_serial(session_id.clone(), session_name, serial)
            }
            SessionType::Local => SessionProfile::new_local(session_id.clone(), session_name),
        };
        // 编码对远程协议生效；Local shell 固定 Unicode/UTF-8；Telnet/Serial/Local 的 SSH-only 字段由构造函数保持 None
        // （username / auth / auth_profile_id / proxy_profile_id / login_script /
        // tunnel / algorithms），这里只填各自协议的选项。
        profile.encoding = if session_type == SessionType::Local {
            Encoding::Utf8
        } else {
            self.editor.encoding
        };
        if session_type == SessionType::Telnet {
            profile.telnet = Some(self.editor.telnet.clone());
        }
        // 页级 Custom 标记：Connection 继承时连接字段仍写当前草稿显示缓存
        // （语义仍继承）；Authentication 继承时四个字段已在上方清空。
        profile.explicit_pages = Some(SessionExplicitPages {
            connection: !self.editor.inherit_connection,
            authentication: !self.editor.inherit_auth,
        });
        // --- session-editor：General / Login Script / Tunnels / Terminal Style --
        profile.icon = self.editor_icon_config_value();
        profile.notes = self.editor_notes_config_value();
        if session_type == SessionType::Ssh {
            profile.login_script = if self.editor.inherit_login_script {
                None
            } else {
                Some(LoginScriptProfile {
                    steps: self.editor.login_steps.clone(),
                })
            };
            profile.tunnel = if self.editor.inherit_tunnels {
                None
            } else {
                // Custom + 空列表 = 明确"本会话无隧道"，覆盖父级继承值。
                Some(TunnelProfile {
                    forwards: self.editor.tunnels.clone(),
                })
            };
        }
        profile.terminal = if self.editor.inherit_terminal_style {
            None
        } else {
            match self.editor_terminal_override() {
                Ok(terminal) => terminal,
                Err(error) => {
                    return Err(AppError::new(format!("{}: {}", error.field, error.message)));
                }
            }
        };

        // Ensure the target folder exists in memory and on disk before writing the session file.
        let _ = self.target_saved_sessions_folder_mut(&target_folder_id)?;
        let existing_folder_id = find_session_folder_id(&self.config_document.folders, &session_id);
        let tree = self.config_store.session_tree();
        if existing_folder_id.as_deref() == Some(target_folder_id.as_str()) {
            if self.config_document.find_session(&session_id).is_some() {
                tree.update_session(&mut self.config_document.folders, profile)
                    .map_err(AppError::from_error)?;
            } else {
                tree.add_session(
                    &mut self.config_document.folders,
                    &target_folder_id,
                    profile,
                )
                .map_err(AppError::from_error)?;
            }
        } else {
            if existing_folder_id.is_some() {
                let _ = tree
                    .delete_session(&mut self.config_document.folders, &session_id)
                    .map_err(AppError::from_error)?;
            }
            tree.add_session(
                &mut self.config_document.folders,
                &target_folder_id,
                profile,
            )
            .map_err(AppError::from_error)?;
        }
        // NET-1：迁移后清掉不再被任何会话引用的旧 `<session_id>-proxy`。
        self.cleanup_legacy_proxy(
            &session_id,
            previous_proxy_id.as_deref(),
            proxy_profile_id.as_deref(),
        );
        self.selected_saved_session_id = Some(session_id.clone());
        self.editor.target_session_id = Some(session_id.clone());
        self.editor.auth_profile_id = auth_profile_id;
        self.editor.target_folder_id = target_folder_id;
        Ok(session_id)
    }

    /// 打开 Session Editor 的文件夹默认值编辑模式（复用页级 Inherit/Custom 页面）。
    /// 要求 Folder Editor 正停在已有文件夹上；仅隐藏 Folder Editor，保留其草稿。
    pub fn open_folder_defaults_editor(&mut self, session_type: &str) -> AppResult<AppProjection> {
        if !self.folder_editor.visible || self.folder_editor.is_new {
            return Err(AppError::new(
                "open the folder editor for an existing folder before editing session defaults",
            ));
        }
        let folder_id = self.folder_editor.folder_id.clone();
        let Some(folder) = self.config_document.find_folder(&folder_id).cloned() else {
            return Err(AppError::new(format!(
                "saved-session folder `{folder_id}` was not found"
            )));
        };
        let parsed_type = match session_type.trim().to_ascii_lowercase().as_str() {
            "ssh" => SessionType::Ssh,
            "telnet" => SessionType::Telnet,
            "serial" => SessionType::Serial,
            "local" => {
                return Err(AppError::new(
                    "local sessions have no type-specific folder defaults",
                ));
            }
            other => {
                return Err(AppError::new(format!(
                    "unknown session type `{other}` (expected ssh, telnet, or serial)"
                )));
            }
        };

        self.begin_new_session_editor_draft();
        self.editor.folder_defaults = Some(FolderDefaultsTarget {
            folder_id: folder_id.clone(),
            session_type: parsed_type,
        });
        self.editor.session_type = parsed_type;
        self.editor.target_folder_id = folder_id.clone();
        self.editor.name = folder.name.clone();
        self.editor_section = EditorSection::Connection;
        self.folder_editor.visible = false;
        self.editor_set_theme_baseline(None);

        // Connection 页：文件夹自身有该类型默认值 = Custom 回填自身，否则 Inherit 回填祖先解析值。
        match parsed_type {
            SessionType::Ssh => {
                if let Some(connection) = &folder.ssh_connection {
                    self.editor.inherit_connection = false;
                    self.editor.host = connection.host.clone();
                    self.editor.port_text = connection.port.to_string();
                    self.editor.encoding = connection.encoding;
                } else {
                    self.editor.inherit_connection = true;
                    let parent = self.editor_parent_resolved();
                    self.editor_apply_connection_from_resolved(&parent);
                }
            }
            SessionType::Telnet => {
                if let Some(connection) = &folder.telnet_connection {
                    self.editor.inherit_connection = false;
                    self.editor.telnet_host = connection.host.clone();
                    self.editor.telnet_port_text = connection.port.to_string();
                    self.editor.telnet = TelnetProfile {
                        local_echo: connection.local_echo,
                    };
                    self.editor.encoding = connection.encoding;
                } else {
                    self.editor.inherit_connection = true;
                    let parent = self.editor_parent_resolved();
                    self.editor_apply_connection_from_resolved(&parent);
                }
            }
            SessionType::Serial => {
                if let Some(connection) = &folder.serial_connection {
                    self.editor.inherit_connection = false;
                    self.editor.serial = connection.serial.clone();
                    self.editor.host = connection.serial.port.clone();
                    self.editor.encoding = connection.encoding;
                } else {
                    self.editor.inherit_connection = true;
                    let parent = self.editor_parent_resolved();
                    self.editor_apply_connection_from_resolved(&parent);
                }
            }
            SessionType::Local => unreachable!("local folder defaults are rejected above"),
        }

        // Authentication 页：ss_authentication / legacy auth / legacy auth_profile_id 任一存在即 Custom。
        let has_own_auth = folder.ssh_authentication.is_some()
            || folder.auth.is_some()
            || folder.auth_profile_id.is_some();
        self.editor.inherit_auth = !has_own_auth;
        if let Some(page) = &folder.ssh_authentication {
            let auth = page.auth.clone().or_else(|| {
                page.auth_profile_id
                    .as_deref()
                    .and_then(|id| self.config_document.auth_profiles.get(id))
                    .cloned()
            });
            let auth_profile_id = auth
                .as_ref()
                .map(|auth| auth.id.clone())
                .or_else(|| page.auth_profile_id.clone());
            self.editor_apply_auth_page(
                page.username.as_deref(),
                page.algorithms.as_ref(),
                auth.as_ref(),
                auth_profile_id.as_deref(),
            );
        } else if has_own_auth {
            let auth = self
                .config_document
                .resolve_folder_own_auth(&folder)
                .cloned();
            let auth_profile_id = auth
                .as_ref()
                .map(|auth| auth.id.clone())
                .or_else(|| folder.auth_profile_id.clone());
            self.editor_apply_auth_page(None, None, auth.as_ref(), auth_profile_id.as_deref());
        } else {
            let parent = self.editor_parent_resolved();
            self.editor_apply_auth_page(
                parent.session.username.as_deref(),
                parent.session.algorithms.as_ref(),
                parent.auth.as_ref(),
                parent.session.auth_profile_id.as_deref(),
            );
        }

        // Login Script / Proxy / Tunnels：存在即 Custom 回填自身，否则 Inherit 回填祖先。
        self.editor.inherit_login_script = folder.login_script.is_none();
        self.editor.login_steps = match &folder.login_script {
            Some(script) => script.steps.clone(),
            None => self
                .editor_parent_resolved()
                .login_script
                .map(|script| script.steps)
                .unwrap_or_default(),
        };
        self.editor.inherit_proxy = folder.proxy_profile_id.is_none();
        if let Some(proxy_id) = &folder.proxy_profile_id {
            self.editor.proxy_profile_id = Some(proxy_id.clone());
            self.editor.proxy_mode = if self.config_document.proxy_profiles.contains_key(proxy_id) {
                EditorProxyMode::Managed
            } else {
                EditorProxyMode::Legacy
            };
        } else {
            let parent = self.editor_parent_resolved();
            match parent.proxy.as_ref() {
                Some(proxy) => {
                    self.editor.proxy_mode = EditorProxyMode::Managed;
                    self.editor.proxy_profile_id = Some(proxy.id.clone());
                }
                None => {
                    self.editor.proxy_mode = EditorProxyMode::None;
                    self.editor.proxy_profile_id = None;
                }
            }
        }
        self.editor.inherit_tunnels = folder.tunnel.is_none();
        self.editor.tunnels = match &folder.tunnel {
            Some(tunnel) => tunnel.forwards.clone(),
            None => self.editor_parent_resolved().tunnel.forwards,
        };
        // Appearance 不参与文件夹默认值编辑。
        self.editor.inherit_terminal_style = true;
        self.editor_baseline = Some(self.editor.clone());
        let folder_name = folder.name.clone();
        self.set_status_kind(
            "folder-defaults-opened",
            format!("Opened folder defaults for `{folder_name}`."),
            folder_name,
            String::new(),
        );
        Ok(self.projection())
    }

    /// 构建文件夹默认值的 auth profile：复用会话保存的 auth 构建逻辑，并用
    /// 文件夹自身旧 auth 作为 existing（保留 secret/口令引用），构建后恢复配置。
    fn editor_build_folder_default_auth_profile(
        &mut self,
        own_id: &str,
        existing_own_auth: Option<&yshell_config::AuthProfile>,
    ) -> AppResult<yshell_config::AuthProfile> {
        let previous = match existing_own_auth {
            Some(auth) => self
                .config_document
                .auth_profiles
                .insert(own_id.to_owned(), auth.clone()),
            None => None,
        };
        let result = self.build_auth_profile_for_editor(own_id);
        if existing_own_auth.is_some() {
            match previous {
                Some(old) => {
                    self.config_document
                        .auth_profiles
                        .insert(own_id.to_owned(), old);
                }
                None => {
                    self.config_document.auth_profiles.remove(own_id);
                }
            }
        }
        result
    }

    /// 持久化 folder-defaults 模式草稿：只写当前类型的 Connection、SSH 页
    /// （Authentication/LoginScript/Proxy/Tunnels），不动其它类型与共享页。
    /// 成功后关闭 Session Editor 并返回 Folder Editor（保留其草稿）。
    fn persist_folder_defaults_editor(
        &mut self,
        target: &FolderDefaultsTarget,
    ) -> AppResult<String> {
        let folder_id = target.folder_id.clone();
        let Some(folder) = self.config_document.find_folder(&folder_id).cloned() else {
            return Err(AppError::new(format!(
                "saved-session folder `{folder_id}` was not found"
            )));
        };
        let session_type = target.session_type;

        // --- Connection 页（按当前类型）------------------------------------
        let mut new_ssh_connection: Option<Option<SshConnectionProfile>> = None;
        let mut new_telnet_connection: Option<Option<TelnetConnectionProfile>> = None;
        let mut new_serial_connection: Option<Option<SerialConnectionProfile>> = None;
        match session_type {
            SessionType::Ssh => {
                if self.editor.inherit_connection {
                    new_ssh_connection = Some(None);
                } else {
                    let host = self.editor.host.trim().to_owned();
                    if host.is_empty() {
                        return Err(AppError::new("editor host must not be empty"));
                    }
                    let port = self.editor.port_text.trim().parse::<u16>().map_err(|_| {
                        AppError::new("editor port must be a valid integer between 1 and 65535")
                    })?;
                    if port == 0 {
                        return Err(AppError::new("editor port must be greater than zero"));
                    }
                    new_ssh_connection = Some(Some(SshConnectionProfile {
                        host,
                        port,
                        encoding: self.editor.encoding,
                    }));
                }
            }
            SessionType::Telnet => {
                if self.editor.inherit_connection {
                    new_telnet_connection = Some(None);
                } else {
                    let host = self.editor.telnet_host.trim().to_owned();
                    if host.is_empty() {
                        return Err(AppError::new("editor Telnet host must not be empty"));
                    }
                    let port =
                        self.editor
                            .telnet_port_text
                            .trim()
                            .parse::<u16>()
                            .map_err(|_| {
                                AppError::new(
                                "editor Telnet port must be a valid integer between 1 and 65535",
                            )
                            })?;
                    if port == 0 {
                        return Err(AppError::new(
                            "editor Telnet port must be greater than zero",
                        ));
                    }
                    new_telnet_connection = Some(Some(TelnetConnectionProfile {
                        host,
                        port,
                        encoding: self.editor.encoding,
                        local_echo: self.editor.telnet.local_echo,
                    }));
                }
            }
            SessionType::Serial => {
                if self.editor.inherit_connection {
                    new_serial_connection = Some(None);
                } else {
                    let mut serial = self.editor.serial.clone();
                    serial.port = serial.port.trim().to_owned();
                    serial.validate().map_err(|error| {
                        AppError::new(format!("invalid serial settings: {error}"))
                    })?;
                    new_serial_connection = Some(Some(SerialConnectionProfile {
                        serial,
                        encoding: self.editor.encoding,
                    }));
                }
            }
            SessionType::Local => {
                return Err(AppError::new(
                    "local sessions have no type-specific folder defaults",
                ));
            }
        }

        // --- SSH 专属页：Authentication / Login Script / Proxy / Tunnels --
        let mut new_ssh_authentication: Option<Option<SshAuthenticationProfile>> = None;
        let mut clear_legacy_auth = false;
        let mut new_login_script: Option<Option<LoginScriptProfile>> = None;
        let mut new_proxy_profile_id: Option<Option<String>> = None;
        let mut new_tunnel: Option<Option<TunnelProfile>> = None;
        if session_type == SessionType::Ssh {
            if self.editor.inherit_auth {
                new_ssh_authentication = Some(None);
                clear_legacy_auth = true;
            } else {
                self.validate_editor_ssh_algorithms(&supported_algorithm_catalog())?;
                let own_auth = self
                    .config_document
                    .resolve_folder_own_auth(&folder)
                    .cloned();
                let own_id = own_auth
                    .as_ref()
                    .map(|auth| auth.id.clone())
                    .or_else(|| {
                        folder
                            .ssh_authentication
                            .as_ref()
                            .and_then(|page| page.auth_profile_id.clone())
                    })
                    .or_else(|| folder.auth_profile_id.clone())
                    .unwrap_or_else(|| yshell_config::generate_opaque_id("auth"));
                self.editor.auth_profile_id = Some(own_id.clone());
                let mut auth_profile =
                    self.editor_build_folder_default_auth_profile(&own_id, own_auth.as_ref())?;
                self.editor_store_key_passphrase(&mut auth_profile)?;
                let username = if self.editor.username.trim().is_empty() {
                    None
                } else {
                    Some(self.editor.username.trim().to_owned())
                };
                new_ssh_authentication = Some(Some(SshAuthenticationProfile {
                    username,
                    auth: Some(auth_profile),
                    auth_profile_id: None,
                    algorithms: Some(self.editor.ssh_algorithms.clone()),
                }));
                clear_legacy_auth = true;
            }
            new_login_script = Some(if self.editor.inherit_login_script {
                None
            } else {
                Some(LoginScriptProfile {
                    steps: self.editor.login_steps.clone(),
                })
            });
            new_proxy_profile_id = Some(if self.editor.inherit_proxy {
                None
            } else {
                match self.editor.proxy_mode {
                    EditorProxyMode::None => None,
                    EditorProxyMode::Managed => {
                        let proxy_id = self.editor.proxy_profile_id.clone().ok_or_else(|| {
                            AppError::new("select a managed proxy profile or choose No Proxy")
                        })?;
                        if !self.config_document.proxy_profiles.contains_key(&proxy_id) {
                            return Err(AppError::new(format!(
                                "the selected managed proxy `{proxy_id}` is no longer available; choose another proxy"
                            )));
                        }
                        Some(proxy_id)
                    }
                    EditorProxyMode::Legacy => self.editor.proxy_profile_id.clone(),
                }
            });
            new_tunnel = Some(if self.editor.inherit_tunnels {
                None
            } else {
                Some(TunnelProfile {
                    forwards: self.editor.tunnels.clone(),
                })
            });
        }

        {
            let Some(folder_mut) = self.config_document.find_folder_mut(&folder_id) else {
                return Err(AppError::new(format!(
                    "saved-session folder `{folder_id}` was not found"
                )));
            };
            if let Some(value) = new_ssh_connection {
                folder_mut.ssh_connection = value;
            }
            if let Some(value) = new_telnet_connection {
                folder_mut.telnet_connection = value;
            }
            if let Some(value) = new_serial_connection {
                folder_mut.serial_connection = value;
            }
            if let Some(value) = new_ssh_authentication {
                folder_mut.ssh_authentication = value;
            }
            if clear_legacy_auth {
                folder_mut.auth = None;
                folder_mut.auth_profile_id = None;
            }
            if let Some(value) = new_login_script {
                folder_mut.login_script = value;
            }
            if let Some(value) = new_proxy_profile_id {
                folder_mut.proxy_profile_id = value;
            }
            if let Some(value) = new_tunnel {
                folder_mut.tunnel = value;
            }
        }
        self.config_store
            .session_tree()
            .save_folder_meta(&self.config_document.folders, &folder_id)
            .map_err(AppError::from_error)?;

        // 返回 Folder Editor（保留其未保存的共享默认值草稿，不重载）。
        self.editor_modal_visible = false;
        self.editor_discard_dialog_visible = false;
        self.editor_baseline = None;
        self.editor_clear_sub_dialogs();
        self.folder_editor.visible = true;
        self.editor.folder_defaults = None;
        let folder_name = self
            .config_document
            .find_folder(&folder_id)
            .map(|folder| folder.name.clone())
            .unwrap_or_default();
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
        Ok(folder_id)
    }

    /// Private Key 口令：非空时写入 secret store 并挂到该 auth profile。
    fn editor_store_key_passphrase(
        &mut self,
        auth_profile: &mut yshell_config::AuthProfile,
    ) -> AppResult<()> {
        // 口令按原样保存（不 trim）：首尾空格可能是口令的一部分。
        if self.editor.passphrase.is_empty()
            || self.editor.auth_method != EditorAuthMethod::PrivateKey
            || self
                .editor
                .key_id
                .as_deref()
                .is_some_and(|key_id| super::plugins::parse_plugin_key_ref(key_id).is_some())
        {
            return Ok(());
        }
        let existing_key = match &auth_profile.method {
            ConfigAuthMethod::PrivateKey {
                passphrase_secret_key,
                ..
            } => passphrase_secret_key
                .as_ref()
                .filter(|key| !key.trim().is_empty())
                .cloned(),
            _ => None,
        };
        let secret_key =
            existing_key.unwrap_or_else(|| yshell_config::generate_opaque_id("secret"));
        self.store_secret_value(&secret_key, &self.editor.passphrase)?;
        if let ConfigAuthMethod::PrivateKey {
            passphrase_secret_key,
            ..
        } = &mut auth_profile.method
        {
            *passphrase_secret_key = Some(secret_key);
        }
        Ok(())
    }

    pub(crate) fn editor_target_parts(&self) -> (bool, String) {
        match &self.editor.target_session_id {
            Some(id) => (true, id.clone()),
            None => (false, String::new()),
        }
    }

    /// 被编辑会话的 auth profile id：优先沿用加载时记录的 id（兼容自定义 id 的
    /// 旧配置），新会话回退到 `{session_id}-auth` 约定。
    pub(crate) fn editor_auth_profile_id(&self) -> Option<String> {
        self.editor.auth_profile_id.clone().or_else(|| {
            self.editor
                .target_session_id
                .as_deref()
                .map(|session_id| format!("{session_id}-auth"))
        })
    }

    pub(crate) fn editor_tunnel_summary_rows_text(&self) -> String {
        self.editor
            .tunnels
            .iter()
            .take(4)
            .map(tunnel_forward_summary)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// NET-1：托管代理下拉的选中下标（无选中/legacy/悬空 → -1）。
    pub(crate) fn editor_proxy_selected_index(&self, options: &[ProxyProfileOptionData]) -> i32 {
        if self.editor.proxy_mode != EditorProxyMode::Managed {
            return -1;
        }
        self.editor
            .proxy_profile_id
            .as_deref()
            .and_then(|proxy_id| options.iter().position(|option| option.id == proxy_id))
            .map(|index| i32::try_from(index).unwrap_or(i32::MAX))
            .unwrap_or(-1)
    }

    /// NET-1：选中托管代理的只读摘要（协议 · 地址 · 用户名 · 口令状态）。
    pub(crate) fn editor_proxy_selected_detail(&self) -> String {
        if self.editor.proxy_mode != EditorProxyMode::Managed {
            return String::new();
        }
        let Some(proxy_id) = self.editor.proxy_profile_id.as_deref() else {
            return String::new();
        };
        self.config_document
            .proxy_profiles
            .get(proxy_id)
            .map(proxy_summary_line)
            .unwrap_or_default()
    }

    /// NET-1：旧 per-session / 悬空代理引用的只读摘要；非 legacy 模式为空。
    pub(crate) fn editor_proxy_legacy_text(&self) -> String {
        if self.editor.proxy_mode != EditorProxyMode::Legacy {
            return String::new();
        }
        let Some(proxy_id) = self.editor.proxy_profile_id.as_deref() else {
            return String::new();
        };
        match self.config_document.proxy_profiles.get(proxy_id) {
            Some(profile) => format!("{} (`{proxy_id}`)", proxy_summary_line(profile)),
            None => {
                format!("Missing proxy profile `{proxy_id}` (legacy per-session proxy reference).")
            }
        }
    }

    /// Selected managed profile disappeared from the config (e.g. deleted while
    /// the editor stayed open); saving would produce a dangling reference.
    pub(crate) fn editor_proxy_selected_missing(&self) -> bool {
        self.editor.proxy_mode == EditorProxyMode::Managed
            && self
                .editor
                .proxy_profile_id
                .as_deref()
                .is_some_and(|proxy_id| !self.config_document.proxy_profiles.contains_key(proxy_id))
    }

    pub(crate) fn editor_folder_parts(&self) -> (String, String, bool) {
        self.editor_folder_choices()
            .into_iter()
            .find(|choice| choice.id == self.editor.target_folder_id)
            .map(|choice| (choice.path_label, choice.id, true))
            .unwrap_or_else(|| (String::new(), self.editor.target_folder_id.clone(), false))
    }

    pub(crate) fn editor_folder_legacy_text(&self) -> String {
        let (label, id, known) = self.editor_folder_parts();
        if known {
            format!("{label} ({id})")
        } else {
            format!("Unknown folder ({id})")
        }
    }

    pub(crate) fn editor_folder_choices(&self) -> Vec<EditorFolderChoice> {
        let mut choices = Vec::new();
        collect_editor_folder_choices(&self.config_document.folders, &mut Vec::new(), &mut choices);
        if !choices
            .iter()
            .any(|choice| choice.id == SAVED_SESSIONS_FOLDER_ID)
        {
            choices.insert(
                0,
                EditorFolderChoice {
                    id: SAVED_SESSIONS_FOLDER_ID.to_owned(),
                    path_label: SAVED_SESSIONS_FOLDER_NAME.to_owned(),
                },
            );
        }
        if choices.is_empty() {
            choices.push(EditorFolderChoice {
                id: SAVED_SESSIONS_FOLDER_ID.to_owned(),
                path_label: SAVED_SESSIONS_FOLDER_NAME.to_owned(),
            });
        }
        choices
    }

    pub(crate) fn rotate_editor_folder(&mut self, forward: bool) {
        let choices = self.editor_folder_choices();
        if choices.is_empty() {
            self.editor.target_folder_id = SAVED_SESSIONS_FOLDER_ID.to_owned();
            return;
        }
        let current_index = choices
            .iter()
            .position(|choice| choice.id == self.editor.target_folder_id)
            .unwrap_or(0);
        let len = choices.len();
        let next_index = if forward {
            (current_index + 1) % len
        } else if current_index == 0 {
            len - 1
        } else {
            current_index - 1
        };
        self.editor.target_folder_id = choices[next_index].id.clone();
    }
}

/// N5：Session Editor 的 Appearance/Terminal 覆盖草稿（含继承来源）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionThemeDraft {
    pub(crate) theme: ThemeDraft,
    pub(crate) scrollback_lines: ThemeFieldDraft,
    pub(crate) scrollback_max_cells: ThemeFieldDraft,
    /// Parent resolution (target folder chain + global) for inherited fields.
    pub(crate) parent: TerminalProfile,
    pub(crate) sources: ThemeSources,
}

impl Default for SessionThemeDraft {
    fn default() -> Self {
        let parent = TerminalProfile::default();
        Self {
            theme: ThemeDraft::from_resolved(&parent, None, &ThemeCatalog::default()),
            scrollback_lines: ThemeFieldDraft {
                text: parent.scrollback_lines.to_string(),
                explicit: false,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: parent.scrollback_max_cells.to_string(),
                explicit: false,
            },
            sources: ThemeSources::resolve(&[], &parent, &LoggingProfile::default()),
            parent,
        }
    }
}

impl SessionThemeDraft {
    pub(crate) fn new(
        parent: TerminalProfile,
        sources: ThemeSources,
        own: Option<&TerminalProfile>,
        catalog: &ThemeCatalog,
    ) -> Self {
        let current = own.unwrap_or(&parent);
        // The saved `TerminalProfile` has plain integers for both scrollback
        // fields (no explicit flags). Treat an own value equal to the resolved
        // parent as inherited so an untouched field round-trips as Inherit
        // instead of becoming an explicit override after Save + reopen
        // (BUG-11-2).
        let lines_explicit =
            own.is_some_and(|profile| profile.scrollback_lines != parent.scrollback_lines);
        let cells_explicit =
            own.is_some_and(|profile| profile.scrollback_max_cells != parent.scrollback_max_cells);
        Self {
            theme: ThemeDraft::from_resolved(&parent, own, catalog),
            scrollback_lines: ThemeFieldDraft {
                text: current.scrollback_lines.to_string(),
                explicit: lines_explicit,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: current.scrollback_max_cells.to_string(),
                explicit: cells_explicit,
            },
            sources,
            parent,
        }
    }

    fn has_explicit_field(&self) -> bool {
        self.theme.has_explicit_field()
            || self.scrollback_lines.explicit
            || self.scrollback_max_cells.explicit
    }

    /// Whole-page override switch: `explicit == true` turns every Appearance
    /// field (theme reference / fonts / scrollback) into a local override
    /// seeded with the currently displayed effective value; `false` is only
    /// ever paired with the full parent reset in
    /// [`AppRuntime::set_editor_inherit_terminal_style`].
    fn set_all_explicit(&mut self, explicit: bool) {
        self.theme.color_scheme.explicit = explicit;
        self.theme.font_family.explicit = explicit;
        self.theme.font_size.explicit = explicit;
        self.theme.backup_font.explicit = explicit;
        self.scrollback_lines.explicit = explicit;
        self.scrollback_max_cells.explicit = explicit;
    }

    fn refresh_sources(
        &mut self,
        parent: TerminalProfile,
        sources: ThemeSources,
        catalog: &ThemeCatalog,
    ) {
        self.theme.refresh_inherited(&parent, catalog);
        if !self.scrollback_lines.explicit {
            self.scrollback_lines.text = parent.scrollback_lines.to_string();
        }
        if !self.scrollback_max_cells.explicit {
            self.scrollback_max_cells.text = parent.scrollback_max_cells.to_string();
        }
        self.parent = parent;
        self.sources = sources;
    }
}

impl AppRuntime {
    /// Recomputes the editor theme baseline for its target folder.
    ///
    /// `own` is the edited session's own terminal override (None for a new
    /// session); explicit flags are taken from it.
    pub(crate) fn editor_set_theme_baseline(&mut self, own: Option<&TerminalProfile>) {
        // folder-defaults 模式下 Appearance 不参与，继承来源只看当前文件夹的祖先。
        let folder_id = self.editor_parent_folder_id();
        let parent = self.terminal_profile_for_draft(Some(&folder_id));
        let chain = self.config_document.folder_chain_to(&folder_id);
        let sources = ThemeSources::resolve(
            &chain,
            &self.config_document.terminal,
            &self.config_document.logging,
        );
        self.editor.theme = SessionThemeDraft::new(parent, sources, own, &self.theme_catalog);
    }

    /// Recomputes inherit sources after the target folder changed, keeping the
    /// explicit values the user already typed.
    pub(crate) fn editor_refresh_theme_for_folder(&mut self) {
        let folder_id = self.editor_parent_folder_id();
        let parent = self.terminal_profile_for_draft(Some(&folder_id));
        let chain = self.config_document.folder_chain_to(&folder_id);
        let sources = ThemeSources::resolve(
            &chain,
            &self.config_document.terminal,
            &self.config_document.logging,
        );
        self.editor
            .theme
            .refresh_sources(parent, sources, &self.theme_catalog);
    }

    /// Applies a three-state action to one editor theme field.
    pub fn editor_theme_field_action(
        &mut self,
        key: &str,
        action: ThemeFieldAction,
    ) -> AppProjection {
        let explicit = matches!(action, ThemeFieldAction::SetExplicit);
        let parent = self.editor.theme.parent.clone();
        if explicit {
            // Page-level Inherit is all-or-nothing: turning this page Custom
            // materialises every field from the effective inherited value.
            self.editor.inherit_terminal_style = false;
            self.editor.theme.set_all_explicit(true);
        }
        if let Some(field) = self.editor.theme.theme.field_mut(key) {
            field.explicit = explicit;
        }
        match key {
            KEY_SCROLLBACK_LINES => {
                let field = &mut self.editor.theme.scrollback_lines;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent.scrollback_lines.to_string();
                }
            }
            KEY_SCROLLBACK_MAX_CELLS => {
                let field = &mut self.editor.theme.scrollback_max_cells;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent.scrollback_max_cells.to_string();
                }
            }
            _ => {}
        }
        // Legacy per-field "back to Inherit" actions keep the page Custom
        // while an override remains; the page inherits again when the last
        // override is cleared.
        if !explicit && !self.editor.theme.has_explicit_field() {
            self.editor.inherit_terminal_style = true;
        }
        self.projection()
    }

    /// Updates the draft text of one editor theme field (typing implies an
    /// explicit override at the session level).
    pub fn update_editor_theme_field(&mut self, key: &str, value: &str) -> AppProjection {
        if self.editor.inherit_terminal_style {
            self.editor.inherit_terminal_style = false;
            self.editor.theme.set_all_explicit(true);
        }
        if let Some(field) = self.editor.theme.theme.field_mut(key) {
            field.text = value.to_owned();
            field.explicit = true;
        } else {
            match key {
                KEY_SCROLLBACK_LINES => {
                    self.editor.theme.scrollback_lines.text = value.to_owned();
                    self.editor.theme.scrollback_lines.explicit = true;
                }
                KEY_SCROLLBACK_MAX_CELLS => {
                    self.editor.theme.scrollback_max_cells.text = value.to_owned();
                    self.editor.theme.scrollback_max_cells.explicit = true;
                }
                _ => {}
            }
        }
        self.projection()
    }

    /// Picks a color scheme for the edited session (built-in + user themes).
    pub fn select_editor_scheme_index(&mut self, index: i32) -> AppProjection {
        if let Some(id) = color_scheme_id_at(&self.theme_catalog, index) {
            if self.editor.inherit_terminal_style {
                self.editor.inherit_terminal_style = false;
                self.editor.theme.set_all_explicit(true);
            }
            let field = &mut self.editor.theme.theme.color_scheme;
            field.text = id;
            field.explicit = true;
        }
        self.projection()
    }

    /// Picks a font family preset for the edited session.
    pub fn select_editor_font_index(&mut self, index: i32) -> AppProjection {
        let labels = appearance_font_preset_labels();
        if let Ok(index) = usize::try_from(index) {
            if let Some(label) = labels.get(index) {
                if self.editor.inherit_terminal_style {
                    self.editor.inherit_terminal_style = false;
                    self.editor.theme.set_all_explicit(true);
                }
                let field = &mut self.editor.theme.theme.font_family;
                field.text = label.clone();
                field.explicit = true;
            }
        }
        self.projection()
    }

    /// Drops every theme override of the edited session（= 回到父级 Inherit）。
    pub fn reset_all_editor_theme(&mut self) -> AppProjection {
        let parent = self.editor.theme.parent.clone();
        let sources = self.editor.theme.sources.clone();
        self.editor.theme = SessionThemeDraft {
            theme: ThemeDraft::from_resolved(&parent, None, &self.theme_catalog),
            scrollback_lines: ThemeFieldDraft {
                text: parent.scrollback_lines.to_string(),
                explicit: false,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: parent.scrollback_max_cells.to_string(),
                explicit: false,
            },
            sources,
            parent,
        };
        self.editor.inherit_terminal_style = true;
        self.projection()
    }

    /// Terminal Style 下拉的选项名（内置 + 用户配色）。
    pub(crate) fn editor_scheme_option_names(&self) -> Vec<String> {
        super::theme::color_scheme_option_names(&self.theme_catalog)
    }

    /// Terminal Style 下拉的当前下标（按生效配色解析）。
    pub(crate) fn editor_scheme_selected_index(&self) -> i32 {
        let scheme = self
            .editor_theme_resolved_terminal()
            .color_scheme
            .unwrap_or_else(|| "yshell-default".to_owned());
        super::theme::color_scheme_index(&self.theme_catalog, &scheme)
    }

    /// Appearance rows of the Session Editor.
    pub(crate) fn editor_appearance_fields(&self) -> Vec<TriStateFieldData> {
        let draft = &self.editor.theme;
        let resolved = self.editor_theme_resolved_terminal();
        let palette = resolve_palette(&resolved, &self.theme_catalog);
        let scheme_label = resolved
            .color_scheme
            .as_deref()
            .map(|id| scheme_display_name(id, &self.theme_catalog))
            .unwrap_or_else(|| "gTerm Default".to_owned());
        theme_field_rows(
            &draft.theme,
            &draft.sources,
            "local-session",
            palette,
            scheme_label,
            &self.theme_catalog,
        )
    }

    /// Terminal rows of the Session Editor (scrollback).
    pub(crate) fn editor_terminal_fields(&self) -> Vec<TriStateFieldData> {
        let draft = &self.editor.theme;
        vec![
            TriStateFieldData::new(
                KEY_SCROLLBACK_LINES,
                "Scrollback lines",
                "Per session",
                "number",
                &draft.scrollback_lines,
                &draft.sources.scrollback_lines,
                "local-session",
            ),
            TriStateFieldData::new(
                KEY_SCROLLBACK_MAX_CELLS,
                "Scrollback memory cap",
                "Cells kept per session",
                "number",
                &draft.scrollback_max_cells,
                &draft.sources.scrollback_max_cells,
                "local-session",
            ),
        ]
    }

    /// Terminal profile the editor is currently showing (draft applied over
    /// the parent resolution).
    pub(crate) fn editor_theme_resolved_terminal(&self) -> TerminalProfile {
        let draft = &self.editor.theme;
        let mut terminal = draft.parent.clone();
        let _ = draft
            .theme
            .write_into(&mut terminal, &draft.parent, &self.theme_catalog);
        terminal
    }

    /// Validates the theme draft and returns the session terminal override.
    pub(crate) fn editor_terminal_override(
        &self,
    ) -> Result<Option<TerminalProfile>, ThemeFieldError> {
        let draft = &self.editor.theme;
        if !draft.has_explicit_field() {
            return Ok(None);
        }
        let mut terminal = draft.parent.clone();
        draft
            .theme
            .write_into(&mut terminal, &draft.parent, &self.theme_catalog)?;
        terminal.scrollback_lines = parse_scrollback(
            &draft.scrollback_lines,
            draft.parent.scrollback_lines,
            SETTINGS_SCROLLBACK_LINES_MIN,
            SETTINGS_SCROLLBACK_LINES_MAX,
            KEY_SCROLLBACK_LINES,
        )?;
        terminal.scrollback_max_cells = parse_scrollback(
            &draft.scrollback_max_cells,
            draft.parent.scrollback_max_cells,
            SETTINGS_SCROLLBACK_MAX_CELLS_MIN,
            SETTINGS_SCROLLBACK_MAX_CELLS_MAX,
            KEY_SCROLLBACK_MAX_CELLS,
        )?;
        Ok(Some(terminal))
    }
}
/// Value-only auth-test result for the session editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditorAuthTestStatus {
    /// Nothing tested yet (fresh editor).
    Hint,
    /// A saved session was loaded into the editor.
    LoadedHint,
    Success {
        host_label: String,
        startup_snippet: String,
    },
    Failed {
        error: String,
    },
}

impl EditorAuthTestStatus {
    pub(crate) const fn kind_id(&self) -> &'static str {
        match self {
            Self::Hint => "hint",
            Self::LoadedHint => "loaded",
            Self::Success { .. } => "success",
            Self::Failed { .. } => "failed",
        }
    }

    pub(crate) fn host_label(&self) -> &str {
        match self {
            Self::Success { host_label, .. } => host_label,
            _ => "",
        }
    }

    pub(crate) fn startup_snippet(&self) -> &str {
        match self {
            Self::Success {
                startup_snippet, ..
            } => startup_snippet,
            _ => "",
        }
    }

    pub(crate) fn error(&self) -> &str {
        match self {
            Self::Failed { error } => error,
            _ => "",
        }
    }

    /// English sentence kept only for the not-yet-migrated status bar channel.
    pub(crate) fn legacy_text(&self) -> String {
        match self {
            Self::Hint => {
                "Run Auth Test to validate the current editor fields without saving.".to_owned()
            }
            Self::LoadedHint => {
                "Saved session loaded. Run Auth Test to check the current form before saving."
                    .to_owned()
            }
            Self::Success {
                host_label,
                startup_snippet,
            } => {
                if startup_snippet.is_empty() {
                    format!("Auth test succeeded for {host_label}.")
                } else {
                    format!("Auth test succeeded for {host_label}. Startup: {startup_snippet}")
                }
            }
            Self::Failed { error } => format!("Auth test failed: {error}"),
        }
    }
}

/// Order of the selectable session types in the editor (`0` SSH, `1` Telnet,
/// `2` serial, `3` local).
const SESSION_EDITOR_TYPE_ORDER: [SessionType; 4] = [
    SessionType::Ssh,
    SessionType::Telnet,
    SessionType::Serial,
    SessionType::Local,
];

/// Order of the Telnet local-echo choices (`0` auto, `1` force local,
/// `2` disabled).
const TELNET_LOCAL_ECHO_ORDER: [TelnetLocalEcho; 3] = [
    TelnetLocalEcho::Auto,
    TelnetLocalEcho::ForceLocal,
    TelnetLocalEcho::Disabled,
];

const SERIAL_PARITY_ORDER: [SerialParity; 3] =
    [SerialParity::None, SerialParity::Odd, SerialParity::Even];

const SERIAL_STOP_BITS_ORDER: [SerialStopBits; 2] = [SerialStopBits::One, SerialStopBits::Two];

const SERIAL_FLOW_CONTROL_ORDER: [SerialFlowControl; 3] = [
    SerialFlowControl::None,
    SerialFlowControl::Software,
    SerialFlowControl::Hardware,
];

const SERIAL_NEWLINE_ORDER: [SerialNewline; 3] =
    [SerialNewline::Cr, SerialNewline::Lf, SerialNewline::CrLf];

fn session_type_label(session_type: SessionType) -> &'static str {
    match session_type {
        SessionType::Ssh => "SSH",
        SessionType::Telnet => "Telnet",
        SessionType::Serial => "Serial",
        SessionType::Local => "Local",
    }
}

fn serial_parity_label(parity: SerialParity) -> &'static str {
    match parity {
        SerialParity::None => "none",
        SerialParity::Odd => "odd",
        SerialParity::Even => "even",
        SerialParity::Mark => "mark",
        SerialParity::Space => "space",
    }
}

/// Position of `current` in an editor option order; `-1` when absent.
fn option_index<T: PartialEq>(options: &[T], current: &T) -> i32 {
    options
        .iter()
        .position(|option| option == current)
        .map_or(-1, |index| i32::try_from(index).unwrap_or(i32::MAX))
}

/// Option at `index` when it is a valid in-range non-negative index.
fn option_at<T: Copy>(options: &[T], index: i32) -> Option<T> {
    usize::try_from(index)
        .ok()
        .and_then(|index| options.get(index))
        .copied()
}

fn serial_newline_from_id(id: &str) -> Option<SerialNewline> {
    match id.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "cr" => Some(SerialNewline::Cr),
        "lf" => Some(SerialNewline::Lf),
        "cr_lf" | "crlf" => Some(SerialNewline::CrLf),
        _ => None,
    }
}

/// One selectable session type for the type picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorSessionTypeOptionData {
    /// `ssh` | `telnet` | `serial` | `local`
    pub(crate) id: String,
    pub(crate) label: String,
}

/// One character-encoding choice, in `Encoding::ALL` order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorEncodingOptionData {
    /// Canonical encoding id (`utf-8`, `gbk`, ...).
    pub(crate) id: String,
    pub(crate) label: String,
    /// Catalog group label.
    pub(crate) group: String,
}

/// One enabled SSH algorithm, in the user's allowlist order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorSshAlgorithmRowData {
    /// `kex` | `host_key` | `cipher` | `mac` | `compression`
    pub(crate) category: String,
    pub(crate) category_label: String,
    pub(crate) name: String,
    /// Present in this build's catalog. `false` = old config name preserved
    /// verbatim; saving fails with the specific unsupported name until the
    /// user removes it.
    pub(crate) supported: bool,
    /// Compatibility-only algorithm in this build's catalog.
    pub(crate) legacy: bool,
    pub(crate) can_move_up: bool,
    pub(crate) can_move_down: bool,
}

/// One picker entry from this build's SSH catalog (all five categories).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorSshAlgorithmOptionData {
    /// `kex` | `host_key` | `cipher` | `mac` | `compression`
    pub(crate) category: String,
    pub(crate) category_label: String,
    pub(crate) name: String,
    /// Compatibility-only algorithm in this build's catalog.
    pub(crate) legacy: bool,
    /// Currently present in the draft allowlist for this category.
    pub(crate) enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorAuthMethod {
    Agent,
    Password,
    KeyboardInteractive,
    PrivateKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorProxyMode {
    /// No proxy for this session.
    None,
    /// A managed profile selected from the proxy manager.
    Managed,
    /// Legacy per-session profile (or a dangling reference) kept readable and
    /// connectable until the user picks a managed profile.
    Legacy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorSection {
    General,
    Connection,
    Authentication,
    LoginScript,
    Sftp,
    Tunnels,
    Proxy,
    Advanced,
    Appearance,
}

impl EditorProxyMode {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Managed => "managed",
            Self::Legacy => "legacy",
        }
    }
}

impl EditorSection {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Connection => "connection",
            Self::Authentication => "authentication",
            Self::LoginScript => "login-script",
            Self::Sftp => "sftp",
            Self::Tunnels => "tunnels",
            Self::Proxy => "proxy",
            Self::Advanced => "advanced",
            // 原 Appearance：本波按原型改名 Terminal Style（内部变体名保留，
            // 因为 `runtime/theme.rs` 引用它；label 才是 UI/接线用的 section 值）。
            Self::Appearance => "terminal-style",
        }
    }
}

impl EditorAuthMethod {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Password => "password",
            Self::KeyboardInteractive => "keyboard_interactive",
            Self::PrivateKey => "private_key",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionEditorDraft {
    pub(crate) target_session_id: Option<String>,
    /// 被编辑会话当前引用的 auth profile id（保留自定义 id，保存时原地更新）。
    pub(crate) auth_profile_id: Option<String>,
    // --- session-editor：General（Icon / Notes）--------------------------------
    /// Icon 引用：空 = Default，内置预设 id（`server` / `database` / `cloud` …），
    /// 其余按自定义图片路径。
    pub(crate) icon: String,
    /// Notes 草稿（保存进 `SessionProfile.notes` / `FolderProfile.notes`）。
    pub(crate) notes: String,
    // --- session-editor：页级 Inherit -----------------------------------------
    /// Connection 页级 Inherit：true = 连接参数（主机/端口/串口/Telnet/编码）按当前会话类型继承父级。
    pub(crate) inherit_connection: bool,
    /// Authentication 页级 Inherit：true = 使用父级解析值，保存不写本级 auth。
    pub(crate) inherit_auth: bool,
    /// Login Script 页级 Inherit。
    pub(crate) inherit_login_script: bool,
    /// Proxy 页级 Inherit。
    pub(crate) inherit_proxy: bool,
    /// Tunnels 页级 Inherit。
    pub(crate) inherit_tunnels: bool,
    /// Terminal Style 页级 Inherit。
    pub(crate) inherit_terminal_style: bool,
    /// `Some` when this draft edits a folder's per-type default pages instead
    /// of a saved session (folder-defaults mode).
    pub(crate) folder_defaults: Option<FolderDefaultsTarget>,
    // --- session-editor：Login Script / 密钥口令 ------------------------------
    /// Login Script 步骤（生效列表：继承时 = 父级解析值，自定义时 = 本级步骤）。
    pub(crate) login_steps: Vec<LoginStep>,
    /// Private Key 口令草稿：填写即保存，留空 = 需要时再问（无 Remember）。
    pub(crate) passphrase: String,
    /// Icon 下拉是否停在「Custom image」上（尚未 Browse 到文件时 `icon` 仍为空；
    /// config 只存最终引用，不存这个 UI 选择态）。
    pub(crate) icon_selected_custom: bool,
    pub(crate) target_folder_id: String,
    pub(crate) name: String,
    pub(crate) host: String,
    pub(crate) port_text: String,
    /// Transport type of the session being edited. Existing saved sessions
    /// keep their fixed type; only a new draft may switch protocols.
    pub(crate) session_type: SessionType,
    /// Character encoding shared by every protocol (default UTF-8).
    pub(crate) encoding: Encoding,
    /// Telnet target host/port, kept apart from the SSH fields so switching a
    /// new draft's type never discards the SSH values already typed.
    pub(crate) telnet_host: String,
    pub(crate) telnet_port_text: String,
    /// Telnet options (local echo).
    pub(crate) telnet: TelnetProfile,
    /// Serial line options (port, baud rate, data bits, parity, stop bits,
    /// flow control, local echo, newline, DTR/RTS, hex display).
    pub(crate) serial: SerialProfile,
    /// SSH algorithm policy loaded from the profile's effective policy and
    /// edited in the five category lists.
    pub(crate) ssh_algorithms: SshAlgorithmPolicy,
    pub(crate) username: String,
    pub(crate) auth_method: EditorAuthMethod,
    pub(crate) password: String,
    /// 选中的托管私钥 id（`AuthMethod::PrivateKey::key_id`）；保存时优先写它。
    pub(crate) key_id: Option<String>,
    /// 旧配置里 path-only 的私钥路径：只读展示，保存时原样保留以便旧会话仍可连接。
    /// 用户从选择器里选中托管密钥后该字段清空（迁移）。
    pub(crate) legacy_key_path: String,
    /// 旧 path-only 私钥在 secret store 里是否有已保存口令（只读提示/连接时复用）。
    pub(crate) legacy_key_has_passphrase: bool,
    /// Edit mode: a password / keyboard-interactive secret is already stored.
    /// Empty password field means "keep existing" rather than "missing".
    pub(crate) has_stored_password: bool,
    pub(crate) proxy_mode: EditorProxyMode,
    /// NET-1: managed profile id (`Managed`) or legacy per-session id
    /// (`Legacy`). Saving writes it verbatim to `SessionProfile.proxy_profile_id`.
    pub(crate) proxy_profile_id: Option<String>,
    pub(crate) tunnel_kind: TunnelForwardKind,
    pub(crate) tunnel_bind_host: String,
    pub(crate) tunnel_bind_port_text: String,
    pub(crate) tunnel_target_host: String,
    pub(crate) tunnel_target_port_text: String,
    pub(crate) tunnels: Vec<TunnelForward>,
    /// N5：Appearance/Terminal 覆盖草稿（三态）。
    pub(crate) theme: SessionThemeDraft,
}

/// Folder-defaults editing target: which folder and which session type's
/// default pages the Session Editor is editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderDefaultsTarget {
    pub(crate) folder_id: String,
    pub(crate) session_type: SessionType,
}

impl Default for SessionEditorDraft {
    fn default() -> Self {
        Self {
            target_session_id: None,
            auth_profile_id: None,
            icon: String::new(),
            notes: String::new(),
            inherit_connection: true,
            inherit_auth: true,
            inherit_login_script: true,
            inherit_proxy: true,
            inherit_tunnels: true,
            inherit_terminal_style: true,
            folder_defaults: None,
            login_steps: Vec::new(),
            passphrase: String::new(),
            icon_selected_custom: false,
            target_folder_id: SAVED_SESSIONS_FOLDER_ID.to_owned(),
            name: String::new(),
            host: String::new(),
            port_text: "22".to_owned(),
            session_type: SessionType::Ssh,
            encoding: Encoding::default(),
            telnet_host: String::new(),
            telnet_port_text: "23".to_owned(),
            telnet: TelnetProfile::default(),
            serial: SerialProfile::default(),
            ssh_algorithms: SshAlgorithmPolicy::default(),
            username: String::new(),
            auth_method: EditorAuthMethod::Agent,
            password: String::new(),
            key_id: None,
            legacy_key_path: String::new(),
            legacy_key_has_passphrase: false,
            has_stored_password: false,
            proxy_mode: EditorProxyMode::None,
            proxy_profile_id: None,
            tunnel_kind: TunnelForwardKind::Local,
            tunnel_bind_host: "127.0.0.1".to_owned(),
            tunnel_bind_port_text: String::new(),
            tunnel_target_host: String::new(),
            tunnel_target_port_text: String::new(),
            tunnels: Vec::new(),
            theme: SessionThemeDraft::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditorFolderChoice {
    pub(crate) id: String,
    pub(crate) path_label: String,
}

pub(crate) fn collect_editor_folder_choices(
    folders: &[FolderProfile],
    ancestors: &mut Vec<String>,
    out: &mut Vec<EditorFolderChoice>,
) {
    for folder in folders {
        ancestors.push(folder.name.clone());
        out.push(EditorFolderChoice {
            id: folder.id.clone(),
            path_label: ancestors.join(" / "),
        });
        collect_editor_folder_choices(&folder.folders, ancestors, out);
        let _ = ancestors.pop();
    }
}

pub(crate) fn parse_port_field(value: &str, invalid_message: &str) -> AppResult<u16> {
    let port = value
        .trim()
        .parse::<u16>()
        .map_err(|_| AppError::new(invalid_message))?;
    if port == 0 {
        return Err(AppError::new("port must be greater than zero"));
    }
    Ok(port)
}

/// NET-1：代理条目的只读摘要（会话编辑器用；不含口令明文）。
pub(crate) fn proxy_summary_line(profile: &ProxyProfile) -> String {
    if profile.is_plugin_provider() {
        return format!(
            "Plugin proxy · {}",
            profile.plugin_id.as_deref().unwrap_or_default().trim()
        );
    }
    let mut line = format!(
        "{} · {}:{}",
        proxy_protocol_display(profile.protocol),
        profile.host.trim(),
        profile.port
    );
    if let Some(username) = profile
        .username
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        line.push_str(&format!(" · user={username}"));
    }
    if profile.password_secret_key.is_some() {
        line.push_str(" · password saved");
    }
    line
}

// ---------------------------------------------------------------------------
// --- session-editor --------------------------------------------------------
// 波 2-B：Session Editor 六分区（General / Authentication / Login Script /
// Proxy / Tunnels / Terminal Style）+ 页级 Inherit + Login Script / Tunnel 子窗。
// 原型：`docs/prototypes/session-editor/`、`docs/prototypes/tunnel-editor/`。
// ---------------------------------------------------------------------------

/// 可页级 Inherit 的分区。顺序 = 投影里 `editor_inherit_sources` 的顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorInheritScope {
    Authentication,
    LoginScript,
    Proxy,
    Tunnels,
    TerminalStyle,
    Connection,
}

impl EditorInheritScope {
    pub(crate) const ALL: [Self; 6] = [
        Self::Authentication,
        Self::LoginScript,
        Self::Proxy,
        Self::Tunnels,
        Self::TerminalStyle,
        Self::Connection,
    ];
}

/// 文件夹是否为该会话类型定义了 Connection 页默认值。
fn folder_defines_connection(folder: &FolderProfile, session_type: SessionType) -> bool {
    match session_type {
        SessionType::Ssh => folder.ssh_connection.is_some(),
        SessionType::Telnet => folder.telnet_connection.is_some(),
        SessionType::Serial => folder.serial_connection.is_some(),
        SessionType::Local => false,
    }
}

/// 页级 Inherit 来源：就近父级文件夹名，或全局。
///
/// 文案在 Slint 侧用 `@tr` 组装（Rust 不投英文句子）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorInheritSourceData {
    /// `folder` | `global`
    pub(crate) kind: String,
    /// 就近定义该分区的父级文件夹名（`kind == "global"` 时为空）。
    pub(crate) param: String,
}

/// Login Script 清单行（Slint `LoginStepRow` 的镜像）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorLoginStepRowData {
    /// `keys` | `wait`
    pub(crate) kind: String,
    /// 步骤名（可空）。
    pub(crate) name: String,
    /// 未命名时的摘要：Keys 原文首行，或 `N ms`。
    pub(crate) detail: String,
}

/// Tunnel 清单行（Slint `TunnelRow` 的镜像）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditorTunnelRowData {
    /// `local` | `remote` | `dynamic`
    pub(crate) kind: String,
    /// 用户命名（可空；空时 Slint 侧回退到类型标签）。
    pub(crate) name: String,
    /// `bind -> target` 摘要（dynamic 只有 bind）。
    pub(crate) route: String,
}

/// Login Script 步骤子窗种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorLoginStepKind {
    Keys,
    Wait,
}

impl EditorLoginStepKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Wait => "wait",
        }
    }

    pub(crate) fn from_label(value: &str) -> Self {
        if value == "wait" {
            Self::Wait
        } else {
            Self::Keys
        }
    }
}

/// Login Script 步骤子窗状态（`login_step_keys` / `login_step_wait`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditorLoginStepDialog {
    pub(crate) kind: EditorLoginStepKind,
    /// 正在编辑的步骤下标；`None` = 新增。
    pub(crate) index: Option<usize>,
    pub(crate) name: String,
    pub(crate) keys: String,
    /// 是否展开 `{host}` / `{username}` 会话令牌。
    pub(crate) tokens: bool,
    pub(crate) millis_text: String,
}

impl EditorLoginStepDialog {
    fn add(kind: EditorLoginStepKind) -> Self {
        Self {
            kind,
            index: None,
            name: String::new(),
            keys: String::new(),
            tokens: false,
            millis_text: "500".to_owned(),
        }
    }

    fn edit(kind: EditorLoginStepKind, index: usize, step: &LoginStep) -> Self {
        let mut dialog = Self {
            kind,
            index: Some(index),
            name: step.name.clone(),
            keys: String::new(),
            tokens: false,
            millis_text: String::new(),
        };
        match &step.action {
            LoginStepAction::Keys { keys, tokens } => {
                dialog.keys = keys.clone();
                dialog.tokens = *tokens;
            }
            LoginStepAction::Wait { millis } => {
                dialog.millis_text = millis.to_string();
            }
        }
        dialog
    }
}

/// Tunnel 子窗状态（`tunnel_editor` 窗）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditorTunnelDialog {
    /// 正在编辑的隧道下标；`None` = 新增。
    pub(crate) index: Option<usize>,
    pub(crate) name: String,
    pub(crate) kind: TunnelForwardKind,
    pub(crate) bind_host: String,
    pub(crate) bind_port_text: String,
    pub(crate) target_host: String,
    pub(crate) target_port_text: String,
    /// On connect：连接后自动启动该转发。
    pub(crate) enabled: bool,
    /// Dynamic SOCKS5 用户名（RFC 1929；为空表示无认证）。当前仅配置文件可写。
    pub(crate) socks5_username: String,
    /// Dynamic SOCKS5 密码（随 `socks5_username`；仅编辑时保留，不投影）。
    pub(crate) socks5_password: String,
}

impl EditorTunnelDialog {
    fn add() -> Self {
        Self {
            index: None,
            name: String::new(),
            kind: TunnelForwardKind::Local,
            bind_host: "127.0.0.1".to_owned(),
            bind_port_text: String::new(),
            target_host: String::new(),
            target_port_text: String::new(),
            enabled: true,
            socks5_username: String::new(),
            socks5_password: String::new(),
        }
    }

    fn edit(index: usize, forward: &TunnelForward) -> Self {
        Self {
            index: Some(index),
            name: forward.name.clone().unwrap_or_default(),
            kind: forward.kind,
            bind_host: forward.bind_host.clone(),
            bind_port_text: forward.bind_port.to_string(),
            target_host: forward.target_host.clone(),
            target_port_text: forward.target_port.to_string(),
            enabled: forward.enabled,
            socks5_username: forward.socks5_username.clone().unwrap_or_default(),
            socks5_password: forward.socks5_password.clone().unwrap_or_default(),
        }
    }
}

/// `{host}` / `{username}` 会话令牌展开上下文。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LoginScriptTokens {
    pub(crate) host: String,
    pub(crate) username: String,
}

/// Login Script 执行状态：连接成功后按列表顺序推进。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoginScriptRun {
    pub(crate) session_key: Option<String>,
    pub(crate) profile_id: String,
    pub(crate) steps: Vec<LoginStep>,
    pub(crate) next_index: usize,
    pub(crate) wait_until: Option<std::time::Instant>,
    pub(crate) tokens: LoginScriptTokens,
}

impl AppRuntime {
    // --- General：Icon / Notes -------------------------------------------
    /// Icon 选择下标：内置预设见 `session_icon::SESSION_ICON_PRESETS`；3 保留
    /// 给自定义图片，默认项是 0。
    pub(crate) fn editor_icon_index(&self) -> i32 {
        let value = self.editor.icon.trim();
        if value.is_empty() {
            return if self.editor.icon_selected_custom {
                CUSTOM_SESSION_ICON_INDEX
            } else {
                0
            };
        }
        session_icon_index_for_id(value).unwrap_or(CUSTOM_SESSION_ICON_INDEX)
    }

    /// 自定义图片路径（仅自定义项非空）。
    pub(crate) fn editor_icon_custom_text(&self) -> String {
        if self.editor_icon_index() == CUSTOM_SESSION_ICON_INDEX {
            self.editor.icon.clone()
        } else {
            String::new()
        }
    }

    /// 保存时写入 `SessionProfile.icon` 的值。
    fn editor_icon_config_value(&self) -> Option<String> {
        let value = self.editor.icon.trim();
        if value.is_empty() {
            None
        } else {
            Some(value.to_owned())
        }
    }

    /// 保存时写入 `SessionProfile.notes` 的值。
    fn editor_notes_config_value(&self) -> Option<String> {
        let value = self.editor.notes.trim();
        if value.is_empty() {
            None
        } else {
            Some(value.to_owned())
        }
    }

    pub fn update_editor_icon_index(&mut self, index: i32) -> AppProjection {
        let current = self.editor.icon.clone();
        let was_custom = self.editor_icon_index() == CUSTOM_SESSION_ICON_INDEX;
        self.editor.icon_selected_custom = index == CUSTOM_SESSION_ICON_INDEX;
        self.editor.icon = match index {
            0 => String::new(),
            // 自定义：保留已经 Browse 到的路径，新选自定义时先留空等 Browse。
            CUSTOM_SESSION_ICON_INDEX if was_custom => current,
            CUSTOM_SESSION_ICON_INDEX => String::new(),
            preset => session_icon_id_for_index(preset)
                .unwrap_or_default()
                .to_owned(),
        };
        self.projection()
    }

    /// Browse 选中的自定义图标路径（rfd 由宿主触发；见 wiring note）。
    pub fn update_editor_icon_custom(&mut self, value: &str) -> AppProjection {
        self.editor.icon = value.trim().to_owned();
        self.editor.icon_selected_custom = true;
        self.projection()
    }

    pub fn reset_editor_icon(&mut self) -> AppProjection {
        self.editor.icon.clear();
        self.editor.icon_selected_custom = false;
        self.projection()
    }

    pub fn update_editor_notes(&mut self, value: &str) -> AppProjection {
        self.editor.notes = value.to_owned();
        self.projection()
    }

    // --- 页级 Inherit ------------------------------------------------------
    /// 从已解析会话回填草稿里的 icon / notes / Inherit 标记 / login script 步骤。
    pub(crate) fn editor_apply_resolved_session(&mut self, resolved: &ResolvedSessionProfile) {
        self.editor.session_type = resolved.session.session_type;
        self.editor.encoding = resolved.session.encoding;
        self.editor.telnet = resolved.session.effective_telnet();
        self.editor.serial = resolved.session.effective_serial();
        self.editor.ssh_algorithms = resolved.session.effective_algorithms();
        self.editor.username = resolved.session.username.clone().unwrap_or_default();
        if resolved.session.session_type == SessionType::Telnet {
            self.editor.telnet_host = resolved.session.host.clone();
            self.editor.telnet_port_text = resolved.session.port.to_string();
        }
        if resolved.session.session_type == SessionType::Serial
            && self.editor.serial.port.trim().is_empty()
        {
            // Serial conventions mirror the port name into `host`; use it only
            // as a fallback when the serial table itself has no port.
            self.editor.serial.port = resolved.session.host.clone();
        }
        if resolved.session.session_type == SessionType::Local {
            self.editor_clear_connection_display();
        }
        self.editor.icon = resolved.session.icon.clone().unwrap_or_default();
        self.editor.notes = resolved.session.notes.clone().unwrap_or_default();
        self.editor.inherit_auth =
            resolved.session.auth.is_none() && resolved.session.auth_profile_id.is_none();
        self.editor.inherit_proxy = resolved.session.proxy_profile_id.is_none();
        self.editor.inherit_login_script = resolved.session.login_script.is_none();
        self.editor.inherit_tunnels = resolved.session.tunnel.is_none();
        self.editor.inherit_terminal_style = resolved.session.terminal.is_none();
        self.editor.login_steps = resolved
            .login_script
            .as_ref()
            .map(|script| script.steps.clone())
            .unwrap_or_default();
        self.editor.passphrase.clear();
    }

    /// folder-defaults 模式下父级链是当前文件夹的祖先（去掉自身）；普通模式
    /// 目标是会话保存文件夹（链含目标文件夹自身）。
    pub(crate) fn editor_parent_folder_id(&self) -> String {
        if let Some(target) = &self.editor.folder_defaults {
            let chain = self.config_document.folder_chain_to(&target.folder_id);
            chain
                .get(1)
                .map(|parent| parent.id.clone())
                .unwrap_or_default()
        } else {
            self.editor.target_folder_id.clone()
        }
    }

    /// 只解析父级链路（会话本级覆盖一律清空），用于 Inherit 锁定视图的展示值。
    pub(crate) fn editor_parent_resolved(&self) -> ResolvedSessionProfile {
        let mut probe = SessionProfile::new("editor-parent-probe", "", "");
        probe.session_type = self.editor.session_type;
        probe.explicit_pages = Some(SessionExplicitPages {
            connection: false,
            authentication: false,
        });
        probe.username = None;
        probe.auth = None;
        probe.auth_profile_id = None;
        probe.algorithms = None;
        let folder_id = self.editor_parent_folder_id();
        self.config_document
            .resolve_session_draft(&probe, &folder_id)
    }

    /// 当前类型在目标文件夹链（或 folder-defaults 祖先链）是否定义了 Connection 默认值。
    fn editor_session_type_folder_defines_connection(&self, session_type: SessionType) -> bool {
        if session_type == SessionType::Local {
            return false;
        }
        if let Some(target) = &self.editor.folder_defaults {
            return self
                .config_document
                .folder_chain_to(&target.folder_id)
                .into_iter()
                .skip(1)
                .any(|folder| folder_defines_connection(folder, session_type));
        }
        self.config_document
            .folder_chain_to(&self.editor.target_folder_id)
            .into_iter()
            .any(|folder| folder_defines_connection(folder, session_type))
    }

    /// 用父级解析值回填当前类型的连接显示字段（host/port/encoding/telnet/serial）。
    pub(crate) fn editor_apply_connection_from_resolved(
        &mut self,
        resolved: &ResolvedSessionProfile,
    ) {
        match self.editor.session_type {
            SessionType::Ssh => {
                self.editor.host = resolved.session.host.clone();
                self.editor.port_text = resolved.session.port.to_string();
                self.editor.encoding = resolved.session.encoding;
            }
            SessionType::Telnet => {
                self.editor.telnet_host = resolved.session.host.clone();
                self.editor.telnet_port_text = resolved.session.port.to_string();
                self.editor.telnet = resolved.session.effective_telnet();
                self.editor.encoding = resolved.session.encoding;
            }
            SessionType::Serial => {
                self.editor.serial = resolved.session.effective_serial();
                self.editor.host = resolved.session.host.clone();
                self.editor.encoding = resolved.session.encoding;
            }
            SessionType::Local => self.editor_clear_connection_display(),
        }
    }

    /// Local 无连接：清空连接字段与编码（固定 UTF-8）。
    pub(crate) fn editor_clear_connection_display(&mut self) {
        self.editor.host.clear();
        self.editor.port_text.clear();
        self.editor.telnet_host.clear();
        self.editor.telnet_port_text.clear();
        self.editor.telnet = TelnetProfile::default();
        self.editor.serial = SerialProfile::default();
        self.editor.encoding = Encoding::Utf8;
    }

    /// 当前类型的内置默认显示值（无父级默认值时使用）。
    pub(crate) fn editor_reset_connection_display_to_builtin_defaults(&mut self) {
        match self.editor.session_type {
            SessionType::Ssh => {
                self.editor.host.clear();
                self.editor.port_text = "22".to_owned();
                self.editor.encoding = Encoding::default();
            }
            SessionType::Telnet => {
                self.editor.telnet_host.clear();
                self.editor.telnet_port_text = "23".to_owned();
                self.editor.telnet = TelnetProfile::default();
                self.editor.encoding = Encoding::default();
            }
            SessionType::Serial => {
                self.editor.serial = SerialProfile::default();
                self.editor.encoding = Encoding::default();
            }
            SessionType::Local => self.editor_clear_connection_display(),
        }
    }

    /// 普通新建 / 预置新草稿：父级链定义 Connection 默认值则 Inherit 并回填，
    /// 否则 Custom + 内置默认值。
    pub(crate) fn editor_apply_new_draft_connection_inheritance(&mut self) {
        let session_type = self.editor.session_type;
        if session_type == SessionType::Local {
            self.editor.inherit_connection = false;
            self.editor_clear_connection_display();
            return;
        }
        if self.editor_session_type_folder_defines_connection(session_type) {
            self.editor.inherit_connection = true;
            let parent = self.editor_parent_resolved();
            self.editor_apply_connection_from_resolved(&parent);
        } else {
            self.editor.inherit_connection = false;
        }
    }

    /// 切换类型 / 切换目标文件夹后的新草稿重新判断。
    /// `previous_inherit` 是切换前 Connection 是否处于 Inherit：若是，则旧显示
    /// 值来自父级默认，切到没有默认值的目标时回到当前类型的内置默认值。
    fn editor_recompute_new_draft_connection_inheritance(&mut self, previous_inherit: bool) {
        let session_type = self.editor.session_type;
        if session_type == SessionType::Local {
            self.editor.inherit_connection = false;
            self.editor_clear_connection_display();
            return;
        }
        if self.editor_session_type_folder_defines_connection(session_type) {
            self.editor.inherit_connection = true;
            let parent = self.editor_parent_resolved();
            self.editor_apply_connection_from_resolved(&parent);
        } else {
            if previous_inherit {
                self.editor_reset_connection_display_to_builtin_defaults();
            }
            self.editor.inherit_connection = false;
        }
    }

    /// 目标文件夹切换（新草稿重新判断；已有会话 Inherit 时刷新父级显示值）。
    pub(crate) fn editor_on_target_folder_changed(&mut self, previous_inherit: bool) {
        if self.editor.folder_defaults.is_some() {
            return;
        }
        if self.editor.target_session_id.is_some() {
            if self.editor.inherit_connection {
                let parent = self.editor_parent_resolved();
                self.editor_apply_connection_from_resolved(&parent);
            }
        } else {
            self.editor_recompute_new_draft_connection_inheritance(previous_inherit);
        }
        if self.editor.session_type == SessionType::Ssh && self.editor.inherit_auth {
            self.editor_mirror_parent_auth();
        }
    }

    fn detach_editor_inherit_connection(&mut self) {
        if self.editor.session_type != SessionType::Local {
            self.editor.inherit_connection = false;
        }
    }

    pub fn set_editor_inherit_connection(&mut self, inherit: bool) -> AppProjection {
        if self.editor.session_type == SessionType::Local {
            self.editor.inherit_connection = false;
            return self.projection();
        }
        if inherit == self.editor.inherit_connection {
            return self.projection();
        }
        self.editor.inherit_connection = inherit;
        if inherit {
            let parent = self.editor_parent_resolved();
            self.editor_apply_connection_from_resolved(&parent);
        }
        self.projection()
    }

    /// 保存校验用：按当前类型解析 Connection 的生效值（Folder 链/内置默认）。
    fn editor_resolved_draft_connection(&self) -> ResolvedSessionProfile {
        let mut probe = SessionProfile::new("editor-connection-probe", "", "");
        probe.session_type = self.editor.session_type;
        probe.explicit_pages = Some(SessionExplicitPages {
            connection: false,
            authentication: true,
        });
        probe.telnet = Some(self.editor.telnet.clone());
        probe.serial = Some(self.editor.serial.clone());
        let folder_id = self.editor_parent_folder_id();
        self.config_document
            .resolve_session_draft(&probe, &folder_id)
    }

    /// 页级 Inherit 来源（就近父级文件夹 / 全局）。
    pub(crate) fn editor_inherit_sources(&self) -> Vec<EditorInheritSourceData> {
        EditorInheritScope::ALL
            .into_iter()
            .map(|scope| self.editor_inherit_source(scope))
            .collect()
    }

    fn editor_inherit_source(&self, scope: EditorInheritScope) -> EditorInheritSourceData {
        let chain: Vec<&FolderProfile> = if let Some(target) = &self.editor.folder_defaults {
            self.config_document
                .folder_chain_to(&target.folder_id)
                .into_iter()
                .skip(1)
                .collect()
        } else {
            let folder_id = self.editor.target_folder_id.clone();
            self.config_document.folder_chain_to(&folder_id)
        };
        let session_type = self.editor.session_type;
        for folder in chain {
            let defines = match scope {
                EditorInheritScope::Authentication => {
                    folder.ssh_authentication.is_some()
                        || folder.auth.is_some()
                        || folder.auth_profile_id.is_some()
                }
                EditorInheritScope::LoginScript => folder.login_script.is_some(),
                EditorInheritScope::Proxy => folder.proxy_profile_id.is_some(),
                EditorInheritScope::Tunnels => folder.tunnel.is_some(),
                EditorInheritScope::TerminalStyle => folder.terminal.is_some(),
                EditorInheritScope::Connection => folder_defines_connection(folder, session_type),
            };
            if defines {
                return EditorInheritSourceData {
                    kind: "folder".to_owned(),
                    param: folder.name.clone(),
                };
            }
        }
        EditorInheritSourceData {
            kind: "global".to_owned(),
            param: String::new(),
        }
    }

    /// Inherit 锁定视图里的父级认证摘要（不含口令明文）。
    pub(crate) fn editor_parent_auth_summary(&self) -> String {
        let Some(auth) = self.editor_parent_resolved().auth else {
            return String::new();
        };
        match &auth.method {
            ConfigAuthMethod::Agent => "Agent".to_owned(),
            ConfigAuthMethod::Password { .. } => "Password · saved".to_owned(),
            ConfigAuthMethod::KeyboardInteractive { .. } => {
                "Keyboard interactive · saved".to_owned()
            }
            ConfigAuthMethod::PrivateKey { key_id, path, .. } => {
                if let Some(label) = key_id
                    .as_deref()
                    .and_then(|key_id| self.config_document.find_key(key_id))
                    .map(|key| key.label.clone())
                {
                    format!("Private key · {label}")
                } else if !path.is_empty() {
                    "Private key · legacy path".to_owned()
                } else {
                    "Private key".to_owned()
                }
            }
            ConfigAuthMethod::PluginKey { plugin_id, key_id } => {
                format!("Plugin key · {plugin_id}/{key_id}")
            }
        }
    }

    /// Inherit 锁定视图里的父级代理摘要。
    pub(crate) fn editor_parent_proxy_summary(&self) -> String {
        match self.editor_parent_resolved().proxy {
            Some(profile) => proxy_summary_line(&profile),
            None => String::new(),
        }
    }

    /// Inherit 锁定视图里的父级 Terminal Style 名。
    pub(crate) fn editor_parent_terminal_style_summary(&self) -> String {
        let resolved = self.editor_parent_resolved();
        let id = resolved
            .terminal
            .color_scheme
            .as_deref()
            .unwrap_or_default();
        if id.is_empty() {
            String::new()
        } else {
            scheme_display_name(id, &self.theme_catalog)
        }
    }

    /// Inherit 锁定视图里的父级 Login Script 步骤数。
    pub(crate) fn editor_parent_login_step_count(&self) -> i32 {
        let resolved = self.editor_parent_resolved();
        resolved.login_script.as_ref().map_or(0, |script| {
            i32::try_from(script.steps.len()).unwrap_or(i32::MAX)
        })
    }

    /// Inherit 锁定视图里的父级 Tunnel 条数。
    pub(crate) fn editor_parent_tunnel_count(&self) -> i32 {
        let resolved = self.editor_parent_resolved();
        i32::try_from(resolved.tunnel.forwards.len()).unwrap_or(i32::MAX)
    }

    /// 用一条 auth profile 回填草稿的认证方式 / 密钥等字段（不含 username/算法）。
    fn editor_apply_auth_profile_fields(
        &mut self,
        auth: Option<&yshell_config::AuthProfile>,
        auth_profile_id: Option<&str>,
    ) {
        let Some(auth) = auth else {
            self.editor.auth_profile_id = auth_profile_id.map(str::to_owned);
            self.editor.auth_method = EditorAuthMethod::Agent;
            self.editor.password.clear();
            self.editor.passphrase.clear();
            self.editor.key_id = None;
            self.editor.legacy_key_path.clear();
            self.editor.legacy_key_has_passphrase = false;
            self.editor.has_stored_password = false;
            return;
        };
        self.editor.auth_profile_id = Some(auth.id.clone());
        self.editor.password.clear();
        self.editor.passphrase.clear();
        self.editor.key_id = None;
        self.editor.legacy_key_path.clear();
        self.editor.legacy_key_has_passphrase = false;
        self.editor.has_stored_password = false;
        match &auth.method {
            ConfigAuthMethod::Agent => self.editor.auth_method = EditorAuthMethod::Agent,
            ConfigAuthMethod::Password { .. } => {
                self.editor.auth_method = EditorAuthMethod::Password;
                self.editor.has_stored_password = true;
            }
            ConfigAuthMethod::KeyboardInteractive { .. } => {
                self.editor.auth_method = EditorAuthMethod::KeyboardInteractive;
                self.editor.has_stored_password = true;
            }
            ConfigAuthMethod::PrivateKey {
                key_id,
                path,
                passphrase_secret_key,
            } => {
                self.editor.auth_method = EditorAuthMethod::PrivateKey;
                if let Some(key_id) = key_id
                    .as_deref()
                    .filter(|key_id| self.config_document.find_key(key_id).is_some())
                {
                    self.editor.key_id = Some(key_id.to_owned());
                } else if !path.is_empty() {
                    self.editor.legacy_key_path = path.clone();
                    self.editor.legacy_key_has_passphrase = passphrase_secret_key.is_some();
                }
            }
            ConfigAuthMethod::PluginKey { plugin_id, key_id } => {
                self.editor.auth_method = EditorAuthMethod::PrivateKey;
                self.editor.key_id = Some(super::plugins::plugin_key_ref(plugin_id, key_id));
            }
        }
    }

    /// 回填 Authentication 页整页：Username + Auth + Algorithms。
    fn editor_apply_auth_page(
        &mut self,
        username: Option<&str>,
        algorithms: Option<&SshAlgorithmPolicy>,
        auth: Option<&yshell_config::AuthProfile>,
        auth_profile_id: Option<&str>,
    ) {
        self.editor.username = username.unwrap_or_default().to_owned();
        self.editor.ssh_algorithms = algorithms.cloned().unwrap_or_default();
        self.editor_apply_auth_profile_fields(auth, auth_profile_id);
    }

    /// 把父级认证镜像进草稿（切 Custom 时"已从父级拷贝"；切 Inherit 时锁定视图同源）。
    fn editor_mirror_parent_auth(&mut self) {
        let parent = self.editor_parent_resolved();
        self.editor_apply_auth_page(
            parent.session.username.as_deref(),
            parent.session.algorithms.as_ref(),
            parent.auth.as_ref(),
            parent.session.auth_profile_id.as_deref(),
        );
    }

    pub fn set_editor_inherit_auth(&mut self, inherit: bool) -> AppProjection {
        if inherit == self.editor.inherit_auth {
            return self.projection();
        }
        self.editor.inherit_auth = inherit;
        self.editor_mirror_parent_auth();
        self.projection()
    }

    pub fn set_editor_inherit_proxy(&mut self, inherit: bool) -> AppProjection {
        if inherit == self.editor.inherit_proxy {
            return self.projection();
        }
        self.editor.inherit_proxy = inherit;
        let parent = self.editor_parent_resolved();
        match parent.proxy.as_ref() {
            Some(proxy) => {
                self.editor.proxy_mode = EditorProxyMode::Managed;
                self.editor.proxy_profile_id = Some(proxy.id.clone());
            }
            None => {
                self.editor.proxy_mode = EditorProxyMode::None;
                self.editor.proxy_profile_id = None;
            }
        }
        self.projection()
    }

    pub fn set_editor_inherit_login_script(&mut self, inherit: bool) -> AppProjection {
        if inherit == self.editor.inherit_login_script {
            return self.projection();
        }
        self.editor.inherit_login_script = inherit;
        let parent = self.editor_parent_resolved();
        self.editor.login_steps = parent
            .login_script
            .as_ref()
            .map(|script| script.steps.clone())
            .unwrap_or_default();
        self.projection()
    }

    pub fn set_editor_inherit_tunnels(&mut self, inherit: bool) -> AppProjection {
        if inherit == self.editor.inherit_tunnels {
            return self.projection();
        }
        self.editor.inherit_tunnels = inherit;
        let parent = self.editor_parent_resolved();
        self.editor.tunnels = parent.tunnel.forwards.clone();
        self.projection()
    }

    pub fn set_editor_inherit_terminal_style(&mut self, inherit: bool) -> AppProjection {
        if inherit == self.editor.inherit_terminal_style {
            return self.projection();
        }
        self.editor.inherit_terminal_style = inherit;
        if inherit {
            // 回到父级：丢掉本级终端覆盖（预览随即回到父级解析值）。
            self.reset_all_editor_theme();
        } else {
            // Custom：整页变为显式覆盖，初值取当前展示的继承有效值，
            // 因此保存时本页每个字段都会写入本级覆盖。
            self.editor.theme.set_all_explicit(true);
        }
        self.projection()
    }

    // --- Authentication：Private Key 口令 ---------------------------------
    pub fn update_editor_passphrase(&mut self, value: &str) -> AppProjection {
        self.detach_editor_inherit_auth();
        self.editor.passphrase = value.to_owned();
        self.projection()
    }

    // --- Login Script 分区 -------------------------------------------------
    pub fn select_session_editor_login_script(&mut self) -> AppProjection {
        self.editor_section = EditorSection::LoginScript;
        self.projection()
    }

    /// Login Script 清单行（Rust → Slint `LoginStepRow`）。
    pub(crate) fn editor_login_step_rows(&self) -> Vec<EditorLoginStepRowData> {
        self.editor
            .login_steps
            .iter()
            .map(|step| {
                let (kind, detail) = match &step.action {
                    LoginStepAction::Keys { keys, .. } => {
                        let first_line = keys.lines().next().unwrap_or_default().trim();
                        let detail = if first_line.is_empty() {
                            String::new()
                        } else {
                            first_line.to_owned()
                        };
                        ("keys", detail)
                    }
                    LoginStepAction::Wait { millis } => ("wait", format!("{millis} ms")),
                };
                EditorLoginStepRowData {
                    kind: kind.to_owned(),
                    name: step.name.clone(),
                    detail,
                }
            })
            .collect()
    }

    pub fn select_editor_login_step(&mut self, index: i32) -> AppProjection {
        self.editor_selected_login_step = usize::try_from(index).ok();
        self.projection()
    }

    /// 打开 Keys / Wait 步骤子窗（`kind` = `keys` | `wait`）。
    pub fn add_editor_login_step(&mut self, kind: &str) -> AppProjection {
        let kind = EditorLoginStepKind::from_label(kind);
        self.editor_login_step_dialog = Some(EditorLoginStepDialog::add(kind));
        self.editor.inherit_login_script = false;
        self.projection()
    }

    pub fn edit_editor_login_step(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        let Some(step) = self.editor.login_steps.get(index) else {
            return self.projection();
        };
        let kind = match step.action {
            LoginStepAction::Keys { .. } => EditorLoginStepKind::Keys,
            LoginStepAction::Wait { .. } => EditorLoginStepKind::Wait,
        };
        self.editor_login_step_dialog = Some(EditorLoginStepDialog::edit(kind, index, step));
        self.editor.inherit_login_script = false;
        self.projection()
    }

    pub fn update_editor_login_step_name(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_login_step_dialog.as_mut() {
            dialog.name = value.to_owned();
        }
        self.projection()
    }

    pub fn update_editor_login_step_keys(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_login_step_dialog.as_mut() {
            dialog.keys = value.to_owned();
        }
        self.projection()
    }

    pub fn set_editor_login_step_tokens(&mut self, tokens: bool) -> AppProjection {
        if let Some(dialog) = self.editor_login_step_dialog.as_mut() {
            dialog.tokens = tokens;
        }
        self.projection()
    }

    pub fn update_editor_login_step_millis(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_login_step_dialog.as_mut() {
            dialog.millis_text = value.to_owned();
        }
        self.projection()
    }

    /// 提交步骤子窗：新增或原地更新。
    pub fn save_editor_login_step(&mut self) -> AppResult<AppProjection> {
        let Some(dialog) = self.editor_login_step_dialog.clone() else {
            return Ok(self.projection());
        };
        let name = dialog.name.trim().to_owned();
        let action = match dialog.kind {
            EditorLoginStepKind::Keys => {
                if dialog.keys.trim().is_empty() {
                    return Err(AppError::new("login step keys must not be empty"));
                }
                LoginStepAction::Keys {
                    keys: dialog.keys.clone(),
                    tokens: dialog.tokens,
                }
            }
            EditorLoginStepKind::Wait => {
                let millis = parse_login_step_millis(&dialog.millis_text)?;
                LoginStepAction::Wait { millis }
            }
        };
        let step = LoginStep { name, action };
        let kind_text = dialog.kind.label();
        match dialog.index {
            Some(index) if index < self.editor.login_steps.len() => {
                self.editor.login_steps[index] = step;
                self.editor_selected_login_step = Some(index);
                self.set_status_kind(
                    "editor-login-step-updated",
                    format!("Updated login script {} step.", kind_text),
                    kind_text.to_owned(),
                    String::new(),
                );
            }
            _ => {
                self.editor.login_steps.push(step);
                self.editor_selected_login_step = Some(self.editor.login_steps.len() - 1);
                self.set_status_kind(
                    "editor-login-step-added",
                    format!("Added login script {} step.", kind_text),
                    kind_text.to_owned(),
                    String::new(),
                );
            }
        }
        self.editor_login_step_dialog = None;
        self.editor.inherit_login_script = false;
        Ok(self.projection())
    }

    pub fn cancel_editor_login_step(&mut self) -> AppProjection {
        self.editor_login_step_dialog = None;
        self.projection()
    }

    /// 子窗 Delete 入口用的目标下标：正在编辑的步骤（-1 = 没有可删对象）。
    pub(crate) fn editor_selected_login_step_index(&self) -> i32 {
        self.editor_login_step_dialog
            .as_ref()
            .and_then(|dialog| dialog.index)
            .map(|index| i32::try_from(index).unwrap_or(-1))
            .unwrap_or(-1)
    }

    pub fn delete_editor_login_step(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        if index >= self.editor.login_steps.len() {
            return self.projection();
        }
        self.editor.login_steps.remove(index);
        self.editor.inherit_login_script = false;
        self.editor_selected_login_step = if self.editor.login_steps.is_empty() {
            None
        } else {
            Some(index.min(self.editor.login_steps.len() - 1))
        };
        if self
            .editor_login_step_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.index == Some(index))
        {
            self.editor_login_step_dialog = None;
        }
        self.set_status_kind(
            "editor-login-step-deleted",
            "Deleted login script step.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    pub fn duplicate_editor_login_step(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        let Some(step) = self.editor.login_steps.get(index).cloned() else {
            return self.projection();
        };
        let mut copy = step;
        copy.name = if copy.name.trim().is_empty() {
            String::new()
        } else {
            format!("{} copy", copy.name)
        };
        self.editor.login_steps.insert(index + 1, copy);
        self.editor.inherit_login_script = false;
        self.editor_selected_login_step = Some(index + 1);
        self.set_status_kind(
            "editor-login-step-duplicated",
            "Duplicated login script step.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// 拖拽 / 右键调序：把 `from` 移到 `to`（下标越界时忽略）。
    pub fn move_editor_login_step(&mut self, from: i32, to: i32) -> AppProjection {
        let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
            return self.projection();
        };
        let len = self.editor.login_steps.len();
        if from >= len || to >= len || from == to {
            return self.projection();
        }
        let step = self.editor.login_steps.remove(from);
        self.editor.login_steps.insert(to, step);
        self.editor.inherit_login_script = false;
        self.editor_selected_login_step = Some(to);
        self.set_status_kind(
            "editor-login-steps-moved",
            "Reordered login script steps.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    // --- Tunnels 分区 -----------------------------------------------------
    /// Tunnel 清单行（Rust → Slint `TunnelRow`）。
    pub(crate) fn editor_tunnel_rows(&self) -> Vec<EditorTunnelRowData> {
        self.editor
            .tunnels
            .iter()
            .map(|forward| EditorTunnelRowData {
                kind: tunnel_kind_label(forward.kind).to_owned(),
                name: forward.name.clone().unwrap_or_default(),
                route: super::ssh_config::tunnel_forward_summary_body(forward),
            })
            .collect()
    }

    pub fn select_editor_tunnel(&mut self, index: i32) -> AppProjection {
        self.editor_selected_tunnel = usize::try_from(index).ok();
        self.projection()
    }

    /// 打开 tunnel-editor 窗（新增 / 编辑）。
    pub fn begin_add_editor_tunnel(&mut self) -> AppProjection {
        self.editor_tunnel_dialog = Some(EditorTunnelDialog::add());
        self.editor.inherit_tunnels = false;
        self.projection()
    }

    pub fn begin_edit_editor_tunnel(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        let Some(forward) = self.editor.tunnels.get(index) else {
            return self.projection();
        };
        self.editor_tunnel_dialog = Some(EditorTunnelDialog::edit(index, forward));
        self.editor.inherit_tunnels = false;
        self.projection()
    }

    pub fn update_editor_tunnel_name(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.name = value.to_owned();
        }
        self.projection()
    }

    pub fn set_editor_tunnel_kind(&mut self, kind: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.kind = match kind {
                "remote" => TunnelForwardKind::Remote,
                "dynamic" => TunnelForwardKind::Dynamic,
                _ => TunnelForwardKind::Local,
            };
        }
        self.projection()
    }

    pub fn update_editor_tunnel_dialog_bind_host(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.bind_host = value.to_owned();
        }
        self.projection()
    }

    pub fn update_editor_tunnel_dialog_bind_port(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.bind_port_text = value.to_owned();
        }
        self.projection()
    }

    pub fn update_editor_tunnel_dialog_target_host(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.target_host = value.to_owned();
        }
        self.projection()
    }

    pub fn update_editor_tunnel_dialog_target_port(&mut self, value: &str) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.target_port_text = value.to_owned();
        }
        self.projection()
    }

    pub fn set_editor_tunnel_enabled(&mut self, enabled: bool) -> AppProjection {
        if let Some(dialog) = self.editor_tunnel_dialog.as_mut() {
            dialog.enabled = enabled;
        }
        self.projection()
    }

    pub fn save_editor_tunnel_dialog(&mut self) -> AppResult<AppProjection> {
        let Some(dialog) = self.editor_tunnel_dialog.clone() else {
            return Ok(self.projection());
        };
        let forward = build_tunnel_forward_from_dialog(&dialog)?;
        let name_text = dialog.name.trim().to_owned();
        let kind_text = tunnel_kind_label(forward.kind);
        let summary = super::ssh_config::tunnel_forward_summary_body(&forward);
        match dialog.index {
            Some(index) if index < self.editor.tunnels.len() => {
                self.editor.tunnels[index] = forward;
                self.editor_selected_tunnel = Some(index);
                self.set_status_kind(
                    "editor-tunnel-updated",
                    format!("Updated tunnel {}.", name_text),
                    kind_text.to_owned(),
                    summary,
                );
            }
            _ => {
                self.editor.tunnels.push(forward);
                self.editor_selected_tunnel = Some(self.editor.tunnels.len() - 1);
                self.set_status_kind(
                    "editor-tunnel-added",
                    format!("Added {kind_text} tunnel {name_text}."),
                    kind_text.to_owned(),
                    summary,
                );
            }
        }
        self.editor_tunnel_dialog = None;
        self.editor.inherit_tunnels = false;
        Ok(self.projection())
    }

    pub fn cancel_editor_tunnel_dialog(&mut self) -> AppProjection {
        self.editor_tunnel_dialog = None;
        self.projection()
    }

    pub fn duplicate_editor_tunnel(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        let Some(forward) = self.editor.tunnels.get(index).cloned() else {
            return self.projection();
        };
        let mut copy = forward;
        copy.name = match copy.name {
            Some(name) if !name.trim().is_empty() => Some(format!("{name} copy")),
            _ => None,
        };
        self.editor.tunnels.insert(index + 1, copy);
        self.editor.inherit_tunnels = false;
        self.editor_selected_tunnel = Some(index + 1);
        self.set_status_kind(
            "editor-tunnel-duplicated",
            "Duplicated tunnel configuration.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    pub fn delete_editor_tunnel(&mut self, index: i32) -> AppProjection {
        let Some(index) = usize::try_from(index).ok() else {
            return self.projection();
        };
        if index >= self.editor.tunnels.len() {
            return self.projection();
        }
        self.editor.tunnels.remove(index);
        self.editor.inherit_tunnels = false;
        self.editor_selected_tunnel = if self.editor.tunnels.is_empty() {
            None
        } else {
            Some(index.min(self.editor.tunnels.len() - 1))
        };
        if self
            .editor_tunnel_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.index == Some(index))
        {
            self.editor_tunnel_dialog = None;
        }
        self.set_status_kind(
            "editor-tunnel-removed",
            "Deleted tunnel configuration.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }
}

/// Login Script 步骤等待上限校验（配置 sanitize 同一上限）。
fn parse_login_step_millis(value: &str) -> AppResult<u64> {
    let millis = value
        .trim()
        .parse::<u64>()
        .map_err(|_| AppError::new("login step wait must be an integer number of milliseconds"))?;
    Ok(millis.min(LOGIN_STEP_MAX_WAIT_MILLIS))
}

/// 由 Tunnel 子窗草稿构建 `TunnelForward`（校验端口与目标；Dynamic 无目标）。
fn build_tunnel_forward_from_dialog(dialog: &EditorTunnelDialog) -> AppResult<TunnelForward> {
    let bind_host = dialog.bind_host.trim();
    if bind_host.is_empty() {
        return Err(AppError::new("tunnel listen host must not be empty"));
    }
    let bind_port = parse_port_field(
        &dialog.bind_port_text,
        "tunnel listen port must be a valid integer between 1 and 65535",
    )?;
    let (target_host, target_port) = if dialog.kind == TunnelForwardKind::Dynamic {
        (String::new(), 0)
    } else {
        let host = dialog.target_host.trim();
        if host.is_empty() {
            return Err(AppError::new("tunnel target host must not be empty"));
        }
        let port = parse_port_field(
            &dialog.target_port_text,
            "tunnel target port must be a valid integer between 1 and 65535",
        )?;
        (host.to_owned(), port)
    };
    let name = dialog.name.trim();
    let socks5_username = dialog.socks5_username.trim();
    let (socks5_username, socks5_password) =
        if dialog.kind == TunnelForwardKind::Dynamic && !socks5_username.is_empty() {
            (
                Some(socks5_username.to_owned()),
                Some(dialog.socks5_password.clone()),
            )
        } else {
            (None, None)
        };
    Ok(TunnelForward {
        name: if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        },
        enabled: dialog.enabled,
        kind: dialog.kind,
        bind_host: bind_host.to_owned(),
        bind_port,
        target_host,
        target_port,
        socks5_username,
        socks5_password,
    })
}

/// A login-script payload segment.
///
/// Literal text (including `{host}` / `{username}` expansions) must be encoded
/// with the target runtime's current character encoding at send time; control
/// keys and VT escape sequences (`{Enter}`, `{Up}`, `{Ctrl+C}`, ...) keep raw
/// bytes and must never be re-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoginKeySegment {
    Text(String),
    Raw(Vec<u8>),
}

/// 把 Login Script 的 Keys 文本展开成文本/原始字节分段。
///
/// 规则（原型 `sections/login-step-keys.html` 的转换表）：
/// * 普通字符进入文本段；`{{` / `}}` 转义为字面量花括号；
/// * 特殊键写成 `{Enter}` / `{Tab}` / `{Ctrl+C}` …（大小写不敏感）→ 原始字节；
/// * `{host}` / `{username}` 在 `expand_tokens` 时展开为会话上下文的文本段；
/// * 未知 token 原样保留（含花括号），不吞用户输入。
pub(crate) fn login_keys_to_segments(
    keys: &str,
    expand_tokens: bool,
    context: &LoginScriptTokens,
) -> Vec<LoginKeySegment> {
    let mut out: Vec<LoginKeySegment> = Vec::new();
    let mut literal = String::new();
    // 用 `Vec<char>` + 下标解析：token 内需要“读到 `}` 为止”的前瞻，普通迭代器
    // 会同时触发 while_let_on_iterator / while_let_loop 两条 clippy 规则。
    let chars: Vec<char> = keys.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        index += 1;
        match ch {
            '{' => {
                if chars.get(index) == Some(&'{') {
                    index += 1;
                    literal.push('{');
                    continue;
                }
                let mut token = String::new();
                let mut closed = false;
                while index < chars.len() {
                    let next = chars[index];
                    index += 1;
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    token.push(next);
                }
                if !closed {
                    // 没有闭合：原样回填（含起始花括号）。
                    literal.push('{');
                    literal.push_str(&token);
                    continue;
                }
                flush_literal(&mut out, &mut literal);
                match login_key_token_segments(&token, expand_tokens, context) {
                    Some(segments) => out.extend(segments),
                    None => {
                        literal.push('{');
                        literal.push_str(&token);
                        literal.push('}');
                    }
                }
            }
            '}' => {
                if chars.get(index) == Some(&'}') {
                    index += 1;
                }
                literal.push('}');
            }
            other => literal.push(other),
        }
    }
    flush_literal(&mut out, &mut literal);
    out
}

fn flush_literal(out: &mut Vec<LoginKeySegment>, literal: &mut String) {
    if !literal.is_empty() {
        out.push(LoginKeySegment::Text(std::mem::take(literal)));
    }
}

/// Test-only UTF-8 flattening kept for the runtime test helper that inspects
/// login-script key expansion without a live session encoding.
#[cfg(test)]
pub(crate) fn login_keys_to_bytes(
    keys: &str,
    expand_tokens: bool,
    context: &LoginScriptTokens,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    for segment in login_keys_to_segments(keys, expand_tokens, context) {
        match segment {
            LoginKeySegment::Text(text) => bytes.extend_from_slice(text.as_bytes()),
            LoginKeySegment::Raw(raw) => bytes.extend_from_slice(&raw),
        }
    }
    bytes
}

/// 单个 `{…}` token → 分段；`None` = 未知 token（保留原文）。
fn login_key_token_segments(
    token: &str,
    expand_tokens: bool,
    context: &LoginScriptTokens,
) -> Option<Vec<LoginKeySegment>> {
    let trimmed = token.trim();
    let lower = trimmed.to_ascii_lowercase();
    if expand_tokens {
        match lower.as_str() {
            "host" => return Some(vec![LoginKeySegment::Text(context.host.clone())]),
            "username" | "user" => {
                return Some(vec![LoginKeySegment::Text(context.username.clone())]);
            }
            _ => {}
        }
    }
    // 组合键：`Ctrl+C` / `Alt+x` / `Shift+Tab`（修饰符大小写不敏感）。
    let mut modifiers: Vec<String> = Vec::new();
    let mut base = lower.as_str();
    while let Some((modifier, rest)) = base.split_once('+') {
        modifiers.push(modifier.trim().to_owned());
        base = rest.trim();
    }
    if !modifiers.is_empty() {
        return modified_key_segments(&modifiers, base);
    }
    simple_key_bytes(&lower).map(|bytes| vec![LoginKeySegment::Raw(bytes)])
}

fn simple_key_bytes(key: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = match key {
        "enter" | "return" => vec![b'\r'],
        "tab" => vec![b'\t'],
        "esc" | "escape" => vec![0x1b],
        "space" => vec![b' '],
        "backspace" => vec![0x7f],
        "delete" | "del" => b"\x1b[3~".to_vec(),
        "insert" | "ins" => b"\x1b[2~".to_vec(),
        "up" => b"\x1b[A".to_vec(),
        "down" => b"\x1b[B".to_vec(),
        "right" => b"\x1b[C".to_vec(),
        "left" => b"\x1b[D".to_vec(),
        "home" => b"\x1b[H".to_vec(),
        "end" => b"\x1b[F".to_vec(),
        "pageup" | "pgup" => b"\x1b[5~".to_vec(),
        "pagedown" | "pgdn" => b"\x1b[6~".to_vec(),
        _ => return None,
    };
    Some(bytes)
}

fn modified_key_segments(modifiers: &[String], base: &str) -> Option<Vec<LoginKeySegment>> {
    if !modifiers
        .iter()
        .all(|modifier| matches!(modifier.as_str(), "ctrl" | "alt" | "shift"))
    {
        return None;
    }
    let has = |name: &str| modifiers.iter().any(|modifier| modifier == name);
    if has("shift") && base == "tab" {
        return Some(vec![LoginKeySegment::Raw(if has("alt") {
            b"\x1b\x1b[Z".to_vec()
        } else {
            b"\x1b[Z".to_vec()
        })]);
    }
    // 命名基键（Enter / Tab / 方向键…）带修饰符时按基键发送。
    if let Some(mut bytes) = simple_key_bytes(base) {
        if has("alt") {
            let mut prefixed = vec![0x1b];
            prefixed.append(&mut bytes);
            return Some(vec![LoginKeySegment::Raw(prefixed)]);
        }
        return Some(vec![LoginKeySegment::Raw(bytes)]);
    }
    let mut chars = base.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        // 多字符串基键（未知）保留原 token。
        return None;
    }
    if has("ctrl") {
        // Ctrl+<char>：ASCII 控制码（a-z、@[\]^_ 与空格）。
        let ch = ch.to_ascii_lowercase();
        let code = ch as u32;
        if (0x40..0x80).contains(&code) {
            let control = (code & 0x1f) as u8;
            if has("alt") {
                return Some(vec![
                    LoginKeySegment::Raw(vec![0x1b]),
                    LoginKeySegment::Raw(vec![control]),
                ]);
            }
            return Some(vec![LoginKeySegment::Raw(vec![control])]);
        }
    }
    if has("shift") {
        let mut out: Vec<LoginKeySegment> = Vec::new();
        if has("alt") {
            out.push(LoginKeySegment::Raw(vec![0x1b]));
        }
        let upper = ch.to_uppercase().collect::<String>();
        out.push(LoginKeySegment::Text(upper));
        return Some(out);
    }
    if has("alt") {
        return Some(vec![
            LoginKeySegment::Raw(vec![0x1b]),
            LoginKeySegment::Text(ch.to_string()),
        ]);
    }
    None
}

/// Encodes login-script segments for the target runtime.
///
/// Text segments go through the runtime's current character encoding; escape
/// sequences/control bytes pass through untouched. If any text character is
/// unmappable the whole step fails before anything is sent to the remote.
fn encode_login_script_segments(
    runtime: &mut SessionRuntime,
    segments: &[LoginKeySegment],
) -> AppResult<Vec<u8>> {
    if runtime.is_local() || !runtime.supports_encoding() {
        let mut bytes = Vec::new();
        for segment in segments {
            match segment {
                LoginKeySegment::Text(text) => bytes.extend_from_slice(text.as_bytes()),
                LoginKeySegment::Raw(raw) => bytes.extend_from_slice(raw),
            }
        }
        return Ok(bytes);
    }
    let encoding_label = runtime.encoding.label();
    let mut unmappable = Vec::new();
    for segment in segments {
        if let LoginKeySegment::Text(text) = segment {
            unmappable.extend(runtime.unmappable_text_input(text));
        }
    }
    if !unmappable.is_empty() {
        let omitted: String = unmappable.iter().collect();
        return Err(AppError::new(format!(
            "login script text cannot be encoded in {encoding_label} ({} character(s) were not sent): {omitted}",
            unmappable.len()
        )));
    }
    let mut bytes = Vec::new();
    for segment in segments {
        match segment {
            LoginKeySegment::Text(text) => {
                let (encoded, _unmappable) = runtime.encode_text_input(text);
                bytes.extend_from_slice(&encoded);
            }
            LoginKeySegment::Raw(raw) => bytes.extend_from_slice(raw),
        }
    }
    Ok(bytes)
}

impl AppRuntime {
    // --- Login Script 执行挂点（连接成功后自动起停；UI tick 推进）------------
    /// 连接成功后启动该会话的 Login Script（空列表 = 不启动）。
    pub fn start_login_script_for_session(&mut self, profile_id: &str) -> AppProjection {
        self.start_login_script_inner(None, profile_id)
    }

    pub(crate) fn start_login_script_for_runtime_session(
        &mut self,
        session_key: &str,
        profile_id: &str,
    ) -> AppProjection {
        self.start_login_script_inner(Some(session_key.to_owned()), profile_id)
    }

    fn start_login_script_inner(
        &mut self,
        session_key: Option<String>,
        profile_id: &str,
    ) -> AppProjection {
        let Some(resolved) = self.config_document.resolve_session(profile_id) else {
            return self.projection();
        };
        let steps: Vec<LoginStep> = resolved
            .login_script
            .as_ref()
            .map(|script| {
                script
                    .steps
                    .iter()
                    .filter(|step| login_step_has_effect(step))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        self.editor_login_script_runs
            .retain(|run| !login_script_run_matches(run, session_key.as_deref(), profile_id));
        if steps.is_empty() {
            return self.projection();
        }
        self.editor_login_script_runs.push(LoginScriptRun {
            session_key,
            profile_id: profile_id.to_owned(),
            steps,
            next_index: 0,
            wait_until: None,
            tokens: LoginScriptTokens {
                host: resolved.session.host.clone(),
                username: resolved.session.username.clone().unwrap_or_default(),
            },
        });
        self.set_status_kind(
            "editor-login-script-started",
            "Running the login script for this session.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// 推进 Login Script（UI tick 调用；Wait 到期后再继续下一段）。
    ///
    /// 返回 `true` 表示状态有变化（调用方据此重投影 / 重绘）。
    pub(crate) fn tick_login_script(&mut self) -> bool {
        let mut changed = false;
        let runs = std::mem::take(&mut self.editor_login_script_runs);
        let mut remaining = Vec::with_capacity(runs.len());
        for mut run in runs {
            let mut keep = true;
            while run.next_index <= run.steps.len() {
                if let Some(deadline) = run.wait_until {
                    if std::time::Instant::now() < deadline {
                        break;
                    }
                }
                if run.next_index >= run.steps.len() {
                    self.set_status_kind(
                        "editor-login-script-finished",
                        "Login script finished.".to_owned(),
                        String::new(),
                        String::new(),
                    );
                    changed = true;
                    keep = false;
                    break;
                }
                let step = &run.steps[run.next_index];
                match &step.action {
                    LoginStepAction::Wait { millis } => {
                        run.next_index += 1;
                        run.wait_until = if *millis == 0 {
                            None
                        } else {
                            Some(
                                std::time::Instant::now()
                                    + std::time::Duration::from_millis(*millis),
                            )
                        };
                    }
                    LoginStepAction::Keys {
                        keys,
                        tokens: expand,
                    } => {
                        let segments = login_keys_to_segments(keys, *expand, &run.tokens);
                        match self.write_login_script_bytes(
                            run.session_key.as_deref(),
                            &run.profile_id,
                            &segments,
                        ) {
                            Ok(()) => {
                                run.next_index += 1;
                                run.wait_until = None;
                                changed = true;
                            }
                            Err(error) => {
                                self.set_status_kind(
                                    "editor-login-script-failed",
                                    format!("Login script stopped: {error}"),
                                    error.to_string(),
                                    String::new(),
                                );
                                changed = true;
                                keep = false;
                                break;
                            }
                        }
                    }
                }
            }
            if keep {
                remaining.push(run);
            }
        }
        if !remaining.is_empty() {
            self.editor_login_script_runs.splice(0..0, remaining);
        }
        changed
    }

    /// UI tick：自动起停 Login Script 并推进执行。
    ///
    /// 连接成功（保存会话变为 `Connected`）→ 启动；断开/关闭 → 中止；
    /// 运行中 → 推进 Keys/Wait。返回 `true` 表示状态有变化（需要重投影）。
    pub(crate) fn pump_login_script(&mut self) -> bool {
        let mut changed = false;
        // 1) 当前已连接且有登录脚本的标签（每个标签每次连接只启动一次）。
        let mut newly_connected: Vec<(String, String)> = Vec::new(); // (tab_id, session_key)
        for tab in &self.tabs {
            if tab.is_sftp() {
                continue;
            }
            let Some(session_key) = tab.session_id() else {
                continue;
            };
            if self.sessions.get(session_key).is_some_and(|runtime| {
                runtime.state == SessionState::Connected
                    && !runtime.is_sftp()
                    && !runtime.is_local()
            }) {
                newly_connected.push((tab.tab_id.clone(), session_key.to_owned()));
            }
        }
        // 断开/关闭的标签从“已启动”集合里移除，重连后会再次执行。
        self.editor_login_script_tabs.retain(|tab_id| {
            newly_connected
                .iter()
                .any(|(connected, _)| connected == tab_id)
        });
        for (tab_id, session_key) in newly_connected {
            if self.editor_login_script_tabs.contains(&tab_id) {
                continue;
            }
            let Some(runtime) = self.sessions.get(&session_key) else {
                continue;
            };
            let SessionSource::SavedSession { profile_id } = &runtime.source else {
                self.editor_login_script_tabs.insert(tab_id);
                continue;
            };
            let profile_id = profile_id.clone();
            let has_script = self
                .config_document
                .resolve_session(&profile_id)
                .and_then(|resolved| resolved.login_script)
                .is_some_and(|script| script.steps.iter().any(login_step_has_effect));
            self.editor_login_script_tabs.insert(tab_id);
            if has_script {
                let _ = self.start_login_script_for_runtime_session(&session_key, &profile_id);
                changed = true;
            }
        }
        // 2) 运行中的脚本：会话已断开 → 中止；否则推进。
        let before_len = self.editor_login_script_runs.len();
        let sessions = &self.sessions;
        self.editor_login_script_runs.retain(|run| match run.session_key.as_deref() {
            Some(key) => sessions.get(key).is_some_and(|runtime| {
                runtime.state == SessionState::Connected && !runtime.is_sftp() && !runtime.is_local()
            }),
            None => sessions.values().any(|runtime| {
                matches!(
                    &runtime.source,
                    SessionSource::SavedSession { profile_id: current } if current == &run.profile_id
                ) && runtime.state == SessionState::Connected
                    && !runtime.is_sftp()
                    && !runtime.is_local()
            }),
        });
        if self.editor_login_script_runs.len() != before_len {
            changed = true;
        }
        if !self.editor_login_script_runs.is_empty() {
            changed |= self.tick_login_script();
        }
        changed
    }

    /// 中止正在执行的 Login Script（断开 / 关标签时调用）。
    pub fn abort_login_script(&mut self) {
        self.editor_login_script_runs.clear();
    }

    /// 中止指定会话的 Login Script，并清理其重连触发护栏。
    pub(crate) fn abort_login_script_for_session(&mut self, session_key: &str) {
        self.editor_login_script_runs
            .retain(|run| run.session_key.as_deref() != Some(session_key));
        let tabs_for_session: Vec<String> = self
            .tabs
            .iter()
            .filter(|tab| tab.session_id() == Some(session_key))
            .map(|tab| tab.tab_id.clone())
            .collect();
        for tab_id in tabs_for_session {
            self.editor_login_script_tabs.remove(&tab_id);
        }
    }

    fn write_login_script_bytes(
        &mut self,
        session_key: Option<&str>,
        profile_id: &str,
        segments: &[LoginKeySegment],
    ) -> AppResult<()> {
        let resolved_key = match session_key {
            Some(key) => key.to_owned(),
            None => self
                .sessions
                .iter()
                .find(|(_, runtime)| {
                    matches!(
                        &runtime.source,
                        SessionSource::SavedSession { profile_id: current } if current == profile_id
                    ) && runtime.state == SessionState::Connected
                        && !runtime.is_sftp()
                        && !runtime.is_local()
                })
                .map(|(key, _)| key.clone())
                .ok_or_else(|| AppError::new("the session is no longer connected"))?,
        };
        let runtime = self
            .sessions
            .get_mut(&resolved_key)
            .ok_or_else(|| AppError::new("the session is no longer connected"))?;
        let bytes = encode_login_script_segments(runtime, segments)?;
        runtime
            .write_terminal_input(&bytes)
            .map(|_| ())
            .map_err(AppError::from_error)
    }
}

fn login_script_run_matches(
    run: &LoginScriptRun,
    session_key: Option<&str>,
    profile_id: &str,
) -> bool {
    match session_key {
        Some(key) => run.session_key.as_deref() == Some(key),
        None => run.session_key.is_none() && run.profile_id == profile_id,
    }
}

/// 空 Keys 步骤不产生输入，直接跳过。
fn login_step_has_effect(step: &LoginStep) -> bool {
    match &step.action {
        LoginStepAction::Keys { keys, .. } => !keys.trim().is_empty(),
        LoginStepAction::Wait { .. } => true,
    }
}

impl AppRuntime {
    // --- Session Editor：Icon Browse（rfd worker 由宿主 tick 拉起）------------
    /// Browse 按钮 → 记一次请求；`windows.rs` 的 tick 消费它并拉起 rfd worker。
    pub fn request_editor_icon_browse(&mut self) {
        self.editor_icon_browse_requested = true;
    }

    #[allow(dead_code)] // Legacy Slint Shell tick consumer (not compiled).
    pub(crate) fn take_editor_icon_browse_request(&mut self) -> bool {
        std::mem::take(&mut self.editor_icon_browse_requested)
    }
}

#[cfg(test)]
mod session_editor_tests {
    use super::*;
    use yshell_config::{AuthProfile, ProxyProfile, ProxyProtocol};

    fn test_runtime() -> (tempfile::TempDir, AppRuntime) {
        let temp = tempfile::tempdir().expect("tempdir");
        let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
            .expect("runtime with temp config dir");
        (temp, runtime)
    }

    fn save_new_session(runtime: &mut AppRuntime, name: &str, host: &str) -> String {
        runtime.start_new_saved_session_editor();
        runtime.update_editor_name(name);
        runtime.update_editor_host(host);
        runtime.update_editor_port("22");
        runtime.update_editor_username("alice");
        runtime
            .save_editor_to_saved_session()
            .expect("save session");
        runtime
            .selected_saved_session_id
            .clone()
            .expect("saved session id")
    }

    fn add_keys_step(runtime: &mut AppRuntime, name: &str, keys: &str) {
        runtime.add_editor_login_step("keys");
        runtime.update_editor_login_step_name(name);
        runtime.update_editor_login_step_keys(keys);
        runtime.save_editor_login_step().expect("save keys step");
    }

    /// Test-only rendering: joins segments as UTF-8 text + raw control bytes.
    fn login_keys_utf8(keys: &str, expand: bool, tokens: &LoginScriptTokens) -> Vec<u8> {
        login_keys_to_bytes(keys, expand, tokens)
    }

    #[test]
    fn login_keys_segments_separate_literal_text_from_control_sequences() {
        let tokens = LoginScriptTokens {
            host: "edge.example.com".to_owned(),
            username: "alice".to_owned(),
        };
        let segments = login_keys_to_segments("ssh {username}@{host}中文{Enter}", true, &tokens);
        assert_eq!(
            segments,
            vec![
                LoginKeySegment::Text("ssh ".to_owned()),
                LoginKeySegment::Text("alice".to_owned()),
                LoginKeySegment::Text("@".to_owned()),
                LoginKeySegment::Text("edge.example.com".to_owned()),
                LoginKeySegment::Text("中文".to_owned()),
                LoginKeySegment::Raw(vec![b'\r']),
            ]
        );
        // Alt-modified letters keep ESC raw while the letter itself is text.
        assert_eq!(
            login_keys_to_segments("{Alt+x}", false, &tokens),
            vec![
                LoginKeySegment::Raw(vec![0x1b]),
                LoginKeySegment::Text("x".to_owned()),
            ]
        );
        assert_eq!(
            login_keys_to_segments("{Up}{Ctrl+C}", false, &tokens),
            vec![
                LoginKeySegment::Raw(b"\x1b[A".to_vec()),
                LoginKeySegment::Raw(vec![0x03]),
            ]
        );
    }

    #[test]
    fn login_script_text_is_encoded_in_the_target_charset_and_unmappable_fails_whole_step() {
        let mut runtime = SessionRuntime::draft(1);
        runtime.set_encoding(Encoding::Gbk);
        let tokens = LoginScriptTokens::default();

        let segments = login_keys_to_segments("中文{Enter}", false, &tokens);
        let bytes =
            encode_login_script_segments(&mut runtime, &segments).expect("GBK login text encodes");
        assert_eq!(bytes, vec![0xD6, 0xD0, 0xCE, 0xC4, b'\r']);

        // Escape sequences/control keys stay raw in a non-UTF-8 session.
        let raw = login_keys_to_segments("{Up}{Ctrl+C}abc", false, &tokens);
        assert_eq!(
            encode_login_script_segments(&mut runtime, &raw).expect("raw sequences"),
            b"\x1b[A\x03abc".to_vec()
        );

        // An unmappable character fails the whole step and sends no bytes.
        let bad = login_keys_to_segments("ok😀{Enter}", false, &tokens);
        let error = encode_login_script_segments(&mut runtime, &bad)
            .expect_err("emoji cannot be encoded in GBK");
        assert!(error.message.contains("GBK"), "{}", error.message);
        assert!(error.message.contains("not sent"), "{}", error.message);

        // Shift_JIS round-trips Japanese text as Shift_JIS bytes.
        runtime.set_encoding(Encoding::ShiftJis);
        let japanese = login_keys_to_segments("日本語{Enter}", false, &tokens);
        assert_eq!(
            encode_login_script_segments(&mut runtime, &japanese).expect("Shift_JIS login text"),
            vec![0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA, b'\r']
        );
    }

    #[test]
    fn login_keys_expand_named_tokens_and_escapes() {
        let tokens = LoginScriptTokens::default();
        assert_eq!(
            login_keys_utf8("cd ~{Enter}", false, &tokens),
            b"cd ~\r".to_vec()
        );
        assert_eq!(
            login_keys_utf8("a{Tab}b{Esc}{Space}c", false, &tokens),
            b"a\tb\x1b c".to_vec()
        );
        assert_eq!(
            login_keys_utf8("{Up}{Down}{Left}{Right}", false, &tokens),
            b"\x1b[A\x1b[B\x1b[D\x1b[C".to_vec()
        );
        // 字面量花括号：`{{` / `}}`。
        assert_eq!(
            login_keys_utf8("echo {{a}}{Enter}", false, &tokens),
            b"echo {a}\r".to_vec()
        );
        // 大小写不敏感 + 回车别名。
        assert_eq!(
            login_keys_utf8("{ENTER}{return}", false, &tokens),
            b"\r\r".to_vec()
        );
    }

    #[test]
    fn login_keys_expand_control_and_alt_modifiers() {
        let tokens = LoginScriptTokens::default();
        assert_eq!(login_keys_utf8("{Ctrl+C}", false, &tokens), vec![0x03]);
        assert_eq!(login_keys_utf8("{Ctrl+d}", false, &tokens), vec![0x04]);
        assert_eq!(
            login_keys_utf8("{Alt+x}", false, &tokens),
            b"\x1bx".to_vec()
        );
        // `{Shift+Tab}` is the xterm back-tab sequence (CSI Z), not a plain Tab.
        assert_eq!(
            login_keys_utf8("{Shift+Tab}", false, &tokens),
            b"\x1b[Z".to_vec()
        );
    }

    #[test]
    fn login_keys_expand_session_tokens_only_when_requested() {
        let tokens = LoginScriptTokens {
            host: "edge.example.com".to_owned(),
            username: "alice".to_owned(),
        };
        assert_eq!(
            login_keys_utf8("ssh {username}@{host}{Enter}", true, &tokens),
            b"ssh alice@edge.example.com\r".to_vec()
        );
        // tokens=false 时保留原文（由终端看到的字面量）。
        assert_eq!(
            login_keys_utf8("{host}", false, &tokens),
            b"{host}".to_vec()
        );
    }

    #[test]
    fn login_keys_keep_unknown_tokens_literal_and_utf8() {
        let tokens = LoginScriptTokens::default();
        assert_eq!(
            login_keys_utf8("{Unknown}中文", false, &tokens),
            "{Unknown}中文".as_bytes().to_vec()
        );
        // 没有闭合花括号：原样回填，不吞输入。
        assert_eq!(login_keys_utf8("a{b", false, &tokens), b"a{b".to_vec());
    }

    #[test]
    fn login_script_steps_add_edit_reorder_delete_and_persist() {
        let (_temp, mut runtime) = test_runtime();
        let session_id = save_new_session(&mut runtime, "prod-edge", "edge.example.com");

        add_keys_step(&mut runtime, "Go home", "cd ~{Enter}");
        runtime.add_editor_login_step("wait");
        runtime.update_editor_login_step_millis("500");
        runtime.save_editor_login_step().expect("save wait step");
        add_keys_step(&mut runtime, "Load env", "source ./env.sh{Enter}");
        assert_eq!(runtime.editor.login_steps.len(), 3);

        // 调序：第 3 步上移到第 1 位；再删除中间步骤。
        runtime.move_editor_login_step(2, 0);
        assert_eq!(runtime.editor.login_steps[0].name, "Load env");
        runtime.delete_editor_login_step(1);
        assert_eq!(runtime.editor.login_steps.len(), 2);

        // 编辑第 2 步（wait），改等待值。
        runtime.edit_editor_login_step(1);
        runtime.update_editor_login_step_millis("1200");
        runtime.save_editor_login_step().expect("save edited wait");

        // 重复一步。
        runtime.duplicate_editor_login_step(0);
        assert_eq!(runtime.editor.login_steps.len(), 3);

        runtime.save_editor_to_saved_session().expect("persist");
        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session");
        let script = session.login_script.as_ref().expect("own login script");
        assert_eq!(script.steps.len(), 3);
        assert_eq!(script.steps[0].name, "Load env");
        assert_eq!(script.steps[1].name, "Load env copy");
        match &script.steps[2].action {
            LoginStepAction::Wait { millis } => assert_eq!(*millis, 1200),
            other => panic!("expected wait step, got {other:?}"),
        }
    }

    #[test]
    fn wait_step_millis_is_clamped_to_config_limit() {
        let (_temp, mut runtime) = test_runtime();
        runtime.add_editor_login_step("wait");
        runtime.update_editor_login_step_millis("999999");
        runtime.save_editor_login_step().expect("save wait");
        match &runtime.editor.login_steps[0].action {
            LoginStepAction::Wait { millis } => {
                assert_eq!(*millis, LOGIN_STEP_MAX_WAIT_MILLIS);
            }
            other => panic!("expected wait step, got {other:?}"),
        }
    }

    #[test]
    fn icon_and_notes_persist_with_the_session() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        runtime.update_editor_name("icon-session");
        runtime.update_editor_host("icon.example.com");
        // 预设图标。
        runtime.update_editor_icon_index(1);
        assert_eq!(runtime.editor_icon_index(), 1);
        runtime.update_editor_notes("Primary edge host.");
        runtime.save_editor_to_saved_session().expect("save");

        let session_id = runtime.selected_saved_session_id.clone().expect("id");
        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session");
        assert_eq!(session.icon.as_deref(), Some("server"));
        assert_eq!(session.notes.as_deref(), Some("Primary edge host."));

        // 重新载入编辑器：icon / notes 回填。
        runtime
            .load_selected_saved_session_into_editor()
            .expect("load into editor");
        assert_eq!(runtime.editor_icon_index(), 1);
        assert_eq!(runtime.editor.notes, "Primary edge host.");

        // 自定义图片路径 + Reset。
        runtime.update_editor_icon_index(3);
        assert_eq!(runtime.editor_icon_index(), 3);
        runtime.update_editor_icon_custom("  C:/icons/edge.png  ");
        assert_eq!(runtime.editor_icon_custom_text(), "C:/icons/edge.png");
        runtime.reset_editor_icon();
        assert_eq!(runtime.editor_icon_index(), 0);

        // 新内置图标走同一索引/配置 id 契约，索引 16 是该内置集合的最后一项。
        runtime.update_editor_icon_index(4);
        assert_eq!(runtime.editor_icon_index(), 4);
        assert_eq!(runtime.editor.icon, "cloud");
        runtime.update_editor_icon_index(16);
        assert_eq!(runtime.editor_icon_index(), 16);
        assert_eq!(runtime.editor.icon, "vpn");
        assert!(runtime.editor_icon_custom_text().is_empty());
        runtime.reset_editor_icon();
    }

    #[test]
    fn connection_and_auth_pages_inherit_and_save_explicit_markers() {
        let (_temp, mut runtime) = test_runtime();
        let mut folder = FolderProfile::new("ops", "Ops");
        folder.ssh_connection = Some(yshell_config::SshConnectionProfile {
            host: "ssh.ops.test".to_owned(),
            port: 2222,
            encoding: Default::default(),
        });
        folder.ssh_authentication = Some(yshell_config::SshAuthenticationProfile {
            username: Some("ops".to_owned()),
            auth: Some(AuthProfile {
                id: "auth-ops".to_owned(),
                name: "Ops agent".to_owned(),
                method: yshell_config::AuthMethod::Agent,
            }),
            auth_profile_id: None,
            algorithms: None,
        });
        runtime.config_document.folders.push(folder);

        runtime
            .start_new_saved_session_editor_in_folder("ops")
            .expect("new in folder");
        runtime.update_editor_name("child");
        assert!(runtime.editor.inherit_connection);
        assert_eq!(runtime.editor.host, "ssh.ops.test");
        assert_eq!(runtime.editor.port_text, "2222");
        assert!(runtime.editor.inherit_auth);
        assert_eq!(runtime.editor.username, "ops");
        runtime
            .save_editor_to_saved_session()
            .expect("save inherit");
        let id = runtime.selected_saved_session_id.clone().expect("id");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved")
            .clone();
        let pages = saved.explicit_pages.expect("explicit pages marker");
        assert!(!pages.connection && !pages.authentication);
        assert!(saved.auth.is_none() && saved.username.is_none() && saved.algorithms.is_none());
        let resolved = runtime
            .config_document
            .resolve_session(&id)
            .expect("resolve");
        assert_eq!(resolved.session.host, "ssh.ops.test");
        assert_eq!(resolved.session.port, 2222);
        assert_eq!(resolved.session.username.as_deref(), Some("ops"));
        assert_eq!(
            resolved.auth.as_ref().map(|auth| auth.id.as_str()),
            Some("auth-ops")
        );

        runtime.selected_saved_session_id = Some(id.clone());
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload");
        assert!(runtime.editor.inherit_connection);
        assert!(runtime.editor.inherit_auth);
        runtime.set_editor_inherit_connection(false);
        runtime.update_editor_host("own.example");
        runtime.update_editor_port("2200");
        runtime.set_editor_inherit_auth(false);
        runtime.update_editor_username("mine");
        runtime.save_editor_to_saved_session().expect("save custom");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved custom")
            .clone();
        let pages = saved.explicit_pages.expect("custom marker");
        assert!(pages.connection && pages.authentication);
        let resolved = runtime
            .config_document
            .resolve_session(&id)
            .expect("resolve custom");
        assert_eq!(resolved.session.host, "own.example");
        assert_eq!(resolved.session.port, 2200);
        assert_eq!(resolved.session.username.as_deref(), Some("mine"));
    }

    #[test]
    fn folder_defaults_editor_saves_ssh_and_returns_to_folder_editor() {
        let (_temp, mut runtime) = test_runtime();
        runtime
            .config_document
            .folders
            .push(FolderProfile::new("ops", "Ops"));
        runtime
            .open_folder_editor("ops")
            .expect("open folder editor");
        assert!(runtime.folder_editor.visible);
        runtime
            .open_folder_defaults_editor("ssh")
            .expect("open ssh defaults");
        assert!(!runtime.folder_editor.visible);
        assert!(runtime.editor_modal_visible);
        assert!(runtime.editor.folder_defaults.is_some());
        assert_eq!(runtime.editor_section, EditorSection::Connection);
        assert!(runtime.editor.inherit_connection);

        runtime.set_editor_inherit_connection(false);
        runtime.update_editor_host("ssh.defaults.test");
        runtime.update_editor_port("2201");
        runtime.set_editor_inherit_auth(false);
        runtime.set_editor_auth_method_agent();
        runtime.update_editor_username("folder-user");
        runtime
            .save_editor_to_saved_session()
            .expect("save ssh defaults");
        assert!(runtime.folder_editor.visible);
        assert!(!runtime.editor_modal_visible);
        let folder = runtime
            .config_document
            .find_folder("ops")
            .expect("folder")
            .clone();
        let connection = folder
            .ssh_connection
            .as_ref()
            .expect("ssh connection default");
        assert_eq!(connection.host, "ssh.defaults.test");
        assert_eq!(connection.port, 2201);
        let auth = folder
            .ssh_authentication
            .as_ref()
            .expect("ssh auth default");
        assert_eq!(auth.username.as_deref(), Some("folder-user"));
        assert!(auth.auth.is_some());
        assert!(auth.algorithms.is_some());

        // Reopen: pages are Custom; flipping both back to Inherit clears them.
        runtime
            .open_folder_defaults_editor("ssh")
            .expect("reopen ssh defaults");
        assert!(!runtime.editor.inherit_connection);
        assert!(!runtime.editor.inherit_auth);
        assert_eq!(runtime.editor.host, "ssh.defaults.test");
        assert_eq!(runtime.editor.username, "folder-user");
        runtime.set_editor_inherit_connection(true);
        runtime.set_editor_inherit_auth(true);
        runtime
            .save_editor_to_saved_session()
            .expect("save inherit defaults");
        let folder = runtime
            .config_document
            .find_folder("ops")
            .expect("folder")
            .clone();
        assert!(folder.ssh_connection.is_none());
        assert!(folder.ssh_authentication.is_none());
        assert!(runtime.folder_editor.visible);
    }

    #[test]
    fn folder_defaults_editor_handles_telnet_serial_and_cancel() {
        let (_temp, mut runtime) = test_runtime();
        runtime
            .config_document
            .folders
            .push(FolderProfile::new("ops", "Ops"));
        runtime
            .open_folder_editor("ops")
            .expect("open folder editor");

        runtime
            .open_folder_defaults_editor("telnet")
            .expect("telnet defaults");
        runtime.set_editor_inherit_connection(false);
        runtime.update_editor_host("telnet.defaults.test");
        runtime.update_editor_port("2323");
        runtime.set_editor_telnet_local_echo(yshell_config::TelnetLocalEcho::ForceLocal);
        runtime
            .save_editor_to_saved_session()
            .expect("save telnet defaults");
        let connection = runtime
            .config_document
            .find_folder("ops")
            .and_then(|folder| folder.telnet_connection.clone())
            .expect("telnet connection default");
        assert_eq!(connection.host, "telnet.defaults.test");
        assert_eq!(connection.port, 2323);
        assert_eq!(
            connection.local_echo,
            yshell_config::TelnetLocalEcho::ForceLocal
        );

        runtime
            .open_folder_defaults_editor("serial")
            .expect("serial defaults");
        runtime.set_editor_inherit_connection(false);
        runtime.update_editor_host("COM9");
        runtime
            .update_editor_serial_baud_rate("57600")
            .expect("baud");
        runtime
            .save_editor_to_saved_session()
            .expect("save serial defaults");
        let serial = runtime
            .config_document
            .find_folder("ops")
            .and_then(|folder| folder.serial_connection.clone())
            .expect("serial connection default");
        assert_eq!(serial.serial.port, "COM9");
        assert_eq!(serial.serial.baud_rate, 57600);

        // Cancel returns to the preserved Folder Editor without writing.
        runtime
            .open_folder_defaults_editor("ssh")
            .expect("ssh defaults cancel");
        runtime.close_session_editor_modal();
        assert!(runtime.folder_editor.visible);
        assert!(!runtime.editor_modal_visible);
        assert!(runtime
            .config_document
            .find_folder("ops")
            .expect("folder")
            .ssh_connection
            .is_none());
    }

    #[test]
    fn inherit_toggles_clear_session_level_overrides_on_save() {
        let (_temp, mut runtime) = test_runtime();
        runtime.config_document.proxy_profiles.insert(
            "corp".to_owned(),
            ProxyProfile {
                id: "corp".to_owned(),
                name: "corp-socks5".to_owned(),
                plugin_id: None,
                protocol: ProxyProtocol::Socks5,
                host: "proxy.example.com".to_owned(),
                port: 1080,
                username: None,
                resolve_dns_by_proxy: true,
                password_secret_key: None,
            },
        );
        let session_id = save_new_session(&mut runtime, "inherit-me", "edge.example.com");

        // 全部切成 Custom 并写入本级覆盖。
        runtime.set_editor_inherit_auth(false);
        runtime.set_editor_auth_method_agent();
        runtime.set_editor_inherit_proxy(false);
        runtime.select_editor_proxy(0);
        runtime.set_editor_inherit_tunnels(false);
        runtime.begin_add_editor_tunnel();
        runtime.update_editor_tunnel_dialog_bind_port("8080");
        runtime.update_editor_tunnel_dialog_target_host("127.0.0.1");
        runtime.update_editor_tunnel_dialog_target_port("80");
        runtime.save_editor_tunnel_dialog().expect("save tunnel");
        runtime.set_editor_inherit_login_script(false);
        add_keys_step(&mut runtime, "hi", "whoami{Enter}");
        runtime.set_editor_inherit_terminal_style(false);
        runtime.select_editor_scheme_index(1);
        runtime.save_editor_to_saved_session().expect("save custom");

        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session")
            .clone();
        assert!(session.auth.is_some());
        assert!(session.auth_profile_id.is_none());
        assert!(session.proxy_profile_id.is_some());
        assert!(session.tunnel.is_some());
        assert!(session.login_script.is_some());
        assert!(session.terminal.is_some());

        // 全部回到 Inherit：保存后本级覆盖清空。
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload");
        assert!(!runtime.editor.inherit_auth);
        assert!(!runtime.editor.inherit_proxy);
        assert!(!runtime.editor.inherit_tunnels);
        assert!(!runtime.editor.inherit_login_script);
        assert!(!runtime.editor.inherit_terminal_style);
        runtime.set_editor_inherit_auth(true);
        runtime.set_editor_inherit_proxy(true);
        runtime.set_editor_inherit_tunnels(true);
        runtime.set_editor_inherit_login_script(true);
        runtime.set_editor_inherit_terminal_style(true);
        runtime
            .save_editor_to_saved_session()
            .expect("save inherit");

        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session");
        assert!(session.auth.is_none() && session.auth_profile_id.is_none());
        assert!(session.proxy_profile_id.is_none());
        assert!(session.tunnel.is_none());
        assert!(session.login_script.is_none());
        assert!(session.terminal.is_none());
    }

    #[test]
    fn inherited_login_script_resolves_from_parent_folder() {
        let (_temp, mut runtime) = test_runtime();
        let mut folder = FolderProfile::new("ops", "Production");
        folder.login_script = Some(LoginScriptProfile {
            steps: vec![LoginStep {
                name: "parent step".to_owned(),
                action: LoginStepAction::Keys {
                    keys: "cd /srv{Enter}".to_owned(),
                    tokens: false,
                },
            }],
        });
        runtime.config_document.folders.push(folder);

        runtime.start_new_saved_session_editor();
        runtime.editor.target_folder_id = "ops".to_owned();
        runtime.update_editor_name("child");
        runtime.update_editor_host("child.example.com");
        // 默认 Inherit 开：会话不写 login_script，解析取父级。
        assert!(runtime.editor.inherit_login_script);
        let sources = runtime.editor_inherit_sources();
        assert_eq!(sources[1].kind, "folder");
        assert_eq!(sources[1].param, "Production");
        assert_eq!(runtime.editor_parent_login_step_count(), 1);

        runtime.save_editor_to_saved_session().expect("save child");
        let session_id = runtime.selected_saved_session_id.clone().expect("id");
        assert!(runtime
            .config_document
            .find_session(&session_id)
            .expect("saved child")
            .login_script
            .is_none());
        let resolved = runtime
            .config_document
            .resolve_session(&session_id)
            .expect("resolve child");
        let script = resolved.login_script.expect("inherited script");
        assert_eq!(script.steps.len(), 1);
        assert_eq!(script.steps[0].name, "parent step");
    }

    #[test]
    fn tunnel_dialog_rows_add_duplicate_delete_and_persist() {
        let (_temp, mut runtime) = test_runtime();
        let session_id = save_new_session(&mut runtime, "tunnels", "tunnel.example.com");

        runtime.begin_add_editor_tunnel();
        runtime.update_editor_tunnel_name("local-postgres");
        runtime.update_editor_tunnel_dialog_bind_host("127.0.0.1");
        runtime.update_editor_tunnel_dialog_bind_port("5432");
        runtime.update_editor_tunnel_dialog_target_host("db.internal");
        runtime.update_editor_tunnel_dialog_target_port("5432");
        runtime.set_editor_tunnel_enabled(true);
        runtime.save_editor_tunnel_dialog().expect("add tunnel");

        runtime.begin_add_editor_tunnel();
        runtime.set_editor_tunnel_kind("dynamic");
        runtime.update_editor_tunnel_dialog_bind_port("1080");
        runtime
            .save_editor_tunnel_dialog()
            .expect("add dynamic tunnel");

        let rows = runtime.editor_tunnel_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "local-postgres");
        assert_eq!(rows[0].kind, "local");
        assert_eq!(rows[1].kind, "dynamic");

        // Duplicate / Delete。
        runtime.duplicate_editor_tunnel(0);
        assert_eq!(runtime.editor_tunnel_rows().len(), 3);
        assert_eq!(runtime.editor_tunnel_rows()[1].name, "local-postgres copy");
        runtime.delete_editor_tunnel(0);
        assert_eq!(runtime.editor_tunnel_rows().len(), 2);
        assert_eq!(runtime.editor_tunnel_rows()[0].name, "local-postgres copy");

        runtime.save_editor_to_saved_session().expect("persist");
        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session");
        let forwards = &session.tunnel.as_ref().expect("tunnel override").forwards;
        assert_eq!(forwards.len(), 2);
        assert_eq!(forwards[0].name.as_deref(), Some("local-postgres copy"));
        assert!(forwards[0].enabled);
        assert_eq!(forwards[0].bind_port, 5432);
        assert_eq!(forwards[1].kind, TunnelForwardKind::Dynamic);
    }

    #[test]
    fn auth_custom_mode_copies_the_inherited_profile() {
        let (_temp, mut runtime) = test_runtime();
        // 父级文件夹提供一个 agent auth profile，子会话默认继承。
        runtime.config_document.auth_profiles.insert(
            "folder-auth".to_owned(),
            AuthProfile {
                id: "folder-auth".to_owned(),
                name: "Folder auth".to_owned(),
                method: ConfigAuthMethod::Agent,
            },
        );
        let mut folder = FolderProfile::new("secure", "Secure");
        folder.auth_profile_id = Some("folder-auth".to_owned());
        runtime.config_document.folders.push(folder);

        runtime.start_new_saved_session_editor();
        runtime.editor.target_folder_id = "secure".to_owned();
        runtime.update_editor_name("child");
        runtime.update_editor_host("secure.example.com");
        assert_eq!(
            runtime.editor_inherit_sources()[0].param,
            "Secure",
            "auth source should point at the nearest parent folder"
        );
        assert_eq!(runtime.editor_parent_auth_summary(), "Agent");

        // Custom：从父级拷贝（保存时写成自己的 inline auth profile）。
        runtime.set_editor_inherit_auth(false);
        let own = runtime.editor.auth_profile_id.clone();
        assert_eq!(own.as_deref(), Some("folder-auth"));
        runtime.save_editor_to_saved_session().expect("save");
        let session_id = runtime.selected_saved_session_id.clone().expect("id");
        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session");
        assert!(session.auth_profile_id.is_none());
        let own_auth = session.auth.as_ref().expect("own inline auth profile");
        assert_ne!(own_auth.id, "folder-auth");
        assert_eq!(own_auth.method, ConfigAuthMethod::Agent);
        // 父级 profile 不被覆盖。
        assert!(runtime
            .config_document
            .auth_profiles
            .contains_key("folder-auth"));
    }

    #[test]
    fn appearance_inherit_is_one_page_level_switch() {
        let (_temp, mut runtime) = test_runtime();
        let session_id = save_new_session(&mut runtime, "appearance-inherit", "edge.example.com");
        runtime
            .load_selected_saved_session_into_editor()
            .expect("load");
        assert!(runtime.editor.inherit_terminal_style);
        assert!(runtime
            .editor_appearance_fields()
            .iter()
            .all(|field| field.state == "inherit"));
        assert!(runtime
            .editor_terminal_fields()
            .iter()
            .all(|field| field.state == "inherit"));

        // Custom: every field on the page becomes an explicit override seeded
        // from the effective inherited value.
        runtime.set_editor_inherit_terminal_style(false);
        assert!(!runtime.editor.inherit_terminal_style);
        assert!(runtime
            .editor_appearance_fields()
            .iter()
            .all(|field| field.state == "explicit"));
        assert!(runtime
            .editor_terminal_fields()
            .iter()
            .all(|field| field.state == "explicit"));
        runtime.save_editor_to_saved_session().expect("save custom");
        let session = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session")
            .clone();
        let terminal = session.terminal.expect("explicit terminal override");
        assert!(terminal.color_scheme.is_some());
        // The bundled default font is canonically stored as `None` in a
        // `TerminalProfile` (`ThemeDraft::write_into` folds the default label),
        // so a Custom page seeded from the inherited default persists
        // `font_family = None` while the rest of the page is explicit.
        assert!(
            terminal.font_family.is_none(),
            "the bundled default font family is canonically None"
        );
        assert!(terminal.font_size.is_some());

        // Inherit again: nothing is written at the session level.
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload");
        runtime.set_editor_inherit_terminal_style(true);
        assert!(runtime
            .editor_appearance_fields()
            .iter()
            .all(|field| field.state == "inherit"));
        runtime
            .save_editor_to_saved_session()
            .expect("save inherit");
        assert!(runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session")
            .terminal
            .is_none());
    }

    #[test]
    fn appearance_inherit_and_custom_work_for_telnet_serial_and_local() {
        let (_temp, mut runtime) = test_runtime();
        for session_type in [SessionType::Telnet, SessionType::Serial, SessionType::Local] {
            runtime.start_new_saved_session_editor();
            runtime
                .set_editor_session_type(session_type)
                .expect("draft protocol");
            runtime.update_editor_name("appearance-inherit");
            if session_type == SessionType::Telnet {
                runtime.update_editor_telnet_host("edge.example.com");
                runtime.update_editor_telnet_port("2323");
            } else if session_type == SessionType::Serial {
                runtime.update_editor_serial_port("COM3");
            }
            assert!(runtime.editor.inherit_terminal_style);
            runtime
                .save_editor_to_saved_session()
                .expect("save inherited appearance");
            let id = runtime
                .selected_saved_session_id
                .clone()
                .expect("saved session id");
            let saved = runtime
                .config_document
                .find_session(&id)
                .expect("saved session")
                .clone();
            assert_eq!(saved.session_type, session_type);
            assert!(
                saved.terminal.is_none(),
                "Inherit must not write a terminal override for {session_type}"
            );

            // Custom writes an explicit terminal for every protocol.
            runtime
                .load_selected_saved_session_into_editor()
                .expect("reload inherited appearance");
            assert!(runtime.editor.inherit_terminal_style);
            runtime.set_editor_inherit_terminal_style(false);
            assert!(!runtime.editor.inherit_terminal_style);
            runtime
                .save_editor_to_saved_session()
                .expect("save custom appearance");
            let saved = runtime
                .config_document
                .find_session(&id)
                .expect("saved session")
                .clone();
            let terminal = saved.terminal.unwrap_or_else(|| {
                panic!("Custom must write a terminal override for {session_type}")
            });
            assert!(terminal.color_scheme.is_some());
            assert!(terminal.font_family.is_none());
            assert!(terminal.font_size.is_some());

            // Back to Inherit: the session-level terminal override is cleared.
            runtime
                .load_selected_saved_session_into_editor()
                .expect("reload custom appearance");
            runtime.set_editor_inherit_terminal_style(true);
            runtime
                .save_editor_to_saved_session()
                .expect("save inherited appearance again");
            assert!(runtime
                .config_document
                .find_session(&id)
                .expect("saved session")
                .terminal
                .is_none());
        }
    }

    #[test]
    fn legacy_ssh_editor_roundtrip_keeps_type_encoding_and_algorithms() {
        let (_temp, mut runtime) = test_runtime();
        let session_id = save_new_session(&mut runtime, "legacy-ssh", "legacy.example.com");
        // Simulate a legacy SSH profile: implicit UTF-8, no explicit algorithm
        // policy, no Telnet/serial tables.
        {
            let profile = runtime
                .config_document
                .find_session_mut(&session_id)
                .expect("saved session");
            profile.session_type = SessionType::Ssh;
            profile.encoding = Encoding::default();
            profile.telnet = None;
            profile.serial = None;
            profile.algorithms = None;
            profile.port = 2222;
        }
        runtime.selected_saved_session_id = Some(session_id.clone());
        runtime
            .load_selected_saved_session_into_editor()
            .expect("open legacy SSH editor");
        assert_eq!(runtime.editor.session_type, SessionType::Ssh);
        assert_eq!(runtime.editor.encoding, Encoding::default());
        assert_eq!(runtime.editor.ssh_algorithms, SshAlgorithmPolicy::default());
        assert_eq!(runtime.editor.host, "legacy.example.com");
        assert_eq!(runtime.editor.port_text, "2222");
        assert_eq!(runtime.editor.username, "alice");
        assert!(runtime.editor_session_type_locked());
        // Existing sessions keep their fixed type.
        let rejected = runtime
            .set_editor_session_type(SessionType::Telnet)
            .expect_err("existing SSH type is fixed");
        assert!(rejected.message.contains("session type is fixed"));
        assert_eq!(runtime.editor.session_type, SessionType::Ssh);

        // 页级 Authentication Custom（legacy 有 username → 推断显式）整体写入：
        // 保存后算法策略显式写为页面展示的默认策略，而不是保留旧的 None。
        runtime.update_editor_name("legacy-ssh-renamed");
        runtime
            .save_editor_to_saved_session()
            .expect("save legacy SSH");
        let saved = runtime
            .config_document
            .find_session(&session_id)
            .expect("saved session")
            .clone();
        assert_eq!(saved.session_type, SessionType::Ssh);
        assert_eq!(saved.encoding, Encoding::default());
        assert_eq!(saved.algorithms, Some(SshAlgorithmPolicy::default()));
        assert_eq!(
            saved.explicit_pages,
            Some(SessionExplicitPages {
                connection: true,
                authentication: true,
            })
        );
        assert_eq!(saved.name, "legacy-ssh-renamed");
        assert_eq!(saved.host, "legacy.example.com");
        assert_eq!(saved.port, 2222);
        assert_eq!(saved.username.as_deref(), Some("alice"));
        assert!(saved.telnet.is_none());
        assert!(saved.serial.is_none());
    }

    #[test]
    fn local_session_editor_saves_without_host_port_and_uses_local_type() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        runtime
            .set_editor_session_type_id("local")
            .expect("select LOCAL by stable id");
        assert_eq!(runtime.editor_session_type_id(), "local");
        assert_eq!(runtime.editor_session_type_index(), 3);
        assert_eq!(
            runtime
                .editor_session_type_options()
                .iter()
                .map(|option| (option.id.as_str(), option.label.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("ssh", "SSH"),
                ("telnet", "Telnet"),
                ("serial", "Serial"),
                ("local", "Local"),
            ]
        );
        runtime.update_editor_name("Local Shell");
        runtime
            .save_editor_to_saved_session()
            .expect("save LOCAL session");
        let id = runtime
            .selected_saved_session_id
            .clone()
            .expect("saved local id");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved local session")
            .clone();
        assert_eq!(saved.session_type, SessionType::Local);
        assert_eq!(saved.name, "Local Shell");
        assert_eq!(saved.host, "");
        assert_eq!(saved.port, 0);
        assert_eq!(saved.encoding, Encoding::Utf8);
        assert!(saved.telnet.is_none());
        assert!(saved.serial.is_none());
        assert!(saved.algorithms.is_none());
        assert!(saved.auth.is_none() && saved.auth_profile_id.is_none());
        assert!(saved.proxy_profile_id.is_none());
        assert!(saved.login_script.is_none());
        assert!(saved.tunnel.is_none());

        // Existing sessions keep LOCAL fixed and reload as LOCAL.
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload LOCAL session");
        assert_eq!(runtime.editor.session_type, SessionType::Local);
        assert_eq!(runtime.editor_session_type_index(), 3);
        assert!(runtime.editor_session_type_locked());
        assert!(runtime.set_editor_session_type(SessionType::Ssh).is_err());
        assert_eq!(runtime.editor.session_type, SessionType::Local);

        // Prefilling from a Local template never asks for host/port or SSH
        // fields and falls back to a readable default name.
        let mut template = SessionProfile::new_local("template-local", "");
        template.encoding = Encoding::Gbk;
        let _ = runtime.open_new_session_editor_prefilled(&template);
        assert!(runtime.editor.session_type == SessionType::Local);
        assert_eq!(runtime.editor.name, "Local terminal");
        assert_eq!(runtime.editor.host, "");
        assert_eq!(runtime.editor.port_text, "");
        assert!(runtime.editor.telnet_host.is_empty());
    }

    #[test]
    fn new_session_type_switch_keeps_ssh_fields_and_type_locks_after_save() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        runtime.update_editor_name("multi");
        runtime.update_editor_host("ssh.example.com");
        runtime.update_editor_port("2200");
        runtime.update_editor_username("bob");
        assert!(!runtime.editor_session_type_locked());

        runtime
            .set_editor_session_type(SessionType::Telnet)
            .expect("switch new draft to Telnet");
        // Switching keeps the SSH draft values and uses the Telnet fields.
        assert_eq!(runtime.editor.host, "ssh.example.com");
        assert_eq!(runtime.editor.port_text, "2200");
        assert_eq!(runtime.editor.telnet_host, "");
        assert_eq!(runtime.editor.telnet_port_text, "23");
        // The generic host/port updates target the active protocol.
        runtime.update_editor_host("telnet.example.com");
        runtime.update_editor_port("2323");
        assert_eq!(runtime.editor.telnet_host, "telnet.example.com");
        assert_eq!(runtime.editor.telnet_port_text, "2323");
        assert_eq!(runtime.editor.host, "ssh.example.com");
        assert_eq!(runtime.editor.port_text, "2200");
        runtime.set_editor_telnet_local_echo(TelnetLocalEcho::ForceLocal);

        runtime
            .set_editor_session_type(SessionType::Ssh)
            .expect("switch back to SSH");
        assert_eq!(runtime.editor.host, "ssh.example.com");
        assert_eq!(runtime.editor.port_text, "2200");
        assert_eq!(runtime.editor.telnet_host, "telnet.example.com");
        runtime
            .set_editor_session_type_id("telnet")
            .expect("switch by stable id");
        runtime
            .save_editor_to_saved_session()
            .expect("save Telnet session");
        let id = runtime
            .selected_saved_session_id
            .clone()
            .expect("saved session id");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved session")
            .clone();
        assert_eq!(saved.session_type, SessionType::Telnet);
        assert_eq!(saved.name, "multi");
        assert_eq!(saved.host, "telnet.example.com");
        assert_eq!(saved.port, 2323);
        assert_eq!(
            saved.telnet,
            Some(TelnetProfile {
                local_echo: TelnetLocalEcho::ForceLocal,
            })
        );
        assert!(saved.serial.is_none());
        assert!(saved.algorithms.is_none());
        assert!(saved.username.is_none());
        assert!(saved.auth.is_none());
        assert!(saved.auth_profile_id.is_none());
        assert!(saved.proxy_profile_id.is_none());

        // Reopening an existing Telnet session locks its type again.
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload Telnet");
        assert_eq!(runtime.editor.session_type, SessionType::Telnet);
        assert!(runtime.editor_session_type_locked());
        assert_eq!(runtime.editor.telnet_host, "telnet.example.com");
        assert_eq!(runtime.editor.telnet_port_text, "2323");
        assert!(runtime.set_editor_session_type(SessionType::Ssh).is_err());
        assert_eq!(runtime.editor.session_type, SessionType::Telnet);
    }

    #[test]
    fn telnet_editor_roundtrip_and_validation_skip_ssh_auth_fields() {
        let (_temp, mut runtime) = test_runtime();
        let gbk = Encoding::from_id("gbk").expect("gbk encoding available");
        runtime.start_new_saved_session_editor();
        runtime
            .set_editor_session_type(SessionType::Telnet)
            .expect("Telnet draft");
        runtime.update_editor_name("telnet-box");
        runtime.update_editor_telnet_host("telnet.example.com");
        runtime.update_editor_telnet_port("2323");
        runtime.set_editor_telnet_local_echo(TelnetLocalEcho::Disabled);
        runtime.set_editor_encoding(gbk);
        // An invalid SSH-only password auth must not block a Telnet save.
        runtime.set_editor_auth_method_password();
        runtime
            .save_editor_to_saved_session()
            .expect("save Telnet session");
        let telnet_id = runtime
            .selected_saved_session_id
            .clone()
            .expect("saved session id");
        let telnet = runtime
            .config_document
            .find_session(&telnet_id)
            .expect("saved session")
            .clone();
        assert_eq!(telnet.session_type, SessionType::Telnet);
        assert_eq!(telnet.name, "telnet-box");
        assert_eq!(telnet.host, "telnet.example.com");
        assert_eq!(telnet.port, 2323);
        assert_eq!(telnet.encoding, gbk);
        assert_eq!(
            telnet.effective_telnet().local_echo,
            TelnetLocalEcho::Disabled
        );
        assert!(telnet.telnet.is_some());
        assert!(telnet.serial.is_none());
        assert!(telnet.algorithms.is_none());
        assert!(telnet.username.is_none());
        assert!(telnet.auth.is_none());
        assert!(telnet.auth_profile_id.is_none());
        assert!(telnet.proxy_profile_id.is_none());
        assert!(telnet.login_script.is_none());
        assert!(telnet.tunnel.is_none());

        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload Telnet");
        assert_eq!(runtime.editor.session_type, SessionType::Telnet);
        assert_eq!(runtime.editor.telnet_host, "telnet.example.com");
        assert_eq!(runtime.editor.telnet_port_text, "2323");
        assert_eq!(runtime.editor.telnet.local_echo, TelnetLocalEcho::Disabled);
        assert_eq!(runtime.editor.encoding, gbk);

        // Telnet validation: host and port, never SSH auth.
        runtime.start_new_saved_session_editor();
        runtime
            .set_editor_session_type(SessionType::Telnet)
            .expect("Telnet draft");
        runtime.update_editor_name("telnet-invalid");
        runtime.set_editor_auth_method_password();
        runtime.update_editor_telnet_port("0");
        let zero_port = runtime
            .save_editor_to_saved_session()
            .expect_err("zero Telnet port");
        assert!(
            zero_port
                .message
                .contains("Telnet port must be greater than zero"),
            "{}",
            zero_port.message
        );
        runtime.update_editor_telnet_port("99999");
        let bad_port = runtime
            .save_editor_to_saved_session()
            .expect_err("invalid Telnet port");
        assert!(
            bad_port
                .message
                .contains("Telnet port must be a valid integer"),
            "{}",
            bad_port.message
        );
        runtime.update_editor_telnet_port("2323");
        let empty_host = runtime
            .save_editor_to_saved_session()
            .expect_err("empty Telnet host");
        assert!(
            empty_host.message.contains("Telnet host must not be empty"),
            "{}",
            empty_host.message
        );
        let count = runtime.projection().saved_session_count;
        assert_eq!(count, 1, "failed Telnet saves must not write a session");
    }

    #[test]
    fn serial_editor_rejects_mark_and_space_parity_with_clear_errors() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        runtime
            .set_editor_session_type(SessionType::Serial)
            .expect("serial draft");
        runtime.update_editor_name("serial-parity");
        runtime.update_editor_serial_port("COM7");

        // The selectable order exposes only none/odd/even.
        assert_eq!(runtime.editor_serial_parity_index(), 0);
        runtime.select_editor_serial_parity_index(2);
        assert_eq!(runtime.editor.serial.parity, SerialParity::Even);
        runtime.select_editor_serial_parity_index(3);
        assert_eq!(
            runtime.editor.serial.parity,
            SerialParity::Even,
            "out-of-range index must not select mark/space"
        );
        runtime.select_editor_serial_parity_index(0);
        assert_eq!(runtime.editor.serial.parity, SerialParity::None);

        for id in ["mark", "space"] {
            let error = runtime
                .set_editor_serial_parity_id(id)
                .expect_err("mark/space parity id is unsupported");
            assert!(error.message.contains("not supported"), "{}", error.message);
        }

        // Direct setter refuses unsupported parity with a visible status.
        runtime.set_editor_serial_parity(SerialParity::Mark);
        assert_eq!(runtime.editor.serial.parity, SerialParity::None);
        assert_eq!(runtime.status_kind, "editor-serial-parity-unsupported");
        assert!(runtime.status_text.contains("not supported"));

        // A legacy draft loaded with mark/space parity cannot be saved.
        runtime.editor.serial.parity = SerialParity::Mark;
        let error = runtime
            .save_editor_to_saved_session()
            .expect_err("mark parity must not save");
        assert!(error.message.contains("not supported"), "{}", error.message);
        runtime.editor.serial.parity = SerialParity::Space;
        let error = runtime
            .save_editor_to_saved_session()
            .expect_err("space parity must not save");
        assert!(error.message.contains("not supported"), "{}", error.message);
    }

    #[test]
    fn serial_editor_roundtrip_and_validation_skip_ssh_auth_fields() {
        let (_temp, mut runtime) = test_runtime();
        let gbk = Encoding::from_id("gbk").expect("gbk encoding available");
        runtime.start_new_saved_session_editor();
        runtime
            .set_editor_session_type(SessionType::Serial)
            .expect("serial draft");
        runtime.update_editor_name("serial-device");
        runtime.update_editor_serial_port("COM7");
        runtime
            .update_editor_serial_baud_rate("115200")
            .expect("baud rate");
        runtime
            .update_editor_serial_data_bits("7")
            .expect("data bits");
        runtime.select_editor_serial_parity_index(2); // even
        runtime.select_editor_serial_stop_bits_index(1); // two
        runtime.select_editor_serial_flow_control_index(2); // hardware
        runtime.set_editor_serial_local_echo(true);
        runtime.select_editor_serial_newline_index(1); // lf
        runtime.set_editor_serial_dtr(false);
        runtime.set_editor_serial_rts(false);
        runtime.set_editor_serial_hex_display(true);
        runtime.select_editor_serial_hex_send_newline_index(2); // crlf
        runtime.set_editor_encoding(gbk);
        // An invalid SSH-only password auth must not block a serial save.
        runtime.set_editor_auth_method_password();
        runtime
            .save_editor_to_saved_session()
            .expect("save serial session");
        let serial_id = runtime
            .selected_saved_session_id
            .clone()
            .expect("saved session id");
        let saved = runtime
            .config_document
            .find_session(&serial_id)
            .expect("saved session")
            .clone();
        assert_eq!(saved.session_type, SessionType::Serial);
        assert_eq!(saved.name, "serial-device");
        assert_eq!(saved.host, "COM7");
        assert_eq!(saved.port, 0);
        assert_eq!(saved.encoding, gbk);
        let serial = saved.serial.clone().expect("serial profile");
        assert_eq!(serial.port, "COM7");
        assert_eq!(serial.baud_rate, 115200);
        assert_eq!(serial.data_bits, 7);
        assert_eq!(serial.parity, SerialParity::Even);
        assert_eq!(serial.stop_bits, SerialStopBits::Two);
        assert_eq!(serial.flow_control, SerialFlowControl::Hardware);
        assert!(serial.local_echo);
        assert_eq!(serial.newline, SerialNewline::Lf);
        assert!(!serial.dtr);
        assert!(!serial.rts);
        assert!(serial.hex_display);
        assert_eq!(serial.hex_send_newline, SerialNewline::CrLf);
        assert!(saved.telnet.is_none());
        assert!(saved.algorithms.is_none());
        assert!(saved.username.is_none());
        assert!(saved.auth.is_none());
        assert!(saved.auth_profile_id.is_none());
        assert!(saved.proxy_profile_id.is_none());
        assert!(saved.login_script.is_none());
        assert!(saved.tunnel.is_none());

        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload serial");
        assert_eq!(runtime.editor.session_type, SessionType::Serial);
        assert_eq!(runtime.editor.serial, serial);
        assert_eq!(runtime.editor.encoding, gbk);
        assert_eq!(runtime.editor_serial_parity_index(), 2);
        assert_eq!(runtime.editor_serial_stop_bits_index(), 1);
        assert_eq!(runtime.editor_serial_flow_control_index(), 2);
        assert_eq!(runtime.editor_serial_newline_index(), 1);
        assert_eq!(runtime.editor_serial_hex_send_newline_index(), 2);

        // Serial validation: port, baud, data bits, stop bits.
        runtime.update_editor_serial_port("   ");
        let empty_port = runtime
            .save_editor_to_saved_session()
            .expect_err("empty serial port");
        assert!(
            empty_port.message.contains("serial port must not be empty"),
            "{}",
            empty_port.message
        );
        runtime.update_editor_serial_port("COM7");
        runtime
            .update_editor_serial_baud_rate("0")
            .expect("zero baud stays in draft");
        let zero_baud = runtime
            .save_editor_to_saved_session()
            .expect_err("zero serial baud");
        assert!(
            zero_baud
                .message
                .contains("baud_rate must be greater than 0"),
            "{}",
            zero_baud.message
        );
        runtime
            .update_editor_serial_baud_rate("9600")
            .expect("valid baud");
        runtime
            .update_editor_serial_data_bits("4")
            .expect("out-of-range bits stay in draft");
        let bad_bits = runtime
            .save_editor_to_saved_session()
            .expect_err("unsupported data bits");
        assert!(
            bad_bits.message.contains("data_bits 4 is unsupported"),
            "{}",
            bad_bits.message
        );
        runtime
            .update_editor_serial_data_bits("5")
            .expect("5 data bits");
        runtime.select_editor_serial_stop_bits_index(1); // two
        let bad_stop = runtime
            .save_editor_to_saved_session()
            .expect_err("5 data bits with two stop bits");
        assert!(
            bad_stop.message.contains("5 data bits with two stop bits"),
            "{}",
            bad_stop.message
        );
        runtime
            .update_editor_serial_data_bits("8")
            .expect("valid data bits");
        runtime
            .save_editor_to_saved_session()
            .expect("serial save ignores SSH auth validation");
        assert_eq!(runtime.projection().saved_session_count, 1);
    }

    #[test]
    fn editor_encoding_options_index_and_unknown_id_validation() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        let options = runtime.editor_encoding_options();
        assert_eq!(options.len(), Encoding::ALL.len());
        assert_eq!(
            runtime.editor_encoding_index(),
            option_index(Encoding::ALL, &Encoding::default())
        );
        assert_eq!(runtime.editor_encoding_id(), Encoding::default().id());
        let gbk_index = Encoding::ALL
            .iter()
            .position(|encoding| encoding.id() == "gbk")
            .expect("gbk in encoding catalog");
        let gbk = Encoding::from_id("gbk").expect("gbk encoding available");
        runtime.select_editor_encoding_index(i32::try_from(gbk_index).expect("index"));
        assert_eq!(runtime.editor.encoding, gbk);
        assert_eq!(runtime.editor_encoding_id(), "gbk");
        assert_eq!(
            runtime.editor_encoding_index(),
            i32::try_from(gbk_index).expect("index")
        );

        // Unknown ids and out-of-range indices are rejected, never coerced.
        let rejected = runtime
            .set_editor_encoding_id("no-such-encoding")
            .expect_err("unknown encoding");
        assert!(
            rejected.message.contains("unknown character encoding"),
            "{}",
            rejected.message
        );
        assert_eq!(runtime.editor.encoding, gbk);
        runtime.select_editor_encoding_index(9999);
        runtime.select_editor_encoding_index(-1);
        assert_eq!(runtime.editor.encoding, gbk);
        runtime
            .set_editor_encoding_id("GBK")
            .expect("case-insensitive alias accepted by Encoding::from_id");
        assert_eq!(runtime.editor.encoding, gbk);
    }

    #[test]
    fn ssh_algorithm_editing_keeps_user_order_and_validates_strictly() {
        let (_temp, mut runtime) = test_runtime();
        let target = QuickConnectTarget {
            username: Some("ops".to_owned()),
            host: "algo.example.com".to_owned(),
            port: 2202,
        };
        let gbk = Encoding::from_id("gbk").expect("gbk encoding available");
        let opened = runtime.open_new_session_editor_prefilled_ssh(&target, gbk, None);
        assert!(opened.editor_modal_visible);
        assert_eq!(runtime.editor.session_type, SessionType::Ssh);
        assert_eq!(runtime.editor.ssh_algorithms, SshAlgorithmPolicy::default());
        assert_eq!(runtime.editor.host, "algo.example.com");
        assert_eq!(runtime.editor.username, "ops");

        let defaults = SshAlgorithmPolicy::default();
        runtime.move_editor_ssh_algorithm_up("kex", &defaults.kex[1]);
        let kex_expected = vec![defaults.kex[1].clone(), defaults.kex[0].clone()]
            .into_iter()
            .chain(defaults.kex.iter().skip(2).cloned())
            .collect::<Vec<_>>();
        assert_eq!(runtime.editor.ssh_algorithms.kex, kex_expected);
        // Moving the first entry further up is a harmless no-op.
        runtime.move_editor_ssh_algorithm_up("kex", &defaults.kex[1]);
        assert_eq!(runtime.editor.ssh_algorithms.kex, kex_expected);
        runtime.move_editor_ssh_algorithm_down("kex", &defaults.kex[1]);
        assert_eq!(runtime.editor.ssh_algorithms.kex, defaults.kex);

        // Toggling a compatibility-only (legacy) algorithm appends it.
        runtime
            .set_editor_ssh_algorithm_enabled("cipher", "aes128-cbc", true)
            .expect("catalog supports legacy cipher");
        let cipher_options = runtime.editor_ssh_algorithm_options();
        let legacy_option = cipher_options
            .iter()
            .find(|option| option.category == "cipher" && option.name == "aes128-cbc")
            .expect("catalog lists legacy cipher");
        assert!(legacy_option.legacy);
        assert!(legacy_option.enabled);
        assert_eq!(
            runtime
                .editor
                .ssh_algorithms
                .cipher
                .last()
                .map(String::as_str),
            Some("aes128-cbc")
        );
        runtime
            .set_editor_ssh_algorithm_enabled("cipher", "aes128-cbc", false)
            .expect("explicitly disable legacy cipher");
        assert!(!runtime
            .editor
            .ssh_algorithms
            .cipher
            .iter()
            .any(|name| name == "aes128-cbc"));

        // Names outside the build catalog are rejected and never inserted.
        let rejected = runtime
            .set_editor_ssh_algorithm_enabled("kex", "not-a-real-kex", true)
            .expect_err("unsupported algorithm");
        assert!(
            rejected.message.contains("not supported by this build"),
            "{}",
            rejected.message
        );
        assert!(!runtime
            .editor
            .ssh_algorithms
            .kex
            .iter()
            .any(|name| name == "not-a-real-kex"));
        let bad_category = runtime
            .set_editor_ssh_algorithm_enabled("bogus", "x", true)
            .expect_err("unknown category");
        assert!(
            bad_category
                .message
                .contains("unknown SSH algorithm category"),
            "{}",
            bad_category.message
        );

        // New SSH sessions save the explicit policy in the user's order.
        runtime.move_editor_ssh_algorithm_up("kex", &defaults.kex[1]);
        let saved_kex = runtime.editor.ssh_algorithms.kex.clone();
        assert_eq!(saved_kex, kex_expected);
        runtime
            .save_editor_to_saved_session()
            .expect("save prefilled SSH");
        let id = runtime
            .selected_saved_session_id
            .clone()
            .expect("saved session id");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved session")
            .clone();
        assert_eq!(saved.session_type, SessionType::Ssh);
        assert_eq!(saved.encoding, gbk);
        assert_eq!(saved.host, "algo.example.com");
        assert_eq!(saved.port, 2202);
        assert_eq!(saved.username.as_deref(), Some("ops"));
        let policy = saved.algorithms.expect("new SSH saves explicit policy");
        assert_eq!(policy.kex, saved_kex);
        assert_eq!(policy.host_key, defaults.host_key);
        assert_eq!(policy.cipher, defaults.cipher);
        assert_eq!(policy.mac, defaults.mac);
        assert_eq!(policy.compression, defaults.compression);

        // An old saved session with a name this build does not support keeps
        // that name in the draft; saving reports the exact name until the user
        // explicitly removes it.
        {
            let profile = runtime
                .config_document
                .find_session_mut(&id)
                .expect("saved session");
            let mut kex = saved_kex.clone();
            kex.insert(0, "ancient-kex".to_owned());
            profile.algorithms = Some(SshAlgorithmPolicy {
                kex,
                ..SshAlgorithmPolicy::default()
            });
        }
        runtime.selected_saved_session_id = Some(id.clone());
        runtime
            .load_selected_saved_session_into_editor()
            .expect("reload SSH with unknown algorithm");
        assert_eq!(runtime.editor.ssh_algorithms.kex[0], "ancient-kex");
        let rows = runtime.editor_ssh_algorithm_enabled_rows();
        let unknown_row = rows
            .iter()
            .find(|row| row.name == "ancient-kex")
            .expect("unknown name preserved in rows");
        assert!(!unknown_row.supported);
        assert!(!unknown_row.legacy);
        assert_eq!(unknown_row.category, "kex");
        assert!(unknown_row.category_label.contains("KEX"));
        let unsupported_save = runtime
            .save_editor_to_saved_session()
            .expect_err("unsupported old algorithm blocks save with its name");
        assert!(
            unsupported_save.message.contains("ancient-kex"),
            "{}",
            unsupported_save.message
        );
        runtime
            .set_editor_ssh_algorithm_enabled("kex", "ancient-kex", false)
            .expect("explicit removal");
        runtime
            .save_editor_to_saved_session()
            .expect("save after removing the unsupported name");
        let saved = runtime
            .config_document
            .find_session(&id)
            .expect("saved session")
            .clone();
        let policy = saved.algorithms.expect("edited policy saved explicitly");
        assert_eq!(policy.kex, kex_expected);
    }

    #[test]
    fn ssh_algorithm_empty_and_duplicate_lists_fail_without_writing() {
        let (_temp, mut runtime) = test_runtime();
        runtime.start_new_saved_session_editor();
        runtime.update_editor_name("algo-invalid");
        runtime.update_editor_host("algo-invalid.example.com");
        let before = runtime.projection().saved_session_count;
        let catalog = supported_algorithm_catalog();
        for info in catalog.kex {
            runtime
                .set_editor_ssh_algorithm_enabled("kex", info.name, false)
                .expect("disable kex entry");
        }
        assert!(runtime.editor.ssh_algorithms.kex.is_empty());
        let empty = runtime
            .save_editor_to_saved_session()
            .expect_err("empty KEX list");
        assert!(
            empty.message.contains("KEX") && empty.message.contains("must not be empty"),
            "{}",
            empty.message
        );
        assert_eq!(
            runtime.projection().saved_session_count,
            before,
            "failed validation must not write a session"
        );
        assert!(runtime.editor.target_session_id.is_none());

        runtime
            .set_editor_ssh_algorithm_enabled("kex", info_first_name(catalog.kex), true)
            .expect("re-enable first kex");
        let first = runtime.editor.ssh_algorithms.kex[0].clone();
        runtime.editor.ssh_algorithms.kex.push(first.clone());
        let duplicate = runtime
            .save_editor_to_saved_session()
            .expect_err("duplicate KEX name");
        assert!(
            duplicate.message.contains("listed more than once")
                && duplicate.message.contains(&first),
            "{}",
            duplicate.message
        );
        assert_eq!(runtime.projection().saved_session_count, before);
    }

    fn info_first_name(infos: &[yshell_ssh::SshAlgorithmInfo]) -> &'static str {
        infos
            .first()
            .map(|info| info.name)
            .unwrap_or("curve25519-sha256")
    }

    #[test]
    fn prefilled_editor_only_prepares_a_draft_and_cancel_writes_nothing() {
        let (_temp, mut runtime) = test_runtime();
        let baseline_count = runtime.projection().saved_session_count;
        let baseline_tabs = runtime.tabs.len();
        let baseline_sessions = runtime.sessions.len();
        let gbk = Encoding::from_id("gbk").expect("gbk encoding available");

        let target = QuickConnectTarget {
            username: Some("ops".to_owned()),
            host: "prefill.example.com".to_owned(),
            port: 2202,
        };
        let opened = runtime.open_new_session_editor_prefilled_ssh(&target, gbk, None);
        assert!(opened.editor_modal_visible);
        assert!(runtime.editor.target_session_id.is_none());
        assert_eq!(runtime.editor.session_type, SessionType::Ssh);
        assert_eq!(runtime.editor.host, "prefill.example.com");
        assert_eq!(runtime.editor.port_text, "2202");
        assert_eq!(runtime.editor.username, "ops");
        assert_eq!(runtime.editor.name, "prefill.example.com");
        assert_eq!(runtime.editor.encoding, gbk);
        assert_eq!(runtime.editor.ssh_algorithms, SshAlgorithmPolicy::default());
        assert!(!runtime.editor_is_dirty());
        assert_eq!(runtime.projection().saved_session_count, baseline_count);
        assert_eq!(runtime.tabs.len(), baseline_tabs);
        assert_eq!(runtime.sessions.len(), baseline_sessions);

        // Clean close: no discard prompt, nothing saved.
        let closed = runtime.request_close_session_editor_modal();
        assert!(!closed.editor_modal_visible);
        assert!(!closed.editor_discard_dialog_visible);
        assert_eq!(runtime.projection().saved_session_count, baseline_count);

        // The toolbar convenience entry uses the same draft-only behaviour.
        let _ = runtime.open_new_session_editor_from_quick_connect(&target);
        assert!(runtime.editor_modal_visible);
        assert!(!runtime.editor_is_dirty());
        assert_eq!(runtime.editor.encoding, Encoding::default());
        let _ = runtime.request_close_session_editor_modal();

        // Telnet prefill: clean open, then a dirty close asks to discard.
        let _ = runtime.open_new_session_editor_prefilled_telnet(
            "tel.example.com",
            2323,
            gbk,
            TelnetLocalEcho::ForceLocal,
        );
        assert_eq!(runtime.editor.session_type, SessionType::Telnet);
        assert_eq!(runtime.editor.telnet_host, "tel.example.com");
        assert_eq!(runtime.editor.telnet_port_text, "2323");
        assert_eq!(
            runtime.editor.telnet.local_echo,
            TelnetLocalEcho::ForceLocal
        );
        assert_eq!(runtime.editor.name, "tel.example.com");
        assert_eq!(runtime.editor.encoding, gbk);
        assert!(!runtime.editor_is_dirty());
        runtime.update_editor_name("changed");
        assert!(runtime.editor_is_dirty());
        let dirty_close = runtime.request_close_session_editor_modal();
        assert!(dirty_close.editor_modal_visible);
        assert!(dirty_close.editor_discard_dialog_visible);
        let discarded = runtime.confirm_discard_session_editor();
        assert!(!discarded.editor_modal_visible);
        assert_eq!(runtime.projection().saved_session_count, baseline_count);
        assert_eq!(runtime.tabs.len(), baseline_tabs);
        assert_eq!(runtime.sessions.len(), baseline_sessions);

        // Serial prefill carries every line parameter in the draft only.
        let serial = SerialProfile {
            port: "COM7".to_owned(),
            baud_rate: 9600,
            data_bits: 7,
            parity: SerialParity::Even,
            stop_bits: SerialStopBits::Two,
            flow_control: SerialFlowControl::Hardware,
            local_echo: true,
            newline: SerialNewline::Lf,
            dtr: false,
            rts: false,
            hex_display: true,
            hex_send_newline: SerialNewline::CrLf,
        };
        let _ = runtime.open_new_session_editor_prefilled_serial(serial.clone(), gbk);
        assert_eq!(runtime.editor.session_type, SessionType::Serial);
        assert_eq!(runtime.editor.serial, serial);
        assert_eq!(runtime.editor.name, "COM7");
        assert_eq!(runtime.editor.encoding, gbk);
        assert!(!runtime.editor_is_dirty());
        let _ = runtime.request_close_session_editor_modal();
        assert!(!runtime.editor_modal_visible);
        assert_eq!(runtime.projection().saved_session_count, baseline_count);

        // Generic entry: routed by the template's session type, id ignored.
        let mut template =
            SessionProfile::new_telnet("ignored-id", "Telnet Title", "host.example.com", 2323);
        template.encoding = gbk;
        template.telnet = Some(TelnetProfile {
            local_echo: TelnetLocalEcho::Auto,
        });
        let _ = runtime.open_new_session_editor_prefilled(&template);
        assert_eq!(runtime.editor.session_type, SessionType::Telnet);
        assert_eq!(runtime.editor.name, "Telnet Title");
        assert_eq!(runtime.editor.telnet_host, "host.example.com");
        assert_eq!(runtime.editor.telnet_port_text, "2323");
        assert_eq!(runtime.editor.encoding, gbk);
        assert!(runtime.editor.target_session_id.is_none());
        let _ = runtime.request_close_session_editor_modal();
        assert_eq!(runtime.projection().saved_session_count, baseline_count);
    }
}

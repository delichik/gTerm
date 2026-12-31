//! Runtime-side plugin state: installed cards, settings drafts, pending
//! declarative prompts, session-provider attempts and panel projection.
//!
//! The Host main loop calls the `plugin_*` UiCall methods below; every blocking
//! plugin RPC lives in `host/plugins` and results arrive through
//! [`PluginEvent`] on the supervisor tick.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use yshell_config::{
    Encoding, PluginSettings, PluginStore, SerialFlowControl, SerialNewline, SerialParity,
    SerialProfile, SerialStopBits, TelnetLocalEcho,
};
use yshell_plugin_wire::{
    is_session_protocol, PluginCard, PluginFieldView, PluginManifest, PluginPaneView,
    PluginPromptView, PluginSettingField, PluginSettingView, PluginUiProjection,
    ProvidedConnection, ResolveSessionRequest, SessionChoice, SignerKeyInfo, UiAnswer, UiField,
    UiPrompt, ANSWER_ACTION_CANCEL, CAPABILITY_KEY_PROVIDER, CAPABILITY_PANEL_PROVIDER,
    CAPABILITY_SESSION_PROVIDER, CAPABILITY_VERSION, ERROR_CODE_CANCELLED,
    ERROR_CODE_UNSUPPORTED_METHOD, FIELD_KIND_CHOICE, FIELD_KIND_NUMBER, FIELD_KIND_SECRET,
    FIELD_KIND_TOGGLE, MAX_VALUE_LEN, METHOD_KEY_LIST, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE,
    METHOD_PANEL_OPEN, METHOD_SESSION_CHOOSE, METHOD_SESSION_RESOLVE, PROJECTION_VERSION,
    TELNET_LOCAL_ECHO_AUTO, TELNET_LOCAL_ECHO_DISABLED, TELNET_LOCAL_ECHO_FORCE_LOCAL,
};
use yshell_ssh::{AuthMethod, HostKeyPolicy, SshConnectionConfig};

use super::*;
use crate::host::plugins::{
    InstalledPlugin, PluginCallError, PluginEvent, PluginHost, PluginManagementOutcome,
    PluginRunStatus,
};
use crate::session_runtime::SessionSource;

/// Name of the Host -> plugin request used to apply resolved settings.
const METHOD_SETTINGS_APPLY: &str = "settings.apply";

/// Synthetic editor key id for a key offered by a plugin key provider.
pub(crate) fn plugin_key_ref(plugin_id: &str, key_id: &str) -> String {
    format!("plugin-key:{plugin_id}:{key_id}")
}

/// Parses a synthetic plugin key id back into `(plugin_id, key_id)`.
pub(crate) fn parse_plugin_key_ref(value: &str) -> Option<(String, String)> {
    let rest = value.strip_prefix("plugin-key:")?;
    let (plugin_id, key_id) = rest.split_once(':')?;
    let plugin_id = plugin_id.trim();
    let key_id = key_id.trim();
    if plugin_id.is_empty() || key_id.is_empty() {
        return None;
    }
    Some((plugin_id.to_owned(), key_id.to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginSessionOpKind {
    Choose,
    Resolve { attempt_id: u64 },
}

struct PluginSessionOp {
    op_id: u64,
    plugin_id: String,
    window_id: u64,
    kind: PluginSessionOpKind,
    call_id: Option<u64>,
    generation: Option<u64>,
    prompt_active: bool,
}

#[derive(Clone)]
struct PendingProviderAttempt {
    attempt_id: u64,
    op_id: u64,
    plugin_id: String,
    protocol: String,
    selection: String,
    display_title: String,
    tab_id: String,
    local_session_id: Option<String>,
    resolve_call_id: u64,
    generation: u64,
    encoding: Encoding,
}

struct PendingPluginPrompt {
    view: PluginPromptView,
    plugin_id: String,
    op_id: u64,
    responder: crate::host::plugins::PluginPromptResponder,
    seq: u64,
    asset_key: Option<(String, u64)>,
}

struct PanelCatalogEntry {
    plugin_id: String,
    id: String,
    title: String,
    description: String,
}

pub(crate) struct PluginRuntimeEntry {
    id: String,
    #[allow(dead_code)]
    install_dir: std::path::PathBuf,
    pub(crate) manifest: Option<PluginManifest>,
    load_error: String,
    enabled: bool,
    status: String,
    error: String,
    busy: bool,
    stored_values: BTreeMap<String, toml::Value>,
    effective: BTreeMap<String, String>,
    drafts: BTreeMap<String, String>,
    /// Present = the user changed the secret (empty string = clear).
    secret_drafts: BTreeMap<String, String>,
    setting_errors: BTreeMap<String, String>,
    settings_load_error: String,
}

/// All runtime-owned plugin state (stored on [`AppRuntime`]).
pub(crate) struct PluginRuntimeState {
    pub(crate) entries: BTreeMap<String, PluginRuntimeEntry>,
    order: Vec<String>,
    management_revision: u64,
    management_error: String,
    prompts: BTreeMap<String, PendingPluginPrompt>,
    prompt_seq: u64,
    revision_seq: u64,
    asset_cache: HashMap<(String, u64), String>,
    ops: BTreeMap<u64, PluginSessionOp>,
    next_op_id: u64,
    attempts: BTreeMap<u64, PendingProviderAttempt>,
    tab_attempts: BTreeMap<String, u64>,
    next_attempt_id: u64,
    panel_catalog: Vec<PanelCatalogEntry>,
    panes: Vec<PluginPaneView>,
    /// Latest `key.list` result per plugin key provider (populated when the
    /// plugin reaches Running and refreshed after settings apply).
    key_catalog: BTreeMap<String, Vec<SignerKeyInfo>>,
}

impl PluginRuntimeState {
    pub(crate) fn load(config_dir: &Path) -> Self {
        let installed = crate::host::plugins::scan_installed_plugins(config_dir);
        let store = PluginStore::new(config_dir);
        let registry = store.registry();
        let mut entries = BTreeMap::new();
        let mut order = Vec::new();
        for plugin in installed {
            let enabled = registry.is_enabled(&plugin.id);
            let id = plugin.id.clone();
            order.push(id.clone());
            entries.insert(
                id,
                PluginRuntimeEntry::from_installed(&store, &plugin, enabled),
            );
        }
        Self {
            entries,
            order,
            management_revision: 0,
            management_error: String::new(),
            prompts: BTreeMap::new(),
            prompt_seq: 0,
            revision_seq: 0,
            asset_cache: HashMap::new(),
            ops: BTreeMap::new(),
            next_op_id: 1,
            attempts: BTreeMap::new(),
            tab_attempts: BTreeMap::new(),
            next_attempt_id: 1,
            panel_catalog: Vec::new(),
            panes: Vec::new(),
            key_catalog: BTreeMap::new(),
        }
    }

    fn allocate_op_id(&mut self) -> u64 {
        let id = self.next_op_id;
        self.next_op_id = self.next_op_id.saturating_add(1);
        id
    }

    fn allocate_attempt_id(&mut self) -> u64 {
        let id = self.next_attempt_id;
        self.next_attempt_id = self.next_attempt_id.saturating_add(1);
        id
    }

    fn next_prompt_seq(&mut self) -> u64 {
        self.prompt_seq = self.prompt_seq.saturating_add(1);
        self.prompt_seq
    }

    fn next_revision(&mut self) -> u64 {
        self.revision_seq = self.revision_seq.saturating_add(1);
        self.revision_seq
    }

    fn projection(&self, window_id: Option<u64>) -> PluginUiProjection {
        let plugins = self
            .order
            .iter()
            .filter_map(|id| self.entries.get(id))
            .map(PluginRuntimeEntry::card)
            .collect();
        let target = window_id.unwrap_or(0);
        let mut active: Option<&PendingPluginPrompt> = None;
        for prompt in self.prompts.values() {
            if prompt.view.window_id == target && active.is_none_or(|best| prompt.seq < best.seq) {
                active = Some(prompt);
            }
        }
        if active.is_none() && target != 0 {
            for prompt in self.prompts.values() {
                if prompt.view.window_id == 0 && active.is_none_or(|best| prompt.seq < best.seq) {
                    active = Some(prompt);
                }
            }
        }
        PluginUiProjection {
            version: PROJECTION_VERSION,
            management_revision: self.management_revision,
            management_error: self.management_error.clone(),
            plugins,
            active_prompt: active.map(|prompt| prompt.view.clone()),
            panes: self.panes.clone(),
        }
    }

    fn finish_management(&mut self, error: Option<String>) {
        self.management_error = error.unwrap_or_default();
        self.management_revision = self.management_revision.saturating_add(1);
    }
}

impl PluginRuntimeEntry {
    /// Builds one runtime entry from an installed package snapshot and its
    /// persisted settings. Used both at startup and after a rescan/install.
    fn from_installed(store: &PluginStore, plugin: &InstalledPlugin, enabled: bool) -> Self {
        let manifest = plugin.manifest.clone();
        let mut stored_values: BTreeMap<String, toml::Value> = BTreeMap::new();
        let mut settings_error = String::new();
        if manifest.is_some() {
            match store.load_settings(&plugin.id) {
                Ok(settings) => {
                    stored_values = settings.values;
                }
                Err(error) => {
                    settings_error = error.to_string();
                }
            }
        }
        let mut effective = BTreeMap::new();
        let mut drafts = BTreeMap::new();
        if let Some(manifest) = &manifest {
            for field in &manifest.settings {
                if field.kind == FIELD_KIND_SECRET {
                    continue;
                }
                let stored = stored_values.get(&field.id).map(toml_value_to_string);
                let value = stored.or_else(|| field.default.clone()).unwrap_or_default();
                effective.insert(field.id.clone(), value.clone());
                drafts.insert(field.id.clone(), value);
            }
        }
        let status = if manifest.is_some() {
            "stopped"
        } else {
            "failed"
        };
        let error = if manifest.is_some() {
            settings_error.clone()
        } else {
            plugin.load_error.clone()
        };
        Self {
            id: plugin.id.clone(),
            install_dir: plugin.install_dir.clone(),
            manifest,
            load_error: plugin.load_error.clone(),
            enabled,
            status: status.to_owned(),
            error,
            busy: false,
            stored_values,
            effective,
            drafts,
            secret_drafts: BTreeMap::new(),
            setting_errors: BTreeMap::new(),
            settings_load_error: settings_error,
        }
    }

    fn is_dirty(&self) -> bool {
        let Some(manifest) = &self.manifest else {
            return false;
        };
        for field in &manifest.settings {
            if field.kind == FIELD_KIND_SECRET {
                if self.secret_drafts.contains_key(&field.id) {
                    return true;
                }
            } else if self.drafts.get(&field.id) != self.effective.get(&field.id) {
                return true;
            }
        }
        false
    }

    fn settings_views(&self) -> Vec<PluginSettingView> {
        let Some(manifest) = &self.manifest else {
            return Vec::new();
        };
        manifest
            .settings
            .iter()
            .map(|field| self.setting_view(field))
            .collect()
    }

    fn setting_view(&self, field: &PluginSettingField) -> PluginSettingView {
        let error = self
            .setting_errors
            .get(&field.id)
            .cloned()
            .unwrap_or_default();
        if field.kind == FIELD_KIND_SECRET {
            let baseline_has = self
                .stored_values
                .get(&field.id)
                .is_some_and(|value| !toml_value_to_string(value).is_empty());
            let has_value = match self.secret_drafts.get(&field.id) {
                Some(value) => !value.is_empty(),
                None => baseline_has,
            };
            return PluginSettingView {
                id: field.id.clone(),
                label: field.label.clone(),
                description: field.description.clone(),
                kind: field.kind.clone(),
                value: String::new(),
                has_value,
                options: field.options.clone(),
                selected: String::new(),
                error,
            };
        }
        let value = self
            .drafts
            .get(&field.id)
            .or_else(|| self.effective.get(&field.id))
            .cloned()
            .unwrap_or_default();
        let selected = if field.kind == FIELD_KIND_CHOICE
            && field.options.iter().any(|option| option.id == value)
        {
            value.clone()
        } else {
            String::new()
        };
        PluginSettingView {
            id: field.id.clone(),
            label: field.label.clone(),
            description: field.description.clone(),
            kind: field.kind.clone(),
            value,
            has_value: true,
            options: field.options.clone(),
            selected,
            error,
        }
    }

    fn card(&self) -> PluginCard {
        let (title, description, version) = match &self.manifest {
            Some(manifest) => (
                manifest.name.clone(),
                manifest.description.clone(),
                manifest.version.clone(),
            ),
            None => (self.id.clone(), String::new(), String::new()),
        };
        PluginCard {
            id: self.id.clone(),
            title,
            description,
            version,
            enabled: self.enabled,
            status: self.status.clone(),
            error: self.error.clone(),
            settings: self.settings_views(),
            dirty: self.is_dirty(),
            busy: self.busy,
        }
    }
}

fn toml_value_to_string(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => number.to_string(),
        toml::Value::Boolean(flag) => flag.to_string(),
        toml::Value::Datetime(datetime) => datetime.to_string(),
        toml::Value::Array(_) | toml::Value::Table(_) => String::new(),
    }
}

fn plugin_secret_ref(plugin_id: &str, setting_id: &str) -> String {
    format!("plugin:{plugin_id}:{setting_id}")
}

fn cancel_answer() -> UiAnswer {
    UiAnswer {
        action: ANSWER_ACTION_CANCEL.to_owned(),
        values: BTreeMap::new(),
        selected: None,
    }
}

fn field_view(field: &UiField) -> PluginFieldView {
    PluginFieldView {
        id: field.id.clone(),
        label: field.label.clone(),
        description: field.description.clone(),
        kind: field.kind.clone(),
        value: field.value.clone().unwrap_or_default(),
        placeholder: field.placeholder.clone().unwrap_or_default(),
        options: field.options.clone(),
        error: field.error.clone().unwrap_or_default(),
    }
}

fn render_prompt_text(prompt: &UiPrompt) -> String {
    let mut text = prompt.body.clone();
    for field in &prompt.fields {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&format!(
            "{}: {}",
            field.label,
            field.value.as_deref().unwrap_or("")
        ));
    }
    for item in &prompt.items {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&format!("- {}", item.label));
    }
    text
}

impl AppRuntime {
    /// Attaches the shared Host plugin hub (called by `HostService::start`).
    pub(crate) fn attach_plugin_host(&mut self, host: PluginHost) {
        self.plugin_hub = Some(host);
    }

    pub(crate) fn plugin_ui_projection(&self) -> PluginUiProjection {
        let window = self.projection_window.get().or(self.focused_window);
        self.plugin_state.projection(window)
    }

    /// Whether `tab_id` has a pending provider resolve attempt (blocks reuse).
    #[must_use]
    pub(crate) fn tab_has_pending_provider_attempt(&self, tab_id: &str) -> bool {
        self.plugin_state.tab_attempts.contains_key(tab_id)
    }

    /// Validates that a plugin is installed, enabled, running and advertises
    /// `session.provider` v1.
    pub(crate) fn plugin_provider_check(&self, plugin_id: &str) -> Result<(), String> {
        let entry = self
            .plugin_state
            .entries
            .get(plugin_id)
            .ok_or_else(|| format!("plugin `{plugin_id}` is not installed"))?;
        let Some(manifest) = &entry.manifest else {
            return Err(format!(
                "plugin `{plugin_id}` is invalid: {}",
                entry.load_error
            ));
        };
        if !manifest.supports_capability(CAPABILITY_SESSION_PROVIDER, CAPABILITY_VERSION) {
            return Err(format!("plugin `{plugin_id}` does not provide sessions"));
        }
        if !entry.enabled {
            return Err(format!("plugin `{plugin_id}` is disabled"));
        }
        if !self
            .plugin_hub
            .as_ref()
            .is_some_and(|hub| hub.is_running(plugin_id))
        {
            return Err(format!("plugin `{plugin_id}` is not running"));
        }
        Ok(())
    }

    /// Requests the public key catalog of a running `key.provider` plugin. The
    /// result arrives via [`PluginEvent::CallResult`] with `key.list:<id>`.
    fn send_plugin_key_list(&mut self, plugin_id: &str) {
        let Some(hub) = self.plugin_hub.clone() else {
            return;
        };
        let supports_keys = self
            .plugin_state
            .entries
            .get(plugin_id)
            .and_then(|entry| entry.manifest.as_ref())
            .is_some_and(|manifest| {
                manifest.supports_capability(CAPABILITY_KEY_PROVIDER, CAPABILITY_VERSION)
            });
        if !supports_keys || !hub.is_running(plugin_id) {
            return;
        }
        let context = format!("key.list:{plugin_id}");
        let _ = hub.call_async(
            plugin_id,
            METHOD_KEY_LIST,
            Value::Null,
            Some(Duration::from_secs(10)),
            context,
        );
    }

    fn apply_plugin_key_list_result(
        &mut self,
        plugin_id: &str,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        if !self.plugin_state.entries.contains_key(plugin_id) {
            return false;
        }
        let parsed = match result {
            Ok(value) => crate::host::plugins::parse_key_list_result(value)
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match parsed {
            Ok(keys) => {
                self.plugin_state
                    .key_catalog
                    .insert(plugin_id.to_owned(), keys);
                if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                    if entry.error.starts_with("Could not list plugin keys") {
                        entry.error.clear();
                    }
                }
            }
            Err(message) => {
                self.plugin_state.key_catalog.remove(plugin_id);
                if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                    entry.error = format!("Could not list plugin keys: {message}");
                }
            }
        }
        true
    }

    /// Editor key choices contributed by running `key.provider` plugins.
    pub(crate) fn plugin_key_options(&self) -> Vec<AuthKeyOptionData> {
        let mut options = Vec::new();
        for (plugin_id, keys) in &self.plugin_state.key_catalog {
            let plugin_name = self
                .plugin_state
                .entries
                .get(plugin_id)
                .and_then(|entry| entry.manifest.as_ref())
                .map(|manifest| manifest.name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| plugin_id.clone());
            for key in keys {
                let label = if key.label.trim().is_empty() {
                    key.id.clone()
                } else {
                    key.label.clone()
                };
                options.push(AuthKeyOptionData {
                    id: plugin_key_ref(plugin_id, &key.id),
                    label,
                    detail: format!("{} · plugin {}", key.algorithm, plugin_name),
                });
            }
        }
        options
    }

    /// Applies one hub event to the runtime. Returns `true` when UI-visible
    /// state changed.
    pub(crate) fn apply_plugin_event(&mut self, event: PluginEvent) -> bool {
        match event {
            PluginEvent::StateChanged {
                plugin_id,
                status,
                error,
                generation,
            } => self.apply_plugin_state_changed(plugin_id, status, error, generation),
            PluginEvent::CallResult {
                plugin_id,
                generation,
                call_id,
                context,
                result,
            } => self.apply_plugin_call_result(plugin_id, generation, call_id, context, result),
            PluginEvent::PromptRequested {
                plugin_id,
                generation,
                request_id,
                prompt,
                responder,
            } => self.apply_plugin_prompt_requested(
                plugin_id, generation, request_id, prompt, responder,
            ),
        }
    }

    fn apply_plugin_state_changed(
        &mut self,
        plugin_id: String,
        status: PluginRunStatus,
        error: String,
        _generation: u64,
    ) -> bool {
        let mut became_running = false;
        let mut changed = false;
        if let Some(entry) = self.plugin_state.entries.get_mut(&plugin_id) {
            let new_status = status.as_str().to_owned();
            let busy = status == PluginRunStatus::Starting;
            if entry.status != new_status || entry.error != error || entry.busy != busy {
                changed = true;
            }
            entry.status = new_status;
            entry.error = error;
            entry.busy = busy;
            if status == PluginRunStatus::Running {
                became_running = true;
            }
        } else {
            return false;
        }
        if became_running {
            self.send_plugin_settings_apply(&plugin_id, false);
            self.send_plugin_panel_describe(&plugin_id);
            self.ensure_plugin_proxy_profile(&plugin_id);
            self.send_plugin_key_list(&plugin_id);
            return true;
        }
        self.plugin_state.key_catalog.remove(&plugin_id);
        let had_ops = self
            .plugin_state
            .ops
            .values()
            .any(|op| op.plugin_id == plugin_id);
        let had_prompts = self
            .plugin_state
            .prompts
            .values()
            .any(|prompt| prompt.plugin_id == plugin_id);
        let had_panels = self
            .plugin_state
            .panes
            .iter()
            .any(|pane| pane.plugin_id == plugin_id);
        if had_ops || had_prompts {
            self.cancel_plugin_ops_for_plugin(&plugin_id, "plugin is not running");
            changed = true;
        }
        if had_panels {
            self.plugin_state
                .panes
                .retain(|pane| pane.plugin_id != plugin_id);
            changed = true;
        }
        self.plugin_state
            .panel_catalog
            .retain(|panel| panel.plugin_id != plugin_id);
        changed
    }

    fn apply_plugin_call_result(
        &mut self,
        plugin_id: String,
        generation: u64,
        call_id: u64,
        context: String,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        if let Some(rest) = context.strip_prefix("settings.apply:") {
            let Some(entry) = self.plugin_state.entries.get_mut(rest) else {
                return false;
            };
            let was_busy = entry.busy;
            entry.busy = false;
            let mut changed = was_busy;
            if let Err(error) = &result {
                let unsupported = matches!(
                    error,
                    PluginCallError::Plugin { code, .. }
                        if code.as_str() == ERROR_CODE_UNSUPPORTED_METHOD
                );
                if !unsupported {
                    entry.error = error.to_string();
                    changed = true;
                }
            }
            // Settings may affect the keys/proxy the provider offers; refresh
            // the catalog after every apply round (also covers unsupported
            // settings.apply on minimal plugins).
            self.send_plugin_key_list(rest);
            return changed;
        }
        if let Some(rest) = context.strip_prefix("key.list:") {
            return self.apply_plugin_key_list_result(rest, result);
        }
        if let Some(rest) = context.strip_prefix("session.choose:") {
            if let Ok(op_id) = rest.parse::<u64>() {
                return self.apply_plugin_choose_result(op_id, &plugin_id, generation, result);
            }
            return false;
        }
        if let Some(rest) = context.strip_prefix("session.resolve:") {
            if let Ok(attempt_id) = rest.parse::<u64>() {
                return self.apply_plugin_resolve_result(
                    attempt_id, &plugin_id, generation, call_id, result,
                );
            }
            return false;
        }
        if let Some(rest) = context.strip_prefix("panel.describe:") {
            return self.apply_plugin_panel_describe_result(rest, result);
        }
        if let Some(rest) = context.strip_prefix("panel.action:") {
            if let Some((plugin, panel_id)) = rest.split_once(':') {
                return self.apply_plugin_panel_prompt_result(plugin, panel_id, result);
            }
            return false;
        }
        if let Some(rest) = context.strip_prefix("panel.open:") {
            if let Some((plugin, panel_id)) = rest.split_once(':') {
                return self.apply_plugin_panel_prompt_result(plugin, panel_id, result);
            }
            return false;
        }
        false
    }

    fn apply_plugin_prompt_requested(
        &mut self,
        plugin_id: String,
        generation: u64,
        _request_id: u64,
        prompt: UiPrompt,
        responder: crate::host::plugins::PluginPromptResponder,
    ) -> bool {
        if !self.plugin_state.entries.contains_key(&plugin_id) {
            let _ = responder.fail(ERROR_CODE_CANCELLED, "plugin is not installed");
            return false;
        }
        let mut associated_op = None;
        // Prompts emitted by a plugin without an associated session op belong
        // to the window the Host is currently serving (not the "any window"
        // 0 marker). Ops with a recorded window id override this below.
        let mut window_id = self
            .projection_window
            .get()
            .or(self.focused_window)
            .unwrap_or(0);
        let mut tab_id = None;
        {
            let mut best: Option<(u64, u64, Option<String>)> = None;
            for op in self.plugin_state.ops.values() {
                if op.plugin_id != plugin_id
                    || op.generation != Some(generation)
                    || op.prompt_active
                {
                    continue;
                }
                let candidate = match &op.kind {
                    PluginSessionOpKind::Choose => Some((op.op_id, op.window_id, None)),
                    PluginSessionOpKind::Resolve { attempt_id } => self
                        .plugin_state
                        .attempts
                        .get(attempt_id)
                        .map(|attempt| (op.op_id, op.window_id, Some(attempt.tab_id.clone()))),
                };
                if let Some(candidate) = candidate {
                    if best.as_ref().is_none_or(|current| candidate.0 < current.0) {
                        best = Some(candidate);
                    }
                }
            }
            if let Some((op_id, op_window, op_tab)) = best {
                associated_op = Some(op_id);
                window_id = op_window;
                tab_id = op_tab;
                if let Some(op) = self.plugin_state.ops.get_mut(&op_id) {
                    op.prompt_active = true;
                }
            }
        }
        let operation_id = match associated_op {
            Some(op_id) => op_id,
            None => self.plugin_state.allocate_op_id(),
        };
        let seq = self.plugin_state.next_prompt_seq();
        let revision = self.plugin_state.next_revision();
        let prompt_id = format!("plugin-prompt-{seq}");
        let asset_key = prompt.image_png_base64.as_ref().map(|image| {
            let asset_id = format!("plugin-image-{seq}");
            self.plugin_state
                .asset_cache
                .insert((asset_id.clone(), revision), image.clone());
            (asset_id, revision)
        });
        let view = PluginPromptView {
            id: prompt_id.clone(),
            window_id,
            tab_id,
            operation_id,
            revision,
            title: prompt.title.clone(),
            body: prompt.body.clone(),
            fields: prompt.fields.iter().map(field_view).collect(),
            items: prompt.items.clone(),
            confirm_label: prompt.confirm_label.clone().unwrap_or_default(),
            cancel_label: prompt.cancel_label.clone().unwrap_or_default(),
            image_asset_id: asset_key.as_ref().map(|(asset_id, _)| asset_id.clone()),
            link: prompt.link.clone(),
            busy: prompt.busy,
        };
        self.plugin_state.prompts.insert(
            prompt_id,
            PendingPluginPrompt {
                view,
                plugin_id,
                op_id: operation_id,
                responder,
                seq,
                asset_key,
            },
        );
        true
    }

    fn remove_prompt_by_id(&mut self, prompt_id: &str) -> Option<PendingPluginPrompt> {
        let prompt = self.plugin_state.prompts.remove(prompt_id)?;
        if let Some((asset_id, revision)) = &prompt.asset_key {
            self.plugin_state
                .asset_cache
                .remove(&(asset_id.clone(), *revision));
        }
        if let Some(op) = self.plugin_state.ops.get_mut(&prompt.op_id) {
            op.prompt_active = false;
        }
        Some(prompt)
    }

    fn remove_prompts_for_op(&mut self, op_id: u64) {
        let prompt_ids: Vec<String> = self
            .plugin_state
            .prompts
            .values()
            .filter(|prompt| prompt.op_id == op_id)
            .map(|prompt| prompt.view.id.clone())
            .collect();
        for prompt_id in prompt_ids {
            if let Some(prompt) = self.remove_prompt_by_id(&prompt_id) {
                let _ = prompt.responder.answer(&cancel_answer());
            }
        }
    }

    fn remove_plugin_operation(&mut self, op_id: u64) -> Option<PluginSessionOp> {
        let op = self.plugin_state.ops.remove(&op_id)?;
        self.remove_prompts_for_op(op_id);
        if let PluginSessionOpKind::Resolve { attempt_id } = op.kind {
            if let Some(attempt) = self.plugin_state.attempts.remove(&attempt_id) {
                if self.plugin_state.tab_attempts.get(&attempt.tab_id).copied() == Some(attempt_id)
                {
                    self.plugin_state.tab_attempts.remove(&attempt.tab_id);
                }
            }
        }
        Some(op)
    }

    fn cancel_plugin_operation(&mut self, op_id: u64, cancelled_status: bool) {
        let Some(op) = self.plugin_state.ops.remove(&op_id) else {
            return;
        };
        let prompt_ids: Vec<String> = self
            .plugin_state
            .prompts
            .values()
            .filter(|prompt| prompt.op_id == op_id)
            .map(|prompt| prompt.view.id.clone())
            .collect();
        for prompt_id in prompt_ids {
            if let Some(prompt) = self.remove_prompt_by_id(&prompt_id) {
                let _ = prompt.responder.answer(&cancel_answer());
            }
        }
        if let Some(call_id) = op.call_id {
            if let Some(hub) = self.plugin_hub.clone() {
                let _ = hub.cancel_call(call_id);
            }
        }
        if let PluginSessionOpKind::Resolve { attempt_id } = op.kind {
            if let Some(attempt) = self.plugin_state.attempts.remove(&attempt_id) {
                if self.plugin_state.tab_attempts.get(&attempt.tab_id).copied() == Some(attempt_id)
                {
                    self.plugin_state.tab_attempts.remove(&attempt.tab_id);
                }
                if cancelled_status {
                    self.set_status_kind(
                        "session-connect-cancelled",
                        "Connection cancelled.".to_owned(),
                        attempt.display_title,
                        String::new(),
                    );
                }
            }
        }
    }

    fn cancel_plugin_ops_for_plugin(&mut self, plugin_id: &str, reason: &str) {
        let op_ids: Vec<u64> = self
            .plugin_state
            .ops
            .values()
            .filter(|op| op.plugin_id == plugin_id)
            .map(|op| op.op_id)
            .collect();
        for op_id in op_ids {
            self.cancel_plugin_operation(op_id, true);
        }
        let attempt_ids: Vec<u64> = self
            .plugin_state
            .attempts
            .values()
            .filter(|attempt| attempt.plugin_id == plugin_id)
            .map(|attempt| attempt.attempt_id)
            .collect();
        for attempt_id in attempt_ids {
            if let Some(attempt) = self.plugin_state.attempts.remove(&attempt_id) {
                if self.plugin_state.tab_attempts.get(&attempt.tab_id).copied() == Some(attempt_id)
                {
                    self.plugin_state.tab_attempts.remove(&attempt.tab_id);
                }
                self.set_status_kind(
                    "session-connect-failed",
                    format!("Could not connect to {}.", attempt.display_title),
                    attempt.display_title,
                    String::new(),
                );
            }
        }
        let prompt_ids: Vec<String> = self
            .plugin_state
            .prompts
            .values()
            .filter(|prompt| prompt.plugin_id == plugin_id)
            .map(|prompt| prompt.view.id.clone())
            .collect();
        for prompt_id in prompt_ids {
            if let Some(prompt) = self.remove_prompt_by_id(&prompt_id) {
                let _ = prompt.responder.fail(ERROR_CODE_CANCELLED, reason);
            }
        }
    }

    fn apply_plugin_choose_result(
        &mut self,
        op_id: u64,
        plugin_id: &str,
        generation: u64,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        let Some(op) = self.plugin_state.ops.get(&op_id) else {
            return false;
        };
        if op.plugin_id != plugin_id
            || op.generation != Some(generation)
            || !matches!(op.kind, PluginSessionOpKind::Choose)
        {
            return false;
        }
        let window_id = op.window_id;
        match result {
            Err(error) => {
                let _ = self.remove_plugin_operation(op_id);
                if matches!(error, PluginCallError::Cancelled) {
                    self.set_status_kind(
                        "session-connect-cancelled",
                        "Connection cancelled.".to_owned(),
                        String::new(),
                        String::new(),
                    );
                } else {
                    self.set_status_kind(
                        "session-connect-failed",
                        format!("Could not start a plugin session: {error}"),
                        String::new(),
                        String::new(),
                    );
                }
                true
            }
            Ok(value) => {
                let parsed = serde_json::from_value::<SessionChoice>(value)
                    .map_err(|error| format!("invalid session.choose response: {error}"))
                    .and_then(|choice| {
                        choice
                            .validate_basic()
                            .map_err(|error| format!("invalid session choice: {error}"))?;
                        Ok(choice)
                    });
                let choice = match parsed {
                    Ok(choice) => choice,
                    Err(message) => {
                        let _ = self.remove_plugin_operation(op_id);
                        self.set_status_kind(
                            "session-connect-failed",
                            format!("Could not start a plugin session: {message}"),
                            String::new(),
                            String::new(),
                        );
                        return true;
                    }
                };
                if let Err(message) = self.plugin_provider_check(plugin_id) {
                    let _ = self.remove_plugin_operation(op_id);
                    self.set_status_kind(
                        "session-connect-failed",
                        format!("Could not start a plugin session: {message}"),
                        String::new(),
                        String::new(),
                    );
                    return true;
                }
                let _ = self.remove_plugin_operation(op_id);
                let _ = self.begin_provider_attempt_from_choice(
                    plugin_id,
                    choice,
                    window_id,
                    Encoding::Utf8,
                );
                true
            }
        }
    }

    fn begin_provider_attempt_from_choice(
        &mut self,
        plugin_id: &str,
        choice: SessionChoice,
        window_id: u64,
        encoding: Encoding,
    ) -> bool {
        let Some(dest_tab) = self.connection_target_tab_for_new_connection() else {
            self.set_status_kind(
                "local-terminal-start-failed",
                "Could not start a local shell for the new tab.".to_owned(),
                String::new(),
                String::new(),
            );
            return false;
        };
        if let Some(index) = self.tab_index(&dest_tab) {
            self.tabs[index].quick_connect_overlay = false;
            self.tabs[index].quick_connect_error.clear();
        }
        self.register_provider_attempt(
            plugin_id,
            &choice.protocol,
            &choice.selection,
            &choice.title,
            &dest_tab,
            window_id,
            encoding,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn register_provider_attempt(
        &mut self,
        plugin_id: &str,
        protocol: &str,
        selection: &str,
        display_title: &str,
        dest_tab: &str,
        window_id: u64,
        encoding: Encoding,
    ) -> bool {
        let Some(hub) = self.plugin_hub.clone() else {
            self.set_status_kind(
                "session-connect-failed",
                "Could not start a plugin session: plugin host is not running.".to_owned(),
                String::new(),
                String::new(),
            );
            return false;
        };
        if !is_session_protocol(protocol) {
            self.set_status_kind(
                "session-connect-failed",
                format!("Could not start a plugin session: unsupported protocol `{protocol}`."),
                String::new(),
                String::new(),
            );
            return false;
        }
        let local_session_id = self
            .tab_index(dest_tab)
            .and_then(|index| self.tabs[index].session_id().map(str::to_owned));
        let attempt_id = self.plugin_state.allocate_attempt_id();
        let op_id = self.plugin_state.allocate_op_id();
        let request = ResolveSessionRequest {
            selection: selection.to_owned(),
            protocol: protocol.to_owned(),
        };
        let params = match serde_json::to_value(&request) {
            Ok(params) => params,
            Err(error) => {
                self.set_status_kind(
                    "session-connect-failed",
                    format!("Could not start a plugin session: {error}"),
                    display_title.to_owned(),
                    String::new(),
                );
                return false;
            }
        };
        let context = format!("session.resolve:{attempt_id}");
        let handle = match hub.call_async(plugin_id, METHOD_SESSION_RESOLVE, params, None, context)
        {
            Ok(handle) => handle,
            Err(error) => {
                self.set_status_kind(
                    "session-connect-failed",
                    format!("Could not connect to {display_title}: {error}"),
                    display_title.to_owned(),
                    String::new(),
                );
                return false;
            }
        };
        self.plugin_state.attempts.insert(
            attempt_id,
            PendingProviderAttempt {
                attempt_id,
                op_id,
                plugin_id: plugin_id.to_owned(),
                protocol: protocol.to_owned(),
                selection: selection.to_owned(),
                display_title: display_title.to_owned(),
                tab_id: dest_tab.to_owned(),
                local_session_id,
                resolve_call_id: handle.call_id,
                generation: handle.generation,
                encoding,
            },
        );
        self.plugin_state
            .tab_attempts
            .insert(dest_tab.to_owned(), attempt_id);
        self.plugin_state.ops.insert(
            op_id,
            PluginSessionOp {
                op_id,
                plugin_id: plugin_id.to_owned(),
                window_id,
                kind: PluginSessionOpKind::Resolve { attempt_id },
                call_id: Some(handle.call_id),
                generation: Some(handle.generation),
                prompt_active: false,
            },
        );
        self.set_status_kind(
            "session-connecting",
            format!("Connecting to {display_title} ..."),
            display_title.to_owned(),
            String::new(),
        );
        true
    }

    fn apply_plugin_resolve_result(
        &mut self,
        attempt_id: u64,
        plugin_id: &str,
        generation: u64,
        call_id: u64,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        let Some(attempt) = self.plugin_state.attempts.get(&attempt_id).cloned() else {
            return false;
        };
        if attempt.plugin_id != plugin_id
            || attempt.generation != generation
            || attempt.resolve_call_id != call_id
        {
            return false;
        }
        let tab_ok = self.tab_index(&attempt.tab_id).is_some_and(|index| {
            self.tabs[index].session_id().map(str::to_owned) == attempt.local_session_id
        });
        let pending_ok =
            self.plugin_state.tab_attempts.get(&attempt.tab_id).copied() == Some(attempt_id);
        if !tab_ok || !pending_ok {
            self.cancel_plugin_operation(attempt.op_id, false);
            return true;
        }
        self.plugin_state.attempts.remove(&attempt_id);
        self.plugin_state.tab_attempts.remove(&attempt.tab_id);
        let _ = self.remove_plugin_operation(attempt.op_id);
        match result {
            Err(error) => {
                if matches!(error, PluginCallError::Cancelled) {
                    self.set_status_kind(
                        "session-connect-cancelled",
                        "Connection cancelled.".to_owned(),
                        attempt.display_title,
                        String::new(),
                    );
                } else {
                    self.set_status_kind(
                        "session-connect-failed",
                        format!("Could not connect to {}.", attempt.display_title),
                        attempt.display_title,
                        String::new(),
                    );
                }
                true
            }
            Ok(value) => {
                let parsed = serde_json::from_value::<ProvidedConnection>(value)
                    .map_err(|error| format!("invalid session.resolve response: {error}"))
                    .and_then(|connection| {
                        connection.validate_basic().map_err(|error| {
                            format!("invalid session.resolve connection: {error}")
                        })?;
                        if connection.protocol() != attempt.protocol {
                            return Err(format!(
                                "session protocol mismatch: expected {}, got {}",
                                attempt.protocol,
                                connection.protocol()
                            ));
                        }
                        Ok(connection)
                    });
                match parsed {
                    Err(message) => {
                        self.set_status_kind(
                            "session-connect-failed",
                            format!("Could not connect to {}: {message}", attempt.display_title),
                            attempt.display_title,
                            String::new(),
                        );
                    }
                    Ok(connection) => {
                        let title = attempt.display_title.clone();
                        if self
                            .activate_provider_connection(&attempt, connection)
                            .is_err()
                        {
                            self.set_status_kind(
                                "session-connect-failed",
                                format!("Could not connect to {title}."),
                                title,
                                String::new(),
                            );
                        }
                    }
                }
                true
            }
        }
    }

    fn activate_provider_connection(
        &mut self,
        attempt: &PendingProviderAttempt,
        connection: ProvidedConnection,
    ) -> Result<(), String> {
        let source = SessionSource::Provider {
            plugin_id: attempt.plugin_id.clone(),
            protocol: attempt.protocol.clone(),
            selection: attempt.selection.clone(),
            display_title: attempt.display_title.clone(),
        };
        let tab_id = attempt.tab_id.clone();
        let ordinal = self.allocate_runtime_ordinal();
        match connection {
            ProvidedConnection::Ssh {
                host,
                port,
                username,
                password,
            } => {
                let mut ssh_config = SshConnectionConfig::new(
                    host,
                    port,
                    AuthMethod::Password { username, password },
                );
                ssh_config.host_key_policy = HostKeyPolicy::Strict;
                let runtime = SessionRuntime::from_provider_ssh(
                    ordinal,
                    attempt.display_title.clone(),
                    source,
                    ssh_config.clone(),
                    attempt.encoding,
                );
                self.activate_runtime_session_with_ssh_config_bound(
                    runtime,
                    ssh_config,
                    Some(tab_id),
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
            }
            ProvidedConnection::Telnet {
                host,
                port,
                local_echo,
            } => {
                let echo = match local_echo.as_str() {
                    TELNET_LOCAL_ECHO_AUTO => TelnetLocalEcho::Auto,
                    TELNET_LOCAL_ECHO_FORCE_LOCAL => TelnetLocalEcho::ForceLocal,
                    TELNET_LOCAL_ECHO_DISABLED => TelnetLocalEcho::Disabled,
                    other => return Err(format!("unsupported telnet local_echo `{other}`")),
                };
                let runtime = SessionRuntime::from_provider_telnet(
                    ordinal,
                    attempt.display_title.clone(),
                    host,
                    port,
                    echo,
                    attempt.encoding,
                    source,
                );
                self.start_protocol_on_target(runtime, Some(tab_id), false)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }
            ProvidedConnection::Serial {
                port,
                baud_rate,
                data_bits,
                parity,
                stop_bits,
                flow_control,
                local_echo,
                newline,
                dtr,
                rts,
                hex_display,
                hex_send_newline,
            } => {
                let profile = SerialProfile {
                    port,
                    baud_rate,
                    data_bits,
                    parity: parse_serial_parity(&parity)?,
                    stop_bits: parse_serial_stop_bits(&stop_bits)?,
                    flow_control: parse_serial_flow_control(&flow_control)?,
                    local_echo,
                    newline: parse_serial_newline(&newline)?,
                    dtr,
                    rts,
                    hex_display,
                    hex_send_newline: parse_serial_newline(&hex_send_newline)?,
                };
                profile
                    .validate()
                    .map_err(|error| format!("invalid serial settings: {error}"))?;
                let runtime = SessionRuntime::from_provider_serial(
                    ordinal,
                    attempt.display_title.clone(),
                    profile,
                    attempt.encoding,
                    source,
                );
                self.start_protocol_on_target(runtime, Some(tab_id), false)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }
        }
    }

    /// Reconnect entry for a retained provider target; caller already validated
    /// that the plugin is available before routing/creating the destination tab.
    pub(crate) fn reconnect_provider_target(
        &mut self,
        plugin_id: &str,
        protocol: &str,
        selection: &str,
        display_title: &str,
        dest_tab: &str,
        encoding: Encoding,
    ) -> AppResult<AppProjection> {
        let window_id = self.window_of_tab(dest_tab).unwrap_or(0);
        if let Some(index) = self.tab_index(dest_tab) {
            self.tabs[index].quick_connect_overlay = false;
            self.tabs[index].quick_connect_error.clear();
        }
        let submitted = self.register_provider_attempt(
            plugin_id,
            protocol,
            selection,
            display_title,
            dest_tab,
            window_id,
            encoding,
        );
        if !submitted {
            // The provider could not be asked (plugin stopped/unavailable):
            // never leave the tab stuck in "Connecting" without a fallback.
            let _ = self.fallback_terminal_tab_after_failed_attempt(
                dest_tab,
                Some("plugin session reconnect could not be submitted"),
            );
            self.mark_ui_dirty();
        }
        Ok(self.projection())
    }

    fn plugin_settings_payload(&self, plugin_id: &str) -> Result<BTreeMap<String, String>, String> {
        let entry = self
            .plugin_state
            .entries
            .get(plugin_id)
            .ok_or_else(|| format!("plugin `{plugin_id}` is not installed"))?;
        let Some(manifest) = &entry.manifest else {
            return Ok(BTreeMap::new());
        };
        let mut payload = BTreeMap::new();
        for field in &manifest.settings {
            if field.kind == FIELD_KIND_SECRET {
                if let Some(value) = entry.stored_values.get(&field.id) {
                    let reference = toml_value_to_string(value);
                    if reference.is_empty() {
                        continue;
                    }
                    if reference.starts_with("plugin:") {
                        let plaintext = self.resolve_secret_value(&reference).map_err(|error| {
                            format!("could not read plugin secret `{}`: {error}", field.id)
                        })?;
                        payload.insert(field.id.clone(), plaintext);
                    }
                    // Legacy plaintext is never echoed back to the plugin.
                }
            } else {
                let value = entry
                    .drafts
                    .get(&field.id)
                    .or_else(|| entry.effective.get(&field.id))
                    .cloned()
                    .unwrap_or_default();
                payload.insert(field.id.clone(), value);
            }
        }
        Ok(payload)
    }

    fn send_plugin_settings_apply(&mut self, plugin_id: &str, mark_busy: bool) {
        let Some(hub) = self.plugin_hub.clone() else {
            return;
        };
        if !hub.is_running(plugin_id) {
            if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                entry.busy = false;
            }
            return;
        }
        let payload = match self.plugin_settings_payload(plugin_id) {
            Ok(payload) => payload,
            Err(error) => {
                if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                    entry.busy = false;
                    entry.error = error;
                }
                return;
            }
        };
        let params = json!({ "settings": payload });
        let context = format!("settings.apply:{plugin_id}");
        match hub.call_async(
            plugin_id,
            METHOD_SETTINGS_APPLY,
            params,
            Some(Duration::from_secs(15)),
            context,
        ) {
            Ok(_) => {
                if mark_busy {
                    if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                        entry.busy = true;
                    }
                }
            }
            Err(error) => {
                if let Some(entry) = self.plugin_state.entries.get_mut(plugin_id) {
                    entry.busy = false;
                    entry.error = error.to_string();
                }
            }
        }
    }

    fn send_plugin_panel_describe(&mut self, plugin_id: &str) {
        let Some(hub) = self.plugin_hub.clone() else {
            return;
        };
        let supports_panels = self
            .plugin_state
            .entries
            .get(plugin_id)
            .and_then(|entry| entry.manifest.as_ref())
            .is_some_and(|manifest| {
                manifest.supports_capability(CAPABILITY_PANEL_PROVIDER, CAPABILITY_VERSION)
            });
        if !supports_panels || !hub.is_running(plugin_id) {
            return;
        }
        let context = format!("panel.describe:{plugin_id}");
        let _ = hub.call_async(
            plugin_id,
            METHOD_PANEL_DESCRIBE,
            Value::Null,
            Some(Duration::from_secs(10)),
            context,
        );
    }

    fn apply_plugin_panel_describe_result(
        &mut self,
        plugin_id: &str,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        let describe_ok = result.is_ok();
        let mut described: Vec<yshell_plugin_wire::PanelContribution> = Vec::new();
        if let Ok(value) = result {
            if let Ok(panels) =
                serde_json::from_value::<Vec<yshell_plugin_wire::PanelContribution>>(value)
            {
                for panel in panels {
                    if panel.id.trim().is_empty() || panel.title.trim().is_empty() {
                        continue;
                    }
                    described.push(panel);
                }
            }
        }
        self.plugin_state
            .panel_catalog
            .retain(|panel| panel.plugin_id != plugin_id);
        for panel in &described {
            self.plugin_state.panel_catalog.push(PanelCatalogEntry {
                plugin_id: plugin_id.to_owned(),
                id: panel.id.clone(),
                title: panel.title.clone(),
                description: panel.description.clone(),
            });
        }
        // `panel.describe` is the authoritative list of panels controlled by
        // this plugin. Reflect it in `plugin_ui.panes`: keep existing content
        // for panels that stay, drop stale panes after a successful refresh,
        // and add placeholders for newly described panels below.
        if describe_ok {
            let described_ids: std::collections::BTreeSet<String> = described
                .iter()
                .map(|panel| format!("plugin:{plugin_id}:{}", panel.id))
                .collect();
            self.plugin_state
                .panes
                .retain(|pane| pane.plugin_id != plugin_id || described_ids.contains(&pane.id));
        }
        let mut open_after_describe = Vec::new();
        for panel in described {
            let pane_id = format!("plugin:{plugin_id}:{}", panel.id);
            let existing_index = self
                .plugin_state
                .panes
                .iter()
                .position(|pane| pane.id == pane_id);
            if let Some(index) = existing_index {
                let existing = &mut self.plugin_state.panes[index];
                existing.title = panel.title;
                existing.body = panel.description;
            } else {
                self.plugin_state.panes.push(PluginPaneView {
                    id: pane_id,
                    plugin_id: plugin_id.to_owned(),
                    title: panel.title,
                    body: panel.description,
                    content: None,
                    busy: false,
                    error: None,
                });
            }
            open_after_describe.push(panel.id);
        }
        // Ask the plugin to open each described panel so the Host receives its
        // current UiPrompt content (`panel.open` result updates the pane).
        for panel_id in open_after_describe {
            let _ = self.plugin_panel_open(plugin_id, &panel_id);
        }
        true
    }

    fn upsert_plugin_pane(&mut self, pane: PluginPaneView) {
        if let Some(existing) = self
            .plugin_state
            .panes
            .iter_mut()
            .find(|existing| existing.id == pane.id)
        {
            *existing = pane;
        } else {
            self.plugin_state.panes.push(pane);
        }
    }

    fn apply_plugin_panel_prompt_result(
        &mut self,
        plugin_id: &str,
        panel_id: &str,
        result: Result<Value, PluginCallError>,
    ) -> bool {
        let pane_id = format!("plugin:{plugin_id}:{panel_id}");
        let response = match result {
            Ok(value) => serde_json::from_value::<UiPrompt>(value)
                .map_err(|error| format!("invalid panel response: {error}"))
                .and_then(|prompt| {
                    prompt.validate()?;
                    Ok(prompt)
                }),
            Err(error) => Err(error.to_string()),
        };
        match response {
            Ok(prompt) => {
                let content = render_prompt_text(&prompt);
                let pane = PluginPaneView {
                    id: pane_id,
                    plugin_id: plugin_id.to_owned(),
                    title: prompt.title.clone(),
                    body: prompt.body,
                    content: Some(content),
                    busy: prompt.busy,
                    error: None,
                };
                self.upsert_plugin_pane(pane);
            }
            Err(message) => {
                if let Some(existing) = self
                    .plugin_state
                    .panes
                    .iter_mut()
                    .find(|pane| pane.id == pane_id)
                {
                    existing.busy = false;
                    existing.error = Some(message);
                } else {
                    self.plugin_state.panes.push(PluginPaneView {
                        id: pane_id,
                        plugin_id: plugin_id.to_owned(),
                        title: panel_id.to_owned(),
                        body: String::new(),
                        content: None,
                        busy: false,
                        error: Some(message),
                    });
                }
            }
        }
        true
    }

    /// Prunes provider attempts for closed/rebound tabs and prompts for closed
    /// windows. Returns `true` when something was cleaned up.
    pub(crate) fn prune_plugin_state(&mut self) -> bool {
        let mut changed = false;
        let stale_attempts: Vec<u64> = self
            .plugin_state
            .attempts
            .values()
            .filter(|attempt| {
                let Some(index) = self.tab_index(&attempt.tab_id) else {
                    return true;
                };
                self.tabs[index].session_id().map(str::to_owned) != attempt.local_session_id
            })
            .map(|attempt| attempt.attempt_id)
            .collect();
        for attempt_id in stale_attempts {
            let op_id = self
                .plugin_state
                .attempts
                .get(&attempt_id)
                .map(|attempt| attempt.op_id);
            if let Some(op_id) = op_id {
                self.cancel_plugin_operation(op_id, false);
                changed = true;
            }
        }
        let stale_prompts: Vec<String> = self
            .plugin_state
            .prompts
            .values()
            .filter(|prompt| {
                prompt.view.window_id != 0
                    && !self.windows.contains_key(&prompt.view.window_id)
                    && self.focused_window != Some(prompt.view.window_id)
            })
            .map(|prompt| prompt.view.id.clone())
            .collect();
        for prompt_id in stale_prompts {
            if let Some(prompt) = self.remove_prompt_by_id(&prompt_id) {
                let _ = prompt.responder.answer(&cancel_answer());
                if self.plugin_state.ops.get(&prompt.op_id).is_some_and(|op| {
                    matches!(
                        op.kind,
                        PluginSessionOpKind::Choose | PluginSessionOpKind::Resolve { .. }
                    )
                }) {
                    self.cancel_plugin_operation(prompt.op_id, false);
                }
                changed = true;
            }
        }
        changed
    }

    // ------------------------------------------------------------------
    // UiCall methods
    // ------------------------------------------------------------------

    pub(crate) fn plugin_set_enabled(&mut self, id: &str, enabled: bool) -> Result<Value, String> {
        let manifest_valid = {
            let entry = self
                .plugin_state
                .entries
                .get(id)
                .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
            entry.manifest.is_some()
        };
        PluginStore::new(&self.config_dir)
            .set_enabled(id, enabled)
            .map_err(|error| error.to_string())?;
        let has_hub = self.plugin_hub.is_some();
        if let Some(entry) = self.plugin_state.entries.get_mut(id) {
            entry.enabled = enabled;
            if enabled {
                if manifest_valid && has_hub {
                    entry.status = "starting".to_owned();
                    entry.busy = true;
                    entry.error.clear();
                } else if manifest_valid {
                    entry.status = "stopped".to_owned();
                    entry.busy = false;
                } else {
                    entry.status = "failed".to_owned();
                    entry.busy = false;
                    entry.error = entry.load_error.clone();
                }
            } else {
                entry.status = if manifest_valid { "stopped" } else { "failed" }.to_owned();
                entry.busy = false;
                entry.error = if manifest_valid {
                    String::new()
                } else {
                    entry.load_error.clone()
                };
            }
        }
        if !enabled {
            self.cancel_plugin_ops_for_plugin(id, "plugin was disabled");
            self.plugin_state
                .panel_catalog
                .retain(|panel| panel.plugin_id != id);
            self.plugin_state.panes.retain(|pane| pane.plugin_id != id);
        }
        if let Some(hub) = self.plugin_hub.clone() {
            hub.set_enabled(id, enabled);
        }
        Ok(Value::Null)
    }

    pub(crate) fn plugin_retry(&mut self, id: &str) -> Result<Value, String> {
        let hub = self
            .plugin_hub
            .clone()
            .ok_or_else(|| "plugin host is not running".to_owned())?;
        let already_active = {
            let entry = self
                .plugin_state
                .entries
                .get(id)
                .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
            if entry.manifest.is_none() {
                return Err(format!("plugin `{id}` is invalid: {}", entry.load_error));
            }
            if !entry.enabled {
                return Err(format!("plugin `{id}` is disabled"));
            }
            matches!(entry.status.as_str(), "running" | "starting")
        };
        if already_active {
            return Ok(Value::Null);
        }
        hub.retry(id)?;
        if let Some(entry) = self.plugin_state.entries.get_mut(id) {
            entry.busy = true;
            entry.error.clear();
            entry.status = "starting".to_owned();
        }
        Ok(Value::Null)
    }

    /// Reconciles the runtime card entries with a fresh installed-directory
    /// scan: vanished plugins lose their entries/ops/prompts/panes, surviving
    /// plugins keep their state unless their manifest or enabled flag changed,
    /// and newly discovered plugins get a card. Returns `true` when any visible
    /// state changed.
    pub(crate) fn reconcile_installed_plugins(&mut self, installed: Vec<InstalledPlugin>) -> bool {
        let store = PluginStore::new(&self.config_dir);
        let registry = store.registry();
        let installed_ids: std::collections::BTreeSet<String> =
            installed.iter().map(|plugin| plugin.id.clone()).collect();
        let mut changed = false;
        let vanished: Vec<String> = self
            .plugin_state
            .entries
            .keys()
            .filter(|id| !installed_ids.contains(*id))
            .cloned()
            .collect();
        for id in vanished {
            if self.plugin_state.entries.remove(&id).is_some() {
                changed = true;
            }
            self.cancel_plugin_ops_for_plugin(&id, "plugin was removed");
            self.plugin_state.key_catalog.remove(&id);
            let catalog_len = self.plugin_state.panel_catalog.len();
            self.plugin_state
                .panel_catalog
                .retain(|panel| panel.plugin_id != id);
            changed |= self.plugin_state.panel_catalog.len() != catalog_len;
            let pane_len = self.plugin_state.panes.len();
            self.plugin_state.panes.retain(|pane| pane.plugin_id != id);
            changed |= self.plugin_state.panes.len() != pane_len;
        }
        let new_order: Vec<String> = installed.iter().map(|plugin| plugin.id.clone()).collect();
        if self.plugin_state.order != new_order {
            self.plugin_state.order = new_order;
            changed = true;
        }
        for plugin in installed {
            let enabled = registry.is_enabled(&plugin.id);
            if let Some(entry) = self.plugin_state.entries.get_mut(&plugin.id) {
                let manifest_changed =
                    entry.manifest != plugin.manifest || entry.load_error != plugin.load_error;
                if entry.enabled != enabled {
                    entry.enabled = enabled;
                    if !enabled {
                        entry.busy = false;
                    }
                    changed = true;
                }
                if manifest_changed {
                    *entry = PluginRuntimeEntry::from_installed(&store, &plugin, enabled);
                    changed = true;
                } else {
                    entry.install_dir = plugin.install_dir.clone();
                }
            } else {
                self.plugin_state.entries.insert(
                    plugin.id.clone(),
                    PluginRuntimeEntry::from_installed(&store, &plugin, enabled),
                );
                changed = true;
            }
        }
        changed
    }

    /// Adds one freshly copied install to the runtime card list (enabled by
    /// default, matching the plugin store registration done by the Host pump).
    pub(crate) fn register_installed_plugin(&mut self, plugin: InstalledPlugin, enabled: bool) {
        let store = PluginStore::new(&self.config_dir);
        let id = plugin.id.clone();
        self.plugin_state.entries.insert(
            id.clone(),
            PluginRuntimeEntry::from_installed(&store, &plugin, enabled),
        );
        if !self.plugin_state.order.contains(&id) {
            self.plugin_state.order.push(id);
            self.plugin_state.order.sort();
        }
    }

    /// Drops all runtime state belonging to an uninstalled plugin.
    pub(crate) fn remove_plugin_runtime(&mut self, id: &str) -> bool {
        let mut changed = self.plugin_state.entries.remove(id).is_some();
        let order_len = self.plugin_state.order.len();
        self.plugin_state.order.retain(|candidate| candidate != id);
        changed |= self.plugin_state.order.len() != order_len;
        self.cancel_plugin_ops_for_plugin(id, "plugin was uninstalled");
        changed |= self.plugin_state.key_catalog.remove(id).is_some();
        let catalog_len = self.plugin_state.panel_catalog.len();
        self.plugin_state
            .panel_catalog
            .retain(|panel| panel.plugin_id != id);
        changed |= self.plugin_state.panel_catalog.len() != catalog_len;
        let pane_len = self.plugin_state.panes.len();
        self.plugin_state.panes.retain(|pane| pane.plugin_id != id);
        changed |= self.plugin_state.panes.len() != pane_len;
        changed
    }

    /// Publishes a completed/failed plugin-management operation to the Shell.
    /// The monotonic revision drives the Plugin Manager busy guard; the error
    /// text is rendered in that window instead of relying on the main status
    /// bar (which is usually occupied by the active session).
    pub(crate) fn finish_plugin_management(&mut self, error: Option<String>) {
        self.plugin_state.finish_management(error);
        self.mark_ui_dirty();
    }

    /// UiCall `plugin_refresh([])`: starts a background rescan of
    /// `{config_dir}/plugins/installed/`; the Host pump applies the result.
    pub(crate) fn plugin_refresh(&mut self) -> Result<Value, String> {
        let Some(hub) = self.plugin_hub.clone() else {
            let error = "plugin host is not running".to_owned();
            self.finish_plugin_management(Some(format!("Could not scan plugins: {error}")));
            return Err(error);
        };
        if let Err(error) = hub.begin_management() {
            self.finish_plugin_management(Some(format!("Could not scan plugins: {error}")));
            return Err(error);
        }
        self.plugin_state.management_error.clear();
        self.set_status_kind(
            "plugin-refreshing",
            "Scanning installed plugins…".to_owned(),
            String::new(),
            String::new(),
        );
        self.mark_ui_dirty();
        let hub_for_thread = hub.clone();
        let config_dir = self.config_dir.clone();
        let spawned = std::thread::Builder::new()
            .name("plugin-refresh".to_owned())
            .spawn(move || {
                let result = crate::host::plugins::try_scan_installed_plugins(&config_dir);
                hub_for_thread.complete_management(PluginManagementOutcome::Refresh { result });
            });
        if let Err(error) = spawned {
            hub.finish_management();
            self.finish_plugin_management(Some(format!("Could not scan plugins: {error}")));
            self.set_status_kind(
                "plugin-refresh-failed",
                format!("Could not scan plugins: {error}"),
                String::new(),
                String::new(),
            );
            self.mark_ui_dirty();
            return Err(format!(
                "could not start the plugin refresh worker: {error}"
            ));
        }
        Ok(Value::Null)
    }

    /// UiCall `plugin_install([source_dir_path])`: validates the local plugin
    /// folder synchronously and copies it on a background thread. The Host
    /// pump registers and starts the plugin once the copy finishes.
    pub(crate) fn plugin_install(&mut self, source_dir: &str) -> Result<Value, String> {
        let source_dir = source_dir.trim();
        if source_dir.is_empty() {
            let error = "a plugin folder is required".to_owned();
            self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
            return Err(error);
        }
        let Some(hub) = self.plugin_hub.clone() else {
            let error = "plugin host is not running".to_owned();
            self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
            return Err(error);
        };
        if let Err(error) = hub.begin_management() {
            self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
            return Err(error);
        }
        let plan = match crate::host::plugins::plan_plugin_install(
            &self.config_dir,
            Path::new(source_dir),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                hub.finish_management();
                self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
                return Err(error);
            }
        };
        let id = plan.manifest.id.clone();
        if hub.is_installed(&id) || self.plugin_state.entries.contains_key(&id) {
            hub.finish_management();
            let error =
                format!("plugin `{id}` is already installed; uninstall it before installing again");
            self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
            return Err(error);
        }
        self.plugin_state.management_error.clear();
        self.set_status_kind(
            "plugin-installing",
            "Installing plugin…".to_owned(),
            id.clone(),
            String::new(),
        );
        self.mark_ui_dirty();
        let hub_for_thread = hub.clone();
        let config_dir = self.config_dir.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("plugin-install-{id}"))
            .spawn(move || {
                let result = crate::host::plugins::copy_plugin_plan(plan);
                let result = match result {
                    Ok(plugin) if hub_for_thread.is_shutting_down() => {
                        let _ = crate::host::plugins::remove_installed_plugin_dir(
                            &config_dir,
                            &plugin.id,
                        );
                        Err("host is shutting down".to_owned())
                    }
                    other => other,
                };
                hub_for_thread.complete_management(PluginManagementOutcome::Install {
                    result: Box::new(result),
                });
            });
        if let Err(error) = spawned {
            hub.finish_management();
            self.finish_plugin_management(Some(format!("Could not install plugin: {error}")));
            self.set_status_kind(
                "plugin-install-failed",
                format!("Could not install plugin: {error}"),
                String::new(),
                String::new(),
            );
            self.mark_ui_dirty();
            return Err(format!(
                "could not start the plugin install worker: {error}"
            ));
        }
        Ok(Value::Null)
    }

    /// UiCall `plugin_uninstall([id])`: stops the supervised child (waits for
    /// it so Windows releases the executable), removes the installed package,
    /// registry entry, settings, data directory and log, then drops the runtime
    /// entry, ops, prompts and panes. The final state is consistent when this
    /// returns.
    pub(crate) fn plugin_uninstall(&mut self, id: &str) -> Result<Value, String> {
        if !yshell_plugin_wire::is_valid_plugin_id(id) {
            return Err(format!("invalid plugin id `{id}`"));
        }
        let known = self.plugin_state.entries.contains_key(id)
            || self
                .plugin_hub
                .as_ref()
                .is_some_and(|hub| hub.is_installed(id));
        if !known {
            return Err(format!("plugin `{id}` is not installed"));
        }
        let Some(hub) = self.plugin_hub.clone() else {
            return Err("plugin host is not running".to_owned());
        };
        hub.begin_management()?;
        let pid = hub.plugin_pid(id);
        hub.mark_stopped(id);
        if let Some(pid) = pid {
            if !crate::host::plugins::terminate_and_wait_pid(pid, Duration::from_secs(3)) {
                hub.finish_management();
                return Err(format!("plugin `{id}` process did not exit; try again"));
            }
        }
        if let Err(error) = crate::host::plugins::remove_installed_plugin_dir(&self.config_dir, id)
        {
            hub.finish_management();
            return Err(error);
        }
        for error in crate::host::plugins::purge_plugin_state_files(&self.config_dir, id) {
            tracing::warn!(plugin = id, %error, "plugin uninstall cleanup incomplete");
        }
        hub.remove_installed(id);
        self.remove_plugin_runtime(id);
        hub.finish_management();
        self.set_status_kind(
            "plugin-uninstalled",
            format!("Uninstalled plugin `{id}`."),
            id.to_owned(),
            String::new(),
        );
        self.mark_ui_dirty();
        Ok(Value::Null)
    }

    pub(crate) fn plugin_setting_update(
        &mut self,
        id: &str,
        key: &str,
        value: &str,
    ) -> Result<Value, String> {
        let field = {
            let entry = self
                .plugin_state
                .entries
                .get(id)
                .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
            let manifest = entry
                .manifest
                .as_ref()
                .ok_or_else(|| format!("plugin `{id}` has no valid manifest"))?;
            manifest
                .settings
                .iter()
                .find(|field| field.id == key)
                .cloned()
                .ok_or_else(|| format!("plugin `{id}` has no setting `{key}`"))?
        };
        if value.len() > MAX_VALUE_LEN {
            let message = format!("Value must be at most {MAX_VALUE_LEN} bytes.");
            if let Some(entry) = self.plugin_state.entries.get_mut(id) {
                entry.setting_errors.insert(key.to_owned(), message.clone());
            }
            return Err(message);
        }
        if field.kind == FIELD_KIND_SECRET {
            if let Some(entry) = self.plugin_state.entries.get_mut(id) {
                entry.secret_drafts.insert(key.to_owned(), value.to_owned());
                entry.setting_errors.remove(key);
            }
            return Ok(Value::Null);
        }
        let validation_error = match field.kind.as_str() {
            FIELD_KIND_TOGGLE => {
                if matches!(value, "true" | "false") {
                    None
                } else {
                    Some("Enter true or false.".to_owned())
                }
            }
            FIELD_KIND_NUMBER => {
                if value
                    .parse::<f64>()
                    .map(|number| number.is_finite())
                    .unwrap_or(false)
                {
                    None
                } else {
                    Some("Enter a number.".to_owned())
                }
            }
            FIELD_KIND_CHOICE => {
                if field.options.iter().any(|option| option.id == value) {
                    None
                } else {
                    Some("Choose one of the listed options.".to_owned())
                }
            }
            _ => None,
        };
        let Some(entry) = self.plugin_state.entries.get_mut(id) else {
            return Err(format!("plugin `{id}` is not installed"));
        };
        match validation_error {
            None => {
                entry.drafts.insert(key.to_owned(), value.to_owned());
                entry.setting_errors.remove(key);
                Ok(Value::Null)
            }
            Some(message) => {
                if field.kind == FIELD_KIND_NUMBER {
                    entry.drafts.insert(key.to_owned(), value.to_owned());
                    entry.setting_errors.insert(key.to_owned(), message);
                    Ok(Value::Null)
                } else {
                    entry.setting_errors.insert(key.to_owned(), message.clone());
                    Err(message)
                }
            }
        }
    }

    pub(crate) fn plugin_setting_save(&mut self, id: &str) -> Result<Value, String> {
        let entry = self
            .plugin_state
            .entries
            .get(id)
            .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
        let manifest = entry
            .manifest
            .as_ref()
            .ok_or_else(|| format!("plugin `{id}` has no valid manifest"))?;
        if !entry.settings_load_error.is_empty() {
            return Err(format!(
                "plugin `{id}` settings could not be loaded: {}",
                entry.settings_load_error
            ));
        }
        let manifest_settings = manifest.settings.clone();
        let current_drafts = entry.drafts.clone();
        let current_secret_drafts = entry.secret_drafts.clone();
        let mut table = entry.stored_values.clone();

        let mut errors = BTreeMap::new();
        for field in manifest_settings
            .iter()
            .filter(|field| field.kind != FIELD_KIND_SECRET)
        {
            let value = current_drafts.get(&field.id).cloned().unwrap_or_default();
            let error = match field.kind.as_str() {
                FIELD_KIND_TOGGLE if !matches!(value.as_str(), "true" | "false") => {
                    Some("Enter true or false.".to_owned())
                }
                FIELD_KIND_NUMBER
                    if !value
                        .parse::<f64>()
                        .map(|number| number.is_finite())
                        .unwrap_or(false) =>
                {
                    Some("Enter a number.".to_owned())
                }
                FIELD_KIND_CHOICE if !field.options.iter().any(|option| option.id == value) => {
                    Some("Choose one of the listed options.".to_owned())
                }
                _ if value.len() > MAX_VALUE_LEN => {
                    Some(format!("Value must be at most {MAX_VALUE_LEN} bytes."))
                }
                _ => None,
            };
            if let Some(error) = error {
                errors.insert(field.id.clone(), error);
            }
        }
        if !errors.is_empty() {
            if let Some(entry) = self.plugin_state.entries.get_mut(id) {
                entry.setting_errors = errors;
            }
            return Err("some plugin settings are invalid".to_owned());
        }

        for field in manifest_settings
            .iter()
            .filter(|field| field.kind == FIELD_KIND_SECRET)
        {
            if let Some(value) = current_secret_drafts.get(&field.id) {
                if value.is_empty() {
                    if let Some(removed) = table.remove(&field.id) {
                        let existing = toml_value_to_string(&removed);
                        if existing.starts_with("plugin:") {
                            let _ = self.delete_secret_value(&existing);
                        }
                    }
                } else {
                    let secret_ref = plugin_secret_ref(id, &field.id);
                    self.store_secret_value(&secret_ref, value)
                        .map_err(|error| {
                            format!("failed to store secret for setting `{}`: {error}", field.id)
                        })?;
                    table.insert(field.id.clone(), toml::Value::String(secret_ref));
                }
            }
        }
        for field in manifest_settings
            .iter()
            .filter(|field| field.kind != FIELD_KIND_SECRET)
        {
            let value = current_drafts.get(&field.id).cloned().unwrap_or_default();
            table.insert(field.id.clone(), toml::Value::String(value));
        }
        let settings = PluginSettings { values: table };
        if let Err(error) = PluginStore::new(&self.config_dir).save_settings(id, &settings) {
            let message = error.to_string();
            if let Some(entry) = self.plugin_state.entries.get_mut(id) {
                entry.error = message.clone();
            }
            return Err(message);
        }
        let effective: BTreeMap<String, String> = manifest_settings
            .iter()
            .filter(|field| field.kind != FIELD_KIND_SECRET)
            .map(|field| {
                (
                    field.id.clone(),
                    current_drafts.get(&field.id).cloned().unwrap_or_default(),
                )
            })
            .collect();
        if let Some(entry) = self.plugin_state.entries.get_mut(id) {
            entry.stored_values = settings.values.clone();
            entry.effective = effective.clone();
            entry.drafts = effective.clone();
            entry.secret_drafts.clear();
            entry.setting_errors.clear();
            entry.settings_load_error.clear();
            entry.busy = false;
        }
        // Best-effort non-secret settings snapshot for plugins that read their
        // data directory at startup; secret values are only delivered through
        // `settings.apply`.
        let data_dir = crate::host::plugins::plugin_data_dir(&self.config_dir, id);
        let _ = std::fs::create_dir_all(&data_dir);
        let json_settings: serde_json::Map<String, Value> = effective
            .iter()
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect();
        let _ = std::fs::write(
            data_dir.join("settings.json"),
            Value::Object(json_settings).to_string(),
        );
        let running = self
            .plugin_hub
            .as_ref()
            .is_some_and(|hub| hub.is_running(id));
        if running {
            self.send_plugin_settings_apply(id, true);
        }
        Ok(Value::Null)
    }

    pub(crate) fn plugin_setting_cancel(&mut self, id: &str) -> Result<Value, String> {
        let entry = self
            .plugin_state
            .entries
            .get_mut(id)
            .ok_or_else(|| format!("plugin `{id}` is not installed"))?;
        entry.drafts = entry.effective.clone();
        entry.secret_drafts.clear();
        entry.setting_errors.clear();
        Ok(Value::Null)
    }

    pub(crate) fn plugin_ui_prompt_submit(
        &mut self,
        prompt_id: &str,
        revision: u64,
        answer_json: &str,
        window_id: Option<u64>,
    ) -> Result<Value, String> {
        {
            let prompt = self
                .plugin_state
                .prompts
                .get(prompt_id)
                .ok_or_else(|| format!("prompt `{prompt_id}` is not active"))?;
            if prompt.view.revision != revision {
                return Err("prompt revision is stale".to_owned());
            }
            if let Some(window) = window_id {
                if prompt.view.window_id != 0 && prompt.view.window_id != window {
                    return Err("prompt belongs to another window".to_owned());
                }
            }
        }
        let answer: UiAnswer = serde_json::from_str(answer_json)
            .map_err(|error| format!("answer_json is invalid: {error}"))?;
        answer
            .validate()
            .map_err(|error| format!("invalid answer: {error}"))?;
        let prompt = self
            .remove_prompt_by_id(prompt_id)
            .ok_or_else(|| "prompt is no longer active".to_owned())?;
        if !prompt.responder.answer(&answer) {
            return Err("plugin is no longer connected".to_owned());
        }
        Ok(Value::Null)
    }

    pub(crate) fn plugin_ui_prompt_cancel(
        &mut self,
        prompt_id: &str,
        revision: u64,
        window_id: Option<u64>,
    ) -> Result<Value, String> {
        let op_id = {
            let prompt = self
                .plugin_state
                .prompts
                .get(prompt_id)
                .ok_or_else(|| format!("prompt `{prompt_id}` is not active"))?;
            if prompt.view.revision != revision {
                return Err("prompt revision is stale".to_owned());
            }
            if let Some(window) = window_id {
                if prompt.view.window_id != 0 && prompt.view.window_id != window {
                    return Err("prompt belongs to another window".to_owned());
                }
            }
            prompt.op_id
        };
        let Some(prompt) = self.remove_prompt_by_id(prompt_id) else {
            return Err("prompt is no longer active".to_owned());
        };
        let _ = prompt.responder.answer(&cancel_answer());
        let is_session_op = self.plugin_state.ops.get(&op_id).is_some_and(|op| {
            matches!(
                op.kind,
                PluginSessionOpKind::Choose | PluginSessionOpKind::Resolve { .. }
            )
        });
        if is_session_op {
            self.cancel_plugin_operation(op_id, true);
        }
        Ok(Value::Null)
    }

    pub(crate) fn plugin_ui_asset(&self, asset_id: &str, revision: u64) -> Result<Value, String> {
        Ok(self
            .plugin_state
            .asset_cache
            .get(&(asset_id.to_owned(), revision))
            .map(|base64| Value::String(base64.clone()))
            .unwrap_or(Value::Null))
    }

    pub(crate) fn plugin_session_start(
        &mut self,
        plugin_id: &str,
        window_id: u64,
    ) -> Result<Value, String> {
        self.plugin_provider_check(plugin_id)?;
        let hub = self
            .plugin_hub
            .clone()
            .ok_or_else(|| "plugin host is not running".to_owned())?;
        let op_id = self.plugin_state.allocate_op_id();
        let context = format!("session.choose:{op_id}");
        let handle = hub
            .call_async(plugin_id, METHOD_SESSION_CHOOSE, Value::Null, None, context)
            .map_err(|error| {
                format!("could not ask plugin `{plugin_id}` to choose a session: {error}")
            })?;
        self.plugin_state.ops.insert(
            op_id,
            PluginSessionOp {
                op_id,
                plugin_id: plugin_id.to_owned(),
                window_id,
                kind: PluginSessionOpKind::Choose,
                call_id: Some(handle.call_id),
                generation: Some(handle.generation),
                prompt_active: false,
            },
        );
        Ok(json!({ "operation_id": op_id }))
    }

    pub(crate) fn plugin_panel_describe(&mut self) -> Result<Value, String> {
        // Explicit refresh: ask every running `panel.provider` plugin for its
        // current panel list; the `panel.describe` results arrive as Host
        // plugin events and update `plugin_ui.panes` through
        // `apply_plugin_panel_describe_result`.
        let plugin_ids: Vec<String> = self
            .plugin_state
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.manifest.as_ref().is_some_and(|manifest| {
                    manifest.supports_capability(CAPABILITY_PANEL_PROVIDER, CAPABILITY_VERSION)
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for plugin_id in plugin_ids {
            self.send_plugin_panel_describe(&plugin_id);
        }
        self.mark_ui_dirty();
        let panels: Vec<Value> = self
            .plugin_state
            .panel_catalog
            .iter()
            .map(|panel| {
                json!({
                    "plugin_id": panel.plugin_id,
                    "id": panel.id,
                    "title": panel.title,
                    "description": panel.description,
                })
            })
            .collect();
        Ok(Value::Array(panels))
    }

    pub(crate) fn plugin_panel_action(
        &mut self,
        plugin_id: &str,
        panel_id: &str,
        action: &str,
        payload_json: &str,
    ) -> Result<Value, String> {
        let entry = self
            .plugin_state
            .entries
            .get(plugin_id)
            .ok_or_else(|| format!("plugin `{plugin_id}` is not installed"))?;
        let manifest = entry
            .manifest
            .as_ref()
            .ok_or_else(|| format!("plugin `{plugin_id}` is invalid: {}", entry.load_error))?;
        if !manifest.supports_capability(CAPABILITY_PANEL_PROVIDER, CAPABILITY_VERSION) {
            return Err(format!("plugin `{plugin_id}` does not provide panels"));
        }
        let hub = self
            .plugin_hub
            .clone()
            .ok_or_else(|| "plugin host is not running".to_owned())?;
        if !hub.is_running(plugin_id) {
            return Err(format!("plugin `{plugin_id}` is not running"));
        }
        if panel_id.trim().is_empty() || action.trim().is_empty() {
            return Err("panel_id and action are required".to_owned());
        }
        let payload = if payload_json.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(payload_json)
                .map_err(|error| format!("payload_json is invalid: {error}"))?
        };
        let request = yshell_plugin_wire::PanelActionRequest {
            panel_id: panel_id.to_owned(),
            action: action.to_owned(),
            payload,
        };
        let params = serde_json::to_value(&request).map_err(|error| error.to_string())?;
        let context = format!("panel.action:{plugin_id}:{panel_id}");
        hub.call_async(
            plugin_id,
            METHOD_PANEL_ACTION,
            params,
            Some(Duration::from_secs(30)),
            context,
        )
        .map_err(|error| error.to_string())?;
        Ok(Value::Null)
    }

    pub(crate) fn plugin_panel_open(
        &mut self,
        plugin_id: &str,
        panel_id: &str,
    ) -> Result<Value, String> {
        let entry = self
            .plugin_state
            .entries
            .get(plugin_id)
            .ok_or_else(|| format!("plugin `{plugin_id}` is not installed"))?;
        let manifest = entry
            .manifest
            .as_ref()
            .ok_or_else(|| format!("plugin `{plugin_id}` is invalid: {}", entry.load_error))?;
        if !manifest.supports_capability(CAPABILITY_PANEL_PROVIDER, CAPABILITY_VERSION) {
            return Err(format!("plugin `{plugin_id}` does not provide panels"));
        }
        let hub = self
            .plugin_hub
            .clone()
            .ok_or_else(|| "plugin host is not running".to_owned())?;
        if !hub.is_running(plugin_id) {
            return Err(format!("plugin `{plugin_id}` is not running"));
        }
        if panel_id.trim().is_empty() {
            return Err("panel_id is required".to_owned());
        }
        let request = yshell_plugin_wire::PanelOpenRequest {
            panel_id: panel_id.to_owned(),
        };
        let params = serde_json::to_value(&request).map_err(|error| error.to_string())?;
        let context = format!("panel.open:{plugin_id}:{panel_id}");
        hub.call_async(
            plugin_id,
            METHOD_PANEL_OPEN,
            params,
            Some(Duration::from_secs(30)),
            context,
        )
        .map_err(|error| error.to_string())?;
        Ok(Value::Null)
    }
}

fn parse_serial_parity(value: &str) -> Result<SerialParity, String> {
    match value {
        "none" => Ok(SerialParity::None),
        "odd" => Ok(SerialParity::Odd),
        "even" => Ok(SerialParity::Even),
        other => Err(format!("unsupported serial parity `{other}`")),
    }
}

fn parse_serial_stop_bits(value: &str) -> Result<SerialStopBits, String> {
    match value {
        "one" => Ok(SerialStopBits::One),
        "two" => Ok(SerialStopBits::Two),
        other => Err(format!("unsupported serial stop bits `{other}`")),
    }
}

fn parse_serial_flow_control(value: &str) -> Result<SerialFlowControl, String> {
    match value {
        "none" => Ok(SerialFlowControl::None),
        "software" => Ok(SerialFlowControl::Software),
        "hardware" => Ok(SerialFlowControl::Hardware),
        other => Err(format!("unsupported serial flow control `{other}`")),
    }
}

fn parse_serial_newline(value: &str) -> Result<SerialNewline, String> {
    match value {
        "cr" => Ok(SerialNewline::Cr),
        "lf" => Ok(SerialNewline::Lf),
        "cr_lf" => Ok(SerialNewline::CrLf),
        other => Err(format!("unsupported serial newline `{other}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::PluginRuntimeState;

    #[test]
    fn plugin_management_completion_advances_revision_and_replaces_error() {
        let temp = tempfile::TempDir::new().expect("temp");
        let mut state = PluginRuntimeState::load(temp.path());
        let initial = state.management_revision;

        state.finish_management(Some("Could not install plugin: duplicate".to_owned()));
        let first = state.projection(None);
        assert_eq!(first.management_revision, initial + 1);
        assert_eq!(
            first.management_error,
            "Could not install plugin: duplicate"
        );

        state.finish_management(None);
        let second = state.projection(None);
        assert_eq!(second.management_revision, initial + 2);
        assert!(second.management_error.is_empty());
    }
}

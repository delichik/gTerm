//! Host-side plugin runtime: installed manifest scan, supervised plugin
//! processes, loopback NDJSON RPC and capability calls.
//!
//! The process lifecycle itself is driven by [`crate::host::HostService`]
//! (children/job ownership, poll_children, begin_shutdown). This module owns the
//! per-plugin connection threads and the shared state/event hub; every
//! blocking wait happens on a background thread or on a caller-provided
//! background thread, never on the Host main loop.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use yshell_config::PluginStore;
use yshell_plugin_wire::{
    is_valid_plugin_id, validate_manifest, PanelActionRequest, PanelContribution, PanelOpenRequest,
    PluginManifest, PluginMessage, ProxyCloseRequest, ProxyEndpoint, ProxyOpenRequest, SignRequest,
    SignResponse, SignerKeyInfo, UiAnswer, UiPrompt, WireError, ERROR_CODE_INTERNAL,
    ERROR_CODE_INVALID_PARAMS, ERROR_CODE_UNSUPPORTED_METHOD, MAX_FRAME_BYTES, METHOD_KEY_LIST,
    METHOD_KEY_SIGN, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE, METHOD_PANEL_OPEN,
    METHOD_PROXY_CLOSE, METHOD_PROXY_OPEN, METHOD_UI_REQUEST, PROTOCOL_VERSION,
    PROXY_PROTOCOL_HTTP_CONNECT, PROXY_PROTOCOL_SOCKS5,
};
use yshell_ssh::ProxyConfig;

use super::spawn::configure_child_spawn;
use super::HostWakeup;
use crate::error::{AppError, AppResult};

/// Directory under `{config_dir}/plugins/` holding installed plugin packages.
const INSTALLED_DIR_NAME: &str = "installed";
/// Manifest file name inside each installed plugin directory.
const MANIFEST_FILE_NAME: &str = "plugin.json";
/// Directory under `{config_dir}/plugins/` holding per-plugin data directories.
const DATA_DIR_NAME: &str = "data";
/// Maximum size of a `plugin.json` manifest read from disk.
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// Maximum automatic restart attempts after unexpected exits.
const MAX_AUTO_RESTARTS: u32 = 3;
/// How long a plugin process has to connect and complete Hello/Welcome.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// One installed plugin package discovered under `plugins/installed/`.
#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub id: String,
    pub install_dir: PathBuf,
    pub manifest: Option<PluginManifest>,
    /// Validation/IO error when the manifest could not be loaded.
    pub load_error: String,
}

/// Lifecycle status of one plugin instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginRunStatus {
    Stopped,
    Starting,
    Running,
    Failed,
}

impl PluginRunStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Failed => "failed",
        }
    }
}

/// Error returned by a Host -> plugin RPC or a lifecycle precondition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginCallError {
    Unavailable(String),
    Disconnected(String),
    Timeout,
    Cancelled,
    Invalid(String),
    Protocol(String),
    Plugin { code: String, message: String },
}

impl fmt::Display for PluginCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => {
                if message.is_empty() {
                    formatter.write_str("plugin is not available")
                } else {
                    formatter.write_str(message)
                }
            }
            Self::Disconnected(message) => {
                if message.is_empty() {
                    formatter.write_str("plugin connection is closed")
                } else {
                    formatter.write_str(message)
                }
            }
            Self::Timeout => formatter.write_str("plugin request timed out"),
            Self::Cancelled => formatter.write_str("plugin request was cancelled"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::Protocol(message) => formatter.write_str(message),
            Self::Plugin { code, message } => {
                if message.is_empty() {
                    write!(formatter, "plugin error ({code})")
                } else {
                    formatter.write_str(message)
                }
            }
        }
    }
}

impl std::error::Error for PluginCallError {}

impl From<PluginCallError> for String {
    fn from(value: PluginCallError) -> Self {
        value.to_string()
    }
}

/// Handle returned by an async Host -> plugin request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginCallHandle {
    pub call_id: u64,
    pub generation: u64,
}

/// Commands queued for [`crate::host::HostService`] to apply to child processes.
#[derive(Debug, Clone)]
pub enum PluginCommand {
    Start { id: String, manual: bool },
    Stop { id: String },
    Restart { id: String, manual: bool },
}

/// Specification returned by [`PluginHost::begin_start`] so the HostService
/// can bind the endpoint, spawn the child and start the connection thread.
#[derive(Debug, Clone)]
pub struct PluginStartSpec {
    pub plugin_id: String,
    pub generation: u64,
    pub manifest: PluginManifest,
    pub install_dir: PathBuf,
}

/// Shared writer handle to one plugin connection.
#[derive(Clone)]
pub struct PluginWriter {
    tx: Sender<PluginMessage>,
    alive: Arc<AtomicBool>,
}

impl PluginWriter {
    /// Whether the connection has not been marked closed.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn send(&self, message: PluginMessage) -> bool {
        self.tx.send(message).is_ok()
    }

    fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

/// Responder for one `ui.request` frame sent by a plugin. The runtime holds it
/// in its pending prompt and sends the user's [`UiAnswer`] back over the same
/// connection.
#[derive(Clone)]
pub struct PluginPromptResponder {
    plugin_id: String,
    generation: u64,
    request_id: u64,
    writer: PluginWriter,
}

impl PluginPromptResponder {
    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn request_id(&self) -> u64 {
        self.request_id
    }

    /// Sends a successful `ui.request` response carrying `answer`.
    pub fn answer(&self, answer: &UiAnswer) -> bool {
        let result = serde_json::to_value(answer).unwrap_or(Value::Null);
        self.writer.send(PluginMessage::Response {
            id: self.request_id,
            ok: true,
            result,
            error: None,
        })
    }

    /// Sends a failed `ui.request` response.
    pub fn fail(&self, code: &str, message: &str) -> bool {
        self.writer.send(PluginMessage::Response {
            id: self.request_id,
            ok: false,
            result: Value::Null,
            error: Some(WireError {
                code: code.to_owned(),
                message: message.to_owned(),
            }),
        })
    }
}

impl fmt::Debug for PluginPromptResponder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PluginPromptResponder")
            .field("plugin_id", &self.plugin_id)
            .field("generation", &self.generation)
            .field("request_id", &self.request_id)
            .finish()
    }
}

/// Events drained by the Host supervisor tick and applied to the runtime.
#[derive(Debug, Clone)]
pub enum PluginEvent {
    StateChanged {
        plugin_id: String,
        status: PluginRunStatus,
        error: String,
        generation: u64,
    },
    CallResult {
        plugin_id: String,
        generation: u64,
        call_id: u64,
        context: String,
        result: Result<Value, PluginCallError>,
    },
    PromptRequested {
        plugin_id: String,
        generation: u64,
        request_id: u64,
        prompt: UiPrompt,
        responder: PluginPromptResponder,
    },
}

struct PendingCall {
    plugin_id: String,
    generation: u64,
    id: u64,
    #[allow(dead_code)]
    method: String,
    context: Option<String>,
    reply: Option<Sender<Result<Value, PluginCallError>>>,
    deadline: Option<Instant>,
}

struct PluginSlot {
    enabled: bool,
    status: PluginRunStatus,
    error: String,
    generation: u64,
    pid: Option<u32>,
    writer: Option<PluginWriter>,
    alive: Option<Arc<AtomicBool>>,
    retry_at: Option<Instant>,
    auto_restarts: u32,
    ready_at: Option<Instant>,
}

struct HubState {
    installed: BTreeMap<String, InstalledPlugin>,
    slots: BTreeMap<String, PluginSlot>,
    pending: BTreeMap<u64, PendingCall>,
    next_call_id: u64,
    next_generation: u64,
    events: VecDeque<PluginEvent>,
    commands: VecDeque<PluginCommand>,
    shutting_down: bool,
}

struct PluginHostInner {
    wakeup: HostWakeup,
    state: Mutex<HubState>,
}

/// Cloneable handle to the plugin hub shared by [`crate::host::HostService`]
/// and [`crate::runtime::AppRuntime`].
#[derive(Clone)]
pub struct PluginHost {
    inner: Arc<PluginHostInner>,
}

impl fmt::Debug for PluginHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PluginHost")
    }
}

impl PluginHost {
    /// Scans installed plugins and queues starts for enabled, valid plugins.
    #[must_use]
    pub fn new(config_dir: &Path, wakeup: HostWakeup) -> Self {
        let installed = scan_installed_plugins(config_dir);
        let registry = PluginStore::new(config_dir).registry();
        let mut installed_map = BTreeMap::new();
        let mut slots = BTreeMap::new();
        let mut commands = VecDeque::new();
        for plugin in installed {
            let enabled = registry.is_enabled(&plugin.id);
            let valid = plugin.manifest.is_some();
            let status = if valid {
                PluginRunStatus::Stopped
            } else {
                PluginRunStatus::Failed
            };
            let error = plugin.load_error.clone();
            let id = plugin.id.clone();
            if enabled && valid {
                commands.push_back(PluginCommand::Start {
                    id: id.clone(),
                    manual: false,
                });
            }
            slots.insert(
                id,
                PluginSlot {
                    enabled,
                    status,
                    error,
                    generation: 0,
                    pid: None,
                    writer: None,
                    alive: None,
                    retry_at: None,
                    auto_restarts: 0,
                    ready_at: None,
                },
            );
            installed_map.insert(plugin.id.clone(), plugin);
        }
        Self {
            inner: Arc::new(PluginHostInner {
                wakeup,
                state: Mutex::new(HubState {
                    installed: installed_map,
                    slots,
                    pending: BTreeMap::new(),
                    next_call_id: 1,
                    next_generation: 0,
                    events: VecDeque::new(),
                    commands,
                    shutting_down: false,
                }),
            }),
        }
    }

    fn notify(&self) {
        self.inner.wakeup.notify();
    }

    /// Queues a lifecycle command for the HostService pump.
    pub fn enqueue(&self, command: PluginCommand) {
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            if state.shutting_down {
                return;
            }
            state.commands.push_back(command);
        }
        self.notify();
    }

    /// Drains commands queued for the HostService.
    #[must_use]
    pub fn take_commands(&self) -> Vec<PluginCommand> {
        let Ok(mut state) = self.inner.state.lock() else {
            return Vec::new();
        };
        let commands = std::mem::take(&mut state.commands);
        commands.into_iter().collect()
    }

    /// Drains events waiting for the Host supervisor tick.
    #[must_use]
    pub fn take_events(&self) -> Vec<PluginEvent> {
        let Ok(mut state) = self.inner.state.lock() else {
            return Vec::new();
        };
        let events = std::mem::take(&mut state.events);
        events.into_iter().collect()
    }

    /// Whether the plugin is currently running (Welcome handshake complete).
    #[must_use]
    pub fn is_running(&self, plugin_id: &str) -> bool {
        let Ok(state) = self.inner.state.lock() else {
            return false;
        };
        state
            .slots
            .get(plugin_id)
            .is_some_and(|slot| slot.status == PluginRunStatus::Running)
    }

    /// Whether the installed manifest of `plugin_id` advertises `capability`
    /// at `version`. Does not require the plugin to be running.
    #[must_use]
    pub fn supports_capability(&self, plugin_id: &str, capability: &str, version: u32) -> bool {
        let Ok(state) = self.inner.state.lock() else {
            return false;
        };
        state
            .installed
            .get(plugin_id)
            .and_then(|plugin| plugin.manifest.as_ref())
            .is_some_and(|manifest| manifest.supports_capability(capability, version))
    }

    /// Current process generation of the plugin, if any.
    #[must_use]
    pub fn generation_of(&self, plugin_id: &str) -> Option<u64> {
        let Ok(state) = self.inner.state.lock() else {
            return None;
        };
        state
            .slots
            .get(plugin_id)
            .map(|slot| slot.generation)
            .filter(|generation| *generation != 0)
    }

    /// Updates the enabled flag and queues start/stop.
    pub fn set_enabled(&self, plugin_id: &str, enabled: bool) {
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            if state.shutting_down {
                return;
            }
            {
                let Some(slot) = state.slots.get_mut(plugin_id) else {
                    return;
                };
                slot.enabled = enabled;
                if !enabled {
                    slot.retry_at = None;
                    slot.auto_restarts = 0;
                }
            }
            let valid = state
                .installed
                .get(plugin_id)
                .is_some_and(|plugin| plugin.manifest.is_some());
            if enabled {
                if valid {
                    state.commands.push_back(PluginCommand::Start {
                        id: plugin_id.to_owned(),
                        manual: true,
                    });
                } else {
                    let error = state
                        .installed
                        .get(plugin_id)
                        .map(|plugin| plugin.load_error.clone())
                        .unwrap_or_else(|| "plugin manifest is invalid".to_owned());
                    state.events.push_back(PluginEvent::StateChanged {
                        plugin_id: plugin_id.to_owned(),
                        status: PluginRunStatus::Failed,
                        error,
                        generation: 0,
                    });
                }
            } else {
                state.commands.push_back(PluginCommand::Stop {
                    id: plugin_id.to_owned(),
                });
            }
        }
        self.notify();
    }

    /// Manual retry: queues a forced restart and resets the retry budget.
    pub fn retry(&self, plugin_id: &str) -> Result<(), String> {
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| "plugin host state is unavailable".to_owned())?;
        if state.shutting_down {
            return Err("host is shutting down".to_owned());
        }
        let Some(installed) = state.installed.get(plugin_id) else {
            return Err(format!("plugin `{plugin_id}` is not installed"));
        };
        if installed.manifest.is_none() {
            return Err(format!(
                "plugin `{plugin_id}` is invalid: {}",
                installed.load_error
            ));
        }
        let Some(slot) = state.slots.get(plugin_id) else {
            return Err(format!("plugin `{plugin_id}` is not registered"));
        };
        if !slot.enabled {
            return Err(format!("plugin `{plugin_id}` is disabled"));
        }
        if matches!(
            slot.status,
            PluginRunStatus::Running | PluginRunStatus::Starting
        ) {
            return Ok(());
        }
        state.commands.push_back(PluginCommand::Restart {
            id: plugin_id.to_owned(),
            manual: true,
        });
        drop(state);
        self.notify();
        Ok(())
    }

    /// Claims a start generation for `plugin_id`; `None` when it cannot start
    /// (disabled, invalid manifest, already starting/running or shutting down).
    pub fn begin_start(&self, plugin_id: &str, manual: bool) -> Option<PluginStartSpec> {
        let result;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return None;
            };
            if state.shutting_down {
                return None;
            }
            let installed = state.installed.get(plugin_id)?.clone();
            let manifest = installed.manifest.clone()?;
            let next_generation = state.next_generation.saturating_add(1);
            state.next_generation = next_generation;
            let slot = state.slots.get_mut(plugin_id)?;
            if !slot.enabled
                || matches!(
                    slot.status,
                    PluginRunStatus::Starting | PluginRunStatus::Running
                )
            {
                return None;
            }
            slot.generation = next_generation;
            slot.status = PluginRunStatus::Starting;
            slot.error.clear();
            slot.pid = None;
            slot.writer = None;
            slot.ready_at = None;
            slot.retry_at = None;
            slot.alive = Some(Arc::new(AtomicBool::new(true)));
            if manual {
                slot.auto_restarts = 0;
            }
            state.events.push_back(PluginEvent::StateChanged {
                plugin_id: plugin_id.to_owned(),
                status: PluginRunStatus::Starting,
                error: String::new(),
                generation: next_generation,
            });
            result = Some(PluginStartSpec {
                plugin_id: plugin_id.to_owned(),
                generation: next_generation,
                manifest,
                install_dir: installed.install_dir,
            });
        }
        self.notify();
        result
    }

    /// Records the spawned child pid; returns the alive flag shared with the
    /// connection thread.
    pub fn attach_process(
        &self,
        plugin_id: &str,
        generation: u64,
        pid: u32,
    ) -> Option<Arc<AtomicBool>> {
        let Ok(mut state) = self.inner.state.lock() else {
            return None;
        };
        let slot = state.slots.get_mut(plugin_id)?;
        if slot.generation != generation || slot.status != PluginRunStatus::Starting {
            return None;
        }
        slot.pid = Some(pid);
        slot.alive.clone()
    }

    /// Marks a spawn failure for the claimed generation.
    pub fn fail_start(&self, plugin_id: &str, generation: u64, error: impl Into<String>) {
        let error = error.into();
        let failed = self.fail_generation(plugin_id, generation, error);
        if failed {
            self.notify();
        }
    }

    /// Marks the connection as ready after Welcome and stores its writer.
    pub fn mark_ready(&self, plugin_id: &str, generation: u64, writer: PluginWriter) -> bool {
        let mut ok = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return false;
            };
            if let Some(slot) = state.slots.get_mut(plugin_id) {
                if slot.generation == generation && slot.status == PluginRunStatus::Starting {
                    slot.status = PluginRunStatus::Running;
                    slot.error.clear();
                    slot.writer = Some(writer);
                    slot.ready_at = Some(Instant::now());
                    ok = true;
                    state.events.push_back(PluginEvent::StateChanged {
                        plugin_id: plugin_id.to_owned(),
                        status: PluginRunStatus::Running,
                        error: String::new(),
                        generation,
                    });
                }
            }
        }
        if ok {
            self.notify();
        }
        ok
    }

    /// Marks the connection generation failed (EOF, protocol error, write
    /// failure, handshake failure) and fails its in-flight calls.
    pub fn fail_generation(&self, plugin_id: &str, generation: u64, error: String) -> bool {
        let Ok(mut state) = self.inner.state.lock() else {
            return false;
        };
        let failed = fail_generation_locked(&mut state, plugin_id, generation, error);
        drop(state);
        if failed {
            self.notify();
        }
        failed
    }

    /// Called by the HostService when a plugin child exited. `detail` is the
    /// exit status text.
    pub fn on_child_exited(&self, plugin_id: &str, pid: u32, detail: &str) {
        let mut failed = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            let generation = state.slots.get(plugin_id).and_then(|slot| {
                if slot.pid == Some(pid) {
                    if matches!(
                        slot.status,
                        PluginRunStatus::Starting | PluginRunStatus::Running
                    ) {
                        Some(slot.generation)
                    } else {
                        None
                    }
                } else {
                    None
                }
            });
            if let Some(generation) = generation {
                failed = fail_generation_locked(
                    &mut state,
                    plugin_id,
                    generation,
                    format!("plugin exited unexpectedly: {detail}"),
                );
            } else if let Some(slot) = state.slots.get_mut(plugin_id) {
                if slot.pid == Some(pid) {
                    slot.pid = None;
                }
            }
        }
        if failed {
            self.notify();
        }
    }

    /// Marks the plugin stopped (manual disable/restart/stop). Invalidates the
    /// current generation and fails pending calls.
    pub fn mark_stopped(&self, plugin_id: &str) {
        let mut changed = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            if let Some(slot) = state.slots.get_mut(plugin_id) {
                changed = slot.status != PluginRunStatus::Stopped
                    || slot.writer.is_some()
                    || slot.alive.is_some();
                slot.status = PluginRunStatus::Stopped;
                slot.generation = 0;
                slot.error.clear();
                slot.pid = None;
                if let Some(writer) = slot.writer.take() {
                    writer.close();
                }
                if let Some(alive) = slot.alive.take() {
                    alive.store(false, Ordering::SeqCst);
                }
                slot.ready_at = None;
                slot.retry_at = None;
            }
            let ids: Vec<u64> = state
                .pending
                .iter()
                .filter(|(_, pending)| pending.plugin_id == plugin_id)
                .map(|(id, _)| *id)
                .collect();
            for id in ids {
                if let Some(pending) = state.pending.remove(&id) {
                    deliver_pending_error(
                        &mut state,
                        pending,
                        PluginCallError::Disconnected("plugin was stopped".to_owned()),
                    );
                }
            }
            if changed {
                state.events.push_back(PluginEvent::StateChanged {
                    plugin_id: plugin_id.to_owned(),
                    status: PluginRunStatus::Stopped,
                    error: String::new(),
                    generation: 0,
                });
            }
        }
        if changed {
            self.notify();
        }
    }

    /// Host shutdown: cancels in-flight requests, closes connections and marks
    /// every plugin stopped. HostService kills the child processes.
    pub fn shutdown(&self) {
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            state.shutting_down = true;
            let pending_ids: Vec<u64> = state.pending.keys().copied().collect();
            for id in &pending_ids {
                if let Some(pending) = state.pending.get(id) {
                    if let Some(slot) = state.slots.get(&pending.plugin_id) {
                        if let Some(writer) = &slot.writer {
                            let _ = writer.send(PluginMessage::Cancel { id: *id });
                        }
                    }
                }
            }
            for id in pending_ids {
                if let Some(pending) = state.pending.remove(&id) {
                    deliver_pending_error(
                        &mut state,
                        pending,
                        PluginCallError::Disconnected("host is shutting down".to_owned()),
                    );
                }
            }
            let plugin_ids: Vec<String> = state.slots.keys().cloned().collect();
            for id in plugin_ids {
                if let Some(slot) = state.slots.get_mut(&id) {
                    slot.status = PluginRunStatus::Stopped;
                    slot.generation = 0;
                    slot.error.clear();
                    slot.pid = None;
                    slot.ready_at = None;
                    slot.retry_at = None;
                    if let Some(writer) = slot.writer.take() {
                        writer.close();
                    }
                    if let Some(alive) = slot.alive.take() {
                        alive.store(false, Ordering::SeqCst);
                    }
                }
                state.events.push_back(PluginEvent::StateChanged {
                    plugin_id: id,
                    status: PluginRunStatus::Stopped,
                    error: String::new(),
                    generation: 0,
                });
            }
        }
        self.notify();
    }

    /// Queues starts for plugins whose bounded auto-restart backoff elapsed.
    pub fn enqueue_due_restarts(&self) {
        let now = Instant::now();
        let mut queued = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            if state.shutting_down {
                return;
            }
            let due: Vec<String> = state
                .slots
                .iter()
                .filter(|(_, slot)| {
                    slot.enabled
                        && slot.status == PluginRunStatus::Failed
                        && slot.retry_at.is_some_and(|at| at <= now)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in due {
                if let Some(slot) = state.slots.get_mut(&id) {
                    slot.retry_at = None;
                }
                state
                    .commands
                    .push_back(PluginCommand::Start { id, manual: false });
                queued = true;
            }
        }
        if queued {
            self.notify();
        }
    }

    /// Fails pending calls whose deadline elapsed. Safe to call every tick.
    pub fn poll_timeouts(&self) {
        let now = Instant::now();
        let ids: Vec<u64> = {
            let Ok(state) = self.inner.state.lock() else {
                return;
            };
            state
                .pending
                .iter()
                .filter(|(_, pending)| pending.deadline.is_some_and(|deadline| deadline <= now))
                .map(|(id, _)| *id)
                .collect()
        };
        for id in ids {
            let _ = self.timeout_call(id, PluginCallError::Timeout);
        }
    }

    fn timeout_call(&self, call_id: u64, error: PluginCallError) -> bool {
        let mut writer = None;
        let mut delivered = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return false;
            };
            if let Some(pending) = state.pending.remove(&call_id) {
                if let Some(slot) = state.slots.get(&pending.plugin_id) {
                    writer = slot.writer.clone();
                }
                deliver_pending_error(&mut state, pending, error);
                delivered = true;
            }
        }
        if let Some(writer) = writer {
            let _ = writer.send(PluginMessage::Cancel { id: call_id });
        }
        if delivered {
            self.notify();
        }
        delivered
    }

    /// Cancels an in-flight Host -> plugin request (sends `Cancel` to the
    /// plugin and completes the caller with [`PluginCallError::Cancelled`]).
    pub fn cancel_call(&self, call_id: u64) -> bool {
        self.timeout_call(call_id, PluginCallError::Cancelled)
    }

    /// Starts an async Host -> plugin request. The result arrives as a
    /// [`PluginEvent::CallResult`] carrying `context`.
    pub fn call_async(
        &self,
        plugin_id: &str,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
        context: impl Into<String>,
    ) -> Result<PluginCallHandle, PluginCallError> {
        let context = context.into();
        let (call_id, generation, writer) = {
            let Ok(mut state) = self.inner.state.lock() else {
                return Err(PluginCallError::Unavailable(
                    "plugin host state is unavailable".to_owned(),
                ));
            };
            if state.shutting_down {
                return Err(PluginCallError::Unavailable(
                    "host is shutting down".to_owned(),
                ));
            }
            let Some(slot) = state.slots.get(plugin_id) else {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` is not installed"
                )));
            };
            if slot.status != PluginRunStatus::Running {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` is not running"
                )));
            }
            let Some(writer) = slot.writer.clone() else {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` has no active connection"
                )));
            };
            let generation = slot.generation;
            let call_id = state.next_call_id;
            state.next_call_id = state.next_call_id.saturating_add(1);
            let deadline = timeout.map(|duration| Instant::now() + duration);
            state.pending.insert(
                call_id,
                PendingCall {
                    plugin_id: plugin_id.to_owned(),
                    generation,
                    id: call_id,
                    method: method.to_owned(),
                    context: Some(context),
                    reply: None,
                    deadline,
                },
            );
            (call_id, generation, writer)
        };
        if !writer.send(PluginMessage::Request {
            id: call_id,
            method: method.to_owned(),
            params,
        }) {
            self.deliver_send_failure(call_id);
            return Err(PluginCallError::Disconnected(
                "plugin connection is closed".to_owned(),
            ));
        }
        Ok(PluginCallHandle {
            call_id,
            generation,
        })
    }

    fn deliver_send_failure(&self, call_id: u64) {
        let mut delivered = false;
        if let Ok(mut state) = self.inner.state.lock() {
            if let Some(pending) = state.pending.remove(&call_id) {
                deliver_pending_error(
                    &mut state,
                    pending,
                    PluginCallError::Disconnected("plugin connection is closed".to_owned()),
                );
                delivered = true;
            }
        }
        if delivered {
            self.notify();
        }
    }

    /// Blocking Host -> plugin request for background threads. NEVER call this
    /// from the Host main loop / UI thread.
    pub fn request_blocking(
        &self,
        plugin_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, PluginCallError> {
        let (call_id, writer, rx) = {
            let Ok(mut state) = self.inner.state.lock() else {
                return Err(PluginCallError::Unavailable(
                    "plugin host state is unavailable".to_owned(),
                ));
            };
            if state.shutting_down {
                return Err(PluginCallError::Unavailable(
                    "host is shutting down".to_owned(),
                ));
            }
            let Some(slot) = state.slots.get(plugin_id) else {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` is not installed"
                )));
            };
            if slot.status != PluginRunStatus::Running {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` is not running"
                )));
            }
            let Some(writer) = slot.writer.clone() else {
                return Err(PluginCallError::Unavailable(format!(
                    "plugin `{plugin_id}` has no active connection"
                )));
            };
            let generation = slot.generation;
            let call_id = state.next_call_id;
            state.next_call_id = state.next_call_id.saturating_add(1);
            let (tx, rx) = mpsc::channel();
            state.pending.insert(
                call_id,
                PendingCall {
                    plugin_id: plugin_id.to_owned(),
                    generation,
                    id: call_id,
                    method: method.to_owned(),
                    context: None,
                    reply: Some(tx),
                    deadline: Some(Instant::now() + timeout),
                },
            );
            (call_id, writer, rx)
        };
        if !writer.send(PluginMessage::Request {
            id: call_id,
            method: method.to_owned(),
            params,
        }) {
            if let Ok(mut state) = self.inner.state.lock() {
                state.pending.remove(&call_id);
            }
            return Err(PluginCallError::Disconnected(
                "plugin connection is closed".to_owned(),
            ));
        }
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                let _ = self.timeout_call(call_id, PluginCallError::Timeout);
                match rx.try_recv() {
                    Ok(result) => result,
                    Err(_) => Err(PluginCallError::Timeout),
                }
            }
            Err(RecvTimeoutError::Disconnected) => Err(PluginCallError::Disconnected(
                "plugin connection is closed".to_owned(),
            )),
        }
    }

    fn complete_response(
        &self,
        plugin_id: &str,
        generation: u64,
        id: u64,
        ok: bool,
        result: Value,
        error: Option<WireError>,
    ) {
        let outcome = if ok {
            Ok(result)
        } else {
            let (code, message) = match error {
                Some(error) => (error.code, error.message),
                None => (
                    String::new(),
                    "plugin returned an error response".to_owned(),
                ),
            };
            Err(PluginCallError::Plugin { code, message })
        };
        let mut delivered = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            let matches = state.pending.get(&id).is_some_and(|pending| {
                pending.plugin_id == plugin_id && pending.generation == generation
            });
            if matches {
                if let Some(pending) = state.pending.remove(&id) {
                    if let Some(reply) = pending.reply {
                        let _ = reply.send(outcome.clone());
                        delivered = true;
                    }
                    if let Some(context) = pending.context {
                        state.events.push_back(PluginEvent::CallResult {
                            plugin_id: plugin_id.to_owned(),
                            generation,
                            call_id: id,
                            context,
                            result: outcome,
                        });
                        delivered = true;
                    }
                }
            }
        }
        if delivered {
            self.notify();
        }
    }

    fn cancel_call_by_plugin(&self, plugin_id: &str, generation: u64, id: u64) {
        let mut delivered = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            let matches = state.pending.get(&id).is_some_and(|pending| {
                pending.plugin_id == plugin_id && pending.generation == generation
            });
            if matches {
                if let Some(pending) = state.pending.remove(&id) {
                    deliver_pending_error(&mut state, pending, PluginCallError::Cancelled);
                    delivered = true;
                }
            }
        }
        if delivered {
            self.notify();
        }
    }

    fn push_prompt_request(
        &self,
        plugin_id: String,
        generation: u64,
        request_id: u64,
        prompt: UiPrompt,
        responder: PluginPromptResponder,
    ) {
        let mut accepted = false;
        {
            let Ok(mut state) = self.inner.state.lock() else {
                return;
            };
            let current = state.slots.get(&plugin_id).is_some_and(|slot| {
                slot.generation == generation && slot.status == PluginRunStatus::Running
            });
            if current {
                state.events.push_back(PluginEvent::PromptRequested {
                    plugin_id,
                    generation,
                    request_id,
                    prompt,
                    responder: responder.clone(),
                });
                accepted = true;
            }
        }
        if accepted {
            self.notify();
        } else {
            let _ = responder.fail(ERROR_CODE_INTERNAL, "plugin is not running");
        }
    }
}

fn fail_generation_locked(
    state: &mut HubState,
    plugin_id: &str,
    generation: u64,
    error: String,
) -> bool {
    let mut failed = false;
    if let Some(slot) = state.slots.get_mut(plugin_id) {
        if slot.generation == generation
            && matches!(
                slot.status,
                PluginRunStatus::Starting | PluginRunStatus::Running
            )
        {
            slot.status = PluginRunStatus::Failed;
            slot.error = error.clone();
            if let Some(writer) = slot.writer.take() {
                writer.close();
            }
            if let Some(alive) = slot.alive.take() {
                alive.store(false, Ordering::SeqCst);
            }
            if slot
                .ready_at
                .take()
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(60))
            {
                slot.auto_restarts = 0;
            }
            let enabled = slot.enabled;
            let auto_restarts = slot.auto_restarts;
            slot.retry_at = None;
            if enabled && auto_restarts < MAX_AUTO_RESTARTS {
                slot.auto_restarts = auto_restarts + 1;
                let backoff = Duration::from_millis(500u64 << auto_restarts.min(6));
                slot.retry_at = Some(Instant::now() + backoff);
            }
            failed = true;
        }
    }
    if failed {
        // Fail in-flight calls first so runtime call-result handlers can map
        // their session attempts before the generic state transition arrives.
        let ids: Vec<u64> = state
            .pending
            .iter()
            .filter(|(_, pending)| {
                pending.plugin_id == plugin_id && pending.generation == generation
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(pending) = state.pending.remove(&id) {
                deliver_pending_error(state, pending, PluginCallError::Disconnected(error.clone()));
            }
        }
        state.events.push_back(PluginEvent::StateChanged {
            plugin_id: plugin_id.to_owned(),
            status: PluginRunStatus::Failed,
            error,
            generation,
        });
    }
    failed
}

fn deliver_pending_error(state: &mut HubState, pending: PendingCall, error: PluginCallError) {
    let plugin_id = pending.plugin_id;
    let generation = pending.generation;
    let call_id = pending.id;
    if let Some(reply) = pending.reply {
        let _ = reply.send(Err(error.clone()));
    }
    if let Some(context) = pending.context {
        state.events.push_back(PluginEvent::CallResult {
            plugin_id,
            generation,
            call_id,
            context,
            result: Err(error),
        });
    }
}

/// Directory holding installed plugin packages.
#[must_use]
pub fn installed_plugins_dir(config_dir: &Path) -> PathBuf {
    config_dir
        .join(yshell_config::PLUGINS_DIR_NAME)
        .join(INSTALLED_DIR_NAME)
}

/// Per-plugin data directory passed as `--gterm-plugin-data-dir`.
#[must_use]
pub fn plugin_data_dir(config_dir: &Path, plugin_id: &str) -> PathBuf {
    config_dir
        .join(yshell_config::PLUGINS_DIR_NAME)
        .join(DATA_DIR_NAME)
        .join(plugin_id)
}

/// Scans `{config_dir}/plugins/installed/<id>/plugin.json` and validates every
/// manifest with [`validate_manifest`]. Invalid plugins are still returned with
/// `manifest: None` and a human-readable `load_error` so the UI can show them.
#[must_use]
pub fn scan_installed_plugins(config_dir: &Path) -> Vec<InstalledPlugin> {
    let directory = installed_plugins_dir(config_dir);
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut plugins = Vec::new();
    for entry in entries.flatten() {
        let install_dir = entry.path();
        if !install_dir.is_dir() {
            continue;
        }
        let Some(dir_name) = install_dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let id = dir_name.to_owned();
        if !is_valid_plugin_id(&id) {
            continue;
        }
        let manifest_path = install_dir.join(MANIFEST_FILE_NAME);
        let loaded = read_and_validate_manifest(&manifest_path, &id);
        let (manifest, load_error) = match loaded {
            Ok(manifest) => (Some(manifest), String::new()),
            Err(error) => (None, error),
        };
        plugins.push(InstalledPlugin {
            id,
            install_dir,
            manifest,
            load_error,
        });
    }
    plugins.sort_by(|left, right| left.id.cmp(&right.id));
    plugins
}

fn read_and_validate_manifest(path: &Path, dir_id: &str) -> Result<PluginManifest, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("failed to read plugin.json: {error}"))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "plugin.json exceeds the {MAX_MANIFEST_BYTES}-byte limit"
        ));
    }
    let manifest: PluginManifest =
        serde_json::from_slice(&bytes).map_err(|error| format!("invalid plugin.json: {error}"))?;
    validate_manifest(&manifest).map_err(|error| format!("invalid plugin manifest: {error}"))?;
    if manifest.id != dir_id {
        return Err(format!(
            "manifest id `{}` does not match its install directory `{dir_id}`",
            manifest.id
        ));
    }
    Ok(manifest)
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| format!("failed to generate plugin token: {error}"))?;
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut token, "{byte:02x}");
    }
    Ok(token)
}

/// Spawns one plugin process bound to the freshly created loopback endpoint.
///
/// The plugin receives its own one-time token only through argv; stderr goes to
/// `{config_dir}/logs/plugins/<id>.log`, never into the protocol stream.
pub fn spawn_plugin_process(
    config_dir: &Path,
    manifest: &PluginManifest,
    install_dir: &Path,
    data_dir: &Path,
    endpoint: &str,
    token: &str,
) -> AppResult<Child> {
    let entry = install_dir.join(manifest.entry.replace('\\', "/"));
    if !entry.is_file() {
        return Err(AppError::new(format!(
            "plugin `{}` entry {} was not found",
            manifest.id,
            entry.display()
        )));
    }
    let _ = std::fs::create_dir_all(data_dir);
    let log_dir = config_dir.join("logs").join("plugins");
    let _ = std::fs::create_dir_all(&log_dir);
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join(format!("{}.log", manifest.id)))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut command = Command::new(&entry);
    for arg in &manifest.args {
        command.arg(arg);
    }
    command
        .arg("--gterm-plugin-endpoint")
        .arg(endpoint)
        .arg("--gterm-plugin-token")
        .arg(token)
        .arg("--gterm-plugin-dir")
        .arg(install_dir)
        .arg("--gterm-plugin-data-dir")
        .arg(data_dir)
        .current_dir(install_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    configure_child_spawn(&mut command);
    command.spawn().map_err(|error| {
        AppError::new(format!(
            "failed to spawn plugin `{}` at {}: {error}",
            manifest.id,
            entry.display()
        ))
    })
}

/// Binds the per-instance loopback endpoint and returns `(listener, address,
/// token)`.
pub fn bind_plugin_endpoint() -> AppResult<(TcpListener, String, String)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| AppError::new(format!("failed to bind plugin endpoint: {error}")))?;
    let address = listener
        .local_addr()
        .map_err(|error| AppError::new(format!("failed to read plugin endpoint address: {error}")))?
        .to_string();
    let token = random_token().map_err(AppError::new)?;
    Ok((listener, address, token))
}

/// Starts the per-plugin connection worker thread (accept, handshake, NDJSON
/// read loop). `alive` comes from [`PluginHost::attach_process`].
pub fn spawn_connection_worker(
    hub: PluginHost,
    listener: TcpListener,
    plugin_id: String,
    generation: u64,
    token: String,
    alive: Arc<AtomicBool>,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name(format!("plugin-{plugin_id}"))
        .spawn(move || {
            run_connection_worker(hub, listener, plugin_id, generation, token, alive);
        })
        .map(|_| ())
}

fn run_connection_worker(
    hub: PluginHost,
    listener: TcpListener,
    plugin_id: String,
    generation: u64,
    token: String,
    alive: Arc<AtomicBool>,
) {
    if listener.set_nonblocking(true).is_err() {
        hub.fail_generation(
            &plugin_id,
            generation,
            "failed to configure the plugin endpoint".to_owned(),
        );
        return;
    }
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let stream = loop {
        if !alive.load(Ordering::SeqCst) {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    hub.fail_generation(
                        &plugin_id,
                        generation,
                        "plugin did not connect before the handshake deadline".to_owned(),
                    );
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                hub.fail_generation(
                    &plugin_id,
                    generation,
                    format!("plugin endpoint accept failed: {error}"),
                );
                return;
            }
        }
    };
    drop(listener);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut writer_stream = match stream.try_clone() {
        Ok(clone) => clone,
        Err(error) => {
            hub.fail_generation(
                &plugin_id,
                generation,
                format!("failed to clone plugin connection: {error}"),
            );
            return;
        }
    };
    let mut reader = BufReader::new(stream);

    // --- Hello / Welcome handshake -----------------------------------------
    let hello_line = match read_ndjson_line(&mut reader) {
        Ok(Some(line)) => line,
        Ok(None) => {
            hub.fail_generation(
                &plugin_id,
                generation,
                "plugin closed the connection before hello".to_owned(),
            );
            return;
        }
        Err(error) => {
            hub.fail_generation(
                &plugin_id,
                generation,
                format!("plugin handshake read failed: {error}"),
            );
            return;
        }
    };
    let hello: PluginMessage = match serde_json::from_slice(&hello_line) {
        Ok(message) => message,
        Err(error) => {
            hub.fail_generation(
                &plugin_id,
                generation,
                format!("plugin hello was not valid JSON: {error}"),
            );
            return;
        }
    };
    let accepted = match &hello {
        PluginMessage::Hello {
            protocol,
            plugin_id: hello_id,
            token: hello_token,
        } => *protocol == PROTOCOL_VERSION && hello_id == &plugin_id && hello_token == &token,
        _ => false,
    };
    if !accepted {
        let _ = write_message_direct(
            &mut writer_stream,
            &PluginMessage::Refuse {
                reason: "handshake rejected: invalid plugin id, protocol, or token".to_owned(),
            },
        );
        let _ = writer_stream.shutdown(Shutdown::Both);
        hub.fail_generation(
            &plugin_id,
            generation,
            "plugin handshake was rejected (id, protocol, or token mismatch)".to_owned(),
        );
        return;
    }
    let _ = reader.get_ref().set_read_timeout(None);

    // --- Writer thread ------------------------------------------------------
    let (tx, rx) = mpsc::channel::<PluginMessage>();
    let writer = PluginWriter {
        tx,
        alive: alive.clone(),
    };
    let writer_alive = alive.clone();
    let writer_thread = std::thread::Builder::new()
        .name(format!("plugin-writer-{plugin_id}"))
        .spawn(move || writer_loop(writer_stream, rx, writer_alive));
    if let Err(error) = writer_thread {
        hub.fail_generation(
            &plugin_id,
            generation,
            format!("failed to start plugin writer thread: {error}"),
        );
        return;
    }
    if !writer.send(PluginMessage::Welcome {
        protocol: PROTOCOL_VERSION,
        plugin_id: plugin_id.clone(),
    }) {
        hub.fail_generation(
            &plugin_id,
            generation,
            "plugin connection closed before welcome".to_owned(),
        );
        writer.close();
        return;
    }
    if !hub.mark_ready(&plugin_id, generation, writer.clone()) {
        writer.close();
        return;
    }

    // --- Frame read loop ----------------------------------------------------
    loop {
        match read_ndjson_line(&mut reader) {
            Ok(Some(line)) => {
                let message: PluginMessage = match serde_json::from_slice(&line) {
                    Ok(message) => message,
                    Err(error) => {
                        hub.fail_generation(
                            &plugin_id,
                            generation,
                            format!("plugin sent an invalid JSON frame: {error}"),
                        );
                        break;
                    }
                };
                match message {
                    PluginMessage::Response {
                        id,
                        ok,
                        result,
                        error,
                    } => {
                        hub.complete_response(&plugin_id, generation, id, ok, result, error);
                    }
                    PluginMessage::Request { id, method, params } => {
                        if method == METHOD_UI_REQUEST {
                            match serde_json::from_value::<UiPrompt>(params) {
                                Ok(prompt) => match prompt.validate() {
                                    Ok(()) => {
                                        let responder = PluginPromptResponder {
                                            plugin_id: plugin_id.clone(),
                                            generation,
                                            request_id: id,
                                            writer: writer.clone(),
                                        };
                                        hub.push_prompt_request(
                                            plugin_id.clone(),
                                            generation,
                                            id,
                                            prompt,
                                            responder,
                                        );
                                    }
                                    Err(error) => {
                                        let _ = writer.send(PluginMessage::Response {
                                            id,
                                            ok: false,
                                            result: Value::Null,
                                            error: Some(WireError {
                                                code: ERROR_CODE_INVALID_PARAMS.to_owned(),
                                                message: error,
                                            }),
                                        });
                                    }
                                },
                                Err(error) => {
                                    let _ = writer.send(PluginMessage::Response {
                                        id,
                                        ok: false,
                                        result: Value::Null,
                                        error: Some(WireError {
                                            code: ERROR_CODE_INVALID_PARAMS.to_owned(),
                                            message: format!(
                                                "ui.request params are invalid: {error}"
                                            ),
                                        }),
                                    });
                                }
                            }
                        } else {
                            let _ = writer.send(PluginMessage::Response {
                                id,
                                ok: false,
                                result: Value::Null,
                                error: Some(WireError {
                                    code: ERROR_CODE_UNSUPPORTED_METHOD.to_owned(),
                                    message: format!("unsupported host method `{method}`"),
                                }),
                            });
                        }
                    }
                    PluginMessage::Cancel { id } => {
                        hub.cancel_call_by_plugin(&plugin_id, generation, id);
                    }
                    PluginMessage::Refuse { reason } => {
                        hub.fail_generation(
                            &plugin_id,
                            generation,
                            format!("plugin refused: {reason}"),
                        );
                        break;
                    }
                    _ => {
                        hub.fail_generation(
                            &plugin_id,
                            generation,
                            "plugin sent an unexpected handshake message".to_owned(),
                        );
                        break;
                    }
                }
            }
            Ok(None) => {
                hub.fail_generation(
                    &plugin_id,
                    generation,
                    "plugin connection closed".to_owned(),
                );
                break;
            }
            Err(error) => {
                hub.fail_generation(
                    &plugin_id,
                    generation,
                    format!("plugin protocol error: {error}"),
                );
                break;
            }
        }
    }
    writer.close();
}

fn writer_loop(mut stream: TcpStream, rx: Receiver<PluginMessage>, alive: Arc<AtomicBool>) {
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(message) => {
                let Ok(frame) = encode_frame(&message) else {
                    break;
                };
                if stream.write_all(&frame).is_err() || stream.flush().is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if !alive.load(Ordering::SeqCst) {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn encode_frame(message: &PluginMessage) -> io::Result<Vec<u8>> {
    let mut text = serde_json::to_string(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    if text.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin frame exceeds the size limit".to_owned(),
        ));
    }
    text.push('\n');
    Ok(text.into_bytes())
}

fn write_message_direct(stream: &mut TcpStream, message: &PluginMessage) -> io::Result<()> {
    let frame = encode_frame(message)?;
    stream.write_all(&frame)?;
    stream.flush()
}

/// Reads one NDJSON line bounded by [`MAX_FRAME_BYTES`].
fn read_ndjson_line(reader: &mut BufReader<TcpStream>) -> io::Result<Option<Vec<u8>>> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let (newline, consume) = {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                if line.is_empty() {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "plugin stream ended in the middle of a frame",
                ));
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let take = newline.unwrap_or(available.len());
            if line.len().saturating_add(take) > MAX_FRAME_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("NDJSON frame exceeds the {MAX_FRAME_BYTES}-byte limit"),
                ));
            }
            line.extend_from_slice(&available[..take]);
            (newline, if newline.is_some() { take + 1 } else { take })
        };
        if consume > 0 {
            reader.consume(consume);
        }
        if newline.is_some() {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some(line));
        }
    }
}

// ---------------------------------------------------------------------------
// Capability RPC wrappers (call from a background thread, never the Host loop)
// ---------------------------------------------------------------------------

/// Converts a `proxy.open` result into the Host SSH proxy configuration.
pub fn proxy_config_from_endpoint(endpoint: &ProxyEndpoint) -> Result<ProxyConfig, String> {
    endpoint.validate_basic()?;
    let address = format!("{}:{}", endpoint.host, endpoint.port);
    match endpoint.protocol.as_str() {
        PROXY_PROTOCOL_SOCKS5 => Ok(ProxyConfig::Socks5 {
            address,
            username: endpoint.username.clone(),
            password: endpoint.password.clone(),
            resolve_dns_by_proxy: true,
        }),
        PROXY_PROTOCOL_HTTP_CONNECT => Ok(ProxyConfig::HttpConnect {
            address,
            username: endpoint.username.clone(),
            password: endpoint.password.clone(),
        }),
        other => Err(format!("unsupported proxy protocol `{other}`")),
    }
}

/// Parses and validates a `key.list` result. Shared by the blocking helper and
/// the runtime's async key catalog refresh.
pub fn parse_key_list_result(value: Value) -> Result<Vec<SignerKeyInfo>, PluginCallError> {
    let keys: Vec<SignerKeyInfo> = serde_json::from_value(value).map_err(|error| {
        PluginCallError::Protocol(format!("invalid key.list response: {error}"))
    })?;
    for key in &keys {
        if key.id.trim().is_empty() || key.algorithm.trim().is_empty() {
            return Err(PluginCallError::Protocol(
                "key.list returned a key without an id or algorithm".to_owned(),
            ));
        }
    }
    Ok(keys)
}

impl PluginHost {
    /// `key.list` (blocking; background threads only).
    pub fn key_list(
        &self,
        plugin_id: &str,
        timeout: Duration,
    ) -> Result<Vec<SignerKeyInfo>, PluginCallError> {
        let value = self.request_blocking(plugin_id, METHOD_KEY_LIST, Value::Null, timeout)?;
        parse_key_list_result(value)
    }

    /// `key.sign` (blocking; background threads only).
    pub fn key_sign(
        &self,
        plugin_id: &str,
        request: &SignRequest,
        timeout: Duration,
    ) -> Result<SignResponse, PluginCallError> {
        request.validate_basic().map_err(|error| {
            PluginCallError::Invalid(format!("key.sign request is invalid: {error}"))
        })?;
        let params = serde_json::to_value(request).map_err(|error| {
            PluginCallError::Invalid(format!("key.sign request is invalid: {error}"))
        })?;
        let value = self.request_blocking(plugin_id, METHOD_KEY_SIGN, params, timeout)?;
        let response: SignResponse = serde_json::from_value(value).map_err(|error| {
            PluginCallError::Protocol(format!("invalid key.sign response: {error}"))
        })?;
        if response.signature_base64.trim().is_empty() {
            return Err(PluginCallError::Protocol(
                "key.sign returned an empty signature".to_owned(),
            ));
        }
        Ok(response)
    }

    /// Alias for [`Self::key_sign`] used by the signer bridge.
    pub fn sign_with_plugin(
        &self,
        plugin_id: &str,
        request: &SignRequest,
        timeout: Duration,
    ) -> Result<SignResponse, PluginCallError> {
        self.key_sign(plugin_id, request, timeout)
    }

    /// `proxy.open` (blocking; background threads only).
    pub fn proxy_open(
        &self,
        plugin_id: &str,
        request: &ProxyOpenRequest,
        timeout: Duration,
    ) -> Result<ProxyEndpoint, PluginCallError> {
        request.validate_basic().map_err(|error| {
            PluginCallError::Invalid(format!("proxy.open request is invalid: {error}"))
        })?;
        let params = serde_json::to_value(request).map_err(|error| {
            PluginCallError::Invalid(format!("proxy.open request is invalid: {error}"))
        })?;
        let value = self.request_blocking(plugin_id, METHOD_PROXY_OPEN, params, timeout)?;
        let endpoint: ProxyEndpoint = serde_json::from_value(value).map_err(|error| {
            PluginCallError::Protocol(format!("invalid proxy.open response: {error}"))
        })?;
        endpoint.validate_basic().map_err(|error| {
            PluginCallError::Protocol(format!("proxy.open response is invalid: {error}"))
        })?;
        Ok(endpoint)
    }

    /// `proxy.close` (blocking; background threads only).
    pub fn proxy_close(
        &self,
        plugin_id: &str,
        request: &ProxyCloseRequest,
        timeout: Duration,
    ) -> Result<(), PluginCallError> {
        let params = serde_json::to_value(request).map_err(|error| {
            PluginCallError::Invalid(format!("proxy.close request is invalid: {error}"))
        })?;
        let _ = self.request_blocking(plugin_id, METHOD_PROXY_CLOSE, params, timeout)?;
        Ok(())
    }

    /// `panel.describe` (blocking; background threads only).
    pub fn panel_describe(
        &self,
        plugin_id: &str,
        timeout: Duration,
    ) -> Result<Vec<PanelContribution>, PluginCallError> {
        let value =
            self.request_blocking(plugin_id, METHOD_PANEL_DESCRIBE, Value::Null, timeout)?;
        let panels: Vec<PanelContribution> = serde_json::from_value(value).map_err(|error| {
            PluginCallError::Protocol(format!("invalid panel.describe response: {error}"))
        })?;
        for panel in &panels {
            if panel.id.trim().is_empty() || panel.title.trim().is_empty() {
                return Err(PluginCallError::Protocol(
                    "panel.describe returned a panel without an id or title".to_owned(),
                ));
            }
        }
        Ok(panels)
    }

    /// `panel.open` (blocking; background threads only).
    pub fn panel_open(
        &self,
        plugin_id: &str,
        request: &PanelOpenRequest,
        timeout: Duration,
    ) -> Result<UiPrompt, PluginCallError> {
        if request.panel_id.trim().is_empty() {
            return Err(PluginCallError::Invalid(
                "panel.open request requires a panel_id".to_owned(),
            ));
        }
        let params = serde_json::to_value(request).map_err(|error| {
            PluginCallError::Invalid(format!("panel.open request is invalid: {error}"))
        })?;
        let value = self.request_blocking(plugin_id, METHOD_PANEL_OPEN, params, timeout)?;
        let prompt: UiPrompt = serde_json::from_value(value).map_err(|error| {
            PluginCallError::Protocol(format!("invalid panel.open response: {error}"))
        })?;
        prompt.validate().map_err(PluginCallError::Protocol)?;
        Ok(prompt)
    }

    /// `panel.action` (blocking; background threads only).
    pub fn panel_action(
        &self,
        plugin_id: &str,
        request: &PanelActionRequest,
        timeout: Duration,
    ) -> Result<UiPrompt, PluginCallError> {
        if request.panel_id.trim().is_empty() || request.action.trim().is_empty() {
            return Err(PluginCallError::Invalid(
                "panel.action request requires panel_id and action".to_owned(),
            ));
        }
        let params = serde_json::to_value(request).map_err(|error| {
            PluginCallError::Invalid(format!("panel.action request is invalid: {error}"))
        })?;
        let value = self.request_blocking(plugin_id, METHOD_PANEL_ACTION, params, timeout)?;
        let prompt: UiPrompt = serde_json::from_value(value).map_err(|error| {
            PluginCallError::Protocol(format!("invalid panel.action response: {error}"))
        })?;
        prompt.validate().map_err(PluginCallError::Protocol)?;
        Ok(prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ndjson_reader_bounds_frame_size() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let address = listener.local_addr().expect("addr");
        let writer = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).expect("connect");
            let _ = stream.write_all(b"{\"type\":\"hello\"}\n");
            let _ = stream.flush();
            let _ = stream.write_all(&vec![b'a'; MAX_FRAME_BYTES + 16]);
            let _ = stream.flush();
        });
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream);
        let line = read_ndjson_line(&mut reader)
            .expect("first frame")
            .expect("some frame");
        assert_eq!(line, b"{\"type\":\"hello\"}");
        assert!(read_ndjson_line(&mut reader).is_err());
        writer.join().expect("join");
    }

    #[test]
    fn proxy_endpoint_maps_to_socks5_config() {
        let endpoint = ProxyEndpoint {
            host: "127.0.0.1".to_owned(),
            port: 1080,
            username: None,
            password: None,
            protocol: PROXY_PROTOCOL_SOCKS5.to_owned(),
        };
        let config = proxy_config_from_endpoint(&endpoint).expect("config");
        match config {
            ProxyConfig::Socks5 { address, .. } => assert_eq!(address, "127.0.0.1:1080"),
            other => panic!("expected socks5, got {other:?}"),
        }
        let bad = ProxyEndpoint {
            protocol: "ftp".to_owned(),
            ..endpoint
        };
        assert!(proxy_config_from_endpoint(&bad).is_err());
    }

    #[test]
    fn manifest_scan_returns_invalid_card_input() {
        let temp = tempfile::TempDir::new().expect("temp");
        let dir = installed_plugins_dir(temp.path()).join("demo");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join(MANIFEST_FILE_NAME),
            json!({
                "manifest_version": 1,
                "id": "other",
                "name": "Demo",
                "version": "1.0.0",
                "entry": "demo.exe",
                "protocol": 1
            })
            .to_string(),
        )
        .expect("write");
        let plugins = scan_installed_plugins(temp.path());
        assert_eq!(plugins.len(), 1);
        assert!(plugins[0].manifest.is_none());
        assert!(!plugins[0].load_error.is_empty());
    }
}

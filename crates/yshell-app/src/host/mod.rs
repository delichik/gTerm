//! Host process facade (D38).
//!
//! See [`docs/prototypes/process-architecture.md`].

pub mod api;
pub mod bridge;
mod dialog_dispatch;
pub mod ensure;
pub mod job;
pub mod liveness;
pub mod lock;
pub mod plugins;
pub mod roles;
pub mod runtime_client;
pub mod runtime_dispatch;
pub mod service;
pub mod session_ipc;
pub mod shell_inbox;
pub mod shell_ipc;
pub mod shell_jobs;
pub mod spawn;
pub mod tray;

#[allow(unused_imports)]
pub use api::{HostCommand, HostEvent, ProcessRole};
pub use bridge::try_notify_existing_instance;
#[allow(unused_imports)] // used by ensure_host_process; re-export for tests / tooling
pub use ensure::spawn_host;
pub use ensure::{connect_shell_client, connect_shell_client_attached, ensure_host_process};
#[allow(unused_imports)] // re-exported for callers / future IPC wiring
pub use liveness::{current_pid, force_terminate_pid, process_is_alive, terminate_pid};
pub use plugins::{
    plugin_data_dir, proxy_config_from_endpoint, scan_installed_plugins, PluginCallError,
    PluginCallHandle, PluginCommand, PluginEvent, PluginHost, PluginPromptResponder,
    PluginRunStatus, PluginWriter,
};
pub use roles::{
    role_exe, role_exe_name, run_host_headless, run_mcp_daemon, run_session_worker, McpDaemonArgs,
    SessionWorkerArgs,
};
pub use runtime_client::{AppRuntimeClient, RemoteRuntimeClient};
pub use service::HostService;
pub use shell_inbox::{ShellCommand, ShellInbox};
#[allow(unused_imports)]
pub use spawn::spawn_mcp_daemon;

/// Lightweight condvar signal used to wake inbox / Host supervisor loops immediately on push.
#[derive(Debug, Clone, Default)]
pub struct HostWakeup(std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

impl HostWakeup {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn notify(&self) {
        let (lock, cvar) = &*self.0;
        if let Ok(mut pending) = lock.lock() {
            *pending = true;
            cvar.notify_all();
        }
    }

    pub fn wait_timeout(&self, timeout: std::time::Duration) {
        let (lock, cvar) = &*self.0;
        let Ok(mut pending) = lock.lock() else {
            return;
        };
        if !*pending {
            match cvar.wait_timeout(pending, timeout) {
                Ok((guard, _)) => pending = guard,
                Err(_) => return,
            }
        }
        *pending = false;
    }
}

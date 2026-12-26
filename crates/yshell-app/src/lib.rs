//! YShell application library shared by role binaries.
//!
//! Role processes (`gterm`, `gterm-ui-gpui`, `gterm-session-worker`,
//! `gterm-mcp-daemon`) are thin `src/bin/*` stubs that call into this crate.
//! `gterm` is the Host entry; each role has its own small entry module.
//!
//! The legacy Slint Shell (`gterm-ui`) has been removed from the build: its
//! sources (`bootstrap`, `dialog_windows`, `remote_dialogs`,
//! `remote_dialog_wire`, `remote_shell`, `win_chrome`, `windows`,
//! `role_shell` and `src/bin/gterm-ui.rs`) are still on disk for reference,
//! but they are not declared as modules, not compiled, not shipped and not
//! launched. The default build (Host, SessionWorker, MCP daemon and the GPUI
//! Shell) has no Slint dependency.

// The split-process scaffold still exposes internal modules so role stubs and
// integration tests can reach them; narrowing this surface is tracked as
// follow-up work rather than blocking the process-architecture delivery.
#![allow(private_interfaces)]

pub mod app_state;
pub mod cli;
pub mod connect_jobs;
pub mod dialog_events;
pub mod error;
pub mod host;
pub mod launcher;
pub mod local_fs;
pub mod logging_setup;
pub mod mcp_server;
pub mod role_mcp;
pub mod role_worker;
pub mod runtime;
pub mod session_runtime;
pub mod sftp_jobs;
pub mod sftp_view;

pub use error::{AppError, AppResult};
pub use launcher::run;
pub use role_mcp::run as run_mcp_daemon_role;
pub use role_worker::run as run_session_worker_role;

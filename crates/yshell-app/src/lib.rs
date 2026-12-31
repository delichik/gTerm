//! YShell application library shared by role binaries.
//!
//! Role processes (`gterm`, `gterm-ui`, `gterm-session-worker`,
//! `gterm-mcp-daemon`) are thin binary targets that call into this crate.
//! `gterm` is the Host entry; each role has its own small entry module.
//!
//! The legacy Slint source tree and its `yshell-app` modules have been
//! removed. The official UI is the GPUI `gterm-ui` binary; the default build
//! (Host, UI, SessionWorker, MCP daemon) has no Slint dependency.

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

//! Lightweight blocking client for the existing yshell Host Shell IPC.
//!
//! This crate is the GPUI Shell's replacement for the transport half of
//! `yshell_app::host::shell_ipc::HostShellClient`. It reuses the **existing**
//! protocol unchanged — the Host process is unmodified:
//!
//! 1. the Host publishes `{config_dir}/host-bridge.json`
//!    (`host`, `port`, `token`, `generation`);
//! 2. the Shell opens a loopback TCP connection and writes `token\nshell\n`;
//! 3. both sides exchange one JSON object per line (NDJSON):
//!    `ShellToHost::Attach` → `HostToShell::Attached`, then `HostTick`,
//!    `GetProjection`, `GetTerminalSnapshot`, `UiCall`, one-way
//!    `SetWindowCount` / `Heartbeat` / `Detach`.
//!
//! It does **not** depend on `yshell-app`, Slint, GPUI, or an async runtime;
//! its only dependencies are `serde`, `serde_json`, and `yshell-terminal` (for
//! the snapshot color/font types already used on the wire).
//!
//! # Quick start (from a GPUI shell's I/O worker)
//!
//! ```no_run
//! use std::path::Path;
//! use std::sync::Arc;
//! use std::time::Duration;
//! use yshell_gpui_host::HostShellClient;
//!
//! # fn run(config_dir: &Path) -> Result<(), yshell_gpui_host::HostClientError> {
//! let client = Arc::new(HostShellClient::connect_when_ready(config_dir, Duration::from_secs(15))?);
//! client.attach(1)?;
//! client.ui_call_null("register_window", serde_json::json!([0u64]))?;
//! client.ui_call_null("focus_window", serde_json::json!([0u64]))?;
//! client.set_window_count(1)?;
//! loop {
//!     let tick = client.host_tick()?;
//!     if client.take_open_window() {
//!         // open another GPUI window and publish the new count
//!     }
//!     if tick.shutdown {
//!         break;
//!     }
//!     if tick.dirty {
//!         let _projection = client.get_projection(0)?;
//!         let _snapshot = client.get_terminal_snapshot(0, false)?;
//!     }
//! }
//! client.set_window_count(0)?;
//! client.detach()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Thread model (important)
//!
//! Every method except [`HostShellClient::shutdown`], [`HostShellClient::is_closed`],
//! [`HostShellClient::take_open_window`] and [`HostShellClient::config_dir`] blocks.
//! They are safe to call from any non-UI thread; calls are serialized by an
//! internal mutex and the single Host connection is processed serially by the
//! Host, so there is no request pipelining. Do **not** call them on the GPUI
//! UI thread: `attach` may wait 10 s, `ui_call` up to 60 s, `host_tick` up to
//! 5 s, projections/snapshots up to 15 s, and the one-way sends may have to
//! redial + re-attach after a Host restart. Instead run one I/O worker owning
//! an `Arc<HostShellClient>`, and send results to the UI via a channel /
//! `cx.spawn` foreground task. See `README.md` for the exact tick/reconnect
//! semantics the Slint Shell relies on.
//!
//! # No new protocol
//!
//! [`wire::ShellToHost`] and [`wire::HostToShell`] are field-for-field mirrors
//! of `yshell_app::host::shell_ipc` (the crate copies the mirror rather than
//! depending on `yshell-app`, which links Slint and the SSH/SFTP backend). The
//! tests drive a real loopback TCP socket fixture speaking that exact wire
//! format; no fake SSH/SFTP backend is involved.

pub mod client;
pub mod error;
pub mod wire;

pub use client::{AttachedHost, HostShellClient, HostTick, Timeouts};
pub use error::HostClientError;
pub use wire::{
    BridgeInfo, HostToShell, ShellToHost, WireFontSelection, WirePrimaryFont, WireSelection,
    WireTerminalAppearance, WireTerminalCell, WireTerminalPalette, WireTerminalSnapshot,
    HOST_BRIDGE_FILE_NAME,
};

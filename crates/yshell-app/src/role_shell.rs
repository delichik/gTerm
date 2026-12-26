//! Legacy Slint Shell entry (`gterm-ui`), kept buildable for development.
//!
//! The current release ships and launches only the GPUI Shell
//! (`gterm-ui-gpui`); `gterm-ui` is no longer packaged and the Host never
//! starts it as a fallback. When run manually in a dev build it attaches to
//! the already-running Host (`--attach`); `--shell` is still accepted for
//! compatibility (ensure a Host, then attach).
//!
//! The old `YSHELL_TEST_INPROCESS_HOST=1` escape hatch — which ran the legacy
//! in-process Host facade inside this Slint-only binary — has been removed; it
//! was a debug-only Slint path that bypassed the product architecture and had
//! no GPUI equivalent.

use crate::cli::{self, CliCommand};
use crate::error::AppResult;
use crate::host;

pub fn run() -> AppResult<()> {
    let invocation = cli::parse_for_role(host::ProcessRole::Shell)?;
    if let Some(result) =
        cli::handle_metadata_command(&invocation.command, invocation.config_dir.clone())
    {
        return result;
    }
    match invocation.command {
        CliCommand::AttachShell => {
            let config_dir = cli::resolve_config_dir(invocation.config_dir)?;
            crate::remote_shell::run_remote_shell(config_dir)
        }
        CliCommand::Shell => {
            let config_dir = cli::resolve_config_dir(invocation.config_dir.clone())?;
            if host::try_notify_existing_instance(&config_dir)? {
                return Ok(());
            }
            host::ensure_host_process(&config_dir)?;
            crate::remote_shell::run_remote_shell(config_dir)
        }
        other => Err(crate::error::AppError::new(format!(
            "gterm-ui cannot run: {other:?}"
        ))),
    }
}

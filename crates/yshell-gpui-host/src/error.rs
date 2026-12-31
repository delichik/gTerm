//! Errors from the blocking Host Shell IPC client.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Failure of a [`crate::HostShellClient`] operation.
///
/// Transport failures (bridge file, TCP, decode, timeout) are normally retried
/// once by the client with a fresh dial + `Attach`, exactly like the existing
/// Slint Shell client. Only the final failure is returned here.
#[derive(Debug)]
pub enum HostClientError {
    /// `shutdown()`/`detach()` was called; a closed client never redials.
    Closed,
    /// The internal state lock was poisoned by a panicking caller.
    LockPoisoned,
    /// A timeout passed to `connect_with_timeouts` was zero.
    InvalidTimeouts,
    /// `host-bridge.json` was missing, unreadable, or not valid JSON.
    BridgeFile { path: PathBuf, source: io::Error },
    /// The Host closed the connection while a reply was expected.
    Disconnected,
    /// Socket I/O failed (connect, handshake, write, or read).
    Io {
        context: &'static str,
        source: io::Error,
    },
    /// No reply arrived within the operation's timeout.
    Timeout {
        operation: &'static str,
        timeout: Duration,
    },
    /// A reply line could not be decoded as a `HostToShell` message.
    Decode {
        operation: &'static str,
        message: String,
    },
    /// The Host replied with a message that does not fit the request.
    Protocol(String),
    /// The Host rejected the request or a UI call (`Err` / `ok: false`).
    /// The connection is still usable; this is not a transport failure.
    Remote(String),
}

impl HostClientError {
    /// `true` for the terminal [`HostClientError::Closed`] state.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }

    /// `true` when the Host could not be reached or did not answer in time.
    /// Useful for a Shell that gives up after a few consecutive failures.
    #[must_use]
    pub fn is_transport(&self) -> bool {
        matches!(
            self,
            Self::BridgeFile { .. }
                | Self::Disconnected
                | Self::Io { .. }
                | Self::Timeout { .. }
                | Self::Decode { .. }
        )
    }

    /// `true` when the Host answered with an error (`Err` / `ok: false`).
    #[must_use]
    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    /// `true` for a timeout / EOF / socket error, i.e. the connection was
    /// dropped and the next call would redial and re-attach (if not closed).
    #[must_use]
    pub fn is_retriable(&self) -> bool {
        self.is_transport() || matches!(self, Self::LockPoisoned)
    }
}

impl fmt::Display for HostClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => formatter.write_str("shell ipc client is closed"),
            Self::LockPoisoned => formatter.write_str("shell ipc state lock poisoned"),
            Self::InvalidTimeouts => formatter.write_str("shell ipc timeouts must all be non-zero"),
            Self::BridgeFile { path, source } => {
                write!(
                    formatter,
                    "failed to read host bridge file {}: {source}",
                    path.display()
                )
            }
            Self::Disconnected => formatter.write_str("host shell ipc closed"),
            Self::Io { context, source } => {
                write!(formatter, "host shell ipc {context}: {source}")
            }
            Self::Timeout { operation, timeout } => write!(
                formatter,
                "host shell ipc timed out waiting for {operation} after {timeout:?}"
            ),
            Self::Decode { operation, message } => {
                write!(formatter, "shell ipc decode ({operation}): {message}")
            }
            Self::Protocol(message) => formatter.write_str(message),
            Self::Remote(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for HostClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::BridgeFile { source, .. } | Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

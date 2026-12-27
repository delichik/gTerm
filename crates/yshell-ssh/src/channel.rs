//! SSH channel and interactive shell session abstractions.

use std::fmt::Debug;

use crate::{pty::PtySize, SshResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    Shell,
    Sftp,
    DirectTcpIp,
}

/// Object-safe boundary for an interactive shell session used by the app runtime.
///
/// `Send` so connect jobs can open the shell on a worker thread and hand it back
/// to the UI thread without freezing the handshake on the event loop.
pub trait ShellSession: Debug + Send {
    /// Returns the kind of channel behind this session.
    fn kind(&self) -> ChannelKind {
        ChannelKind::Shell
    }

    /// Returns true when the session is still connected.
    fn is_connected(&self) -> bool;

    /// Polls currently available output bytes from the session.
    fn poll_output(&mut self) -> SshResult<Vec<u8>>;

    /// Takes locally echoed bytes that were generated from user input.
    ///
    /// Local echo is a display-only side channel: it must not be mixed into
    /// [`Self::poll_output`] because that stream represents data actually
    /// received from the remote host or device (RX HEX, transcript output,
    /// output activity). Defaults to no local echo.
    fn take_local_echo(&mut self) -> Vec<u8> {
        Vec::new()
    }

    /// Writes terminal input bytes into the session.
    fn write_input(&mut self, bytes: &[u8]) -> SshResult<()>;

    /// Write bytes without terminal newline translation or local echo. Used by
    /// protocol-specific auxiliary senders such as serial HEX send.
    fn write_raw_input(&mut self, _bytes: &[u8]) -> SshResult<()> {
        Err(crate::error::SshError::new(
            crate::error::SshErrorKind::Unsupported,
            "this session does not support raw writes",
        ))
    }

    /// Resizes the remote PTY.
    fn resize_pty(&mut self, size: PtySize) -> SshResult<()>;

    /// Disconnects the channel.
    fn disconnect(&mut self) -> SshResult<()>;

    /// Optional diagnostic reason explaining why the session disconnected or failed.
    fn disconnect_reason(&self) -> Option<String> {
        None
    }

    /// Waits briefly for any asynchronous reader loop to drain final output
    /// and exit metadata after the backing process exits.
    fn wait_for_exit_drain(&self, _timeout: std::time::Duration) {}

    /// Serial control line: DTR. Backends that have no serial control lines
    /// reject this explicitly instead of silently pretending it succeeded.
    fn set_dtr(&mut self, _enabled: bool) -> SshResult<()> {
        Err(crate::error::SshError::new(
            crate::error::SshErrorKind::Unsupported,
            "this session does not have a DTR control line",
        ))
    }

    /// Serial control line: RTS.
    fn set_rts(&mut self, _enabled: bool) -> SshResult<()> {
        Err(crate::error::SshError::new(
            crate::error::SshErrorKind::Unsupported,
            "this session does not have an RTS control line",
        ))
    }

    /// Send a serial BREAK condition for a short, bounded interval.
    fn send_break(&mut self) -> SshResult<()> {
        Err(crate::error::SshError::new(
            crate::error::SshErrorKind::Unsupported,
            "this session does not support sending BREAK",
        ))
    }
}

#[cfg(test)]
mod tests {
    use crate::{pty::PtySize, SshErrorKind, SshResult};

    use super::ShellSession;

    #[derive(Debug)]
    struct DefaultRawSession;

    impl ShellSession for DefaultRawSession {
        fn is_connected(&self) -> bool {
            true
        }

        fn poll_output(&mut self) -> SshResult<Vec<u8>> {
            Ok(Vec::new())
        }

        fn write_input(&mut self, _bytes: &[u8]) -> SshResult<()> {
            Ok(())
        }

        fn resize_pty(&mut self, _size: PtySize) -> SshResult<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> SshResult<()> {
            Ok(())
        }
    }

    #[test]
    fn raw_write_defaults_to_unsupported_for_non_serial_sessions() {
        let mut session = DefaultRawSession;
        assert!(session.write_input(b"abc").is_ok());
        let error = session
            .write_raw_input(b"abc")
            .expect_err("sessions without an explicit raw path must reject it");
        assert_eq!(error.kind, SshErrorKind::Unsupported);
        assert_eq!(error.message, "this session does not support raw writes");
    }
}

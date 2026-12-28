//! Per-request context handed to [`crate::PluginHandler`] methods.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

use yshell_plugin_wire::{PluginMessage, UiAnswer, UiPrompt, METHOD_UI_REQUEST};

use crate::error::PluginError;
use crate::runtime::Shared;

/// Outcome delivered by the SDK's reader thread to a waiting UI request.
pub(crate) enum UiOutcome {
    Answer(UiAnswer),
    Cancelled,
    Error(PluginError),
    Disconnected(String),
}

/// Context for one Host to plugin request.
///
/// Besides the request's id, method, and the plugin id announced in `hello`,
/// it lets the handler ask the user for input with
/// [`RequestContext::ui_request`] and observe cooperative cancellation
/// through [`RequestContext::is_cancelled`].
pub struct RequestContext {
    shared: Arc<Shared>,
    plugin_id: String,
    request_id: u64,
    method: String,
    cancelled: Arc<AtomicBool>,
}

impl RequestContext {
    pub(crate) fn new(
        shared: Arc<Shared>,
        plugin_id: String,
        request_id: u64,
        method: String,
        cancelled: Arc<AtomicBool>,
    ) -> Self {
        Self {
            shared,
            plugin_id,
            request_id,
            method,
            cancelled,
        }
    }

    /// The Host's request id this context belongs to.
    #[must_use]
    pub fn request_id(&self) -> u64 {
        self.request_id
    }

    /// The plugin id announced in the `hello` message.
    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// The Host to plugin method being handled, such as `session.choose`.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Whether the Host sent `cancel` for this request.
    ///
    /// Cancellation is best effort: the flag may turn true at any time and
    /// the Host may stop waiting for the response once it has sent `cancel`.
    /// Long-running handlers should check it between work units.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Whether the connection to the Host is still open.
    ///
    /// A closed connection makes further [`RequestContext::ui_request`] calls
    /// fail immediately.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.shared.is_connected()
    }

    /// Sends a `ui.request` to the Host and blocks until the user answers.
    ///
    /// The returned [`UiAnswer`] is the user's answer; inspect
    /// [`UiAnswer::action`] (for example against `ANSWER_ACTION_CANCEL`)
    /// before treating it as a confirmation. The SDK keeps reading the Host
    /// connection on its reader thread while this call blocks, so `response`
    /// and `cancel` frames are handled even though the handler thread waits.
    ///
    /// # Errors
    ///
    /// - `cancelled` when the Host cancels the enclosing request while this
    ///   call is waiting;
    /// - `internal` when the connection closes or fails, or the Host returns
    ///   something that is not a valid [`UiAnswer`];
    /// - the Host's own error code and message when it answers with
    ///   `ok = false`;
    /// - `invalid_params` when `prompt` fails [`UiPrompt::validate`].
    pub fn ui_request(&mut self, prompt: UiPrompt) -> Result<UiAnswer, PluginError> {
        self.ui_request_inner(prompt, None)
    }

    /// Like [`RequestContext::ui_request`], but gives up after `timeout`.
    ///
    /// A timeout returns an error with [`crate::ERROR_CODE_TIMEOUT`]. A late
    /// `response` from the Host for this prompt is ignored.
    pub fn ui_request_with_timeout(
        &mut self,
        prompt: UiPrompt,
        timeout: Duration,
    ) -> Result<UiAnswer, PluginError> {
        self.ui_request_inner(prompt, Some(timeout))
    }

    fn ui_request_inner(
        &mut self,
        prompt: UiPrompt,
        timeout: Option<Duration>,
    ) -> Result<UiAnswer, PluginError> {
        if self.is_cancelled() {
            return Err(PluginError::cancelled(
                "the request was cancelled by the host",
            ));
        }
        prompt.validate().map_err(|error| {
            PluginError::invalid_params(format!("ui prompt is invalid: {error}"))
        })?;
        let params = serde_json::to_value(&prompt).map_err(|error| {
            PluginError::internal(format!("failed to encode the ui prompt: {error}"))
        })?;
        let (ui_id, receiver) = self
            .shared
            .begin_ui_request(self.request_id, &self.cancelled)?;
        let _guard = UiWaitGuard {
            shared: &self.shared,
            host_request_id: self.request_id,
            ui_id,
        };
        let message = PluginMessage::Request {
            id: ui_id,
            method: METHOD_UI_REQUEST.to_owned(),
            params,
        };
        if let Err(error) = self.shared.send(&message) {
            return Err(match self.shared.close_reason() {
                Some(reason) => {
                    PluginError::internal(format!("the host connection is closed: {reason}"))
                }
                None => PluginError::internal(format!(
                    "failed to send the ui request to the host: {error}"
                )),
            });
        }
        let outcome = match timeout {
            Some(limit) => receiver.recv_timeout(limit).map_err(|error| match error {
                RecvTimeoutError::Timeout => PluginError::timeout(format!(
                    "timed out after {} ms waiting for the user's answer",
                    limit.as_millis()
                )),
                RecvTimeoutError::Disconnected => PluginError::internal(
                    "the host connection closed while waiting for the user's answer",
                ),
            })?,
            None => receiver.recv().map_err(|_| {
                PluginError::internal(
                    "the host connection closed while waiting for the user's answer",
                )
            })?,
        };
        match outcome {
            UiOutcome::Answer(answer) => Ok(answer),
            UiOutcome::Cancelled => Err(PluginError::cancelled(
                "the request was cancelled by the host",
            )),
            UiOutcome::Error(error) => Err(error),
            UiOutcome::Disconnected(reason) => Err(PluginError::internal(format!(
                "the host connection closed while waiting for the user's answer: {reason}"
            ))),
        }
    }
}

/// Removes this UI waiter from the shared routing table on every exit path.
struct UiWaitGuard<'a> {
    shared: &'a Shared,
    host_request_id: u64,
    ui_id: u64,
}

impl Drop for UiWaitGuard<'_> {
    fn drop(&mut self) {
        self.shared.forget_ui(self.host_request_id, self.ui_id);
    }
}

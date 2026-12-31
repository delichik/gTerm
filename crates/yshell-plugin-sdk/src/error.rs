//! Plugin-side error type returned by handlers and request context helpers.

use std::fmt;

use yshell_plugin_wire::{
    WireError, ERROR_CODE_CANCELLED, ERROR_CODE_INTERNAL, ERROR_CODE_INVALID_PARAMS,
    ERROR_CODE_INVALID_REQUEST, ERROR_CODE_PERMISSION_DENIED, ERROR_CODE_UNSUPPORTED_METHOD,
};

/// Error code for a `ui.request` wait that exceeded its timeout.
///
/// The wire protocol has no dedicated timeout code. The Host treats unknown
/// codes as ordinary plugin errors and shows [`PluginError::message`].
pub const ERROR_CODE_TIMEOUT: &str = "timeout";

/// A plugin-side error that is sent to the Host as a [`WireError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginError {
    /// Stable machine-readable error code, such as `unsupported_method`.
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
}

impl PluginError {
    /// Creates an error with any `code` and `message`.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The plugin does not implement the requested method
    /// (`unsupported_method`).
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_UNSUPPORTED_METHOD, message)
    }

    /// Request parameters are missing, malformed, or invalid (`invalid_params`).
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_INVALID_PARAMS, message)
    }

    /// The request itself is malformed (`invalid_request`).
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_INVALID_REQUEST, message)
    }

    /// The Host did not grant the capability or permission (`permission_denied`).
    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_PERMISSION_DENIED, message)
    }

    /// The operator cancelled the work (`cancelled`).
    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_CANCELLED, message)
    }

    /// A bounded wait elapsed (`timeout`, an SDK extension).
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_TIMEOUT, message)
    }

    /// Unexpected plugin-side failure (`internal`).
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ERROR_CODE_INTERNAL, message)
    }

    /// Whether the error carries the `cancelled` code.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.code == ERROR_CODE_CANCELLED
    }

    /// Converts the error into the wire payload of a failed response.
    #[must_use]
    pub fn to_wire(&self) -> WireError {
        WireError {
            code: self.code.clone(),
            message: self.message.clone(),
        }
    }

    /// Consumes the error into the wire payload of a failed response.
    #[must_use]
    pub fn into_wire(self) -> WireError {
        WireError {
            code: self.code,
            message: self.message,
        }
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(formatter, "{}", self.code)
        } else {
            write!(formatter, "{}: {}", self.code, self.message)
        }
    }
}

impl std::error::Error for PluginError {}

impl From<PluginError> for WireError {
    fn from(error: PluginError) -> Self {
        error.into_wire()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_use_the_protocol_error_codes() {
        assert_eq!(
            PluginError::unsupported("x").code,
            ERROR_CODE_UNSUPPORTED_METHOD
        );
        assert_eq!(
            PluginError::invalid_params("x").code,
            ERROR_CODE_INVALID_PARAMS
        );
        assert_eq!(
            PluginError::invalid_request("x").code,
            ERROR_CODE_INVALID_REQUEST
        );
        assert_eq!(
            PluginError::permission_denied("x").code,
            ERROR_CODE_PERMISSION_DENIED
        );
        assert_eq!(PluginError::internal("x").code, ERROR_CODE_INTERNAL);
        assert_eq!(PluginError::new("custom", "x").code, "custom");
    }

    #[test]
    fn cancellation_and_timeout_are_distinct() {
        let cancelled = PluginError::cancelled("stopped");
        assert_eq!(cancelled.code, ERROR_CODE_CANCELLED);
        assert!(cancelled.is_cancelled());

        let timed_out = PluginError::timeout("too slow");
        assert_eq!(timed_out.code, ERROR_CODE_TIMEOUT);
        assert!(!timed_out.is_cancelled());
        assert_ne!(timed_out.code, cancelled.code);
    }

    #[test]
    fn errors_convert_to_wire_payloads() {
        let error = PluginError::invalid_params("missing host");
        assert_eq!(
            error.to_wire(),
            WireError {
                code: ERROR_CODE_INVALID_PARAMS.to_owned(),
                message: "missing host".to_owned(),
            }
        );
        let display = error.to_string();
        assert!(display.contains(ERROR_CODE_INVALID_PARAMS), "{display}");
        assert!(display.contains("missing host"), "{display}");
        assert_eq!(
            WireError::from(error),
            WireError {
                code: ERROR_CODE_INVALID_PARAMS.to_owned(),
                message: "missing host".to_owned(),
            }
        );
    }
}

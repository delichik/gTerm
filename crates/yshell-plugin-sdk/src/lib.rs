//! Rust SDK for yshell plugins (protocol version 1).
//!
//! The Host launches a plugin binary, passes it a loopback endpoint and a
//! one-time token on the command line, and speaks NDJSON over TCP. This crate
//! hides that plumbing:
//!
//! - [`LaunchArgs`] parses the `--gterm-plugin-*` flags and loads `plugin.json`.
//! - [`run`] connects, performs the `hello` / `welcome` handshake, and serves
//!   Host requests with a [`PluginHandler`].
//! - [`PluginHandler`] has one method per Host call (`session.choose`,
//!   `session.resolve`, `key.list`, `key.sign`, `proxy.open`, `proxy.close`,
//!   `panel.describe`, `panel.open`, `panel.action`, plus the Host's
//!   `settings.apply`). Unimplemented methods return `unsupported_method`.
//! - [`RequestContext`] lets a handler ask the user for input with
//!   [`RequestContext::ui_request`] and observe cooperative cancellation.
//!
//! # Minimal plugin
//!
//! ```text
//! use yshell_plugin_sdk::{
//!     run, HandlerResult, PluginError, PluginHandler, RequestContext, SessionChoice,
//!     SESSION_PROTOCOL_SSH,
//! };
//!
//! struct Plugin;
//!
//! impl PluginHandler for Plugin {
//!     fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
//!         // demo_prompt() builds a UiPrompt; see examples/plugin-session-demo.
//!         let answer = ctx.ui_request(demo_prompt())?;
//!         if answer.action != "confirm" {
//!             return Err(PluginError::cancelled("cancelled by the user"));
//!         }
//!         Ok(SessionChoice {
//!             protocol: SESSION_PROTOCOL_SSH.to_owned(),
//!             title: "Demo".to_owned(),
//!             selection: "demo".to_owned(),
//!         })
//!     }
//! }
//!
//! fn main() {
//!     if let Err(error) = run(Plugin) {
//!         eprintln!("demo: {error}");
//!         std::process::exit(1);
//!     }
//! }
//! ```
//!
//! See `examples/plugin-session-demo` in the yshell repository for a complete,
//! runnable `session.provider` and `panel.provider` implementation.

mod args;
mod context;
mod error;
mod handler;
mod runtime;

pub use args::LaunchArgs;
pub use context::RequestContext;
pub use error::{PluginError, ERROR_CODE_TIMEOUT};
pub use handler::{HandlerResult, PluginHandler};
pub use runtime::{run_with_args, UI_REQUEST_ID_BASE};
pub use yshell_plugin_wire as wire;
pub use yshell_plugin_wire::{
    PanelActionRequest, PanelContribution, PanelOpenRequest, PluginManifest, PluginMessage,
    ProvidedConnection, ProxyCloseRequest, ProxyEndpoint, ProxyOpenRequest, ResolveSessionRequest,
    SessionChoice, SignRequest, SignResponse, SignerKeyInfo, UiAnswer, UiField, UiOption, UiPrompt,
    WireError, ANSWER_ACTION_CANCEL, ANSWER_ACTION_CONFIRM, ANSWER_ACTION_SECONDARY,
    CAPABILITY_KEY_PROVIDER, CAPABILITY_PANEL_PROVIDER, CAPABILITY_PROXY_PROVIDER,
    CAPABILITY_SESSION_PROVIDER, CAPABILITY_VERSION, ERROR_CODE_CANCELLED, ERROR_CODE_INTERNAL,
    ERROR_CODE_INVALID_PARAMS, ERROR_CODE_INVALID_REQUEST, ERROR_CODE_PERMISSION_DENIED,
    ERROR_CODE_UNSUPPORTED_METHOD, FIELD_KIND_CHOICE, FIELD_KIND_NUMBER, FIELD_KIND_SECRET,
    FIELD_KIND_TEXT, FIELD_KIND_TOGGLE, MANIFEST_VERSION, MAX_FRAME_BYTES, METHOD_KEY_LIST,
    METHOD_KEY_SIGN, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE, METHOD_PANEL_OPEN,
    METHOD_PROXY_CLOSE, METHOD_PROXY_OPEN, METHOD_SESSION_CHOOSE, METHOD_SESSION_RESOLVE,
    METHOD_UI_REQUEST, PROTOCOL_VERSION, SESSION_PROTOCOL_SERIAL, SESSION_PROTOCOL_SSH,
    SESSION_PROTOCOL_TELNET, TELNET_LOCAL_ECHO_AUTO,
};

/// Host to plugin method that delivers resolved plugin settings.
///
/// The Host sends `params = {"settings": {key: text}}`; this method name is
/// not part of `yshell-plugin-wire`'s protocol constants, so the SDK defines
/// it here.
pub const METHOD_SETTINGS_APPLY: &str = "settings.apply";

/// Name of the `params` field carrying the settings map in `settings.apply`.
pub const SETTINGS_PARAMS_FIELD: &str = "settings";

/// Runs `handler` as a yshell plugin process.
///
/// Parses the Host launch arguments from the environment
/// ([`LaunchArgs::from_env`]), reads and validates `plugin.json`, connects to
/// the loopback Host endpoint, sends `hello`, waits for `welcome`, and then
/// serves requests until the connection ends.
///
/// Returns a human-readable error for invalid launch arguments, an unreadable
/// or invalid manifest, connection or handshake failures (including a
/// `refuse`, a wrong protocol version or plugin id, and EOF), invalid JSON or
/// framing, and any disconnect (including a normal Host-side close). The SDK
/// itself never panics on malformed input; panics inside a handler are not
/// caught.
pub fn run<H: PluginHandler>(handler: H) -> Result<(), String> {
    let args = LaunchArgs::from_env()?;
    run_with_args(&args, handler)
}

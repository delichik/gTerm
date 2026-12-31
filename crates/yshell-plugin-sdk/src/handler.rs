//! The [`PluginHandler`] trait and dispatch of Host requests onto its methods.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use yshell_plugin_wire::{
    PanelActionRequest, PanelContribution, PanelOpenRequest, ProvidedConnection, ProxyCloseRequest,
    ProxyEndpoint, ProxyOpenRequest, ResolveSessionRequest, SessionChoice, SignRequest,
    SignResponse, SignerKeyInfo, UiPrompt, ERROR_CODE_INVALID_PARAMS, METHOD_KEY_LIST,
    METHOD_KEY_SIGN, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE, METHOD_PANEL_OPEN,
    METHOD_PROXY_CLOSE, METHOD_PROXY_OPEN, METHOD_SESSION_CHOOSE, METHOD_SESSION_RESOLVE,
};

use crate::context::RequestContext;
use crate::error::PluginError;
use crate::{METHOD_SETTINGS_APPLY, SETTINGS_PARAMS_FIELD};

/// Result type returned by every [`PluginHandler`] method.
pub type HandlerResult<T> = Result<T, PluginError>;

/// A plugin's request handler.
///
/// Every method has a default implementation that returns an
/// `unsupported_method` error, so a plugin only implements the calls its
/// manifest advertises. Methods may block (for example on
/// [`RequestContext::ui_request`]): the SDK keeps reading the Host connection
/// on its own thread, so a waiting handler cannot deadlock the protocol and
/// the Host can still cancel the request.
///
/// The SDK calls handler methods one at a time on the thread that called
/// [`crate::run`]. Requests the Host sends meanwhile stay queued until the
/// current method returns.
pub trait PluginHandler {
    /// `session.choose`: choose the session to connect to, usually by asking
    /// the user through [`RequestContext::ui_request`].
    fn session_choose(&mut self, _ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_SESSION_CHOOSE}`"
        )))
    }

    /// `session.resolve`: turn a selection returned by `session.choose` into
    /// connection details.
    fn session_resolve(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &ResolveSessionRequest,
    ) -> HandlerResult<ProvidedConnection> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_SESSION_RESOLVE}`"
        )))
    }

    /// `key.list`: list the signing keys the plugin offers.
    fn key_list(&mut self, _ctx: &mut RequestContext) -> HandlerResult<Vec<SignerKeyInfo>> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_KEY_LIST}`"
        )))
    }

    /// `key.sign`: sign data with one of the plugin's keys.
    fn key_sign(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &SignRequest,
    ) -> HandlerResult<SignResponse> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_KEY_SIGN}`"
        )))
    }

    /// `proxy.open`: open a proxy tunnel for the Host.
    fn proxy_open(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &ProxyOpenRequest,
    ) -> HandlerResult<ProxyEndpoint> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_PROXY_OPEN}`"
        )))
    }

    /// `proxy.close`: close a proxy tunnel previously opened with the same
    /// `request_id`.
    fn proxy_close(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &ProxyCloseRequest,
    ) -> HandlerResult<()> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_PROXY_CLOSE}`"
        )))
    }

    /// `panel.describe`: list the panels the plugin contributes.
    fn panel_describe(
        &mut self,
        _ctx: &mut RequestContext,
    ) -> HandlerResult<Vec<PanelContribution>> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_PANEL_DESCRIBE}`"
        )))
    }

    /// `panel.open`: return the prompt describing a panel's content.
    fn panel_open(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &PanelOpenRequest,
    ) -> HandlerResult<UiPrompt> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_PANEL_OPEN}`"
        )))
    }

    /// `panel.action`: handle an action on a panel and return its updated
    /// content.
    fn panel_action(
        &mut self,
        _ctx: &mut RequestContext,
        _request: &PanelActionRequest,
    ) -> HandlerResult<UiPrompt> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_PANEL_ACTION}`"
        )))
    }

    /// `settings.apply`: replace the plugin's current settings with the map
    /// resolved by the Host.
    ///
    /// The wire params are `{"settings":{key:text}}`; the SDK unwraps the
    /// `settings` object before calling this method. Values of `secret`
    /// settings arrive as plaintext; do not log them.
    fn settings_apply(
        &mut self,
        _ctx: &mut RequestContext,
        _settings: BTreeMap<String, String>,
    ) -> HandlerResult<()> {
        Err(PluginError::unsupported(format!(
            "this plugin does not implement `{METHOD_SETTINGS_APPLY}`"
        )))
    }
}

pub(crate) fn dispatch<H: PluginHandler>(
    handler: &mut H,
    ctx: &mut RequestContext,
    method: &str,
    params: Value,
) -> HandlerResult<Value> {
    match method {
        METHOD_SESSION_CHOOSE => {
            let choice = handler.session_choose(ctx)?;
            choice.validate_basic().map_err(|error| {
                PluginError::internal(format!(
                    "invalid result for `{METHOD_SESSION_CHOOSE}`: {error}"
                ))
            })?;
            encode(method, &choice)
        }
        METHOD_SESSION_RESOLVE => {
            let request: ResolveSessionRequest = parse_params(method, params)?;
            request.validate_basic().map_err(|error| {
                PluginError::invalid_params(format!("invalid params for `{method}`: {error}"))
            })?;
            let connection = handler.session_resolve(ctx, &request)?;
            connection.validate_basic().map_err(|error| {
                PluginError::internal(format!(
                    "invalid result for `{METHOD_SESSION_RESOLVE}`: {error}"
                ))
            })?;
            encode(method, &connection)
        }
        METHOD_KEY_LIST => {
            let keys = handler.key_list(ctx)?;
            encode(method, &keys)
        }
        METHOD_KEY_SIGN => {
            let request: SignRequest = parse_params(method, params)?;
            request.validate_basic().map_err(|error| {
                PluginError::invalid_params(format!("invalid params for `{method}`: {error}"))
            })?;
            let response = handler.key_sign(ctx, &request)?;
            encode(method, &response)
        }
        METHOD_PROXY_OPEN => {
            let request: ProxyOpenRequest = parse_params(method, params)?;
            request.validate_basic().map_err(|error| {
                PluginError::invalid_params(format!("invalid params for `{method}`: {error}"))
            })?;
            let endpoint = handler.proxy_open(ctx, &request)?;
            endpoint.validate_basic().map_err(|error| {
                PluginError::internal(format!("invalid result for `{METHOD_PROXY_OPEN}`: {error}"))
            })?;
            encode(method, &endpoint)
        }
        METHOD_PROXY_CLOSE => {
            let request: ProxyCloseRequest = parse_params(method, params)?;
            if request.request_id.trim().is_empty() {
                return Err(PluginError::invalid_params(format!(
                    "invalid params for `{method}`: request_id must not be empty"
                )));
            }
            handler.proxy_close(ctx, &request)?;
            Ok(Value::Null)
        }
        METHOD_PANEL_DESCRIBE => {
            let panels = handler.panel_describe(ctx)?;
            encode(method, &panels)
        }
        METHOD_PANEL_OPEN => {
            let request: PanelOpenRequest = parse_params(method, params)?;
            if request.panel_id.trim().is_empty() {
                return Err(PluginError::invalid_params(format!(
                    "invalid params for `{method}`: panel_id must not be empty"
                )));
            }
            let prompt = handler.panel_open(ctx, &request)?;
            validate_panel_prompt(method, &prompt)?;
            encode(method, &prompt)
        }
        METHOD_PANEL_ACTION => {
            let request: PanelActionRequest = parse_params(method, params)?;
            if request.panel_id.trim().is_empty() || request.action.trim().is_empty() {
                return Err(PluginError::invalid_params(format!(
                    "invalid params for `{method}`: panel_id and action must not be empty"
                )));
            }
            let prompt = handler.panel_action(ctx, &request)?;
            validate_panel_prompt(method, &prompt)?;
            encode(method, &prompt)
        }
        METHOD_SETTINGS_APPLY => {
            let settings = parse_settings_params(method, params)?;
            handler.settings_apply(ctx, settings)?;
            Ok(Value::Null)
        }
        other => Err(PluginError::unsupported(format!(
            "unsupported method `{other}`"
        ))),
    }
}

fn parse_params<T: DeserializeOwned>(method: &str, params: Value) -> HandlerResult<T> {
    serde_json::from_value(params).map_err(|error| {
        PluginError::invalid_params(format!("invalid params for `{method}`: {error}"))
    })
}

fn parse_settings_params(method: &str, params: Value) -> HandlerResult<BTreeMap<String, String>> {
    let Value::Object(mut object) = params else {
        return Err(PluginError::invalid_params(format!(
            "invalid params for `{method}`: expected an object with a `{SETTINGS_PARAMS_FIELD}` field"
        )));
    };
    let Some(settings) = object.remove(SETTINGS_PARAMS_FIELD) else {
        return Err(PluginError::invalid_params(format!(
            "invalid params for `{method}`: missing `{SETTINGS_PARAMS_FIELD}`"
        )));
    };
    serde_json::from_value(settings).map_err(|error| {
        PluginError::new(
            ERROR_CODE_INVALID_PARAMS,
            format!(
                "invalid params for `{method}`: `{SETTINGS_PARAMS_FIELD}` must be an object of string values: {error}"
            ),
        )
    })
}

fn encode<T: Serialize>(method: &str, value: &T) -> HandlerResult<Value> {
    serde_json::to_value(value).map_err(|error| {
        PluginError::internal(format!("failed to encode `{method}` result: {error}"))
    })
}

fn validate_panel_prompt(method: &str, prompt: &UiPrompt) -> HandlerResult<()> {
    prompt
        .validate()
        .map_err(|error| PluginError::internal(format!("invalid result for `{method}`: {error}")))
}

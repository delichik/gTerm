//! Integration tests that drive the SDK against a mock Host over loopback TCP.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{json, Value};
use yshell_plugin_sdk::{
    run_with_args, HandlerResult, LaunchArgs, PanelActionRequest, PanelContribution,
    PanelOpenRequest, PluginError, PluginHandler, PluginMessage, RequestContext, SessionChoice,
    UiAnswer, UiField, UiPrompt, ANSWER_ACTION_CONFIRM, ERROR_CODE_CANCELLED,
    ERROR_CODE_INVALID_PARAMS, ERROR_CODE_TIMEOUT, ERROR_CODE_UNSUPPORTED_METHOD, FIELD_KIND_TEXT,
    METHOD_KEY_LIST, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE, METHOD_PANEL_OPEN,
    METHOD_SESSION_CHOOSE, METHOD_SESSION_RESOLVE, METHOD_SETTINGS_APPLY, METHOD_UI_REQUEST,
    PROTOCOL_VERSION, SESSION_PROTOCOL_SSH, UI_REQUEST_ID_BASE,
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn demo_manifest() -> Value {
    json!({
        "manifest_version": 1,
        "id": "demo",
        "name": "SDK Test Plugin",
        "version": "0.1.0",
        "description": "test plugin",
        "protocol": 1,
        "entry": "demo-binary",
        "args": [],
        "capabilities": [
            {"id": "session.provider", "version": 1},
            {"id": "panel.provider", "version": 1}
        ],
        "permissions": [],
        "settings": []
    })
}

fn choose_prompt() -> UiPrompt {
    UiPrompt {
        title: "Connect".to_owned(),
        body: "Pick a host".to_owned(),
        fields: vec![UiField {
            id: "host".to_owned(),
            label: "Host".to_owned(),
            kind: FIELD_KIND_TEXT.to_owned(),
            placeholder: Some("example.com".to_owned()),
            ..UiField::default()
        }],
        ..UiPrompt::default()
    }
}

/// Per-test scratch directory under Cargo's target tmp dir.
struct TestPluginDir {
    root: PathBuf,
}

impl TestPluginDir {
    fn new(name: &str, manifest: &Value) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("plugin-sdk-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        let install_dir = root.join("demo");
        std::fs::create_dir_all(&install_dir).expect("create plugin install dir");
        std::fs::write(install_dir.join("plugin.json"), manifest.to_string())
            .expect("write plugin.json");
        Self { root }
    }

    fn install_dir(&self) -> PathBuf {
        self.root.join("demo")
    }

    fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }
}

impl Drop for TestPluginDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn launch_args(dir: &TestPluginDir, endpoint: &str) -> LaunchArgs {
    let plugin_dir = dir.install_dir().to_string_lossy().into_owned();
    let data_dir = dir.data_dir().to_string_lossy().into_owned();
    LaunchArgs::parse([
        "--gterm-plugin-endpoint",
        endpoint,
        "--gterm-plugin-token",
        TOKEN,
        "--gterm-plugin-dir",
        plugin_dir.as_str(),
        "--gterm-plugin-data-dir",
        data_dir.as_str(),
    ])
    .expect("launch arguments parse")
}

/// The Host end of one plugin connection.
struct MockHost {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl MockHost {
    fn new(stream: TcpStream) -> Self {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set host read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("set host write timeout");
        let writer = stream.try_clone().expect("clone host stream");
        Self {
            reader: BufReader::new(stream),
            writer,
        }
    }

    fn read(&mut self) -> PluginMessage {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => panic!("plugin closed the connection while the host expected a frame"),
            Ok(_) => serde_json::from_str(&line).expect("plugin frame is valid JSON"),
            Err(error) => panic!("failed to read a plugin frame: {error}"),
        }
    }

    fn send(&mut self, message: &PluginMessage) {
        let mut text = serde_json::to_string(message).expect("encode host message");
        text.push('\n');
        self.writer
            .write_all(text.as_bytes())
            .expect("write host frame");
        self.writer.flush().expect("flush host frame");
    }

    fn send_raw(&mut self, text: &str) {
        self.writer
            .write_all(text.as_bytes())
            .expect("write raw text");
        self.writer.flush().expect("flush raw text");
    }

    fn close(&mut self) {
        let _ = self.writer.shutdown(Shutdown::Both);
    }
}

fn start_plugin<H>(
    name: &str,
    handler: H,
) -> (MockHost, TestPluginDir, JoinHandle<Result<(), String>>)
where
    H: PluginHandler + Send + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback listener");
    let endpoint = listener.local_addr().expect("listener address").to_string();
    let dir = TestPluginDir::new(name, &demo_manifest());
    let args = launch_args(&dir, &endpoint);
    let plugin = std::thread::spawn(move || run_with_args(&args, handler));
    let (stream, _) = listener.accept().expect("accept the plugin connection");
    let host = MockHost::new(stream);
    (host, dir, plugin)
}

/// Joins the plugin thread with a timeout, so a broken SDK cannot hang a test.
fn wait_plugin(handle: JoinHandle<Result<(), String>>) -> Result<(), String> {
    let (sender, receiver) = mpsc::channel();
    let _watcher = std::thread::spawn(move || {
        let _ = sender.send(handle.join());
    });
    match receiver.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => panic!("plugin thread panicked"),
        Err(_) => panic!("plugin thread did not stop within 10s"),
    }
}

fn host_handshake(host: &mut MockHost) {
    match host.read() {
        PluginMessage::Hello {
            protocol,
            plugin_id,
            token,
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            assert_eq!(plugin_id, "demo");
            assert_eq!(token, TOKEN);
        }
        other => panic!("expected hello, got {other:?}"),
    }
    host.send(&PluginMessage::Welcome {
        protocol: PROTOCOL_VERSION,
        plugin_id: "demo".to_owned(),
    });
}

fn expect_ok_response(host: &mut MockHost, expected_id: u64) -> Value {
    match host.read() {
        PluginMessage::Response {
            id,
            ok,
            result,
            error,
        } => {
            assert_eq!(id, expected_id);
            assert!(ok, "response {id} should succeed: {error:?}");
            assert_eq!(error, None);
            result
        }
        other => panic!("expected a response, got {other:?}"),
    }
}

fn expect_error_response(host: &mut MockHost, expected_id: u64, expected_code: &str) -> String {
    match host.read() {
        PluginMessage::Response {
            id,
            ok,
            result,
            error,
        } => {
            assert_eq!(id, expected_id);
            assert!(!ok, "response {id} should fail");
            assert_eq!(result, Value::Null);
            let error = error.expect("a failed response carries a wire error");
            assert_eq!(
                error.code, expected_code,
                "unexpected error code for request {expected_id}: {}",
                error.message
            );
            assert!(!error.message.is_empty());
            error.message
        }
        other => panic!("expected a response, got {other:?}"),
    }
}

/// Reads the `ui.request` the plugin sent and returns its id and prompt.
fn expect_ui_request(host: &mut MockHost, host_request_id: u64) -> (u64, UiPrompt) {
    match host.read() {
        PluginMessage::Request { id, method, params } => {
            assert_eq!(method, METHOD_UI_REQUEST);
            assert_ne!(id, host_request_id);
            assert!(
                id >= UI_REQUEST_ID_BASE,
                "ui request id {id} must be in the SDK's high id range"
            );
            let prompt: UiPrompt =
                serde_json::from_value(params).expect("ui.request params are a UiPrompt");
            (id, prompt)
        }
        other => panic!("expected ui.request, got {other:?}"),
    }
}

struct ChooseHandler;

impl PluginHandler for ChooseHandler {
    fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        assert_eq!(ctx.plugin_id(), "demo");
        assert_eq!(ctx.request_id(), 1);
        assert_eq!(ctx.method(), METHOD_SESSION_CHOOSE);
        assert!(ctx.is_connected());
        assert!(!ctx.is_cancelled());
        let answer = ctx.ui_request(choose_prompt())?;
        assert_eq!(answer.action, ANSWER_ACTION_CONFIRM);
        assert_eq!(
            answer.values.get("host").map(String::as_str),
            Some("example.com")
        );
        Ok(SessionChoice {
            protocol: SESSION_PROTOCOL_SSH.to_owned(),
            title: "Demo".to_owned(),
            selection: "ssh://example.com".to_owned(),
        })
    }
}

#[test]
fn session_choose_round_trips_a_ui_request() {
    let (mut host, _dir, plugin) = start_plugin("choose", ChooseHandler);
    host_handshake(&mut host);
    host.send(&PluginMessage::Request {
        id: 1,
        method: METHOD_SESSION_CHOOSE.to_owned(),
        params: Value::Null,
    });

    let (ui_id, prompt) = expect_ui_request(&mut host, 1);
    assert_eq!(prompt.title, "Connect");
    assert_eq!(prompt.fields.len(), 1);
    assert_eq!(prompt.fields[0].id, "host");

    let answer = UiAnswer {
        action: ANSWER_ACTION_CONFIRM.to_owned(),
        values: BTreeMap::from([("host".to_owned(), "example.com".to_owned())]),
        selected: None,
    };
    host.send(&PluginMessage::Response {
        id: ui_id,
        ok: true,
        result: serde_json::to_value(&answer).expect("encode answer"),
        error: None,
    });

    let result = expect_ok_response(&mut host, 1);
    let choice: SessionChoice = serde_json::from_value(result).expect("session choice result");
    assert_eq!(choice.protocol, SESSION_PROTOCOL_SSH);
    assert_eq!(choice.title, "Demo");
    assert_eq!(choice.selection, "ssh://example.com");

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

struct DefaultHandler;

impl PluginHandler for DefaultHandler {}

#[test]
fn unsupported_and_unknown_methods_return_wire_errors() {
    let (mut host, _dir, plugin) = start_plugin("unsupported", DefaultHandler);
    host_handshake(&mut host);

    host.send(&PluginMessage::Request {
        id: 7,
        method: METHOD_KEY_LIST.to_owned(),
        params: Value::Null,
    });
    let message = expect_error_response(&mut host, 7, ERROR_CODE_UNSUPPORTED_METHOD);
    assert!(
        message.contains("key.list"),
        "unexpected message: {message}"
    );

    host.send(&PluginMessage::Request {
        id: 8,
        method: "made.up".to_owned(),
        params: Value::Null,
    });
    let message = expect_error_response(&mut host, 8, ERROR_CODE_UNSUPPORTED_METHOD);
    assert!(message.contains("made.up"), "unexpected message: {message}");

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

struct ErrorHandler;

impl PluginHandler for ErrorHandler {
    fn session_choose(&mut self, _ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        Err(PluginError::internal("boom"))
    }
}

#[test]
fn handler_errors_and_invalid_params_map_to_wire_errors() {
    let (mut host, _dir, plugin) = start_plugin("errors", ErrorHandler);
    host_handshake(&mut host);

    host.send(&PluginMessage::Request {
        id: 10,
        method: METHOD_SESSION_RESOLVE.to_owned(),
        params: json!({"selection": "", "protocol": "ssh"}),
    });
    let message = expect_error_response(&mut host, 10, ERROR_CODE_INVALID_PARAMS);
    assert!(
        message.contains("selection"),
        "unexpected message: {message}"
    );

    host.send(&PluginMessage::Request {
        id: 11,
        method: METHOD_SESSION_CHOOSE.to_owned(),
        params: Value::Null,
    });
    let message = expect_error_response(&mut host, 11, "internal");
    assert_eq!(message, "boom");

    host.send(&PluginMessage::Request {
        id: 12,
        method: METHOD_SETTINGS_APPLY.to_owned(),
        params: json!({"settings": {"a": 1}}),
    });
    let message = expect_error_response(&mut host, 12, ERROR_CODE_INVALID_PARAMS);
    assert!(
        message.contains("settings"),
        "unexpected message: {message}"
    );

    host.send(&PluginMessage::Request {
        id: 13,
        method: METHOD_SESSION_RESOLVE.to_owned(),
        params: json!({"selection": 5}),
    });
    expect_error_response(&mut host, 13, ERROR_CODE_INVALID_PARAMS);

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

struct SettingsPanelHandler {
    applied: Arc<Mutex<Option<BTreeMap<String, String>>>>,
}

impl PluginHandler for SettingsPanelHandler {
    fn settings_apply(
        &mut self,
        _ctx: &mut RequestContext,
        settings: BTreeMap<String, String>,
    ) -> HandlerResult<()> {
        *self.applied.lock().expect("lock applied settings") = Some(settings);
        Ok(())
    }

    fn panel_describe(
        &mut self,
        _ctx: &mut RequestContext,
    ) -> HandlerResult<Vec<PanelContribution>> {
        Ok(vec![PanelContribution {
            id: "about".to_owned(),
            title: "About".to_owned(),
            description: "Demo panel".to_owned(),
        }])
    }

    fn panel_open(
        &mut self,
        _ctx: &mut RequestContext,
        request: &PanelOpenRequest,
    ) -> HandlerResult<UiPrompt> {
        assert_eq!(request.panel_id, "about");
        Ok(UiPrompt {
            title: "About".to_owned(),
            body: "Usage".to_owned(),
            ..UiPrompt::default()
        })
    }

    fn panel_action(
        &mut self,
        _ctx: &mut RequestContext,
        request: &PanelActionRequest,
    ) -> HandlerResult<UiPrompt> {
        assert_eq!(request.panel_id, "about");
        assert_eq!(request.action, "refresh");
        Ok(UiPrompt {
            title: "About".to_owned(),
            body: "Refreshed".to_owned(),
            ..UiPrompt::default()
        })
    }
}

#[test]
fn settings_apply_and_panel_calls_dispatch_to_the_handler() {
    let applied: Arc<Mutex<Option<BTreeMap<String, String>>>> = Arc::new(Mutex::new(None));
    let handler = SettingsPanelHandler {
        applied: Arc::clone(&applied),
    };
    let (mut host, _dir, plugin) = start_plugin("settings-panels", handler);
    host_handshake(&mut host);

    host.send(&PluginMessage::Request {
        id: 20,
        method: METHOD_SETTINGS_APPLY.to_owned(),
        params: json!({
            "settings": {"default_host": "example.com", "default_password": "secret"}
        }),
    });
    assert_eq!(expect_ok_response(&mut host, 20), Value::Null);

    host.send(&PluginMessage::Request {
        id: 21,
        method: METHOD_PANEL_DESCRIBE.to_owned(),
        params: Value::Null,
    });
    let panels: Vec<PanelContribution> =
        serde_json::from_value(expect_ok_response(&mut host, 21)).expect("panel list");
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].id, "about");

    host.send(&PluginMessage::Request {
        id: 22,
        method: METHOD_PANEL_OPEN.to_owned(),
        params: json!({"panel_id": "about"}),
    });
    let prompt: UiPrompt =
        serde_json::from_value(expect_ok_response(&mut host, 22)).expect("panel prompt");
    assert_eq!(prompt.title, "About");
    assert_eq!(prompt.body, "Usage");

    host.send(&PluginMessage::Request {
        id: 23,
        method: METHOD_PANEL_ACTION.to_owned(),
        params: json!({"panel_id": "about", "action": "refresh", "payload": {}}),
    });
    let prompt: UiPrompt =
        serde_json::from_value(expect_ok_response(&mut host, 23)).expect("panel prompt");
    assert_eq!(prompt.body, "Refreshed");

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");

    let applied = applied.lock().expect("lock applied settings").clone();
    let applied = applied.expect("settings.apply reached the handler");
    assert_eq!(
        applied.get("default_host").map(String::as_str),
        Some("example.com")
    );
    assert_eq!(
        applied.get("default_password").map(String::as_str),
        Some("secret")
    );
}

struct CancelDuringUiHandler;

impl PluginHandler for CancelDuringUiHandler {
    fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        let error = ctx
            .ui_request(choose_prompt())
            .expect_err("the host cancelled the request");
        assert_eq!(error.code, ERROR_CODE_CANCELLED);
        assert!(ctx.is_cancelled());
        Err(error)
    }
}

#[test]
fn host_cancel_wakes_a_handler_waiting_for_a_ui_answer() {
    let (mut host, _dir, plugin) = start_plugin("cancel", CancelDuringUiHandler);
    host_handshake(&mut host);
    host.send(&PluginMessage::Request {
        id: 5,
        method: METHOD_SESSION_CHOOSE.to_owned(),
        params: Value::Null,
    });
    let (_ui_id, _prompt) = expect_ui_request(&mut host, 5);

    host.send(&PluginMessage::Cancel { id: 5 });
    let message = expect_error_response(&mut host, 5, ERROR_CODE_CANCELLED);
    assert!(!message.is_empty());

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

struct TimeoutHandler;

impl PluginHandler for TimeoutHandler {
    fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        let answer = ctx.ui_request_with_timeout(choose_prompt(), Duration::from_millis(120))?;
        Ok(SessionChoice {
            protocol: SESSION_PROTOCOL_SSH.to_owned(),
            title: "Late".to_owned(),
            selection: answer.action,
        })
    }
}

#[test]
fn ui_request_timeout_is_reported_and_a_late_answer_is_ignored() {
    let (mut host, _dir, plugin) = start_plugin("timeout", TimeoutHandler);
    host_handshake(&mut host);
    host.send(&PluginMessage::Request {
        id: 3,
        method: METHOD_SESSION_CHOOSE.to_owned(),
        params: Value::Null,
    });
    let (ui_id, _prompt) = expect_ui_request(&mut host, 3);

    let message = expect_error_response(&mut host, 3, ERROR_CODE_TIMEOUT);
    assert!(
        message.contains("timed out"),
        "unexpected message: {message}"
    );

    let late = UiAnswer {
        action: ANSWER_ACTION_CONFIRM.to_owned(),
        values: BTreeMap::new(),
        selected: None,
    };
    host.send(&PluginMessage::Response {
        id: ui_id,
        ok: true,
        result: serde_json::to_value(&late).expect("encode late answer"),
        error: None,
    });
    host.send(&PluginMessage::Request {
        id: 4,
        method: METHOD_KEY_LIST.to_owned(),
        params: Value::Null,
    });
    expect_error_response(&mut host, 4, ERROR_CODE_UNSUPPORTED_METHOD);

    host.close();
    let error = wait_plugin(plugin).expect_err("closing the host connection is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

#[test]
fn host_refusal_is_returned_as_an_error() {
    let (mut host, _dir, plugin) = start_plugin("refuse", DefaultHandler);
    match host.read() {
        PluginMessage::Hello {
            protocol,
            plugin_id,
            token,
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            assert_eq!(plugin_id, "demo");
            assert_eq!(token, TOKEN);
        }
        other => panic!("expected hello, got {other:?}"),
    }
    host.send(&PluginMessage::Refuse {
        reason: "bad token".to_owned(),
    });
    let error = wait_plugin(plugin).expect_err("a refusal is an error");
    assert!(error.contains("refused"), "unexpected error: {error}");
    assert!(error.contains("bad token"), "unexpected error: {error}");
    host.close();
}

fn welcome_failure(name: &str, welcome: PluginMessage) -> String {
    let (mut host, _dir, plugin) = start_plugin(name, DefaultHandler);
    match host.read() {
        PluginMessage::Hello { .. } => {}
        other => panic!("expected hello, got {other:?}"),
    }
    host.send(&welcome);
    let error = wait_plugin(plugin).expect_err("a mismatched welcome is an error");
    host.close();
    error
}

#[test]
fn welcome_protocol_and_plugin_id_are_verified() {
    let error = welcome_failure(
        "welcome-protocol",
        PluginMessage::Welcome {
            protocol: PROTOCOL_VERSION + 1,
            plugin_id: "demo".to_owned(),
        },
    );
    assert!(error.contains("protocol"), "unexpected error: {error}");

    let error = welcome_failure(
        "welcome-id",
        PluginMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            plugin_id: "other".to_owned(),
        },
    );
    assert!(error.contains("plugin id"), "unexpected error: {error}");
}

#[test]
fn invalid_json_and_eof_after_handshake_are_errors() {
    let (mut host, _dir, plugin) = start_plugin("invalid-json", DefaultHandler);
    host_handshake(&mut host);
    host.send_raw("this is not json\n");
    let error = wait_plugin(plugin).expect_err("invalid JSON is an error");
    assert!(error.contains("invalid JSON"), "unexpected error: {error}");
    host.close();

    let (mut host, _dir, plugin) = start_plugin("eof", DefaultHandler);
    host_handshake(&mut host);
    host.close();
    let error = wait_plugin(plugin).expect_err("EOF is an error");
    assert!(error.contains("closed"), "unexpected error: {error}");
}

#[test]
fn manifest_is_loaded_from_the_plugin_directory() {
    let dir = TestPluginDir::new("manifest-ok", &demo_manifest());
    let args = launch_args(&dir, "127.0.0.1:9");
    let manifest = args.load_manifest().expect("a valid manifest loads");
    assert_eq!(manifest.id, "demo");
    assert_eq!(args.plugin_id().expect("plugin id"), "demo");

    std::fs::remove_file(dir.install_dir().join("plugin.json")).expect("remove manifest");
    let error = args.load_manifest().expect_err("missing manifest");
    assert!(error.contains("plugin.json"), "unexpected error: {error}");
}

#[test]
fn manifest_id_must_match_the_install_directory() {
    let mut manifest = demo_manifest();
    manifest["id"] = json!("other-plugin");
    let dir = TestPluginDir::new("manifest-mismatch", &manifest);
    let args = launch_args(&dir, "127.0.0.1:9");
    let error = args.load_manifest().expect_err("id mismatch");
    assert!(
        error.contains("does not match"),
        "unexpected error: {error}"
    );
}

#[test]
fn invalid_manifest_is_rejected() {
    let dir = TestPluginDir::new("manifest-invalid", &json!({"id": "demo"}));
    let args = launch_args(&dir, "127.0.0.1:9");
    let error = args.load_manifest().expect_err("incomplete manifest");
    assert!(
        error.contains("invalid plugin manifest"),
        "unexpected error: {error}"
    );
}

//! Runnable yshell plugin example: a `session.provider` and `panel.provider`
//! demo built on `yshell-plugin-sdk`.
//!
//! The Host launches this binary with the four `--gterm-plugin-*` flags. The
//! SDK parses them, reads `plugin.json`, performs the loopback handshake, and
//! dispatches requests to [`DemoPlugin`].

use std::collections::{BTreeMap, HashMap};

use serde_json::json;
use yshell_plugin_sdk::{
    run, HandlerResult, PanelActionRequest, PanelContribution, PanelOpenRequest, PluginError,
    PluginHandler, ProvidedConnection, RequestContext, ResolveSessionRequest, SessionChoice,
    UiAnswer, UiField, UiOption, UiPrompt, ANSWER_ACTION_CONFIRM, FIELD_KIND_CHOICE,
    FIELD_KIND_SECRET, FIELD_KIND_TEXT, SESSION_PROTOCOL_SERIAL, SESSION_PROTOCOL_SSH,
    SESSION_PROTOCOL_TELNET, TELNET_LOCAL_ECHO_AUTO,
};

const SETTING_PROTOCOL: &str = "default_protocol";
const SETTING_HOST: &str = "default_host";
const SETTING_USERNAME: &str = "default_username";
const SETTING_PASSWORD: &str = "default_password";

const PANEL_ID: &str = "about";
const SERIAL_BAUD_RATE: u32 = 115_200;

fn main() {
    if let Err(error) = run(DemoPlugin::default()) {
        eprintln!("session-demo: {error}");
        std::process::exit(1);
    }
}

/// In-memory state of the demo plugin.
///
/// Settings arrive through `settings.apply`. SSH passwords are cached only in
/// this process, keyed by the selection string; a restart makes
/// `session.resolve` ask for the password again.
#[derive(Default)]
struct DemoPlugin {
    settings: BTreeMap<String, String>,
    passwords: HashMap<String, String>,
}

impl DemoPlugin {
    fn setting(&self, id: &str) -> &str {
        self.settings.get(id).map(String::as_str).unwrap_or("")
    }

    fn default_protocol(&self) -> &str {
        let configured = self.setting(SETTING_PROTOCOL);
        if configured == SESSION_PROTOCOL_SSH
            || configured == SESSION_PROTOCOL_TELNET
            || configured == SESSION_PROTOCOL_SERIAL
        {
            configured
        } else {
            SESSION_PROTOCOL_SSH
        }
    }

    fn choose_prompt(&self) -> UiPrompt {
        UiPrompt {
            title: "新建连接".to_owned(),
            body: "选择协议并填写对应参数，用不到的字段可以留空。".to_owned(),
            fields: vec![
                UiField {
                    id: "protocol".to_owned(),
                    label: "协议".to_owned(),
                    kind: FIELD_KIND_CHOICE.to_owned(),
                    value: Some(self.default_protocol().to_owned()),
                    options: vec![
                        UiOption {
                            id: SESSION_PROTOCOL_SSH.to_owned(),
                            label: "SSH".to_owned(),
                            description: String::new(),
                        },
                        UiOption {
                            id: SESSION_PROTOCOL_TELNET.to_owned(),
                            label: "Telnet".to_owned(),
                            description: String::new(),
                        },
                        UiOption {
                            id: SESSION_PROTOCOL_SERIAL.to_owned(),
                            label: "串口".to_owned(),
                            description: String::new(),
                        },
                    ],
                    ..UiField::default()
                },
                UiField {
                    id: "host".to_owned(),
                    label: "主机".to_owned(),
                    description: "SSH / Telnet".to_owned(),
                    kind: FIELD_KIND_TEXT.to_owned(),
                    value: optional_value(self.setting(SETTING_HOST)),
                    placeholder: Some("example.com".to_owned()),
                    ..UiField::default()
                },
                UiField {
                    id: "port".to_owned(),
                    label: "端口".to_owned(),
                    description: "留空用默认端口（SSH 22，Telnet 23）".to_owned(),
                    kind: FIELD_KIND_TEXT.to_owned(),
                    placeholder: Some("22".to_owned()),
                    ..UiField::default()
                },
                UiField {
                    id: "username".to_owned(),
                    label: "用户名".to_owned(),
                    description: "SSH".to_owned(),
                    kind: FIELD_KIND_TEXT.to_owned(),
                    value: optional_value(self.setting(SETTING_USERNAME)),
                    placeholder: Some("alice".to_owned()),
                    ..UiField::default()
                },
                UiField {
                    id: "password".to_owned(),
                    label: "密码".to_owned(),
                    description: "SSH；留空则连接时再询问".to_owned(),
                    kind: FIELD_KIND_SECRET.to_owned(),
                    value: optional_value(self.setting(SETTING_PASSWORD)),
                    placeholder: Some("SSH 密码".to_owned()),
                    ..UiField::default()
                },
                UiField {
                    id: "serial_port".to_owned(),
                    label: "串口设备".to_owned(),
                    description: "串口；固定 115200 8N1".to_owned(),
                    kind: FIELD_KIND_TEXT.to_owned(),
                    value: Some("COM3".to_owned()),
                    placeholder: Some("COM3 或 /dev/ttyUSB0".to_owned()),
                    ..UiField::default()
                },
            ],
            confirm_label: Some("连接".to_owned()),
            cancel_label: Some("取消".to_owned()),
            ..UiPrompt::default()
        }
    }
}

impl PluginHandler for DemoPlugin {
    fn session_choose(&mut self, ctx: &mut RequestContext) -> HandlerResult<SessionChoice> {
        let answer = ctx.ui_request(self.choose_prompt())?;
        if answer.action != ANSWER_ACTION_CONFIRM {
            return Err(PluginError::cancelled("已取消新建连接"));
        }
        let values = &answer.values;
        let protocol = values
            .get("protocol")
            .map(|value| value.trim())
            .unwrap_or("");
        let host = values
            .get("host")
            .map(|value| value.trim())
            .unwrap_or("")
            .to_owned();
        let username = values
            .get("username")
            .map(|value| value.trim())
            .unwrap_or("")
            .to_owned();
        let password = values.get("password").cloned().unwrap_or_default();
        let serial_port = values
            .get("serial_port")
            .map(|value| value.trim())
            .unwrap_or("")
            .to_owned();

        let (connection_value, title) = match protocol {
            SESSION_PROTOCOL_SSH => {
                if host.is_empty() {
                    return Err(PluginError::invalid_params("请填写主机地址"));
                }
                if username.is_empty() {
                    return Err(PluginError::invalid_params("请填写 SSH 用户名"));
                }
                let port = parse_port(values, 22)?;
                (
                    json!({
                        "protocol": SESSION_PROTOCOL_SSH,
                        "host": host.as_str(),
                        "port": port,
                        "username": username.as_str()
                    }),
                    format!("{username}@{host}"),
                )
            }
            SESSION_PROTOCOL_TELNET => {
                if host.is_empty() {
                    return Err(PluginError::invalid_params("请填写主机地址"));
                }
                let port = parse_port(values, 23)?;
                (
                    json!({
                        "protocol": SESSION_PROTOCOL_TELNET,
                        "host": host.as_str(),
                        "port": port,
                        "local_echo": TELNET_LOCAL_ECHO_AUTO
                    }),
                    format!("Telnet {host}"),
                )
            }
            SESSION_PROTOCOL_SERIAL => {
                if serial_port.is_empty() {
                    return Err(PluginError::invalid_params("请填写串口设备，例如 COM3"));
                }
                (
                    json!({
                        "protocol": SESSION_PROTOCOL_SERIAL,
                        "port": serial_port.as_str(),
                        "baud_rate": SERIAL_BAUD_RATE
                    }),
                    format!("串口 {serial_port}"),
                )
            }
            other => {
                return Err(PluginError::invalid_params(format!(
                    "不支持的协议 `{other}`，请选择 SSH、Telnet 或串口"
                )));
            }
        };

        // Deserializing through the wire type fills the protocol defaults
        // (`local_echo`, the serial 8N1 fields, and an empty SSH password).
        let connection: ProvidedConnection = serde_json::from_value(connection_value)
            .map_err(|error| PluginError::internal(format!("无法构造连接参数：{error}")))?;
        connection
            .validate_basic()
            .map_err(|error| PluginError::invalid_params(format!("连接参数无效：{error}")))?;
        let selection = serde_json::to_string(&connection)
            .map_err(|error| PluginError::internal(format!("无法编码连接选择：{error}")))?;
        // The selection never contains the password; it stays in memory.
        // Leaving the password blank clears a cached entry so that
        // `session.resolve` asks again.
        if protocol == SESSION_PROTOCOL_SSH {
            if password.is_empty() {
                self.passwords.remove(&selection);
            } else {
                self.passwords.insert(selection.clone(), password);
            }
        }
        Ok(SessionChoice {
            protocol: protocol.to_owned(),
            title,
            selection,
        })
    }

    fn session_resolve(
        &mut self,
        ctx: &mut RequestContext,
        request: &ResolveSessionRequest,
    ) -> HandlerResult<ProvidedConnection> {
        request
            .validate_basic()
            .map_err(|error| PluginError::invalid_params(format!("无效的连接选择：{error}")))?;
        let mut connection: ProvidedConnection = serde_json::from_str(&request.selection)
            .map_err(|_| PluginError::invalid_params("无法识别的连接选择，请重新新建连接"))?;
        if connection.protocol() != request.protocol {
            return Err(PluginError::invalid_params(
                "连接选择的协议与请求不一致，请重新新建连接",
            ));
        }
        connection
            .validate_basic()
            .map_err(|error| PluginError::invalid_params(format!("连接参数无效：{error}")))?;
        if let ProvidedConnection::Ssh { host, password, .. } = &mut connection {
            if password.is_empty() {
                let cached = self
                    .passwords
                    .get(&request.selection)
                    .cloned()
                    .unwrap_or_default();
                if cached.is_empty() {
                    let answer = ask_password(ctx, host.as_str())?;
                    let entered = answer.values.get("password").cloned().unwrap_or_default();
                    if entered.is_empty() {
                        return Err(PluginError::invalid_params("密码不能为空"));
                    }
                    self.passwords
                        .insert(request.selection.clone(), entered.clone());
                    *password = entered;
                } else {
                    *password = cached;
                }
            }
        }
        Ok(connection)
    }

    fn settings_apply(
        &mut self,
        _ctx: &mut RequestContext,
        settings: BTreeMap<String, String>,
    ) -> HandlerResult<()> {
        eprintln!("session-demo: applied {} setting(s)", settings.len());
        self.settings = settings;
        Ok(())
    }

    fn panel_describe(
        &mut self,
        _ctx: &mut RequestContext,
    ) -> HandlerResult<Vec<PanelContribution>> {
        Ok(vec![PanelContribution {
            id: PANEL_ID.to_owned(),
            title: "使用说明".to_owned(),
            description: "示例插件的连接步骤。".to_owned(),
        }])
    }

    fn panel_open(
        &mut self,
        _ctx: &mut RequestContext,
        request: &PanelOpenRequest,
    ) -> HandlerResult<UiPrompt> {
        if request.panel_id != PANEL_ID {
            return Err(PluginError::invalid_params(format!(
                "未知面板 `{}`",
                request.panel_id
            )));
        }
        Ok(usage_prompt())
    }

    fn panel_action(
        &mut self,
        _ctx: &mut RequestContext,
        request: &PanelActionRequest,
    ) -> HandlerResult<UiPrompt> {
        if request.panel_id != PANEL_ID {
            return Err(PluginError::invalid_params(format!(
                "未知面板 `{}`",
                request.panel_id
            )));
        }
        if request.action != "refresh" {
            return Err(PluginError::invalid_params(format!(
                "不支持的面板动作 `{}`",
                request.action
            )));
        }
        Ok(usage_prompt())
    }
}

fn optional_value(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

fn parse_port(values: &BTreeMap<String, String>, default_port: u16) -> HandlerResult<u16> {
    let raw = values
        .get("port")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty());
    let Some(raw) = raw else {
        return Ok(default_port);
    };
    let port: u16 = raw.parse().map_err(|_| {
        PluginError::invalid_params(format!("端口 `{raw}` 不是 1-65535 之间的数字"))
    })?;
    if port == 0 {
        return Err(PluginError::invalid_params("端口必须在 1-65535 之间"));
    }
    Ok(port)
}

fn ask_password(ctx: &mut RequestContext, host: &str) -> HandlerResult<UiAnswer> {
    let prompt = UiPrompt {
        title: "输入 SSH 密码".to_owned(),
        body: format!("连接到 {host} 需要密码。"),
        fields: vec![UiField {
            id: "password".to_owned(),
            label: "密码".to_owned(),
            kind: FIELD_KIND_SECRET.to_owned(),
            placeholder: Some("SSH 密码".to_owned()),
            ..UiField::default()
        }],
        confirm_label: Some("连接".to_owned()),
        cancel_label: Some("取消".to_owned()),
        ..UiPrompt::default()
    };
    let answer = ctx.ui_request(prompt)?;
    if answer.action != ANSWER_ACTION_CONFIRM {
        return Err(PluginError::cancelled("已取消连接"));
    }
    Ok(answer)
}

fn usage_prompt() -> UiPrompt {
    UiPrompt {
        title: "Session Demo".to_owned(),
        body: [
            "1. 在“新建连接”里选择 Session Demo，填写表单后点“连接”。",
            "2. SSH 密码只保存在本进程内，插件重启后会再次询问。",
            "3. 在设置页可以修改默认协议、主机、用户名和密码。",
        ]
        .join("\n"),
        ..UiPrompt::default()
    }
}

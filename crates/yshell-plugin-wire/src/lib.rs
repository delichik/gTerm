//! Pure data contract shared by the yshell Host, GPUI shell, and plugin SDKs.
//!
//! Modules:
//! - [`manifest`]: plugin manifest schema and validation.
//! - [`protocol`]: NDJSON envelope, method names, and request/result payloads.
//! - [`ui`]: declarative prompts and answers (no HTML/CSS/script).
//! - [`projection`]: Host-filled, GPUI-rendered plugin UI projection.
//!
//! Only `serde` and `serde_json` are used; there is no runtime, async, UI, or
//! platform dependency.

pub mod manifest;
pub mod projection;
pub mod protocol;
pub mod ui;

pub use manifest::{
    is_valid_plugin_id, supports_capability, validate_entry, validate_manifest,
    validate_plugin_version, CapabilityDecl, PluginManifest, PluginSettingField,
    CAPABILITY_KEY_PROVIDER, CAPABILITY_PANEL_PROVIDER, CAPABILITY_PROXY_PROVIDER,
    CAPABILITY_SESSION_PROVIDER, CAPABILITY_VERSION, MANIFEST_VERSION, MAX_ARGS, MAX_ARG_LEN,
    MAX_ENTRY_LEN, MAX_MANIFEST_SETTINGS, MAX_PERMISSION_LEN, MAX_PLUGIN_ID_LEN,
    MAX_PLUGIN_NAME_LEN, MAX_PLUGIN_VERSION_LEN, SUPPORTED_CAPABILITIES,
};
pub use projection::{
    PluginCard, PluginFieldView, PluginPaneView, PluginPromptView, PluginSettingView,
    PluginUiProjection, PROJECTION_VERSION,
};
pub use protocol::{
    is_serial_flow_control, is_serial_newline, is_serial_parity, is_serial_stop_bits,
    is_session_protocol, is_supported_proxy_protocol, is_supported_sign_algorithm,
    is_telnet_local_echo, PanelActionRequest, PanelContribution, PanelOpenRequest, PluginMessage,
    ProvidedConnection, ProxyCloseRequest, ProxyEndpoint, ProxyOpenRequest, ResolveSessionRequest,
    SessionChoice, SignRequest, SignResponse, SignerKeyInfo, WireError, ERROR_CODE_CANCELLED,
    ERROR_CODE_INTERNAL, ERROR_CODE_INVALID_PARAMS, ERROR_CODE_INVALID_REQUEST,
    ERROR_CODE_PERMISSION_DENIED, ERROR_CODE_UNSUPPORTED_METHOD, MAX_FRAME_BYTES, METHOD_KEY_LIST,
    METHOD_KEY_SIGN, METHOD_PANEL_ACTION, METHOD_PANEL_DESCRIBE, METHOD_PANEL_OPEN,
    METHOD_PROXY_CLOSE, METHOD_PROXY_OPEN, METHOD_SESSION_CHOOSE, METHOD_SESSION_RESOLVE,
    METHOD_UI_REQUEST, PROTOCOL_VERSION, PROXY_PROTOCOLS, PROXY_PROTOCOL_HTTP_CONNECT,
    PROXY_PROTOCOL_SOCKS5, SERIAL_FLOW_CONTROL_HARDWARE, SERIAL_FLOW_CONTROL_NONE,
    SERIAL_FLOW_CONTROL_SOFTWARE, SERIAL_NEWLINE_CR, SERIAL_NEWLINE_CR_LF, SERIAL_NEWLINE_LF,
    SERIAL_PARITY_EVEN, SERIAL_PARITY_NONE, SERIAL_PARITY_ODD, SERIAL_STOP_BITS_ONE,
    SERIAL_STOP_BITS_TWO, SESSION_PROTOCOLS, SESSION_PROTOCOL_SERIAL, SESSION_PROTOCOL_SSH,
    SESSION_PROTOCOL_TELNET, SIGN_ALGORITHMS, SIGN_ALGORITHM_SSH_ED25519, TELNET_LOCAL_ECHO_AUTO,
    TELNET_LOCAL_ECHO_DISABLED, TELNET_LOCAL_ECHO_FORCE_LOCAL,
};
pub use ui::{
    is_field_kind, is_safe_id, UiAnswer, UiField, UiOption, UiPrompt, ANSWER_ACTIONS,
    ANSWER_ACTION_CANCEL, ANSWER_ACTION_CONFIRM, ANSWER_ACTION_SECONDARY, FIELD_KINDS,
    FIELD_KIND_CHOICE, FIELD_KIND_NUMBER, FIELD_KIND_SECRET, FIELD_KIND_TEXT, FIELD_KIND_TOGGLE,
    MAX_BODY_LEN, MAX_DESCRIPTION_LEN, MAX_ID_LEN, MAX_LABEL_LEN, MAX_LINK_LEN, MAX_OPTIONS,
    MAX_PROMPT_FIELDS, MAX_PROMPT_IMAGE_BYTES, MAX_VALUE_LEN,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    fn sample_manifest() -> PluginManifest {
        PluginManifest {
            id: "demo-plugin".to_owned(),
            name: "Demo Plugin".to_owned(),
            version: "0.1.0".to_owned(),
            description: "demo".to_owned(),
            entry: "bin/demo-plugin".to_owned(),
            args: vec!["--stdio".to_owned()],
            capabilities: vec![
                CapabilityDecl {
                    id: CAPABILITY_SESSION_PROVIDER.to_owned(),
                    version: CAPABILITY_VERSION,
                },
                CapabilityDecl {
                    id: CAPABILITY_PANEL_PROVIDER.to_owned(),
                    version: CAPABILITY_VERSION,
                },
            ],
            permissions: vec!["network".to_owned()],
            settings: vec![PluginSettingField {
                id: "theme".to_owned(),
                label: "Theme".to_owned(),
                description: String::new(),
                kind: FIELD_KIND_CHOICE.to_owned(),
                default: Some("dark".to_owned()),
                options: vec![
                    UiOption {
                        id: "light".to_owned(),
                        label: "Light".to_owned(),
                        description: String::new(),
                    },
                    UiOption {
                        id: "dark".to_owned(),
                        label: "Dark".to_owned(),
                        description: String::new(),
                    },
                ],
            }],
            ..PluginManifest::default()
        }
    }

    #[test]
    fn manifest_valid_and_supports_capability() {
        let manifest = sample_manifest();
        assert_eq!(manifest.manifest_version, MANIFEST_VERSION);
        assert_eq!(manifest.protocol, PROTOCOL_VERSION);
        assert_eq!(validate_manifest(&manifest), Ok(()));
        assert!(manifest.supports_capability(CAPABILITY_SESSION_PROVIDER, CAPABILITY_VERSION));
        assert!(supports_capability(
            &manifest,
            CAPABILITY_PANEL_PROVIDER,
            CAPABILITY_VERSION
        ));
        assert!(!manifest.supports_capability(CAPABILITY_KEY_PROVIDER, CAPABILITY_VERSION));
        assert!(!manifest.supports_capability(CAPABILITY_SESSION_PROVIDER, 2));
    }

    #[test]
    fn manifest_rejects_invalid_id_and_entry() {
        let mut manifest = sample_manifest();
        manifest.id = "Demo Plugin".to_owned();
        assert!(validate_manifest(&manifest).is_err());
        manifest.id = "-demo".to_owned();
        assert!(validate_manifest(&manifest).is_err());
        manifest.id = "demo_plugin-2".to_owned();
        assert!(validate_manifest(&manifest).is_ok());

        for entry in [
            "",
            "/abs/plugin",
            "C:/plugin",
            "..\\plugin",
            "bin/../../plugin",
            "bin/plugin/",
        ] {
            manifest.entry = entry.to_owned();
            assert!(
                validate_manifest(&manifest).is_err(),
                "entry {entry:?} should be rejected"
            );
        }
        manifest.entry = "bin\\demo-plugin.exe".to_owned();
        assert!(validate_manifest(&manifest).is_ok());
    }

    #[test]
    fn manifest_rejects_wrong_versions_and_protocols() {
        let mut manifest = sample_manifest();
        manifest.manifest_version = 2;
        assert!(validate_manifest(&manifest).is_err());
        manifest.manifest_version = MANIFEST_VERSION;
        manifest.protocol = 2;
        assert!(validate_manifest(&manifest).is_err());
        manifest.protocol = PROTOCOL_VERSION;
        manifest.version = "latest".to_owned();
        assert!(validate_manifest(&manifest).is_err());
        manifest.version = "1.2.3-beta.1+build.5".to_owned();
        assert!(validate_manifest(&manifest).is_ok());
    }

    #[test]
    fn manifest_rejects_bad_capabilities_and_permissions() {
        let mut manifest = sample_manifest();
        manifest.capabilities.push(CapabilityDecl {
            id: CAPABILITY_SESSION_PROVIDER.to_owned(),
            version: CAPABILITY_VERSION,
        });
        assert!(validate_manifest(&manifest).is_err());
        manifest.capabilities.pop();
        manifest.capabilities.push(CapabilityDecl {
            id: "unknown.provider".to_owned(),
            version: CAPABILITY_VERSION,
        });
        assert!(validate_manifest(&manifest).is_err());
        manifest.capabilities.pop();
        manifest.capabilities.push(CapabilityDecl {
            id: CAPABILITY_KEY_PROVIDER.to_owned(),
            version: 2,
        });
        assert!(validate_manifest(&manifest).is_err());
        manifest.capabilities.pop();

        manifest.permissions.push("network".to_owned());
        assert!(validate_manifest(&manifest).is_err());
        manifest.permissions = vec!["has space".to_owned()];
        assert!(validate_manifest(&manifest).is_err());
    }

    #[test]
    fn manifest_validates_settings() {
        let mut manifest = sample_manifest();
        manifest.settings[0].kind = "slider".to_owned();
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        manifest.settings[0].options.clear();
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        manifest.settings[0].default = Some("solarized".to_owned());
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        let duplicate_option = manifest.settings[0].options[0].clone();
        manifest.settings[0].options.push(duplicate_option);
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        let duplicate_setting = manifest.settings[0].clone();
        manifest.settings.push(duplicate_setting);
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        manifest.settings[0].id = "bad id".to_owned();
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        manifest.settings[0].kind = FIELD_KIND_TEXT.to_owned();
        assert!(validate_manifest(&manifest).is_err());

        let mut manifest = sample_manifest();
        manifest.settings = vec![PluginSettingField {
            id: "enabled".to_owned(),
            label: "Enabled".to_owned(),
            kind: FIELD_KIND_TOGGLE.to_owned(),
            default: Some("yes".to_owned()),
            ..PluginSettingField::default()
        }];
        assert!(validate_manifest(&manifest).is_err());
    }

    #[test]
    fn manifest_deserializes_with_defaults() {
        let manifest: PluginManifest = serde_json::from_value(json!({
            "id": "demo",
            "name": "Demo",
            "version": "1.0.0",
            "entry": "demo.exe",
            "capabilities": [{ "id": "key.provider", "version": 1 }]
        }))
        .expect("manifest json");
        assert_eq!(manifest.manifest_version, MANIFEST_VERSION);
        assert_eq!(manifest.protocol, PROTOCOL_VERSION);
        assert!(validate_manifest(&manifest).is_ok());
    }

    #[test]
    fn ssh_connection_validates() {
        let connection = ProvidedConnection::Ssh {
            host: "example.com".to_owned(),
            port: 22,
            username: "alice".to_owned(),
            password: "secret".to_owned(),
        };
        assert_eq!(connection.validate_basic(), Ok(()));
        let json = serde_json::to_value(&connection).expect("ssh json");
        assert_eq!(json["protocol"], "ssh");
        let back: ProvidedConnection = serde_json::from_value(json).expect("ssh back");
        assert_eq!(back, connection);

        let mut bad = connection;
        if let ProvidedConnection::Ssh { host, .. } = &mut bad {
            host.clear();
        }
        assert!(bad.validate_basic().is_err());

        let bad = ProvidedConnection::Ssh {
            host: "example.com".to_owned(),
            port: 0,
            username: "alice".to_owned(),
            password: String::new(),
        };
        assert!(bad.validate_basic().is_err());

        let bad = ProvidedConnection::Ssh {
            host: "example.com".to_owned(),
            port: 22,
            username: " ".to_owned(),
            password: String::new(),
        };
        assert!(bad.validate_basic().is_err());

        let missing: ProvidedConnection =
            serde_json::from_value(json!({"protocol": "ssh", "host": "example.com"}))
                .expect("ssh defaults");
        assert!(missing.validate_basic().is_err());
    }

    #[test]
    fn telnet_connection_validates() {
        let telnet = ProvidedConnection::Telnet {
            host: "router.local".to_owned(),
            port: 23,
            local_echo: TELNET_LOCAL_ECHO_FORCE_LOCAL.to_owned(),
        };
        assert_eq!(telnet.validate_basic(), Ok(()));
        let json = serde_json::to_value(&telnet).expect("telnet json");
        assert_eq!(json["protocol"], "telnet");
        assert_eq!(json["local_echo"], "force_local");
        let back: ProvidedConnection = serde_json::from_value(json).expect("telnet back");
        assert_eq!(back, telnet);

        let bad = ProvidedConnection::Telnet {
            host: "router.local".to_owned(),
            port: 23,
            local_echo: "always".to_owned(),
        };
        assert!(bad.validate_basic().is_err());
    }

    #[test]
    fn serial_connection_validates_against_config_vocabulary() {
        let serial = ProvidedConnection::Serial {
            port: "COM3".to_owned(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: SERIAL_PARITY_NONE.to_owned(),
            stop_bits: SERIAL_STOP_BITS_ONE.to_owned(),
            flow_control: SERIAL_FLOW_CONTROL_NONE.to_owned(),
            local_echo: false,
            newline: SERIAL_NEWLINE_CR_LF.to_owned(),
            dtr: true,
            rts: true,
            hex_display: false,
            hex_send_newline: SERIAL_NEWLINE_CR_LF.to_owned(),
        };
        assert_eq!(serial.validate_basic(), Ok(()));
        let json = serde_json::to_value(&serial).expect("serial json");
        assert_eq!(json["protocol"], "serial");
        assert_eq!(json["port"], "COM3");
        assert_eq!(json["hex_send_newline"], "cr_lf");
        assert_eq!(json["dtr"], true);
        let back: ProvidedConnection = serde_json::from_value(json).expect("serial back");
        assert_eq!(back, serial);

        let minimal: ProvidedConnection =
            serde_json::from_value(json!({ "protocol": "serial", "port": "COM3" }))
                .expect("serial defaults");
        if let ProvidedConnection::Serial {
            baud_rate,
            data_bits,
            parity,
            stop_bits,
            flow_control,
            local_echo,
            newline,
            dtr,
            rts,
            hex_display,
            hex_send_newline,
            ..
        } = &minimal
        {
            assert_eq!(*baud_rate, 115_200);
            assert_eq!(*data_bits, 8);
            assert_eq!(parity.as_str(), "none");
            assert_eq!(stop_bits.as_str(), "one");
            assert_eq!(flow_control.as_str(), "none");
            assert!(!*local_echo);
            assert_eq!(newline.as_str(), "cr");
            assert!(*dtr);
            assert!(*rts);
            assert!(!*hex_display);
            assert_eq!(hex_send_newline.as_str(), "cr");
        } else {
            panic!("expected serial connection");
        }
        assert_eq!(minimal.validate_basic(), Ok(()));

        let mut bad = serial.clone();
        if let ProvidedConnection::Serial { parity, .. } = &mut bad {
            *parity = "mark".to_owned();
        }
        assert!(bad.validate_basic().is_err());

        let mut bad = serial.clone();
        if let ProvidedConnection::Serial { data_bits, .. } = &mut bad {
            *data_bits = 9;
        }
        assert!(bad.validate_basic().is_err());

        let mut bad = serial.clone();
        if let ProvidedConnection::Serial { baud_rate, .. } = &mut bad {
            *baud_rate = 0;
        }
        assert!(bad.validate_basic().is_err());

        let mut bad = serial.clone();
        if let ProvidedConnection::Serial { stop_bits, .. } = &mut bad {
            *stop_bits = "three".to_owned();
        }
        assert!(bad.validate_basic().is_err());

        let mut bad = serial;
        if let ProvidedConnection::Serial {
            data_bits,
            stop_bits,
            ..
        } = &mut bad
        {
            *data_bits = 5;
            *stop_bits = SERIAL_STOP_BITS_TWO.to_owned();
        }
        assert!(bad.validate_basic().is_err());
    }

    #[test]
    fn sign_and_proxy_contracts_validate() {
        let sign = SignRequest {
            key_id: "primary".to_owned(),
            algorithm: SIGN_ALGORITHM_SSH_ED25519.to_owned(),
            data_base64: "aGVsbG8=".to_owned(),
        };
        assert_eq!(sign.validate_basic(), Ok(()));
        let bad = SignRequest {
            algorithm: "rsa-sha2-256".to_owned(),
            ..sign.clone()
        };
        assert!(bad.validate_basic().is_err());
        let bad = SignRequest {
            data_base64: "not base64!".to_owned(),
            ..sign
        };
        assert!(bad.validate_basic().is_err());

        let endpoint = ProxyEndpoint {
            host: "127.0.0.1".to_owned(),
            port: 1080,
            username: Some("user".to_owned()),
            password: Some("pass".to_owned()),
            protocol: PROXY_PROTOCOL_SOCKS5.to_owned(),
        };
        assert_eq!(endpoint.validate_basic(), Ok(()));
        let json = serde_json::to_value(&endpoint).expect("proxy json");
        let back: ProxyEndpoint = serde_json::from_value(json).expect("proxy back");
        assert_eq!(back, endpoint);
        let bad = ProxyEndpoint {
            protocol: "ftp".to_owned(),
            ..endpoint
        };
        assert!(bad.validate_basic().is_err());

        let open = ProxyOpenRequest {
            target_host: "db.internal".to_owned(),
            target_port: 5432,
            request_id: "req-1".to_owned(),
        };
        assert_eq!(open.validate_basic(), Ok(()));
        let open_json = serde_json::to_value(&open).expect("open json");
        assert_eq!(open_json["target_port"], 5432);

        let close = ProxyCloseRequest {
            request_id: "req-1".to_owned(),
        };
        let close_back: ProxyCloseRequest =
            serde_json::from_value(serde_json::to_value(&close).expect("close json"))
                .expect("close back");
        assert_eq!(close_back, close);
    }

    fn sample_prompt() -> UiPrompt {
        UiPrompt {
            title: "Connect".to_owned(),
            body: "Choose a target".to_owned(),
            fields: vec![UiField {
                id: "username".to_owned(),
                label: "Username".to_owned(),
                description: String::new(),
                kind: FIELD_KIND_TEXT.to_owned(),
                value: Some("alice".to_owned()),
                placeholder: Some("name".to_owned()),
                options: Vec::new(),
                error: None,
            }],
            items: vec![
                UiOption {
                    id: "prod".to_owned(),
                    label: "Production".to_owned(),
                    description: "prod.example.com".to_owned(),
                },
                UiOption {
                    id: "staging".to_owned(),
                    label: "Staging".to_owned(),
                    description: String::new(),
                },
            ],
            confirm_label: Some("Connect".to_owned()),
            cancel_label: Some("Cancel".to_owned()),
            image_png_base64: Some("iVBORw0KGgo=".to_owned()),
            link: Some("https://example.com/help".to_owned()),
            busy: false,
        }
    }

    #[test]
    fn ui_prompt_accepts_valid_prompt_and_roundtrips() {
        let prompt = sample_prompt();
        assert_eq!(prompt.validate(), Ok(()));
        let json = serde_json::to_value(&prompt).expect("prompt json");
        let back: UiPrompt = serde_json::from_value(json).expect("prompt back");
        assert_eq!(back, prompt);

        let answer = UiAnswer {
            action: ANSWER_ACTION_CONFIRM.to_owned(),
            values: BTreeMap::from([("username".to_owned(), "bob".to_owned())]),
            selected: Some("prod".to_owned()),
        };
        assert_eq!(answer.validate(), Ok(()));
        let back: UiAnswer =
            serde_json::from_value(serde_json::to_value(&answer).expect("answer json"))
                .expect("answer back");
        assert_eq!(back, answer);
    }

    #[test]
    fn ui_prompt_rejects_unsafe_ids_and_duplicates() {
        let mut prompt = sample_prompt();
        let duplicate = prompt.fields[0].clone();
        prompt.fields.push(duplicate);
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.fields[0].id = "bad id".to_owned();
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.fields[0].id = "../evil".to_owned();
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.items[0].id = String::new();
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.items.push(UiOption {
            id: "prod".to_owned(),
            label: "Duplicate".to_owned(),
            description: String::new(),
        });
        assert!(prompt.validate().is_err());
    }

    #[test]
    fn ui_field_validates_kind_and_options() {
        let mut prompt = sample_prompt();
        prompt.fields[0].kind = "unknown".to_owned();
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.fields.push(UiField {
            id: "protocol".to_owned(),
            label: "Protocol".to_owned(),
            kind: FIELD_KIND_CHOICE.to_owned(),
            options: vec![
                UiOption {
                    id: "ssh".to_owned(),
                    label: "SSH".to_owned(),
                    description: String::new(),
                },
                UiOption {
                    id: "telnet".to_owned(),
                    label: "Telnet".to_owned(),
                    description: String::new(),
                },
            ],
            value: Some("ssh".to_owned()),
            ..UiField::default()
        });
        assert!(prompt.validate().is_ok());
        prompt.fields[1].value = Some("serial".to_owned());
        assert!(prompt.validate().is_err());
        prompt.fields[1].value = Some("ssh".to_owned());
        prompt.fields[1].options[1].id = "ssh".to_owned();
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        prompt.fields.push(UiField {
            id: "enabled".to_owned(),
            label: "Enabled".to_owned(),
            kind: FIELD_KIND_TOGGLE.to_owned(),
            value: Some("yes".to_owned()),
            ..UiField::default()
        });
        assert!(prompt.validate().is_err());
    }

    #[test]
    fn ui_prompt_validates_link_and_image() {
        for link in [
            "ftp://example.com",
            "javascript:alert(1)",
            "example.com",
            "http://",
            "https:///path",
            "https://example.com/a b",
        ] {
            let mut prompt = sample_prompt();
            prompt.link = Some(link.to_owned());
            assert!(
                prompt.validate().is_err(),
                "link {link:?} should be rejected"
            );
        }
        let mut prompt = sample_prompt();
        prompt.link = Some("HTTP://example.com/ok".to_owned());
        assert!(prompt.validate().is_ok());

        let mut prompt = sample_prompt();
        prompt.image_png_base64 = Some("bm90IGEgcG5n".to_owned());
        assert!(prompt.validate().is_err());
        let mut prompt = sample_prompt();
        prompt.image_png_base64 = Some("iVBORw0KGgo".to_owned());
        assert!(prompt.validate().is_err());
        let mut prompt = sample_prompt();
        prompt.image_png_base64 = Some("iVBORw0KGgo=***".to_owned());
        assert!(prompt.validate().is_err());

        let mut prompt = sample_prompt();
        let oversized = format!(
            "iVBORw0KGgo{}",
            "A".repeat(MAX_PROMPT_IMAGE_BYTES.div_ceil(3) * 4 + 4 - 11)
        );
        prompt.image_png_base64 = Some(oversized);
        assert!(prompt.validate().is_err());
    }

    fn roundtrip(message: &PluginMessage) -> PluginMessage {
        let line = serde_json::to_string(message).expect("serialize message");
        assert!(
            !line.contains('\n'),
            "an NDJSON frame must not contain raw newlines"
        );
        serde_json::from_str(&line).expect("deserialize message")
    }

    #[test]
    fn plugin_message_roundtrips_and_uses_type_tag() {
        let messages = [
            PluginMessage::Hello {
                protocol: PROTOCOL_VERSION,
                plugin_id: "demo".to_owned(),
                token: "tok".to_owned(),
            },
            PluginMessage::Welcome {
                protocol: PROTOCOL_VERSION,
                plugin_id: "demo".to_owned(),
            },
            PluginMessage::Request {
                id: 1,
                method: METHOD_SESSION_CHOOSE.to_owned(),
                params: serde_json::Value::Null,
            },
            PluginMessage::Request {
                id: 2,
                method: METHOD_SESSION_RESOLVE.to_owned(),
                params: json!({"selection": "prod", "protocol": "ssh"}),
            },
            PluginMessage::Response {
                id: 1,
                ok: true,
                result: json!({"protocol": "ssh", "title": "Prod", "selection": "prod"}),
                error: None,
            },
            PluginMessage::Response {
                id: 2,
                ok: false,
                result: serde_json::Value::Null,
                error: Some(WireError {
                    code: ERROR_CODE_INVALID_PARAMS.to_owned(),
                    message: "bad".to_owned(),
                }),
            },
            PluginMessage::Cancel { id: 3 },
            PluginMessage::Refuse {
                reason: "not ready".to_owned(),
            },
        ];
        for message in &messages {
            let back = roundtrip(message);
            assert_eq!(&back, message);
        }

        let hello = serde_json::to_value(&messages[0]).expect("hello json");
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["protocol"], 1);
        let hello_back: PluginMessage = serde_json::from_value(hello).expect("hello back");
        assert_eq!(hello_back, messages[0]);

        let request = serde_json::to_value(&messages[2]).expect("request json");
        assert_eq!(request["type"], "request");
        assert_eq!(request["params"], serde_json::Value::Null);

        let response = serde_json::to_value(&messages[4]).expect("response json");
        assert_eq!(response["type"], "response");
        assert!(response.get("error").is_none());

        let error_response: PluginMessage = serde_json::from_value(json!({
            "type": "response",
            "id": 9,
            "ok": false,
            "error": {"code": "cancelled", "message": "user cancelled"}
        }))
        .expect("tolerant response");
        match error_response {
            PluginMessage::Response {
                id,
                ok,
                result,
                error,
            } => {
                assert_eq!(id, 9);
                assert!(!ok);
                assert_eq!(result, serde_json::Value::Null);
                assert_eq!(
                    error,
                    Some(WireError {
                        code: ERROR_CODE_CANCELLED.to_owned(),
                        message: "user cancelled".to_owned(),
                    })
                );
            }
            other => panic!("expected response, got {other:?}"),
        }
    }

    #[test]
    fn method_payload_types_roundtrip() {
        let choice = SessionChoice {
            protocol: SESSION_PROTOCOL_SSH.to_owned(),
            title: "Prod".to_owned(),
            selection: "prod".to_owned(),
        };
        assert_eq!(choice.validate_basic(), Ok(()));
        let choice_back: SessionChoice =
            serde_json::from_value(serde_json::to_value(&choice).expect("choice json"))
                .expect("choice back");
        assert_eq!(choice_back, choice);

        let resolve = ResolveSessionRequest {
            selection: "prod".to_owned(),
            protocol: SESSION_PROTOCOL_SSH.to_owned(),
        };
        assert_eq!(resolve.validate_basic(), Ok(()));
        let bad = ResolveSessionRequest {
            protocol: "vnc".to_owned(),
            ..resolve
        };
        assert!(bad.validate_basic().is_err());

        let key = SignerKeyInfo {
            id: "k1".to_owned(),
            algorithm: SIGN_ALGORITHM_SSH_ED25519.to_owned(),
            public_key_base64: "AAAA".to_owned(),
            label: "Primary".to_owned(),
        };
        let key_back: SignerKeyInfo =
            serde_json::from_value(serde_json::to_value(&key).expect("key json"))
                .expect("key back");
        assert_eq!(key_back, key);

        let sign_response = SignResponse {
            signature_base64: "c2ln".to_owned(),
        };
        let sign_back: SignResponse =
            serde_json::from_value(serde_json::to_value(&sign_response).expect("sign json"))
                .expect("sign back");
        assert_eq!(sign_back, sign_response);

        let panel = PanelContribution {
            id: "main".to_owned(),
            title: "Demo".to_owned(),
            description: "Demo panel".to_owned(),
        };
        let panel_back: PanelContribution =
            serde_json::from_value(serde_json::to_value(&panel).expect("panel json"))
                .expect("panel back");
        assert_eq!(panel_back, panel);

        let action = PanelActionRequest {
            panel_id: "main".to_owned(),
            action: "refresh".to_owned(),
            payload: json!({"page": 2}),
        };
        let action_back: PanelActionRequest =
            serde_json::from_value(serde_json::to_value(&action).expect("action json"))
                .expect("action back");
        assert_eq!(action_back, action);

        let open = PanelOpenRequest {
            panel_id: "main".to_owned(),
        };
        let open_back: PanelOpenRequest =
            serde_json::from_value(serde_json::to_value(&open).expect("open json"))
                .expect("open back");
        assert_eq!(open_back, open);

        assert!(is_session_protocol(SESSION_PROTOCOL_SERIAL));
        assert!(!is_session_protocol("vnc"));
    }

    #[test]
    fn projection_defaults_missing_fields() {
        let empty: PluginUiProjection =
            serde_json::from_value(json!({})).expect("empty projection");
        assert_eq!(empty, PluginUiProjection::default());
        assert_eq!(empty.version, 0);
        assert_eq!(empty.management_revision, 0);
        assert!(empty.management_error.is_empty());
        let card: PluginCard = serde_json::from_value(json!({"id": "demo"})).expect("card");
        assert!(card.title.is_empty());
        assert!(!card.enabled);
        assert!(card.settings.is_empty());

        let projection = PluginUiProjection {
            version: PROJECTION_VERSION,
            management_revision: 4,
            management_error: "Could not install plugin: duplicate".to_owned(),
            plugins: vec![PluginCard {
                id: "demo".to_owned(),
                title: "Demo".to_owned(),
                description: "Demo plugin".to_owned(),
                version: "1.0.0".to_owned(),
                enabled: true,
                status: "ready".to_owned(),
                error: String::new(),
                settings: vec![PluginSettingView {
                    id: "enabled".to_owned(),
                    label: "Enabled".to_owned(),
                    description: String::new(),
                    kind: FIELD_KIND_TOGGLE.to_owned(),
                    value: "true".to_owned(),
                    has_value: true,
                    options: Vec::new(),
                    selected: String::new(),
                    error: String::new(),
                }],
                dirty: false,
                busy: false,
            }],
            active_prompt: Some(PluginPromptView {
                id: "prompt-1".to_owned(),
                window_id: 7,
                tab_id: Some("tab-1".to_owned()),
                operation_id: 11,
                revision: 2,
                title: "Connect".to_owned(),
                body: String::new(),
                fields: vec![PluginFieldView {
                    id: "host".to_owned(),
                    label: "Host".to_owned(),
                    description: String::new(),
                    kind: FIELD_KIND_TEXT.to_owned(),
                    value: "example.com".to_owned(),
                    placeholder: String::new(),
                    options: Vec::new(),
                    error: String::new(),
                }],
                items: Vec::new(),
                confirm_label: "Connect".to_owned(),
                cancel_label: String::new(),
                image_asset_id: None,
                link: None,
                busy: false,
            }),
            panes: vec![PluginPaneView {
                id: "pane-1".to_owned(),
                plugin_id: "demo".to_owned(),
                title: "Demo".to_owned(),
                body: String::new(),
                content: Some("hello".to_owned()),
                busy: false,
                error: None,
            }],
        };
        let back: PluginUiProjection =
            serde_json::from_value(serde_json::to_value(&projection).expect("projection json"))
                .expect("projection back");
        assert_eq!(back, projection);
    }
}

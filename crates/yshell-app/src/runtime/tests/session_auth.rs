//! Saved-session auth profiles: secrets, password/keyboard-interactive prompts and retries.

use std::{fs, sync::Arc};
use tempfile::tempdir;
use yshell_config::{
    AuthMethod as ConfigAuthMethod, AuthProfile, ConfigDocument, ConfigStore, FolderProfile,
    HostKeyPolicy as ConfigHostKeyPolicy, KeyProfile, QuickConnectTarget,
};
use yshell_secret::{FakeKeychain, Keychain, SecretRef, SecretString};
use yshell_ssh::{AuthMethod as SshAuthMethod, HostKeyPolicy};

use super::*;

#[test]
fn quick_connect_enters_runtime_pipeline() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");

    let projection = runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    assert_eq!(projection.active_session_kind_text, "session");
    assert!(projection
        .active_session_name_text
        .contains("alice@example.com:2200"));
    assert_eq!(projection.tab_state_text, "connected");
    // D15：连接成功写用户向文案（kind 供 Slint @tr 模板映射）。
    assert_eq!(projection.status_kind, "session-connected");
    assert!(projection
        .status_text
        .contains("Connected to alice@example.com:2200"));
    assert!(projection.tab_name_text.contains("alice@example.com:2200"));
    assert!(projection
        .terminal_body_text
        .contains("Test shell established"));
    assert_eq!(runtime.emitted_events().len(), 1);
}

#[test]
fn hydrates_saved_sessions_from_config() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(
        QuickConnectTarget {
            username: Some("ops".to_owned()),
            host: "saved.example.test".to_owned(),
            port: 22,
        }
        .into_session_profile("saved-session-1"),
    );
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    assert_eq!(runtime.saved_session_profiles().len(), 1);
    let projection = runtime.projection();
    assert_eq!(projection.active_session_kind_text, "saved-sessions");
    assert_eq!(projection.saved_session_count, 1);
    assert!(projection
        .saved_session_selection_name_text
        .contains("saved.example.test"));
    assert!(projection
        .saved_session_selection_kind_text
        .contains("profile"));
    assert!(projection
        .saved_session_inventory_rows_text
        .contains("[folder] Saved Sessions"));
}

#[test]
fn saved_session_agent_auth_profile_is_applied_to_runtime_shell_config() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-agent".to_owned(),
        AuthProfile {
            id: "auth-agent".to_owned(),
            name: "Agent".to_owned(),
            method: ConfigAuthMethod::Agent,
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "agent.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-agent");
    profile.auth_profile_id = Some("auth-agent".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-agent")
        .expect("open saved session");

    let session_key = runtime.active_session_key().expect("active session");
    let runtime_session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        runtime_session.ssh_config.auth,
        SshAuthMethod::Agent { ref username } if username == "ops"
    ));
    assert_eq!(
        runtime_session.ssh_config.host_key_policy,
        HostKeyPolicy::Strict
    );
}

#[test]
fn saved_session_host_key_policy_is_applied_to_runtime_shell_config() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut profile = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "host-key.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-host-key");
    profile.host_key_policy = Some(ConfigHostKeyPolicy::TrustOnFirstUse);
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-host-key")
        .expect("open saved session");

    let session_key = runtime.active_session_key().expect("active session");
    let runtime_session = runtime.sessions.get(&session_key).expect("runtime session");
    assert_eq!(
        runtime_session.ssh_config.host_key_policy,
        HostKeyPolicy::TrustOnFirstUse
    );
}

#[test]
fn runtime_shell_config_carries_host_key_policy_before_connect() {
    // D7：密码挂起前的主机密钥探针读取 `runtime.ssh_config`（activate 之后才被
    // resolved 配置覆盖），所以 `from_profile` 必须先把会话策略装进运行时配置，
    // 否则探针退回 Strict，对 accept_any_for_testing 会话错误地弹确认框。
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut profile = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "probe.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-probe");
    profile.host_key_policy = Some(ConfigHostKeyPolicy::AcceptAnyForTesting);
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let profile = document.find_session("saved-probe").expect("session");
    let runtime_session = SessionRuntime::from_profile(profile, 0);
    assert_eq!(
        runtime_session.ssh_config.host_key_policy,
        HostKeyPolicy::AcceptAnyForTesting
    );
}

#[test]
fn saved_session_password_auth_profile_uses_secret_from_keychain() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let secret_ref = SecretRef::new("fake://yshell/password");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    keychain
        .put(secret_ref.clone(), SecretString::from("hunter2"))
        .expect("put secret");

    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: secret_ref.as_str().to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-password")
        .expect("open saved session");

    let session_key = runtime.active_session_key().expect("active session");
    let runtime_session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        runtime_session.ssh_config.auth,
        SshAuthMethod::Password {
            ref username,
            ref password
        } if username == "root" && password == "hunter2"
    ));
}

#[test]
fn saved_session_keyboard_interactive_auth_profile_uses_secret_from_keychain() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let secret_ref = SecretRef::new("fake://yshell/keyboard-interactive");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    keychain
        .put(secret_ref.clone(), SecretString::from("one-time-secret"))
        .expect("put secret");

    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-kbdint".to_owned(),
        AuthProfile {
            id: "auth-kbdint".to_owned(),
            name: "Keyboard Interactive".to_owned(),
            method: ConfigAuthMethod::KeyboardInteractive {
                secret_key: secret_ref.as_str().to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "kbdint.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-kbdint");
    profile.auth_profile_id = Some("auth-kbdint".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-kbdint")
        .expect("open saved session");

    let session_key = runtime.active_session_key().expect("active session");
    let runtime_session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        runtime_session.ssh_config.auth,
        SshAuthMethod::KeyboardInteractive {
            ref username,
            ref secret
        } if username == "root" && secret == "one-time-secret"
    ));
}

#[test]
fn saved_session_private_key_auth_profile_resolves_passphrase_secret() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let secret_ref = SecretRef::new("fake://yshell/passphrase");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    keychain
        .put(secret_ref.clone(), SecretString::from("open-sesame"))
        .expect("put secret");

    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-key".to_owned(),
        AuthProfile {
            id: "auth-key".to_owned(),
            name: "Private Key".to_owned(),
            method: ConfigAuthMethod::PrivateKey {
                key_id: None,
                path: "/tmp/id_ed25519".to_owned(),
                passphrase_secret_key: Some(secret_ref.as_str().to_owned()),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("deploy".to_owned()),
        host: "key.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-key");
    profile.auth_profile_id = Some("auth-key".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-key")
        .expect("open saved session");

    let session_key = runtime.active_session_key().expect("active session");
    let runtime_session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        runtime_session.ssh_config.auth,
        SshAuthMethod::PrivateKey {
            ref username,
            ref key_path,
            ref passphrase
        } if username == "deploy"
            && key_path == "/tmp/id_ed25519"
            && passphrase.as_deref() == Some("open-sesame")
    ));
}

#[test]
fn saved_session_password_auth_profile_prompts_without_keychain() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 2200,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let projection = runtime
        .open_saved_session("saved-password")
        .expect("missing password should suspend the connection, not error");

    // 投影：弹窗可见 + user@host:port 文案；连接尚未创建。
    assert!(projection.password_prompt_visible);
    assert_eq!(
        projection.password_prompt_host_text,
        "root@password.example.test:2200"
    );
    assert!(projection.status_text.contains("Password required"));
    // The prompt is bound to a fresh new page whose local shell is already
    // running underneath; no remote runtime exists yet.
    let underlying = runtime.active_session_id.clone().expect("local shell page");
    assert!(runtime.sessions[&underlying].is_local());
    assert_eq!(runtime.tabs.len(), 1);

    // 合成认证错误驱动弹窗，副标题只应出现一次端口。
    let pending = runtime
        .pending_password_prompt
        .as_ref()
        .expect("pending password prompt");
    assert_eq!(pending.profile_id, "saved-password");
    assert_eq!(pending.host, "password.example.test");
    assert_eq!(pending.port, 2200);
    assert_eq!(pending.username, "root");
    assert_eq!(pending.auth_method, PendingPasswordAuthMethod::Password);
    assert_eq!(pending.reuse_tab_id, runtime.active_tab_id.clone());
    assert_eq!(
        pending.view_mode,
        crate::session_runtime::SessionViewMode::Terminal
    );
}

#[test]
fn submit_password_retries_saved_session_and_connects() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");
    let config_before = fs::read(temp.path().join("config.toml")).expect("read config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("open saved session");
    assert!(prompted.password_prompt_visible);

    // 测试壳：带密码重试后进入 connected。
    // 说明：测试壳不校验密码正确性，"密码错误 → 认证失败"只能在真实 SSH 上验证；
    // 这里断言的是"挂起 → 重试 → 连接成功"这条状态机，以及密码不写密钥库/配置文件。

    let projection = runtime
        .submit_password("hunter2")
        .expect("submit password should retry the connection");
    assert!(!projection.password_prompt_visible);
    assert!(projection.has_active_session);
    assert!(projection.active_session_connected);
    assert_eq!(projection.active_session_state_text, "connected");
    assert!(runtime.pending_password_prompt.is_none());

    // 密码只存在于本次运行时的 ssh 配置里；密钥库与配置文件都不应被写入。
    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        session.ssh_config.auth,
        SshAuthMethod::Password {
            ref username,
            ref password
        } if username == "root" && password == "hunter2"
    ));
    assert!(runtime.keychain.is_none());
    let config_after = fs::read(temp.path().join("config.toml")).expect("read config");
    assert_eq!(
        config_before, config_after,
        "password retry must not write config"
    );
    assert!(
        !fs::read_dir(temp.path())
            .expect("temp dir")
            .flatten()
            .any(|entry| entry.file_name() == "secret-store.toml"),
        "password retry must not create a secret store"
    );
}

#[test]
fn submit_password_reports_failure_and_closes_prompt_when_target_is_gone() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("open saved session");
    assert!(prompted.password_prompt_visible);

    // 弹窗挂起后目标被删掉：重试失败写进 status_text，弹窗关闭。
    let deleted = runtime
        .delete_selected_saved_session()
        .expect("delete the prompted saved session");
    assert!(!deleted.has_saved_selection);

    let projection = runtime
        .submit_password("hunter2")
        .expect("failure is reported through the projection");
    assert!(!projection.password_prompt_visible);
    // The new page's local shell stays underneath; no remote runtime exists.
    assert!(projection.has_active_session);
    let active_key = runtime.active_session_key().expect("local shell page");
    assert!(runtime.sessions[&active_key].is_local());
    assert!(projection.status_text.contains("Could not connect"));
    assert!(runtime.pending_password_prompt.is_none());
}

#[test]
fn submit_password_reports_auth_failure_from_real_ssh() {
    // 真实 SSH + 本地 TCP 探针：握手必失败，用来验证"密码重试失败"会写入 status_text。

    let (port, accept_handle) = start_tcp_probe_target();
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("alice".to_owned()),
        host: "127.0.0.1".to_owned(),
        port,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    runtime.force_real_ssh_in_tests = true;
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("open saved session");
    assert!(prompted.password_prompt_visible);

    let projection = runtime
        .submit_password("wrong-password")
        .expect("retry reports failure through the projection");
    accept_handle.join().expect("accept thread");

    assert!(!projection.password_prompt_visible);
    // A failed password retry falls back to a local shell in the new page
    // instead of leaving a dead failed tab.
    assert_eq!(projection.tab_state_text, "connected");
    let active_row = projection
        .tabs
        .iter()
        .find(|row| row.active)
        .expect("active tab");
    assert!(active_row.local_shell_fallback);
    assert_eq!(active_row.connection_badge, "disconnected");
    assert!(projection.status_text.contains("Could not connect"));
    // D1：内部失败诊断不再写进终端网格。
    assert!(!projection
        .terminal_body_text
        .contains("Shell runtime failed"));
    assert!(runtime.pending_password_prompt.is_none());
    // Failed password retry keeps only the local Connecting line; no success
    // notice or escape hint is written into the fallback screen.
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    let fallback_text = runtime.sessions[&fallback_key].visible_text();
    assert!(
        fallback_text
            .lines()
            .any(|line| line == format!("Connecting to 127.0.0.1:{port}...")),
        "{fallback_text}"
    );
    assert!(
        !fallback_text.contains("Connection established."),
        "{fallback_text}"
    );
    assert!(!fallback_text.contains("Ctrl+Alt+]"), "{fallback_text}");
}

#[test]
fn cancel_password_prompt_clears_pending_state() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.pending_password_prompt = Some(PendingPasswordPrompt {
        profile_id: "saved-password".to_owned(),
        host: "password.example.test".to_owned(),
        port: 22,
        username: "root".to_owned(),
        auth_method: PendingPasswordAuthMethod::KeyboardInteractive,
        reuse_tab_id: None,
        view_mode: crate::session_runtime::SessionViewMode::Terminal,
    });
    assert!(runtime.projection().password_prompt_visible);
    assert_eq!(
        runtime.projection().password_prompt_host_text,
        "root@password.example.test:22"
    );

    let projection = runtime.cancel_password_prompt();
    assert!(!projection.password_prompt_visible);
    assert!(projection.password_prompt_host_text.is_empty());
    assert!(runtime.pending_password_prompt.is_none());

    // 没有挂起目标时提交密码是显式错误（UI 层不应触发）。
    let error = runtime
        .submit_password("hunter2")
        .expect_err("submit without a pending prompt must fail");
    assert!(error.to_string().contains("no password prompt is pending"));
}

#[test]
fn saved_session_keyboard_interactive_auth_prompts_without_keychain() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-kbdint".to_owned(),
        AuthProfile {
            id: "auth-kbdint".to_owned(),
            name: "Keyboard Interactive".to_owned(),
            method: ConfigAuthMethod::KeyboardInteractive {
                secret_key: "fake://yshell/missing-kbdint".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("ops".to_owned()),
        host: "kbdint.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-kbdint");
    profile.auth_profile_id = Some("auth-kbdint".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let projection = runtime
        .open_saved_session("saved-kbdint")
        .expect("keyboard-interactive should prompt too");
    assert!(projection.password_prompt_visible);
    assert_eq!(
        runtime
            .pending_password_prompt
            .as_ref()
            .map(|prompt| prompt.auth_method),
        Some(PendingPasswordAuthMethod::KeyboardInteractive)
    );
}

/// D6：认证弹窗副标题 `user@host:port` 只允许出现一次端口（回归 B ）。 高：
/// `tester@127.0.0.1:2222:2222`）。
#[test]
fn auth_prompt_host_shows_port_once() {
    use crate::runtime::connection::AuthPromptContext;
    use yshell_ssh::{AuthMethods, AuthProblemKind, SshError, SshErrorKind};

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let _ = runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");

    // D6：生产路径与测试共用 `AuthPromptContext::for_runtime`（host 只放裸主机），
    // 挂起目标保存了重试所需的最小上下文。
    let context = AuthPromptContext::for_runtime(&session_key, session);
    assert_eq!(context.host, "example.com");
    let error = SshError::new(SshErrorKind::Authentication, "denied").with_auth_context(
        Some(AuthMethods::parse("password").expect("methods")),
        AuthProblemKind::InvalidCredentials,
    );
    assert!(runtime.apply_auth_prompt_from_error(context, &error));

    let projection = runtime.projection();
    assert!(projection.auth_prompt_visible);
    assert_eq!(projection.auth_prompt_host_text, "alice@example.com:2200");

    // 密码挂起路径同样只拼一次端口。
    let prompt = PendingPasswordPrompt {
        profile_id: "saved-password".to_owned(),
        host: "example.com".to_owned(),
        port: 2200,
        username: "alice".to_owned(),
        auth_method: PendingPasswordAuthMethod::Password,
        reuse_tab_id: None,
        view_mode: crate::session_runtime::SessionViewMode::Terminal,
    };
    assert_eq!(prompt.host_text(), "alice@example.com:2200");
}

/// SSH-1：保存的会话只写 `key_id`；连接时由运行时物化托管密钥材料并复用密钥管理器
/// 里保存的口令（secret store）。
#[test]
fn saved_session_managed_key_resolves_material_and_stored_passphrase() {
    let temp = tempdir().expect("tempdir");
    let material_ref = "local://yshell/keys/key-1/material";
    let passphrase_ref = "local://yshell/keys/key-1/passphrase";
    let material = "-----BEGIN OPENSSH PRIVATE KEY-----\nmanaged-key-material\n-----END OPENSSH PRIVATE KEY-----\n";
    let keychain_inner = FakeKeychain::new("master");
    keychain_inner
        .put(SecretRef::new(material_ref), SecretString::from(material))
        .expect("seed key material");
    keychain_inner
        .put(
            SecretRef::new(passphrase_ref),
            SecretString::from("key-pass"),
        )
        .expect("seed key passphrase");
    let keychain: Arc<dyn Keychain> = Arc::new(keychain_inner);

    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.keys.push(KeyProfile {
        id: "key-1".to_owned(),
        label: "Managed".to_owned(),
        algorithm: "ssh-ed25519".to_owned(),
        fingerprint: "SHA256:test".to_owned(),
        public_key: String::new(),
        secret_ref: material_ref.to_owned(),
        passphrase_secret_ref: None,
        comment: None,
    });
    document.auth_profiles.insert(
        "auth-key".to_owned(),
        AuthProfile {
            id: "auth-key".to_owned(),
            name: "Managed Key".to_owned(),
            method: ConfigAuthMethod::PrivateKey {
                key_id: Some("key-1".to_owned()),
                path: String::new(),
                passphrase_secret_key: None,
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("deploy".to_owned()),
        host: "managed-key.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-managed-key");
    profile.auth_profile_id = Some("auth-key".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-managed-key")
        .expect("open managed-key session");

    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    match &session.ssh_config.auth {
        SshAuthMethod::PrivateKey {
            key_path,
            passphrase,
            ..
        } => {
            let expected_path = temp.path().join("keys").join("key-1.key");
            assert_eq!(key_path, &expected_path.display().to_string());
            assert_eq!(
                fs::read_to_string(&expected_path).expect("materialized key"),
                material
            );
            assert_eq!(passphrase.as_deref(), Some("key-pass"));
        }
        other => panic!("expected private key auth, got {other:?}"),
    }
}

/// SSH-1：旧 path-only 配置继续可连接（不回退到空路径），口令仍从 secret store 解析。
#[test]
fn saved_session_legacy_key_path_stays_connectable() {
    let temp = tempdir().expect("tempdir");
    let secret_ref = SecretRef::new("fake://yshell/legacy-key-passphrase");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    keychain
        .put(secret_ref.clone(), SecretString::from("open-sesame"))
        .expect("put secret");

    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-key".to_owned(),
        AuthProfile {
            id: "auth-key".to_owned(),
            name: "Legacy Key".to_owned(),
            method: ConfigAuthMethod::PrivateKey {
                key_id: None,
                path: "/legacy/id_ed25519".to_owned(),
                passphrase_secret_key: Some(secret_ref.as_str().to_owned()),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("deploy".to_owned()),
        host: "legacy-key.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-legacy-key");
    profile.auth_profile_id = Some("auth-key".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-legacy-key")
        .expect("open legacy-key session");

    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    match &session.ssh_config.auth {
        SshAuthMethod::PrivateKey {
            key_path,
            passphrase,
            ..
        } => {
            assert_eq!(key_path, "/legacy/id_ed25519");
            assert_eq!(passphrase.as_deref(), Some("open-sesame"));
        }
        other => panic!("expected legacy private key auth, got {other:?}"),
    }
}

/// 密码是逐字节值：手输密码带首尾空格时必须原样送给服务器。
///
/// 旧实现 `password_text.trim()` 会把首尾空格吃掉，服务器只回一个笼统的
/// "authentication failed"，看起来就像密码填错了。
#[test]
fn submit_password_keeps_surrounding_whitespace() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("open saved session");
    assert!(prompted.password_prompt_visible);

    let projection = runtime
        .submit_password("  hunter2  ")
        .expect("submit password should retry the connection");
    assert!(!projection.password_prompt_visible);
    assert!(projection.active_session_connected);

    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        session.ssh_config.auth,
        SshAuthMethod::Password {
            ref username,
            ref password
        } if username == "root" && password == "  hunter2  "
    ));
}

/// 密钥库里存了一个空值（或是空条目）时，不能再把空串当密码发出去，也不能
/// 让"已配置密码"的会话静默变成"请输入密码"——这里保证会走密码弹窗而不是
/// 一次注定失败的连接。
#[test]
fn saved_session_password_with_empty_secret_prompts_instead_of_connecting() {
    let temp = tempdir().expect("tempdir");
    let secret_ref = SecretRef::new("fake://yshell/empty-password");
    let keychain = FakeKeychain::new("master");
    keychain
        .put(secret_ref.clone(), SecretString::from(""))
        .expect("seed empty secret");
    let keychain: Arc<dyn Keychain> = Arc::new(keychain);

    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: secret_ref.as_str().to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "empty-password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-empty-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let error = runtime
        .resolve_secret_value(secret_ref.as_str())
        .expect_err("an empty stored secret is not a usable password");
    assert!(error.to_string().contains("empty"), "unexpected: {error}");

    let projection = runtime
        .open_saved_session("saved-empty-password")
        .expect("empty secret should suspend, not connect with an empty password");
    assert!(projection.password_prompt_visible);
    let underlying = runtime.active_session_id.clone().expect("local shell page");
    assert!(runtime.sessions[&underlying].is_local());
    assert_eq!(
        runtime
            .pending_password_prompt
            .as_ref()
            .and_then(|prompt| prompt.reuse_tab_id.clone()),
        runtime.active_tab_id.clone()
    );
}

/// 服务器拒绝"会话里保存的密码"时，认证弹窗必须说清楚是已存密码被拒，
/// 而不是让用户以为要从头输入凭据。
#[test]
fn rejected_saved_password_is_reported_as_saved_password_in_the_auth_prompt() {
    use crate::runtime::connection::AuthPromptContext;
    use yshell_ssh::{AuthMethods, AuthProblemKind, SshError, SshErrorKind};

    let temp = tempdir().expect("tempdir");
    let secret_ref = SecretRef::new("fake://yshell/saved-password");
    let keychain = FakeKeychain::new("master");
    keychain
        .put(secret_ref.clone(), SecretString::from("right-password"))
        .expect("seed secret");
    let keychain: Arc<dyn Keychain> = Arc::new(keychain);

    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: secret_ref.as_str().to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "saved-password.example.test".to_owned(),
        port: 22,
    }
    .into_session_profile("saved-stored-password");
    profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    let _ = runtime
        .open_saved_session("saved-stored-password")
        .expect("open saved session");
    let session_key = runtime.active_session_key().expect("active session");
    let context = {
        let session = runtime.sessions.get(&session_key).expect("runtime session");
        AuthPromptContext::for_runtime(&session_key, session)
    };

    let error = SshError::new(SshErrorKind::Authentication, "denied").with_auth_context(
        Some(AuthMethods::parse("password").expect("methods")),
        AuthProblemKind::InvalidCredentials,
    );
    assert!(runtime.apply_auth_prompt_from_error(context, &error));

    let projection = runtime.projection();
    assert!(projection.auth_prompt_visible);
    assert!(
        projection
            .auth_prompt_problem_text
            .contains("saved in this session's profile"),
        "unexpected problem text: {}",
        projection.auth_prompt_problem_text
    );
}

/// 后台连接任务卡死（worker 没起来 / 排在别的卡死任务后面）时，看门狗必须把
/// 会话从 Connecting 拉出来，而不是让 overlay 永远停在 TCP 阶段。
#[test]
fn stalled_connect_jobs_are_failed_by_the_watchdog() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    // 真实地走一遍运行时激活路径，让 core dispatcher 认识这个会话
    // （否则失败状态无法回填）。
    let _ = runtime
        .handle_quick_connect("alice@stalled.example.test:22")
        .expect("quick connect");
    let session_key = runtime.active_session_key().expect("active session");
    assert!(!runtime.expire_stalled_connect_jobs());

    runtime
        .connect_job_started
        .insert(session_key.clone(), std::time::Instant::now());
    assert!(!runtime.expire_stalled_connect_jobs());

    runtime.connect_job_started.insert(
        session_key.clone(),
        std::time::Instant::now() - Duration::from_secs(60 * 60),
    );
    assert!(runtime.expire_stalled_connect_jobs());
    // A stalled attempt ends in a fallback local shell in the same tab instead
    // of leaving a dead failed runtime behind.
    assert!(!runtime.sessions.contains_key(&session_key));
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    let session = runtime
        .sessions
        .get(&fallback_key)
        .expect("fallback session");
    assert!(session.is_local());
    assert_eq!(session.state_label(), "connected");
    assert_eq!(session.connection_stage, "");
    assert_eq!(
        runtime
            .projection()
            .tabs
            .iter()
            .find(|row| row.active)
            .expect("active tab")
            .connection_badge,
        "disconnected"
    );
    assert!(runtime.connect_job_started.is_empty());
    // 已经处理过：再次 tick 是空转。
    assert!(!runtime.expire_stalled_connect_jobs());
}

#[test]
fn cancel_and_password_failure_on_a_reused_disconnected_sftp_tab_keep_sftp_honest() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: "fake://yshell/missing".to_owned(),
            },
        },
    );
    let mut password_profile = QuickConnectTarget {
        username: Some("root".to_owned()),
        host: "password.example.test".to_owned(),
        port: 2200,
    }
    .into_session_profile("saved-password");
    password_profile.auth_profile_id = Some("auth-password".to_owned());
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions.push(yshell_config::SessionProfile::new(
        "saved-sftp",
        "SFTP Edge",
        "sftp.example.test",
    ));
    folder.sessions.push(password_profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");

    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("runtime without keychain");
    let sftp_tab = runtime
        .open_saved_session_sftp("saved-sftp")
        .expect("open sftp")
        .active_tab_id;
    let sftp_key = runtime.active_session_key().expect("sftp session");
    runtime
        .disconnect_session_by_key(&sftp_key)
        .expect("disconnect sftp");
    assert_eq!(
        runtime.sessions[&sftp_key].state,
        yshell_core::SessionState::Disconnected
    );
    let tab_is_sftp = |runtime: &AppRuntime| {
        runtime
            .tabs
            .iter()
            .find(|tab| tab.tab_id == sftp_tab)
            .expect("sftp tab")
            .is_sftp()
    };
    assert!(tab_is_sftp(&runtime));

    // A password-prompted saved session reuses the disconnected SFTP tab as
    // its landing page. Cancelling must not replace the honest SFTP view.
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("password prompt");
    assert!(prompted.password_prompt_visible);
    assert_eq!(
        runtime
            .pending_password_prompt
            .as_ref()
            .and_then(|prompt| prompt.reuse_tab_id.clone()),
        Some(sftp_tab.clone())
    );
    assert!(
        !runtime.tab_reusable_for_new_session(&sftp_tab),
        "a reused disconnected SFTP tab waiting for a password must not be reused again"
    );
    assert_eq!(runtime.reusable_active_tab_id(), None);
    let cancelled = runtime.cancel_password_prompt();
    assert!(!cancelled.password_prompt_visible);
    assert_eq!(cancelled.status_kind, "session-password-canceled");
    assert_eq!(
        runtime.active_session_id.as_deref(),
        Some(sftp_key.as_str())
    );
    assert!(runtime.sessions.contains_key(&sftp_key));
    assert!(runtime.sessions[&sftp_key].is_sftp());
    assert_eq!(
        runtime.sessions[&sftp_key].state,
        yshell_core::SessionState::Disconnected
    );
    assert!(!runtime.tabs[0].local_shell_fallback);
    assert!(tab_is_sftp(&runtime));

    // Prompt again, then make the saved target disappear: submitting the
    // password fails before connecting and must also keep the honest SFTP view.
    let prompted = runtime
        .open_saved_session("saved-password")
        .expect("password prompt again");
    assert!(prompted.password_prompt_visible);
    for folder in &mut runtime.config_document.folders {
        folder
            .sessions
            .retain(|profile| profile.id != "saved-password");
    }
    let failed = runtime
        .submit_password("hunter2")
        .expect("failure is reported through the projection");
    assert!(!failed.password_prompt_visible);
    assert!(runtime.pending_password_prompt.is_none());
    assert_eq!(
        runtime.active_session_id.as_deref(),
        Some(sftp_key.as_str())
    );
    assert!(runtime.sessions.contains_key(&sftp_key));
    assert!(runtime.sessions[&sftp_key].is_sftp());
    assert_eq!(
        runtime.sessions[&sftp_key].state,
        yshell_core::SessionState::Disconnected
    );
    assert!(!runtime.tabs[0].local_shell_fallback);
    assert!(tab_is_sftp(&runtime));
}

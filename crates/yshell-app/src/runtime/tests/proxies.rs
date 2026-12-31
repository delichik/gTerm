//! NET-1：代理管理器生命周期、引用删除（D8）与后台测试动作。

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
    thread,
    time::Duration,
};

use tempfile::tempdir;
use yshell_config::{
    ConfigDocument, ConfigStore, FolderProfile, ProxyProfile, ProxyProtocol, SessionProfile,
};
use yshell_secret::{FakeKeychain, Keychain};

use super::*;

fn proxy_profile(id: &str, name: &str, host: &str, port: u16) -> ProxyProfile {
    ProxyProfile {
        id: id.to_owned(),
        name: name.to_owned(),
        plugin_id: None,
        protocol: ProxyProtocol::Socks5,
        host: host.to_owned(),
        port,
        username: Some("proxy-user".to_owned()),
        resolve_dns_by_proxy: true,
        password_secret_key: None,
    }
}

fn store_with_proxies(
    config_dir: &std::path::Path,
    proxies: Vec<ProxyProfile>,
    sessions: Vec<SessionProfile>,
) -> ConfigStore {
    let store = ConfigStore::new(config_dir);
    let mut document = ConfigDocument::default();
    for proxy in proxies {
        document.proxy_profiles.insert(proxy.id.clone(), proxy);
    }
    let mut folder = FolderProfile::new("saved-sessions", "Saved Sessions");
    folder.sessions = sessions;
    document.folders.push(folder);
    store.save_all(&document).expect("save config");
    store
}

#[test]
fn proxy_manager_create_edit_duplicate_delete() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = file_keychain_runtime(temp.path());

    let opened = runtime.open_proxies_manager();
    assert!(opened.proxies_modal_visible);
    assert!(!opened.proxies_editor_visible);
    assert!(opened.proxies_editor_is_new);

    let new_draft = runtime.start_new_proxy();
    assert!(new_draft.proxies_editor_visible);
    let _ = runtime.update_proxy_editor_name("Corp SOCKS");
    let _ = runtime.update_proxy_editor_host("127.0.0.1");
    let _ = runtime.update_proxy_editor_port("1080");
    let _ = runtime.update_proxy_editor_username("proxy-user");
    let _ = runtime.update_proxy_editor_password("proxy-secret");
    let projection = runtime.save_proxy_editor();
    assert!(
        projection.proxies_modal_visible,
        "Save keeps the Proxies Manager open"
    );
    assert!(
        !projection.proxies_editor_visible,
        "Save closes only the ProxyEditorWindow sub-dialog"
    );
    assert_eq!(runtime.config_document.proxy_profiles.len(), 1);
    assert_eq!(projection.proxies_selected_index, 0);
    assert_eq!(projection.proxies_rows.len(), 1);
    assert_eq!(projection.proxies_rows[0].name, "Corp SOCKS");
    assert_eq!(projection.proxies_rows[0].address, "127.0.0.1:1080");
    assert!(projection.proxies_rows[0].password_stored);
    assert!(projection.proxies_rows[0].dns_by_proxy);
    let proxy_id = projection.proxies_editor_id_text.clone();
    assert!(
        proxy_id.starts_with("proxy-")
            && proxy_id["proxy-".len()..].len() == 8
            && proxy_id["proxy-".len()..]
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "unexpected proxy id {proxy_id}"
    );
    let secret_key = runtime
        .config_document
        .proxy_profiles
        .get(&proxy_id)
        .and_then(|profile| profile.password_secret_key.clone())
        .expect("password secret ref");
    assert_eq!(
        runtime
            .resolve_secret_value(&secret_key)
            .expect("stored proxy password"),
        "proxy-secret"
    );
    let store_contents =
        std::fs::read_to_string(temp.path().join("secret-store.toml")).expect("read store");
    assert!(!store_contents.contains("proxy-secret"));

    // 编辑同一条：打开编辑子窗，保存后子窗关闭、管理器仍打开，id 不变。
    let _ = runtime.open_proxies_manager();
    let editing = runtime.begin_edit_proxy();
    assert!(editing.proxies_editor_visible);
    let _ = runtime.update_proxy_editor_name("Corp SOCKS (edited)");
    let _ = runtime.update_proxy_editor_host("10.0.0.5");
    let _ = runtime.update_proxy_editor_port("1081");
    let projection = runtime.save_proxy_editor();
    assert!(projection.proxies_modal_visible);
    assert!(!projection.proxies_editor_visible);
    assert_eq!(runtime.config_document.proxy_profiles.len(), 1);
    assert_eq!(projection.proxies_rows[0].name, "Corp SOCKS (edited)");
    assert_eq!(projection.proxies_rows[0].address, "10.0.0.5:1081");
    assert_eq!(projection.proxies_editor_id_text, proxy_id);
    assert!(temp
        .path()
        .join("proxies/Corp SOCKS (edited).toml")
        .exists());
    if let Ok(config_toml) = std::fs::read_to_string(temp.path().join("config.toml")) {
        assert!(!config_toml.contains("[proxy_profiles"));
    }

    // 复制：新 id + 复制口令，且不弹出编辑子窗。
    let _ = runtime.open_proxies_manager();
    let projection = runtime.duplicate_selected_proxy();
    assert!(!projection.proxies_editor_visible);
    assert_eq!(runtime.config_document.proxy_profiles.len(), 2);
    assert_eq!(projection.proxies_rows.len(), 2);
    let copy = runtime
        .config_document
        .proxy_profiles
        .values()
        .find(|profile| profile.id != proxy_id)
        .expect("duplicated profile")
        .clone();
    assert_eq!(copy.name, "Corp SOCKS (edited) copy");
    let copy_secret = copy
        .password_secret_key
        .as_deref()
        .expect("copied password secret ref");
    assert_eq!(
        runtime
            .resolve_secret_value(copy_secret)
            .expect("copied password"),
        "proxy-secret"
    );

    // 删除未被引用的副本：先确认再删除。
    let copy_index = runtime
        .proxy_row_data()
        .iter()
        .position(|row| row.id == copy.id)
        .expect("copy row") as i32;
    let _ = runtime.select_proxy(copy_index);
    let projection = runtime.request_proxy_remove();
    assert!(!projection.proxies_remove_blocked);
    assert!(projection.proxies_remove_confirm_visible);
    let projection = runtime.confirm_proxy_remove();
    assert!(!projection.proxies_remove_confirm_visible);
    assert_eq!(runtime.config_document.proxy_profiles.len(), 1);
    assert!(!runtime
        .config_document
        .proxy_profiles
        .contains_key(&copy.id));
}

#[test]
fn deleting_a_referenced_proxy_is_blocked_and_can_be_cleared_explicitly() {
    let temp = tempdir().expect("tempdir");
    let mut prod = SessionProfile::new("session-prod", "Prod", "prod.example.test");
    prod.proxy_profile_id = Some("proxy-1".to_owned());
    let mut staging = SessionProfile::new("session-staging", "Staging", "staging.example.test");
    staging.proxy_profile_id = Some("proxy-1".to_owned());
    let other = SessionProfile::new("session-direct", "Direct", "direct.example.test");
    store_with_proxies(
        temp.path(),
        vec![proxy_profile("proxy-1", "Shared SOCKS", "127.0.0.1", 1080)],
        vec![prod, staging, other],
    );

    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime.open_proxies_manager();
    let _ = runtime.select_proxy(0);
    let projection = runtime.request_proxy_remove();

    // D8：阻止删除，并列出引用会话；配置文件保持完整。
    assert!(projection.proxies_remove_blocked);
    assert!(!projection.proxies_remove_confirm_visible);
    assert!(projection.proxies_referencing_text.contains("Prod"));
    assert!(projection.proxies_referencing_text.contains("Staging"));
    assert_eq!(
        projection.proxies_status_kind_text,
        "proxies-remove-blocked"
    );
    assert_eq!(projection.proxies_status_param_1_text, "Shared SOCKS");
    assert!(projection.proxies_status_param_2_text.contains("Prod"));
    assert!(projection.proxies_status_text.contains("Prod"));
    assert!(runtime
        .config_document
        .proxy_profiles
        .contains_key("proxy-1"));

    // 显式"设为无代理"：只清引用，条目保留。
    let projection = runtime.set_referencing_sessions_to_no_proxy();
    assert!(!projection.proxies_remove_blocked);
    assert_eq!(projection.proxies_rows[0].used_by, "");
    let sessions = runtime.saved_session_profiles();
    assert!(sessions
        .iter()
        .all(|session| session.proxy_profile_id.is_none()));
    // BUG-14-A: the cleared references must be persisted to session files,
    // not only mutated in memory, so a reload does not resurrect a dangling
    // proxy reference.
    let reloaded = AppRuntime::new(temp.path().to_path_buf()).expect("reload after clear");
    let persisted = reloaded.saved_session_profiles();
    assert!(persisted
        .iter()
        .all(|session| session.proxy_profile_id.is_none()));
    assert_eq!(
        persisted
            .iter()
            .filter(|session| session.name == "Prod" || session.name == "Staging")
            .count(),
        2
    );
    assert!(reloaded
        .proxy_row_data()
        .iter()
        .all(|row| row.used_by.is_empty()));

    // 现在可以正常确认删除。
    let projection = runtime.request_proxy_remove();
    assert!(!projection.proxies_remove_blocked);
    assert!(projection.proxies_remove_confirm_visible);
    let projection = runtime.confirm_proxy_remove();
    assert!(projection.proxies_rows.is_empty());
    assert!(runtime.config_document.proxy_profiles.is_empty());
    // The removed proxy must not leave dangling references on disk either.
    let reloaded = AppRuntime::new(temp.path().to_path_buf()).expect("reload after delete");
    assert!(reloaded
        .saved_session_profiles()
        .iter()
        .all(|session| session.proxy_profile_id.is_none()));
}

#[test]
fn proxy_test_action_reports_success_and_failure() {
    // 最小 SOCKS5 stub：读取 greeting，回"无需认证"。
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5 stub");
    let port = listener.local_addr().expect("local addr").port();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept probe");
        let mut header = [0u8; 2];
        socket.read_exact(&mut header).expect("greeting header");
        let mut methods = vec![0u8; usize::from(header[1])];
        socket.read_exact(&mut methods).expect("greeting methods");
        socket.write_all(&[0x05, 0x00]).expect("method reply");
    });

    // 关闭一个临时监听器，得到必然拒绝连接的端口。
    let closed = TcpListener::bind(("127.0.0.1", 0)).expect("bind closed port");
    let closed_port = closed.local_addr().expect("local addr").port();
    drop(closed);

    let temp = tempdir().expect("tempdir");
    store_with_proxies(
        temp.path(),
        vec![
            proxy_profile("proxy-broken", "A Broken", "127.0.0.1", closed_port),
            proxy_profile("proxy-ok", "B Working", "127.0.0.1", port),
        ],
        Vec::new(),
    );
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let _ = runtime.open_proxies_manager();
    assert_eq!(runtime.proxy_row_data().len(), 2);

    // 成功路径（SOCKS5 协商，不阻塞 UI：worker + poll）。
    let ok_index = runtime
        .proxy_row_data()
        .iter()
        .position(|row| row.id == "proxy-ok")
        .expect("ok row") as i32;
    let _ = runtime.select_proxy(ok_index);
    let projection = runtime.test_selected_proxy();
    assert!(projection.proxies_test_in_flight);
    runtime.wait_for_proxy_test_result(Duration::from_secs(3));
    let projection = runtime.projection();
    assert!(!projection.proxies_test_in_flight);
    assert!(projection.proxies_test_result_text.contains("Test passed"));
    assert!(projection.proxies_test_result_text.contains("SOCKS5"));
    server.join().expect("socks5 stub");

    // 失败路径：端口拒绝连接，错误可读并回填到页面。
    let broken_index = runtime
        .proxy_row_data()
        .iter()
        .position(|row| row.id == "proxy-broken")
        .expect("broken row") as i32;
    let _ = runtime.select_proxy(broken_index);
    let _ = runtime.test_selected_proxy();
    runtime.wait_for_proxy_test_result(Duration::from_secs(3));
    let projection = runtime.projection();
    assert!(!projection.proxies_test_in_flight);
    assert!(projection.proxies_test_result_text.contains("Test failed"));
    assert!(projection
        .proxies_test_result_text
        .contains("cannot connect to proxy"));
}

#[test]
fn proxy_manager_open_close_and_password_input_hygiene() {
    let temp = tempdir().expect("tempdir");
    store_with_proxies(
        temp.path(),
        vec![proxy_profile("proxy-1", "SOCKS", "127.0.0.1", 1080)],
        Vec::new(),
    );
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("proxy-manager-master"));
    runtime.keychain = Some(RuntimeKeychain(keychain));
    let opened = runtime.open_proxies_manager();
    assert!(opened.proxies_modal_visible);
    assert!(!opened.proxies_editor_visible);
    assert_eq!(opened.proxies_selected_index, 0);

    let editing = runtime.begin_edit_proxy();
    assert!(editing.proxies_editor_visible);
    assert!(!editing.proxies_editor_is_new);
    assert_eq!(editing.proxies_editor_name_text, "SOCKS");

    let _ = runtime.update_proxy_editor_password("typed-but-not-saved");
    let closed = runtime.close_proxies_manager();
    assert!(!closed.proxies_modal_visible);
    assert!(!closed.proxies_editor_visible);
    assert!(runtime.proxies_editor_password.is_empty());
}

#[test]
fn cancel_proxy_editor_discards_and_closes_like_chrome_x() {
    let temp = tempdir().expect("tempdir");
    store_with_proxies(
        temp.path(),
        vec![proxy_profile("proxy-1", "SOCKS", "127.0.0.1", 1080)],
        Vec::new(),
    );
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("proxy-cancel-master"));
    runtime.keychain = Some(RuntimeKeychain(keychain));
    let opened = runtime.open_proxies_manager();
    assert!(opened.proxies_modal_visible);
    assert!(!opened.proxies_editor_visible);

    let editing = runtime.begin_edit_proxy();
    assert!(editing.proxies_editor_visible);
    let _ = runtime.update_proxy_editor_name("unsaved-rename");
    let _ = runtime.update_proxy_editor_password("unsaved-password");
    let _ = runtime.update_proxy_editor_port("invalid");
    let errored = runtime.save_proxy_editor();
    assert!(errored.proxies_editor_visible);
    assert!(!errored.proxies_editor_error_text.is_empty());

    let canceled = runtime.cancel_proxy_editor();
    assert!(
        !canceled.proxies_editor_visible,
        "Cancel must close the ProxyEditorWindow sub-dialog"
    );
    assert!(
        canceled.proxies_modal_visible,
        "Cancel must keep the Proxies Manager open"
    );
    assert!(canceled.proxies_editor_error_text.is_empty());
    assert!(runtime.proxies_editor_password.is_empty());
    assert_eq!(
        runtime
            .config_document
            .proxy_profiles
            .get("proxy-1")
            .map(|profile| profile.name.as_str()),
        Some("SOCKS")
    );
}

/// Real operating-system keychain entries (not the mock/in-memory store):
/// saving a proxy's password writes a Windows Credential Manager generic
/// credential (`<secret-ref>.<service>`), a fresh `OsKeychain` over the same
/// service can read it back, and duplicating the password-bearing profile
/// stores a second real entry for the copy. Runs only on Windows because it
/// touches the real OS keychain; the service name is unique per run and the
/// test removes both entries again.
#[cfg(target_os = "windows")]
#[test]
fn real_os_keychain_stores_proxy_password_and_copy_secret_entry() {
    use std::time::{SystemTime, UNIX_EPOCH};

    use yshell_secret::{OsKeychain, SecretError, SecretRef};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let service = format!("yshell-edge16-test-{}-{stamp}", std::process::id());

    // Cleanup guard: even a failing assertion must not leave OS entries behind.
    struct EntryCleanup {
        keychain: Arc<OsKeychain>,
        refs: Vec<String>,
    }
    impl EntryCleanup {
        fn track(&mut self, secret_ref: &str) {
            if !self.refs.iter().any(|known| known == secret_ref) {
                self.refs.push(secret_ref.to_owned());
            }
        }
    }
    impl Drop for EntryCleanup {
        fn drop(&mut self) {
            for secret_ref in &self.refs {
                let _ = self.keychain.delete(&SecretRef::new(secret_ref));
            }
        }
    }

    let backend = Arc::new(OsKeychain::new(&service));
    let mut cleanup = EntryCleanup {
        keychain: Arc::clone(&backend),
        refs: Vec::new(),
    };
    let keychain: Arc<dyn Keychain> = backend.clone();
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain))
        .expect("runtime over real OS keychain");

    let _ = runtime.open_proxies_manager();
    let _ = runtime.start_new_proxy();
    let _ = runtime.update_proxy_editor_name("Edge16 Real Keychain");
    let _ = runtime.update_proxy_editor_host("127.0.0.1");
    let _ = runtime.update_proxy_editor_port("1080");
    let _ = runtime.update_proxy_editor_username("edge16");
    let _ = runtime.update_proxy_editor_password("edge16-real-secret");
    let projection = runtime.save_proxy_editor();
    assert!(projection.proxies_modal_visible);
    assert!(!projection.proxies_editor_visible);
    let (proxy_id, secret_key) = runtime
        .config_document
        .proxy_profiles
        .iter()
        .find(|(_, profile)| profile.name == "Edge16 Real Keychain")
        .map(|(id, profile)| {
            (
                id.clone(),
                profile
                    .password_secret_key
                    .clone()
                    .expect("password secret ref"),
            )
        })
        .expect("saved proxy profile");
    cleanup.track(&secret_key);

    // 1) The actual OS entry exists: a direct `OsKeychain::get` round-trips
    // through Windows Credential Manager, not through any in-memory map. The
    // stored value is the runtime's encrypted envelope (`gterm-enc:v1:...`,
    // encrypted with the app security password and bound to the secret ref) —
    // never the plaintext password. A separate `OsKeychain` over the same
    // service behaves like a freshly started process and sees the same entry.
    let fresh = OsKeychain::new(&service);
    let raw_original = backend
        .get(&SecretRef::new(&secret_key))
        .expect("direct os entry");
    assert!(
        yshell_secret::is_encrypted_envelope(raw_original.expose_secret()),
        "OS entry should hold the runtime's encrypted envelope, got {:?}",
        raw_original.expose_secret()
    );
    assert!(
        !raw_original.expose_secret().contains("edge16-real-secret"),
        "the raw OS keychain value must not contain the plaintext password"
    );
    assert_eq!(
        fresh
            .get(&SecretRef::new(&secret_key))
            .expect("fresh os entry")
            .expose_secret(),
        raw_original.expose_secret(),
        "a fresh OsKeychain over the same service reads the same real entry"
    );
    assert_eq!(
        runtime
            .resolve_secret_value(&secret_key)
            .expect("runtime resolve"),
        "edge16-real-secret"
    );
    let proxy_text = std::fs::read_to_string(
        temp.path()
            .join("proxies")
            .join("Edge16 Real Keychain.toml"),
    )
    .expect("saved proxy metadata");
    assert!(
        !proxy_text.contains("edge16-real-secret"),
        "profile metadata must carry only the opaque ref"
    );
    assert!(proxy_text.contains(&secret_key));

    // 2) Copy the password-bearing profile: the duplicate gets its own secret
    // ref and a second real OS keychain entry with the same password.
    let _ = runtime.open_proxies_manager();
    let projection = runtime.duplicate_selected_proxy();
    assert!(!projection.proxies_editor_visible);
    assert_eq!(projection.proxies_rows.len(), 2);
    let copy = runtime
        .config_document
        .proxy_profiles
        .values()
        .find(|profile| profile.id != proxy_id)
        .expect("duplicated profile")
        .clone();
    assert!(copy.name.contains("copy"), "copy name: {}", copy.name);
    let copy_secret = copy
        .password_secret_key
        .clone()
        .expect("copied password secret ref");
    cleanup.track(&copy_secret);
    assert_ne!(
        copy_secret, secret_key,
        "the copy must not share the original OS entry"
    );
    let raw_copy = fresh
        .get(&SecretRef::new(&copy_secret))
        .expect("copied os entry");
    assert!(
        yshell_secret::is_encrypted_envelope(raw_copy.expose_secret()),
        "the copy's OS entry must also hold an encrypted envelope"
    );
    assert!(
        !raw_copy.expose_secret().contains("edge16-real-secret"),
        "the copied raw OS entry must not contain the plaintext password"
    );
    assert_ne!(
        raw_copy.expose_secret(),
        raw_original.expose_secret(),
        "the copied entry gets its own ciphertext (bound to the new secret ref)"
    );
    assert_eq!(
        runtime
            .resolve_secret_value(&copy_secret)
            .expect("copy resolves through the os keychain"),
        "edge16-real-secret"
    );
    // The original OS entry is still intact after the copy.
    assert_eq!(
        fresh
            .get(&SecretRef::new(&secret_key))
            .expect("original os entry")
            .expose_secret(),
        raw_original.expose_secret()
    );

    // Cleanup and prove both real entries are gone.
    fresh
        .delete(&SecretRef::new(&secret_key))
        .expect("delete original os entry");
    fresh
        .delete(&SecretRef::new(&copy_secret))
        .expect("delete copied os entry");
    assert!(matches!(
        fresh.get(&SecretRef::new(&secret_key)),
        Err(SecretError::NotFound(_))
    ));
    assert!(matches!(
        fresh.get(&SecretRef::new(&copy_secret)),
        Err(SecretError::NotFound(_))
    ));
    cleanup.refs.clear();
}

/// BUG-A1 runtime regression on the real Windows Credential Manager: the
/// OpenSSH RSA-4096 material (and the encrypted envelope the runtime stores)
/// is far longer than one Windows credential blob (2560 bytes = 1280 UTF-16
/// units), so it must be stored transparently as chunk entries. Both a plain
/// and a passphrase-protected key are generated through the managed-key form,
/// read back through the runtime, and re-read by a fresh runtime over the same
/// config directory + a fresh `OsKeychain` over the same service (simulating a
/// process restart). The service name is unique per run; a cleanup guard
/// removes every OS entry recorded by the test, even if an assertion fails.
#[cfg(target_os = "windows")]
#[test]
fn real_os_keychain_generates_and_reloads_rsa_4096_keys() {
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    use yshell_secret::{
        is_encrypted_envelope, Keychain, OsKeychain, SecretError, SecretRef, SecretString,
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let service = format!("yshell-edge17-rsa-test-{}-{stamp}", std::process::id());
    let backend = Arc::new(OsKeychain::new(&service));
    let recorded: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    /// Delegates to the real `OsKeychain` while remembering every secret ref
    /// the runtime writes, so the cleanup guard can delete them afterwards.
    struct RecordingKeychain {
        inner: Arc<OsKeychain>,
        recorded: Arc<Mutex<Vec<String>>>,
    }

    impl Keychain for RecordingKeychain {
        fn put(&self, secret_ref: SecretRef, secret: SecretString) -> Result<(), SecretError> {
            if let Ok(mut refs) = self.recorded.lock() {
                if !refs.iter().any(|known| known == secret_ref.as_str()) {
                    refs.push(secret_ref.as_str().to_owned());
                }
            }
            self.inner.put(secret_ref, secret)
        }

        fn get(&self, secret_ref: &SecretRef) -> Result<SecretString, SecretError> {
            self.inner.get(secret_ref)
        }

        fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
            self.inner.delete(secret_ref)
        }
    }

    struct RuntimeEntryCleanup {
        backend: Arc<OsKeychain>,
        recorded: Arc<Mutex<Vec<String>>>,
    }

    impl Drop for RuntimeEntryCleanup {
        fn drop(&mut self) {
            let refs = self
                .recorded
                .lock()
                .map(|refs| refs.clone())
                .unwrap_or_default();
            for secret_ref in refs {
                let _ = self.backend.delete(&SecretRef::new(secret_ref));
            }
        }
    }

    let cleanup = RuntimeEntryCleanup {
        backend: Arc::clone(&backend),
        recorded: Arc::clone(&recorded),
    };
    let keychain: Arc<dyn Keychain> = Arc::new(RecordingKeychain {
        inner: Arc::clone(&backend),
        recorded: Arc::clone(&recorded),
    });
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain))
        .expect("runtime over real OS keychain");

    let mut expected: Vec<(String, String, String)> = Vec::new();
    for (passphrase, label) in [(None, "rsa4096-plain"), (Some("pass1234"), "rsa4096-pass")] {
        let _ = runtime.open_private_keys_manager();
        let _ = runtime.open_private_keys_generate_dialog();
        let selected = runtime.select_private_keys_generate_algorithm(1);
        assert_eq!(selected.keys_generate_algorithm_index, 1);
        let _ = runtime.update_private_keys_generate_label(label);
        if let Some(passphrase) = passphrase {
            let _ = runtime.update_private_keys_generate_passphrase(passphrase);
            let _ = runtime.update_private_keys_generate_confirm(passphrase);
        }
        let projection = runtime.generate_private_key_from_form();
        assert_eq!(
            projection.keys_generate_error_text, "",
            "RSA-4096 generation ({label}) must not fail on the real Windows Credential Manager"
        );
        assert!(
            projection.keys_generate_result_visible,
            "{label} result page"
        );
        assert_eq!(projection.keys_generate_result_label_text, label);
        assert!(
            projection
                .keys_generate_public_key_text
                .starts_with("ssh-rsa "),
            "{label} public key"
        );
        assert!(projection
            .keys_generate_fingerprint_text
            .starts_with("SHA256:"));
        let row = projection
            .private_keys_rows
            .iter()
            .find(|row| row.label == label)
            .cloned()
            .expect("generated RSA-4096 key row");
        assert!(row.material_present, "{label} material must be present");
        assert_eq!(row.passphrase_stored, passphrase.is_some());
        let material = runtime
            .private_key_material(&row.id)
            .unwrap_or_else(|error| {
                panic!("read {label} material through real OS keychain: {error}")
            });
        assert!(material.contains("BEGIN OPENSSH PRIVATE KEY"));
        assert!(
            material.len() > 3000,
            "RSA-4096 OpenSSH material should be several KB (got {} bytes) so the test exercises chunking",
            material.len()
        );
        if passphrase.is_some() {
            let report = runtime
                .test_private_key(&row.id, None)
                .expect("test stored passphrase");
            assert!(
                report.parsed.decrypted,
                "{label} must decrypt with stored passphrase"
            );
        }
        expected.push((row.id, label.to_owned(), material));
    }
    assert_eq!(expected.len(), 2);

    // Raw entries read straight from the real OS keychain hold the runtime's
    // encrypted envelope (reassembled transparently for long values), never
    // OpenSSH private-key plaintext.
    let recorded_refs = recorded.lock().expect("recorded refs").clone();
    assert!(
        recorded_refs.len() >= 3,
        "expected material entries for both keys plus the stored passphrase, got {recorded_refs:?}"
    );
    for secret_ref in &recorded_refs {
        let raw = backend
            .get(&SecretRef::new(secret_ref))
            .unwrap_or_else(|error| panic!("raw OS entry `{secret_ref}`: {error}"));
        assert!(
            is_encrypted_envelope(raw.expose_secret()),
            "entry `{secret_ref}` must hold the runtime's encrypted envelope"
        );
        assert!(
            !raw.expose_secret().contains("BEGIN OPENSSH PRIVATE KEY"),
            "entry `{secret_ref}` must not contain OpenSSH private-key plaintext"
        );
    }

    // Simulated restart: fresh runtime over the same config dir and a fresh
    // `OsKeychain` over the same service reassemble/decrypt the same keys.
    let fresh_backend: Arc<dyn Keychain> = Arc::new(OsKeychain::new(&service));
    let fresh_runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(fresh_backend.clone()))
            .expect("fresh runtime over same config dir");
    let fresh_entries = fresh_runtime.private_key_entries();
    assert_eq!(fresh_entries.len(), 2);
    for (id, label, material) in &expected {
        let fresh_row = fresh_entries
            .iter()
            .find(|row| &row.id == id)
            .unwrap_or_else(|| panic!("fresh runtime lost key {label}"));
        assert_eq!(&fresh_row.label, label);
        assert!(fresh_row.material_present);
        assert_eq!(
            &fresh_runtime
                .private_key_material(id)
                .unwrap_or_else(|error| panic!("fresh runtime read {label}: {error}")),
            material,
            "restart must read the same {label} material from the real OS keychain"
        );
    }

    // Explicit cleanup + proof the tracked real entries (and their chunks) are gone.
    for secret_ref in &recorded_refs {
        fresh_backend
            .delete(&SecretRef::new(secret_ref))
            .unwrap_or_else(|error| panic!("delete runtime secret `{secret_ref}`: {error}"));
    }
    for secret_ref in &recorded_refs {
        assert!(
            matches!(
                fresh_backend.get(&SecretRef::new(secret_ref)),
                Err(SecretError::NotFound(_))
            ),
            "runtime secret `{secret_ref}` must be gone after delete (including all chunks)"
        );
        assert!(matches!(
            backend.get(&SecretRef::new(secret_ref)),
            Err(SecretError::NotFound(_))
        ));
    }
    drop(cleanup);
}

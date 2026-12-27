//! N2：Quick Connect 页（标签、历史、行投影、`+` 行为）。

use tempfile::tempdir;
use yshell_config::QuickConnectEntry;

use super::*;
use crate::runtime::quick_connect::{
    format_relative_time, next_relative_change_at, now_epoch_seconds,
};
use crate::session_runtime::SessionSource;
use std::sync::Arc;
use yshell_config::{
    AuthMethod as ConfigAuthMethod, AuthProfile, HostKeyPolicy as ConfigHostKeyPolicy,
    QuickConnectTarget,
};
use yshell_secret::{FakeKeychain, Keychain, SecretRef, SecretString};
use yshell_ssh::{AuthMethod as SshAuthMethod, HostKeyPolicy};

/// 读取磁盘上的配置（验证即时写回）。
fn reload_config(config_dir: &std::path::Path) -> ConfigDocument {
    ConfigStore::new(config_dir.to_path_buf())
        .load_or_recover()
        .expect("reload config")
        .document
}

#[test]
fn submit_records_history_on_success_and_clears_input() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);

    let projection = runtime
        .submit_quick_connect("ssh://root@example.com:2200")
        .expect("submit");

    assert_eq!(projection.quick_connect_error_text, "");
    // 成功后清空输入框。
    assert_eq!(projection.quick_connect_input_text, "");
    // 直连开的是终端标签，QC 页不可见。
    assert!(!projection.quick_connect_visible);
    assert_eq!(runtime.tabs.len(), 1);
    assert!(runtime.tabs[0].session_id().is_some());

    // 历史：canonical 形式、use_count=1、有时间戳。
    let history = &runtime.config_document.quick_connect.history;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].target, "root@example.com:2200");
    assert_eq!(history[0].use_count, 1);
    assert!(history[0].last_used_at > 0);
    // 不写入 sessions 树（配置里没有新的已保存会话）。
    assert!(runtime.saved_session_profiles().is_empty());
    // 行投影：历史条以 recent 出现，带相对时间文案。
    assert!(projection
        .quick_connect_rows
        .iter()
        .any(|row| row.kind == "recent"
            && row.target == "root@example.com:2200"
            && !row.last_used_text.is_empty()));
    // 即时写回：quick_connect_history.toml 已经有这条历史，config.toml 不再内联 history。
    assert!(temp.path().join("quick_connect_history.toml").exists());
    if let Ok(config_toml) = std::fs::read_to_string(temp.path().join("config.toml")) {
        assert!(!config_toml.contains("[[quick_connect.history]]"));
    }
    assert_eq!(reload_config(temp.path()).quick_connect.history.len(), 1);
}

#[test]
fn failed_submit_does_not_record_history() {
    // 与设置 YSHELL_FAKE_AUTH_FAILURE 的测试串行，避免读到别的场景。
    let _guard = lock_env();
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let _ = runtime
        .submit_quick_connect("ssh://root@example.com:2200")
        .expect("successful submit");

    // 失败的连接不写入历史（已有的一条保持不变）。
    let (port, accept_handle) = start_tcp_probe_target();
    runtime.force_real_ssh_in_tests = true;
    let projection = runtime
        .submit_quick_connect(&format!("root@127.0.0.1:{port}"))
        .expect("failing submit is reported through the projection");
    accept_handle.join().expect("accept thread");

    // A failed first connection falls back to a fresh local shell in the new
    // tab (never a dead tab); the active runtime is connected to that shell.
    assert_eq!(projection.tab_state_text, "connected");
    assert!(runtime.config_document.quick_connect.history.len() == 1);
}

#[test]
fn whitespace_only_input_is_treated_as_empty() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    runtime.open_new_tab();

    let projection = runtime.update_quick_connect_input("   \t  ");
    assert_eq!(projection.quick_connect_input_text, "");
    assert_eq!(projection.quick_connect_error_text, "");

    let projection = runtime
        .submit_quick_connect("  \n")
        .expect("whitespace submit is a no-op");
    assert!(projection.quick_connect_visible);
    assert!(runtime.tabs[0].is_new_tab());
    assert!(runtime.config_document.quick_connect.history.is_empty());
}

#[test]
fn submit_invalid_target_sets_inline_error_without_tab() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);

    let projection = runtime
        .submit_quick_connect("bad host:notaport")
        .expect("submit");

    assert!(!projection.quick_connect_error_text.is_empty());
    assert!(projection.status_text.contains("Quick Connect error"));
    // 解析失败保持 New Tab 打开（方便直接改），不建会话、不记历史。
    assert!(projection.quick_connect_visible);
    assert_eq!(runtime.tabs.len(), 1);
    assert!(runtime.tabs[0].is_new_tab());
    assert!(runtime.config_document.quick_connect.history.is_empty());
    assert_eq!(projection.quick_connect_input_text, "bad host:notaport");

    // 重新输入会清掉错误态。
    let projection = runtime.update_quick_connect_input("root@example.com");
    assert_eq!(projection.quick_connect_input_text, "root@example.com");
    assert_eq!(projection.quick_connect_error_text, "");
}

#[test]
fn history_dedupes_truncates_and_clears() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    runtime.config_document.quick_connect.limit = 3;

    for host in [
        "a.example.test",
        "b.example.test",
        "c.example.test",
        "d.example.test",
    ] {
        runtime
            .submit_quick_connect(&format!("ops@{host}:22"))
            .expect("connect");
    }
    let history = &runtime.config_document.quick_connect.history;
    assert_eq!(history.len(), 3, "limit 生效");
    assert_eq!(history[0].target, "ops@d.example.test:22", "最新在前");

    // 去重 + 计数：重复提交已存在的目标不会新增条目。
    runtime
        .submit_quick_connect("ops@b.example.test:22")
        .expect("connect again");
    let history = &runtime.config_document.quick_connect.history;
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].target, "ops@b.example.test:22");
    assert_eq!(history[0].use_count, 2);

    // 清空 + 持久化。
    let projection = runtime.quick_connect_history_clear().expect("clear");
    assert!(projection.quick_connect_rows.is_empty());
    assert!(runtime.config_document.quick_connect.history.is_empty());
    assert!(reload_config(temp.path()).quick_connect.history.is_empty());
}

#[test]
fn disabled_history_is_not_recorded() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    runtime.config_document.quick_connect.enabled = false;

    let projection = runtime
        .submit_quick_connect("ops@example.com:22")
        .expect("connect");

    assert!(runtime.config_document.quick_connect.history.is_empty());
    assert!(!projection.quick_connect_history_enabled);
    assert!(projection.quick_connect_summary_text.contains("disabled"));
    // D37：历史关闭态没有模板（kind 为空 → UI 回退 `quick_connect_summary_text`）。
    assert_eq!(projection.quick_connect_summary_kind_text, "");
    // 连接本身不受影响。
    assert!(runtime.tabs[0].session_id().is_some());
}

#[test]
fn history_summary_projects_kind_and_params() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    runtime.config_document.quick_connect.limit = 3;

    for host in ["a.example.test", "b.example.test"] {
        runtime
            .submit_quick_connect(&format!("ops@{host}:22"))
            .expect("connect");
    }

    // D37：启用态由 `TextFormats.status-message` 按 kind + 条数/上限渲染。
    let projection = runtime.projection();
    assert_eq!(
        projection.quick_connect_summary_kind_text,
        "quick-connect-history"
    );
    assert_eq!(projection.quick_connect_summary_param_1_text, "2");
    assert_eq!(projection.quick_connect_summary_param_2_text, "3");
    assert_eq!(
        projection.quick_connect_summary_text,
        "2 recorded target(s); keep up to 3."
    );
}

#[test]
fn relative_time_refreshes_when_the_next_change_point_is_reached() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    // 90 秒前的记录：文案是 "1 minute ago"。
    let now = now_epoch_seconds();
    runtime
        .config_document
        .quick_connect
        .history
        .push(QuickConnectEntry {
            target: "ops@example.com:22".to_owned(),
            last_used_at: now - 90,
            use_count: 1,
        });
    // QC 页可见（New Tab）。
    runtime.open_new_tab();

    // 文案与刷新点：相对时间按"秒 → 分 → 时 → 天"推进。
    assert_eq!(format_relative_time(now - 90, now), "1 minute ago");
    assert_eq!(format_relative_time(now - 120, now), "2 minutes ago");
    assert_eq!(next_relative_change_at(now - 90, now), Some(now + 30));

    // 第一次检查只排期：下一次变化在 30 秒后（文案变成 "2 minutes ago"）。
    assert!(!runtime.quick_connect_relative_time_due_at(now));
    assert_eq!(runtime.quick_connect_next_refresh_at, Some(now + 30));

    // 到达刷新点：必须重新投影，否则文案一直停在 "1 minute ago"。
    assert!(runtime.quick_connect_relative_time_due_at(now + 30));
    // 刷新后排下一次变化点（再过 60 秒 → "3 minutes ago"）。
    assert_eq!(runtime.quick_connect_next_refresh_at, Some(now + 90));

    // QC 页不可见时不排期（没有要显示的时间文案）。
    runtime.dismiss_quick_connect();
    assert!(!runtime.quick_connect_relative_time_due_at(now + 3_600));
}

#[test]
fn submit_invalid_input_keeps_the_new_tab_and_success_converts_it() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    // 启动新标签页。
    let opened = runtime.open_new_tab();
    assert!(opened.quick_connect_visible);
    assert_eq!(opened.tab_count, 1);

    // 解析失败：内联错误 + 标签保持 New Tab，不建会话。
    let invalid = runtime
        .submit_quick_connect("bad host:notaport")
        .expect("invalid submit");
    assert!(!invalid.quick_connect_error_text.is_empty());
    assert!(invalid.quick_connect_visible);
    assert_eq!(invalid.tab_count, 1);
    assert!(runtime.tabs[0].is_new_tab());

    // 成功：同一个 New Tab 原地变成 Terminal，标签数量不变。
    let connected = runtime
        .submit_quick_connect("ssh://root@example.com:2200")
        .expect("submit");
    assert!(!connected.quick_connect_visible);
    assert_eq!(connected.tab_count, 1);
    assert!(connected.has_active_session);
    assert_eq!(runtime.tabs[0].kind.mode_text(), "terminal");
    assert_tab_invariants(&runtime);
}

#[test]
fn open_and_dismiss_quick_connect_keeps_underlying_local_shell() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);

    // 打开 New Tab（页面底层已有本地 shell）。
    let opened = runtime.open_quick_connect();
    assert!(opened.quick_connect_visible);
    assert_eq!(opened.tab_count, 1);
    assert_eq!(runtime.tabs[0].kind.mode_text(), "new");
    assert!(opened.has_active_session);
    let new_page_tab = opened.active_tab_id.clone();

    // 重复打开只聚焦已有 New Tab，不新增。
    let reopened = runtime.open_quick_connect();
    assert!(reopened.quick_connect_visible);
    assert_eq!(reopened.tab_count, 1);

    // 打开终端标签后 New Tab 不再是活动标签。
    let tab = open_saved_tab(&mut runtime, "saved-0");
    assert!(!runtime.projection().quick_connect_visible);
    let before = runtime.tabs.len();
    let opened = runtime.open_quick_connect();
    assert!(opened.quick_connect_visible);
    assert_eq!(opened.tab_count, i32::try_from(before + 1).unwrap());
    assert_ne!(opened.active_tab_id, tab);
    let dismissed = runtime.dismiss_quick_connect();
    assert!(!dismissed.quick_connect_visible);
    // Closing the layer only hides it: the tab and its local shell stay.
    assert_eq!(dismissed.tab_count, i32::try_from(before + 1).unwrap());
    assert!(dismissed.has_active_session);
    assert!(dismissed.tabs.iter().any(|row| row.id == new_page_tab));
    // toggle on the local-shell tab shows the layer in place (no new tab).
    assert!(runtime.toggle_quick_connect().quick_connect_visible);
    let toggled_off = runtime.toggle_quick_connect();
    assert!(!toggled_off.quick_connect_visible);
    assert_eq!(runtime.tabs.len(), before + 1);
    assert_tab_invariants(&runtime);
}

#[test]
fn dismissing_the_only_new_page_keeps_its_local_shell() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);

    let opened = runtime.open_quick_connect();
    assert!(opened.quick_connect_visible);
    let tab_id = opened.active_tab_id.clone();
    let closed = runtime.dismiss_quick_connect();
    assert!(!closed.quick_connect_visible);
    assert_eq!(closed.tab_count, 1);
    assert_eq!(closed.active_tab_id, tab_id);
    assert!(closed.has_active_session, "the local shell stays alive");
    // Dismiss must not quit the window (unlike tab × on the last tab).
    assert_eq!(runtime.take_requested_window_close(), None);

    // Reopening the layer reuses the local-shell tab in place.
    let reopened = runtime.open_quick_connect();
    assert!(reopened.quick_connect_visible);
    assert_eq!(reopened.tab_count, 1);
}

#[test]
fn toggle_quick_connect_on_sole_new_page_only_hides_the_layer() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);

    assert!(runtime.toggle_quick_connect().quick_connect_visible);
    let toggled_off = runtime.toggle_quick_connect();
    assert!(!toggled_off.quick_connect_visible);
    assert_eq!(toggled_off.tabs.len(), 1);
    assert!(toggled_off.has_active_session);
    assert_eq!(runtime.take_requested_window_close(), None);

    assert!(runtime.toggle_quick_connect().quick_connect_visible);
    assert_eq!(runtime.tabs.len(), 1);
}

#[test]
fn new_tab_lives_in_the_focused_split_pane() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 2);
    let _first = open_saved_tab(&mut runtime, "saved-0");
    let second = open_saved_tab(&mut runtime, "saved-1");

    // 左右分屏（被拖侧 = 右叶并获得焦点）。
    let split = runtime
        .place_tab_split(&second, 0, "right")
        .expect("split right");
    assert!(split.workspace_split.active);
    assert_eq!(split.workspace_split.leaves.len(), 2);
    let left = split.workspace_split.leaves[0].pane_id;
    let right = split.workspace_split.leaves[1].pane_id;

    let opened = runtime.open_quick_connect();
    assert!(opened.quick_connect_visible);
    let focused = opened
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.focused)
        .expect("focused leaf");
    assert_eq!(focused.pane_id, right);
    assert_eq!(focused.mode_text, "new");
    assert_eq!(opened.tab_count, 3);

    // 聚焦左叶：右叶仍是 New Tab 模式（按叶子独立渲染）。
    let moved = runtime.focus_split_pane(left).expect("focus left pane");
    let right_leaf = moved
        .workspace_split
        .leaves
        .iter()
        .find(|leaf| leaf.pane_id == right)
        .expect("right leaf");
    assert_eq!(right_leaf.mode_text, "new");
    assert_eq!(moved.tab_count, 3);

    // 回到右叶并关闭 New Tab：分屏和两个终端标签保留。
    let moved = runtime.focus_split_pane(right).expect("focus right pane");
    assert!(moved.quick_connect_visible);
    let dismissed = runtime.dismiss_quick_connect();
    assert!(!dismissed.quick_connect_visible);
    assert!(dismissed.workspace_split.active);
    assert_eq!(dismissed.tab_count, 3);
    assert!(dismissed
        .workspace_split
        .leaves
        .iter()
        .any(|leaf| leaf.pane_id == right && leaf.mode_text == "new"));
    assert_eq!(runtime.sessions.len(), 3);
}

#[test]
fn live_terminal_is_untouched_when_quick_connect_opens_a_new_page() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let tab = open_saved_tab(&mut runtime, "saved-0");
    let session = runtime.tabs[0].session_id().expect("session").to_owned();
    runtime
        .send_active_terminal_input("keep-alive\n")
        .expect("send input");
    assert!(runtime.sessions[&session]
        .visible_text()
        .contains("keep-alive"));

    runtime.open_quick_connect();
    let overlayed = runtime.projection();
    assert!(overlayed.quick_connect_visible);
    assert_eq!(overlayed.tab_count, 2);
    assert_ne!(overlayed.active_tab_id, tab);
    // The live tab/session is untouched: same session, output still there.
    assert!(runtime.sessions.contains_key(&session));
    assert!(runtime.sessions[&session]
        .visible_text()
        .contains("keep-alive"));
    assert!(runtime
        .tabs
        .iter()
        .any(|row| row.tab_id == tab && row.session_id() == Some(session.as_str())));
    // Dismiss only hides the layer on the new page; its local shell stays.
    let new_tab = overlayed.active_tab_id.clone();
    let dismissed = runtime.dismiss_quick_connect();
    assert!(!dismissed.quick_connect_visible);
    assert_eq!(dismissed.active_tab_id, new_tab);
    assert!(dismissed.has_active_session);
    assert_tab_invariants(&runtime);
}

#[test]
fn saved_session_connect_adds_saved_row_and_history() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);

    runtime.open_saved_session("saved-0").expect("open saved");

    let projection = runtime.projection();
    let saved_row = projection
        .quick_connect_rows
        .iter()
        .find(|row| row.kind == "saved")
        .expect("saved row");
    assert_eq!(saved_row.title, "Session 0");
    assert_eq!(saved_row.target, "host0.example.test:22");
    assert!(!saved_row.last_used_text.is_empty());
    // 同一目标在历史里也有一条（行投影按目标去重，saved 优先显示）。
    assert!(runtime
        .config_document
        .quick_connect
        .history
        .iter()
        .any(|entry| entry.target == "host0.example.test:22"));
    assert_eq!(
        projection
            .quick_connect_rows
            .iter()
            .filter(|row| row.target == "host0.example.test:22")
            .count(),
        1
    );
}

// ---------------------------------------- E8：Saved 行走真实已保存会话认证流程

/// 写入一个密码型已保存会话（可选主机密钥策略）；密码 secret 留在密钥库由调用方提供。
#[allow(clippy::too_many_arguments)]
fn install_password_saved_profile(
    config_dir: &std::path::Path,
    profile_id: &str,
    name: &str,
    host: &str,
    port: u16,
    username: &str,
    secret_key: &str,
    host_key_policy: Option<ConfigHostKeyPolicy>,
) {
    let store = ConfigStore::new(config_dir.to_path_buf());
    let mut document = ConfigDocument::default();
    document.auth_profiles.insert(
        "auth-password".to_owned(),
        AuthProfile {
            id: "auth-password".to_owned(),
            name: "Password".to_owned(),
            method: ConfigAuthMethod::Password {
                secret_key: secret_key.to_owned(),
            },
        },
    );
    let mut profile = QuickConnectTarget {
        username: Some(username.to_owned()),
        host: host.to_owned(),
        port,
    }
    .into_session_profile(profile_id);
    profile.name = name.to_owned();
    profile.auth_profile_id = Some("auth-password".to_owned());
    profile.host_key_policy = host_key_policy;
    let mut folder = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    folder.sessions.push(profile);
    document.folders.push(folder);
    store.save_all(&document).expect("save config");
}

/// 目标为已保存会话密码缺失：Saved 行激活必须挂起真实密码弹窗；提交后在同一
/// New Tab 内用已保存 profile 的认证/主机密钥策略/端口连上（不再是裸 QC 的
/// agent-only 连接）。
#[test]
fn saved_quick_connect_row_prompts_for_password_and_connects_with_saved_profile() {
    let temp = tempdir().expect("tempdir");
    install_password_saved_profile(
        temp.path(),
        "saved-password",
        "Edge Password",
        "password.example.test",
        2200,
        "root",
        "fake://yshell/missing",
        Some(ConfigHostKeyPolicy::AcceptAnyForTesting),
    );
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.recent_saved_usage = vec![("saved-password".to_owned(), now_epoch_seconds())];
    runtime.open_new_tab();
    let tab_id = runtime.active_tab_id.clone().expect("new tab");

    let projection = runtime.projection();
    let saved_row = projection
        .quick_connect_rows
        .iter()
        .find(|row| row.kind == "saved")
        .expect("saved row projected");
    assert_eq!(saved_row.title, "Edge Password");
    assert_eq!(saved_row.target, "root@password.example.test:2200");

    // GPUI 行点击把行上的 target 原样发给 handle_quick_connect。
    let prompted = runtime
        .handle_quick_connect(&saved_row.target)
        .expect("saved row activation must not fail");
    assert!(
        prompted.password_prompt_visible,
        "saved row must mount the real password prompt instead of failing"
    );
    assert_eq!(prompted.status_kind, "session-password-required");
    assert!(prompted.status_text.contains("Password required"));
    assert_eq!(
        prompted.password_prompt_host_text,
        "root@password.example.test:2200"
    );
    assert!(
        prompted.quick_connect_visible,
        "still on the New Tab while prompting"
    );
    // The new page's local shell stays underneath while the prompt is open.
    let underlying = runtime
        .active_session_id
        .clone()
        .expect("new page local shell");
    assert!(runtime.sessions[&underlying].is_local());
    let pending = runtime
        .pending_password_prompt
        .as_ref()
        .expect("pending password prompt");
    assert_eq!(pending.profile_id, "saved-password");
    assert_eq!(pending.reuse_tab_id.as_deref(), Some(tab_id.as_str()));

    // 用户输入密码：同一 New Tab 就地变成已保存会话的终端，使用 profile 的
    // 认证方式与会话级主机密钥策略（AcceptAnyForTesting 来自 profile，而非 QC 默认）。
    let connected = runtime
        .submit_password("hunter2")
        .expect("submit password should retry the saved session");
    assert!(!connected.password_prompt_visible);
    assert!(connected.has_active_session);
    assert!(connected.active_session_connected);
    assert_eq!(
        connected.active_tab_id, tab_id,
        "New Tab is reused in place"
    );
    assert_eq!(connected.tab_count, 1);
    assert!(runtime.pending_password_prompt.is_none());
    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        session.source,
        SessionSource::SavedSession { ref profile_id } if profile_id == "saved-password"
    ));
    assert!(matches!(
        session.ssh_config.auth,
        SshAuthMethod::Password {
            ref username,
            ref password
        } if username == "root" && password == "hunter2"
    ));
    assert_eq!(
        session.ssh_config.host_key_policy,
        HostKeyPolicy::AcceptAnyForTesting
    );
    assert_eq!(session.ssh_config.host, "password.example.test");
    assert_eq!(session.ssh_config.port, 2200);
}

/// 密钥库里有保存的密码：Saved 行不弹窗，直接用 profile 的密码认证连接。
#[test]
fn saved_quick_connect_row_uses_stored_password_without_prompt() {
    let temp = tempdir().expect("tempdir");
    let secret_ref = SecretRef::new("fake://yshell/stored-password");
    let secret_key = secret_ref.as_str().to_owned();
    install_password_saved_profile(
        temp.path(),
        "saved-stored",
        "Stored Edge",
        "stored.example.test",
        22,
        "ops",
        &secret_key,
        None,
    );
    let keychain: Arc<dyn Keychain> = Arc::new(FakeKeychain::new("master"));
    keychain
        .put(secret_ref, SecretString::from("stored-secret"))
        .expect("seed secret");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), Some(keychain)).expect("runtime");
    runtime.recent_saved_usage = vec![("saved-stored".to_owned(), now_epoch_seconds())];
    let target = runtime
        .quick_connect_row_data()
        .into_iter()
        .find(|row| row.kind == "saved")
        .expect("saved row")
        .target;
    runtime.open_new_tab();

    let projection = runtime
        .handle_quick_connect(&target)
        .expect("activate saved row with stored password");
    assert!(!projection.password_prompt_visible);
    assert!(projection.has_active_session);
    assert!(projection.active_session_connected);
    assert_eq!(projection.tab_count, 1, "QC New Tab converted in place");
    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(
        session.source,
        SessionSource::SavedSession { ref profile_id } if profile_id == "saved-stored"
    ));
    assert!(matches!(
        session.ssh_config.auth,
        SshAuthMethod::Password {
            ref username,
            ref password
        } if username == "ops" && password == "stored-secret"
    ));
}

/// 取消密码弹窗必须诚实：不创建失败会话/失败标签，New Tab 保留，可以再次点击
/// Saved 行重试。
#[test]
fn saved_quick_connect_row_password_cancel_is_honest_and_keeps_new_tab() {
    let temp = tempdir().expect("tempdir");
    install_password_saved_profile(
        temp.path(),
        "saved-password",
        "Edge Password",
        "password.example.test",
        22,
        "root",
        "fake://yshell/missing",
        None,
    );
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.recent_saved_usage = vec![("saved-password".to_owned(), now_epoch_seconds())];
    runtime.open_new_tab();
    let tab_id = runtime.active_tab_id.clone().expect("new tab");
    let target = "root@password.example.test:22".to_owned();

    let prompted = runtime
        .handle_quick_connect(&target)
        .expect("first saved row activation");
    assert!(prompted.password_prompt_visible);

    let cancelled = runtime.cancel_password_prompt();
    assert!(!cancelled.password_prompt_visible);
    assert_eq!(cancelled.status_kind, "session-password-canceled");
    assert!(cancelled.status_text.contains("Canceled"));
    assert!(runtime.pending_password_prompt.is_none());
    assert!(
        cancelled.has_active_session,
        "the local shell underneath stays"
    );
    let underlying = runtime.active_session_id.clone().expect("local shell");
    assert!(runtime.sessions[&underlying].is_local());
    assert_eq!(cancelled.tab_count, 1);
    assert_eq!(cancelled.active_tab_id, tab_id);
    assert!(runtime.tabs[0].is_new_tab(), "the New Tab stays a New Tab");
    assert!(cancelled.quick_connect_visible);
    assert!(
        runtime
            .sessions
            .values()
            .all(|session| session.is_local() || session.shell_session.is_none()),
        "cancel must not leave a failed/connected remote shell behind"
    );

    // 再次激活仍走同一真实流程，能重新挂起密码弹窗。
    let retried = runtime
        .handle_quick_connect(&target)
        .expect("retry saved row activation");
    assert!(retried.password_prompt_visible);
    assert_eq!(
        runtime
            .pending_password_prompt
            .as_ref()
            .map(|p| p.profile_id.as_str()),
        Some("saved-password")
    );
}

/// 手输目标与某条 Saved 行相同 → 同样走已保存会话认证；没有对应 Saved 行的裸
/// 目标仍是 Quick Connect（Agent 认证）会话，行为不变。
#[test]
fn quick_connect_target_matching_a_saved_row_uses_profile_while_unknown_stays_quick_connect() {
    let temp = tempdir().expect("tempdir");
    install_password_saved_profile(
        temp.path(),
        "saved-password",
        "Edge Password",
        "password.example.test",
        2200,
        "root",
        "fake://yshell/missing",
        None,
    );
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.recent_saved_usage = vec![("saved-password".to_owned(), now_epoch_seconds())];
    runtime.open_new_tab();

    let routed = runtime
        .handle_quick_connect("root@password.example.test:2200")
        .expect("typed saved target");
    assert!(
        routed.password_prompt_visible,
        "a typed target matching a Saved row must use the saved profile's prompt flow"
    );
    assert_eq!(
        runtime
            .pending_password_prompt
            .as_ref()
            .map(|p| p.profile_id.as_str()),
        Some("saved-password")
    );
    let cancelled = runtime.cancel_password_prompt();
    assert!(!cancelled.password_prompt_visible);

    let quick = runtime
        .handle_quick_connect("other@other.example.test:22")
        .expect("bare quick connect");
    assert!(!quick.password_prompt_visible);
    assert!(quick.has_active_session);
    assert!(quick.active_session_connected);
    let session_key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&session_key).expect("runtime session");
    assert!(matches!(session.source, SessionSource::QuickConnect));
    assert!(matches!(
        session.ssh_config.auth,
        SshAuthMethod::Agent { .. }
    ));
}

#[test]
fn serial_form_allows_manual_port_and_rejects_unsupported_parity() {
    use crate::runtime::quick_connect::QuickConnectDraft;

    let mut draft = QuickConnectDraft::default();
    assert!(draft.set_protocol("serial"));
    assert!(draft.set_field("port", "COM7"));
    draft.serial_ports = vec!["COM1".to_owned(), "COM2".to_owned()];
    let fields = draft.fields();
    let port = fields
        .iter()
        .find(|field| field.id == "port")
        .expect("port field");
    assert_eq!(port.kind, "text", "the port must stay manually editable");
    assert_eq!(port.value, "COM7");
    assert_eq!(
        port.options
            .iter()
            .map(|option| option.id.as_str())
            .collect::<Vec<_>>(),
        ["COM7", "COM1", "COM2"],
        "the typed port stays selected at the front of the enumerated suggestions"
    );
    let parity = fields
        .iter()
        .find(|field| field.id == "parity")
        .expect("parity field");
    assert_eq!(
        parity
            .options
            .iter()
            .map(|option| option.id.as_str())
            .collect::<Vec<_>>(),
        ["none", "odd", "even"],
        "Mark/Space parity is not offered because the transport rejects it"
    );

    let (profile, _) = draft.serial_fields().expect("a typed port is accepted");
    assert_eq!(profile.port, "COM7");
    draft.set_field("parity", "mark");
    let error = draft
        .serial_fields()
        .expect_err("Mark parity must be rejected explicitly");
    assert!(error.contains("not supported"), "error: {error}");
    draft.set_field("parity", "even");
    assert!(draft.serial_fields().is_ok());
}

#[test]
fn legacy_quick_connect_never_matches_saved_telnet_or_serial_profiles() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let folder = runtime
        .config_document
        .folders
        .iter_mut()
        .find(|folder| folder.id == SAVED_SESSIONS_FOLDER_ID)
        .expect("saved sessions root");
    folder
        .sessions
        .push(yshell_config::SessionProfile::new_telnet(
            "saved-telnet",
            "Telnet Edge",
            "telnet.example.test",
            23,
        ));
    let serial_profile = yshell_config::SerialProfile {
        port: "COM3".to_owned(),
        ..yshell_config::SerialProfile::default()
    };
    folder
        .sessions
        .push(yshell_config::SessionProfile::new_serial(
            "saved-serial",
            "Serial Console",
            serial_profile,
        ));
    let now = now_epoch_seconds();
    runtime.recent_saved_usage = vec![
        ("saved-telnet".to_owned(), now),
        ("saved-serial".to_owned(), now - 1),
    ];
    let telnet_target = QuickConnectTarget {
        username: None,
        host: "telnet.example.test".to_owned(),
        port: 23,
    }
    .canonical();
    let serial_target = QuickConnectTarget {
        username: None,
        host: "COM3".to_owned(),
        port: 0,
    }
    .canonical();
    assert_eq!(
        runtime.saved_profile_id_for_quick_connect_target(&telnet_target),
        None,
        "the legacy SSH input must not open a saved Telnet profile"
    );
    assert_eq!(
        runtime.saved_profile_id_for_quick_connect_target(&serial_target),
        None,
        "the legacy SSH input must not open a saved serial profile"
    );

    // The legacy input path falls through to a bare SSH Quick Connect instead
    // of opening the saved Telnet profile with the same host:port text.
    runtime.open_new_tab();
    let projection = runtime
        .handle_quick_connect("telnet.example.test:23")
        .expect("legacy quick connect");
    assert!(projection.active_session_connected);
    let key = runtime.active_session_key().expect("active session");
    let session = runtime.sessions.get(&key).expect("runtime session");
    assert!(matches!(session.source, SessionSource::QuickConnect));
    assert_eq!(
        session.transport_kind,
        crate::session_runtime::TransportKind::Ssh
    );
}

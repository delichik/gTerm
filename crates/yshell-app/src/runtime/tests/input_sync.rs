//! N9: input sync — bidirectional group model (no source/target roles),
//! membership fan-out, pause/stop, per-target charset re-encoding and the
//! AI/MCP opt-out.

use std::sync::{Arc, Mutex};

use tempfile::tempdir;
use yshell_config::Encoding;
use yshell_core::SessionState;

use super::*;

/// 打开 `count` 个已保存会话标签（测试壳 → 全部 connected），返回
/// `(tempdir, runtime, tab ids, session keys)`。
fn sync_setup(count: usize) -> (tempfile::TempDir, AppRuntime, Vec<String>, Vec<String>) {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), count);
    let mut tabs = Vec::new();
    let mut sessions = Vec::new();
    for index in 0..count {
        let tab = open_saved_tab(&mut runtime, &format!("saved-{index}"));
        let session = runtime.tabs[index]
            .session_id()
            .expect("terminal tab")
            .to_owned();
        tabs.push(tab);
        sessions.push(session);
    }
    (temp, runtime, tabs, sessions)
}

fn target_text(runtime: &AppRuntime, session: &str) -> String {
    runtime.sessions[session].visible_text()
}

fn join_group(runtime: &mut AppRuntime, tab_id: &str) {
    runtime
        .toggle_tab_receives_key_input(tab_id)
        .expect("join sync group");
}

/// Minimal recording shell: captures the exact bytes each runtime writes to
/// its transport, so charset re-encoding can be asserted without the lossy
/// UTF-8 echo produced by the ordinary test shell.
#[derive(Debug)]
struct RecordingShell {
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl yshell_ssh::ShellSession for RecordingShell {
    fn is_connected(&self) -> bool {
        true
    }

    fn poll_output(&mut self) -> yshell_ssh::SshResult<Vec<u8>> {
        Ok(Vec::new())
    }

    fn write_input(&mut self, bytes: &[u8]) -> yshell_ssh::SshResult<()> {
        self.writes
            .lock()
            .expect("recording shell writes lock")
            .push(bytes.to_vec());
        Ok(())
    }

    fn resize_pty(&mut self, _size: yshell_ssh::PtySize) -> yshell_ssh::SshResult<()> {
        Ok(())
    }

    fn disconnect(&mut self) -> yshell_ssh::SshResult<()> {
        Ok(())
    }
}

fn record_session_writes(runtime: &mut AppRuntime, session_key: &str) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let writes = Arc::new(Mutex::new(Vec::new()));
    runtime
        .sessions
        .get_mut(session_key)
        .expect("runtime session")
        .attach_shell_session(Box::new(RecordingShell {
            writes: writes.clone(),
        }));
    writes
}

fn written_batches(writes: &Arc<Mutex<Vec<Vec<u8>>>>) -> Vec<Vec<u8>> {
    writes.lock().expect("recording shell writes lock").clone()
}

fn set_session_encoding(runtime: &mut AppRuntime, session_key: &str, encoding: Encoding) {
    runtime
        .sessions
        .get_mut(session_key)
        .expect("runtime session")
        .set_encoding(encoding);
}

#[test]
fn enabling_sync_adds_the_focused_session_to_the_group() {
    let (_temp, mut runtime, tabs, _sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate terminal");

    // 组模型：第一个加入的会话即创建组（不再有 “no targets” 错误）。
    let projection = runtime
        .start_input_sync_mode("toggle")
        .expect("enable sync");
    assert!(projection.input_sync_active);
    assert_eq!(projection.input_sync_mode_text, "group");
    assert_eq!(projection.input_sync_target_count, 0);
    assert!(projection.terminal_sync_stop_enabled);
    assert!(projection.terminal_sync_all_enabled);
    // `terminal_sync_visible_enabled` = 焦点会话已在组内（菜单勾选/文案）。
    assert!(projection.terminal_sync_visible_enabled);
    assert_eq!(projection.status_kind, "input-sync-member-on");
    assert_eq!(projection.tabs[0].sync_role_text, "sync");
    assert_eq!(projection.tabs[1].sync_role_text, "");
    // 组模型没有“源会话”投影。
    assert_eq!(projection.input_sync_source_name_text, "");
    assert_eq!(runtime.input_sync.members.len(), 1);
    assert!(runtime.input_sync.is_member(&tabs[0]));
}

#[test]
fn group_members_broadcast_bidirectionally_in_member_order() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    let projection = runtime.projection();
    assert_eq!(projection.input_sync_target_count, 2);

    // 焦点在成员 0：写入 → 其它两个成员各收到一次。
    runtime
        .send_active_terminal_input("first\n")
        .expect("send first");
    runtime
        .send_active_terminal_input("second\n")
        .expect("send second");
    for session in &sessions[1..] {
        let text = target_text(&runtime, session);
        assert_eq!(text.matches("received input: first").count(), 1);
        assert_eq!(text.matches("received input: second").count(), 1);
        assert!(text.find("first") < text.find("second"), "order preserved");
    }

    // 焦点换到另一个成员：同样广播回其余成员（双向，无源/目的角色）。
    runtime.activate_tab(&tabs[1]).expect("activate member 1");
    runtime
        .send_active_terminal_input("from-member-one\n")
        .expect("send from member 1");
    assert!(target_text(&runtime, &sessions[0]).contains("received input: from-member-one"));
    assert!(target_text(&runtime, &sessions[2]).contains("received input: from-member-one"));
}

#[test]
fn input_from_a_non_member_is_not_broadcast() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    join_group(&mut runtime, &tabs[0]);
    join_group(&mut runtime, &tabs[1]);

    // 焦点落在非成员 tab2：输入只写给 tab2，不进组。
    runtime.activate_tab(&tabs[2]).expect("activate non-member");
    let before_first = target_text(&runtime, &sessions[0]);
    let before_second = target_text(&runtime, &sessions[1]);
    runtime
        .send_active_terminal_input("local-only\n")
        .expect("type on non-member");
    assert_eq!(target_text(&runtime, &sessions[0]), before_first);
    assert_eq!(target_text(&runtime, &sessions[1]), before_second);
    assert!(target_text(&runtime, &sessions[2]).contains("received input: local-only"));
}

#[test]
fn pause_keeps_the_group_but_stops_broadcast_until_resume() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let paused = runtime.start_input_sync_mode("pause").expect("pause");
    assert!(paused.input_sync_active, "paused group keeps its members");
    assert!(runtime.input_sync.paused);
    assert_eq!(paused.input_sync_mode_text, "paused");
    assert_eq!(paused.status_kind, "input-sync-paused");
    assert_eq!(runtime.input_sync.members.len(), 3);

    let before = target_text(&runtime, &sessions[1]);
    runtime
        .send_active_terminal_input("while-paused\n")
        .expect("send while paused");
    assert_eq!(
        target_text(&runtime, &sessions[1]),
        before,
        "paused sync must not copy input"
    );

    let resumed = runtime.start_input_sync_mode("resume").expect("resume");
    assert_eq!(resumed.input_sync_mode_text, "group");
    assert_eq!(resumed.status_kind, "input-sync-resumed");
    runtime
        .send_active_terminal_input("after-resume\n")
        .expect("send after resume");
    assert!(target_text(&runtime, &sessions[1]).contains("received input: after-resume"));
}

#[test]
fn stop_clears_the_group_and_stops_broadcast() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let stopped = runtime.stop_input_sync_command();
    assert!(!stopped.input_sync_active);
    assert_eq!(stopped.input_sync_mode_text, "");
    assert_eq!(stopped.input_sync_target_count, 0);
    assert!(!stopped.terminal_sync_stop_enabled);
    assert!(stopped.tabs.iter().all(|tab| tab.sync_role_text.is_empty()));
    assert_eq!(stopped.status_kind, "input-sync-stopped");

    let before = target_text(&runtime, &sessions[1]);
    runtime
        .send_active_terminal_input("after-stop\n")
        .expect("send after stop");
    assert_eq!(target_text(&runtime, &sessions[1]), before);
}

#[test]
fn closing_a_member_removes_it_and_keeps_the_rest_of_the_group() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    runtime.close_tab_immediate(&tabs[2]);
    let projection = runtime.projection();
    assert!(projection.input_sync_active);
    assert_eq!(projection.input_sync_target_count, 1);
    assert_eq!(projection.input_sync_notice_kind_text, "member-removed");
    assert!(projection
        .input_sync_notice_param_text
        .contains("Session 2"));

    runtime
        .send_active_terminal_input("still\n")
        .expect("send to remaining member");
    assert!(target_text(&runtime, &sessions[1]).contains("received input: still"));
}

#[test]
fn disconnecting_a_member_reconciles_the_group() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let after_target = runtime
        .disconnect_tab_session(&tabs[1])
        .expect("disconnect member");
    assert!(after_target.input_sync_active);
    assert_eq!(after_target.input_sync_target_count, 1);
    assert_eq!(after_target.input_sync_notice_kind_text, "member-removed");
    assert_eq!(after_target.tabs[1].sync_role_text, "");
    let _ = &sessions;

    // 断开最后一个成员 → 组清空、chip 不再显示。
    runtime
        .disconnect_tab_session(&tabs[0])
        .expect("disconnect focus member");
    runtime
        .disconnect_tab_session(&tabs[2])
        .expect("disconnect last member");
    let projection = runtime.projection();
    assert!(!projection.input_sync_active);
    assert!(!runtime.input_sync.paused);
}

#[test]
fn poll_tick_removes_members_whose_connection_dropped() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    runtime
        .sessions
        .get_mut(&sessions[2])
        .expect("member session")
        .set_state(SessionState::Disconnected);
    let polled = runtime
        .poll_all_terminal_outputs()
        .expect("poll tick")
        .expect("sync reconciliation must refresh the projection");
    assert!(polled.input_sync_active);
    assert_eq!(polled.input_sync_target_count, 1);
    assert_eq!(polled.input_sync_notice_kind_text, "member-removed");
    assert!(!runtime.input_sync.is_member(&tabs[2]));
}

#[test]
fn ai_input_opts_the_target_session_out_of_sync() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let before_other = target_text(&runtime, &sessions[2]);
    // MCP/AI 写入 tab1：tab1 自动退出同步，且这次输入不广播给其它成员。
    runtime
        .mcp_send_terminal_input(&tabs[1], "ai-command", true)
        .expect("ai input");
    let projection = runtime.projection();
    assert!(!runtime.input_sync.is_member(&tabs[1]));
    assert_eq!(projection.tabs[1].sync_role_text, "");
    assert_eq!(projection.input_sync_notice_kind_text, "ai-input-opt-out");
    assert!(projection
        .input_sync_notice_param_text
        .contains("Session 1"));
    assert_eq!(projection.status_kind, "input-sync-ai-opt-out");
    assert_eq!(
        target_text(&runtime, &sessions[2]),
        before_other,
        "AI input must never be broadcast to group members"
    );
    // 其余成员仍在组内（只把该会话移出）。
    assert!(runtime.input_sync.is_member(&tabs[0]));
    assert!(runtime.input_sync.is_member(&tabs[2]));
}

#[test]
fn control_key_broadcast_sets_a_non_blocking_notice() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let before_writes = target_text(&runtime, &sessions[1])
        .matches("received input:")
        .count();
    let ctrl_c = runtime
        .send_active_terminal_key("c", true, false, false, false)
        .expect("ctrl+c");
    assert_eq!(ctrl_c.input_sync_notice_kind_text, "control-broadcast");
    assert_eq!(ctrl_c.input_sync_notice_param_text, "Ctrl+C");
    // D4：按键本身不写状态文案（提示只在 chip 上，不弹窗）。
    assert!(!ctrl_c.status_text.contains("Sent"));
    assert_eq!(
        target_text(&runtime, &sessions[1])
            .matches("received input:")
            .count(),
        before_writes + 1
    );

    // Enter / 普通粘贴不触发控制键提示（先清掉上一条 notice）。
    runtime.stop_input_sync_command();
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    let enter = runtime
        .send_active_terminal_key("\u{000a}", false, false, false, false)
        .expect("enter");
    assert!(enter.input_sync_notice_kind_text.is_empty());
    let pasted = runtime
        .send_active_terminal_input("plain paste\n")
        .expect("paste");
    assert!(pasted.input_sync_notice_kind_text.is_empty());
}

#[test]
fn ime_commit_text_is_sent_once_and_empty_keys_are_noops() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let before_source = target_text(&runtime, &sessions[0]);
    let before_target = target_text(&runtime, &sessions[1]);
    let _ = runtime
        .send_active_terminal_key("", false, false, false, false)
        .expect("empty key");
    assert_eq!(target_text(&runtime, &sessions[0]), before_source);
    assert_eq!(target_text(&runtime, &sessions[1]), before_target);

    runtime
        .send_active_terminal_input("你好\n")
        .expect("commit");
    let text = target_text(&runtime, &sessions[1]);
    assert_eq!(text.matches("received input: 你好").count(), 1);
}

#[test]
fn unknown_action_and_disconnected_tab_are_rejected() {
    let (_temp, mut runtime, tabs, _sessions) = sync_setup(1);
    runtime.activate_tab(&tabs[0]).expect("activate");
    assert!(runtime.start_input_sync_mode("bogus").is_err());

    // 断开后不能加入同步组（标签右键/终端菜单会以 tooltip 说明原因）。
    runtime
        .disconnect_tab_session(&tabs[0])
        .expect("disconnect");
    assert!(runtime.toggle_tab_receives_key_input(&tabs[0]).is_err());
}

/// New Tab 是标签页，不破坏已有的同步组；关闭后组保持。
#[test]
fn new_tab_does_not_change_input_sync_state() {
    let (_temp, mut runtime, tabs, _sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate first");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }

    let opened = runtime.open_quick_connect();
    assert!(opened.quick_connect_visible);
    assert_eq!(opened.tab_count, 3);
    assert!(opened.input_sync_active);
    // 焦点在 New Tab（非成员）时，chip 把全部组成员都算作目标。
    assert_eq!(opened.input_sync_target_count, 2);
    assert_tab_invariants(&runtime);

    let closed = runtime.dismiss_quick_connect();
    assert!(!closed.quick_connect_visible);
    // Dismissing the layer keeps the new page (and its local shell): still 3 tabs.
    assert_eq!(closed.tab_count, 3);
    assert!(closed.input_sync_active);
    // Focus stays on the new page (local shell, not a sync member): all group
    // members remain targets.
    assert_eq!(closed.input_sync_target_count, 2);
    assert_tab_invariants(&runtime);
}

#[test]
fn literal_text_is_reencoded_in_each_synced_target_charset() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[2], Encoding::ShiftJis);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let gbk_writes = record_session_writes(&mut runtime, &sessions[1]);
    let shift_jis_writes = record_session_writes(&mut runtime, &sessions[2]);

    // UTF-8 source -> GBK target: 中文 = D6 D0 CE C4.
    runtime
        .send_active_terminal_input("中文\n")
        .expect("send to GBK target");
    // UTF-8 source -> Shift_JIS target: 日本語 = 93 FA 96 7B 8C EA.
    runtime
        .send_active_terminal_input("日本語\n")
        .expect("send to Shift_JIS target");

    assert_eq!(
        written_batches(&source_writes),
        vec!["中文\n".as_bytes().to_vec(), "日本語\n".as_bytes().to_vec(),]
    );
    let gbk_batches = written_batches(&gbk_writes);
    assert_eq!(
        gbk_batches.first().cloned(),
        Some(vec![0xD6, 0xD0, 0xCE, 0xC4, b'\n'])
    );
    let shift_jis_batches = written_batches(&shift_jis_writes);
    assert_eq!(
        shift_jis_batches.last().cloned(),
        Some(vec![0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA, b'\n'])
    );
}

#[test]
fn alt_literal_text_reencodes_characters_and_keeps_raw_esc_prefix_per_target() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    // Alt+printable text is literal text in keys.rs: every character keeps its
    // raw ESC prefix while the character itself is encoded per target.
    let alt_text = runtime
        .send_active_terminal_key("中", false, true, false, false)
        .expect("alt literal text key");
    assert!(alt_text.input_sync_notice_kind_text.is_empty());

    let mut expected_source = vec![0x1b];
    expected_source.extend_from_slice("中".as_bytes());
    assert_eq!(written_batches(&source_writes), vec![expected_source]);
    assert_eq!(
        written_batches(&target_writes),
        vec![vec![0x1b, 0xD6, 0xD0]]
    );

    // An unmappable Alt character drops its raw ESC prefix together with the
    // character for that target (no stray ESC), reports it and keeps the member.
    let unmappable = runtime
        .send_active_terminal_key("😀", false, true, false, false)
        .expect("alt emoji key");
    assert_eq!(unmappable.status_kind, "terminal-input-unmappable");
    assert!(
        unmappable.status_text.contains("GBK"),
        "{}",
        unmappable.status_text
    );
    assert_eq!(written_batches(&target_writes).len(), 1);
    assert!(runtime.input_sync.is_member(&tabs[1]));

    runtime
        .send_active_terminal_key("中", false, true, false, false)
        .expect("alt GBK text next");
    assert_eq!(
        written_batches(&target_writes),
        vec![vec![0x1b, 0xD6, 0xD0], vec![0x1b, 0xD6, 0xD0]]
    );
}

#[test]
fn gbk_source_text_is_reencoded_as_utf8_for_a_synced_target() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Utf8);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    runtime
        .send_active_terminal_input("中文\n")
        .expect("send from GBK source");

    assert_eq!(
        written_batches(&source_writes),
        vec![vec![0xD6, 0xD0, 0xCE, 0xC4, b'\n']]
    );
    assert_eq!(
        written_batches(&target_writes),
        vec!["中文\n".as_bytes().to_vec()]
    );
}

#[test]
fn control_keys_and_escape_sequences_broadcast_raw_bytes_across_encodings() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Utf8);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    let ctrl_c = runtime
        .send_active_terminal_key("c", true, false, false, false)
        .expect("ctrl+c");
    assert_eq!(ctrl_c.input_sync_notice_kind_text, "control-broadcast");
    assert_eq!(ctrl_c.input_sync_notice_param_text, "Ctrl+C");

    // Clear the control-broadcast notice before checking that the arrow key
    // (a raw escape sequence) does not raise one.
    runtime.stop_input_sync_command();
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    let arrow = runtime
        .send_active_terminal_key("\u{F700}", false, false, false, false)
        .expect("up arrow");
    assert!(arrow.input_sync_notice_kind_text.is_empty());

    assert_eq!(
        written_batches(&source_writes),
        vec![vec![0x03], vec![0x1b, b'[', b'A']]
    );
    assert_eq!(
        written_batches(&target_writes),
        vec![vec![0x03], vec![0x1b, b'[', b'A']]
    );
}

#[test]
fn single_byte_non_ascii_text_is_not_a_control_broadcast_notice() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Iso8859_1);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Utf8);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    // Latin-1 'é' is one byte (0xE9) on the wire, but still ordinary literal
    // text; the old single-byte whitelist misclassified it as a control key.
    let latin1 = runtime
        .send_active_terminal_key("é", false, false, false, false)
        .expect("Latin-1 text key");
    assert!(latin1.input_sync_notice_kind_text.is_empty());

    // Windows-1252 '€' is 0x80 on the wire; same ordinary-text semantics.
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Windows1252);
    let windows1252 = runtime
        .send_active_terminal_key("€", false, false, false, false)
        .expect("Windows-1252 text key");
    assert!(windows1252.input_sync_notice_kind_text.is_empty());

    assert_eq!(
        written_batches(&source_writes),
        vec![vec![0xE9], vec![0x80]]
    );
    assert_eq!(
        written_batches(&target_writes),
        vec!["é".as_bytes().to_vec(), "€".as_bytes().to_vec()]
    );
}

#[test]
fn paste_and_bracketed_paste_reencode_inner_text_per_target() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    let pasted = runtime
        .paste_text_into_terminal("中文")
        .expect("paste text");
    assert!(pasted.input_sync_notice_kind_text.is_empty());
    let bracketed = runtime
        .paste_text_into_terminal_bracketed("中文")
        .expect("bracketed paste");
    assert!(bracketed.input_sync_notice_kind_text.is_empty());

    let source_batches = written_batches(&source_writes);
    assert_eq!(source_batches.len(), 2);
    assert_eq!(source_batches[0], "中文".as_bytes().to_vec());
    let mut expected_source_bracketed = b"\x1b[200~".to_vec();
    expected_source_bracketed.extend_from_slice("中文".as_bytes());
    expected_source_bracketed.extend_from_slice(b"\x1b[201~");
    assert_eq!(source_batches[1], expected_source_bracketed);

    let target_batches = written_batches(&target_writes);
    assert_eq!(target_batches.len(), 2);
    assert_eq!(target_batches[0], vec![0xD6, 0xD0, 0xCE, 0xC4]);
    let mut expected_target_bracketed = b"\x1b[200~".to_vec();
    expected_target_bracketed.extend_from_slice(&[0xD6, 0xD0, 0xCE, 0xC4]);
    expected_target_bracketed.extend_from_slice(b"\x1b[201~");
    assert_eq!(target_batches[1], expected_target_bracketed);
}

#[test]
fn unmappable_text_is_skipped_per_target_with_a_report_and_no_placeholder_bytes() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[2], Encoding::Utf8);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let gbk_writes = record_session_writes(&mut runtime, &sessions[1]);
    let utf8_writes = record_session_writes(&mut runtime, &sessions[2]);

    let projection = runtime
        .send_active_terminal_input("中😀文")
        .expect("send with emoji");
    assert_eq!(projection.status_kind, "terminal-input-unmappable");
    assert!(
        projection.status_text.contains("GBK"),
        "{}",
        projection.status_text
    );
    assert!(
        projection.status_text.contains("😀"),
        "{}",
        projection.status_text
    );
    assert!(
        projection.status_text.contains("not sent"),
        "{}",
        projection.status_text
    );
    assert_eq!(projection.status_param_2, "1");

    assert_eq!(
        written_batches(&source_writes),
        vec!["中😀文".as_bytes().to_vec()]
    );
    // GBK target receives only representable characters, in GBK bytes, never
    // a replacement ('?') or placeholder byte for the skipped emoji.
    assert_eq!(
        written_batches(&gbk_writes),
        vec![vec![0xD6, 0xD0, 0xCE, 0xC4]]
    );
    // The UTF-8 target can encode the full original text.
    assert_eq!(
        written_batches(&utf8_writes),
        vec!["中😀文".as_bytes().to_vec()]
    );
}

#[test]
fn target_that_cannot_encode_any_character_gets_no_bytes_but_stays_in_sync() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let gbk_writes = record_session_writes(&mut runtime, &sessions[1]);

    let projection = runtime
        .send_active_terminal_input("😀")
        .expect("send emoji only");
    assert_eq!(projection.status_kind, "terminal-input-unmappable");
    assert!(
        projection.status_text.contains("GBK"),
        "{}",
        projection.status_text
    );
    assert_eq!(written_batches(&gbk_writes), Vec::<Vec<u8>>::new());
    assert_eq!(
        written_batches(&source_writes),
        vec!["😀".as_bytes().to_vec()]
    );
    assert!(runtime.input_sync.is_member(&tabs[1]));

    // Skipping the whole segment does not poison the target's encoder or
    // remove it from the group: the next representable text arrives normally.
    runtime
        .send_active_terminal_input("中文")
        .expect("send GBK text next");
    assert_eq!(
        written_batches(&gbk_writes),
        vec![vec![0xD6, 0xD0, 0xCE, 0xC4]]
    );
    assert!(runtime.input_sync.is_member(&tabs[1]));
}

#[test]
fn source_with_no_representable_bytes_still_delivers_original_text_to_target_charset() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Utf8);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let target_writes = record_session_writes(&mut runtime, &sessions[1]);

    let projection = runtime
        .send_active_terminal_input("😀")
        .expect("send emoji from GBK source");
    assert_eq!(projection.status_kind, "terminal-input-unmappable");
    assert!(
        projection.status_text.contains("GBK"),
        "{}",
        projection.status_text
    );
    assert_eq!(written_batches(&source_writes), Vec::<Vec<u8>>::new());
    // Target re-encodes the original Unicode text, not the (empty) source bytes.
    assert_eq!(
        written_batches(&target_writes),
        vec!["😀".as_bytes().to_vec()]
    );
}

#[test]
fn source_and_target_omissions_are_combined_into_one_status_message() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(2);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Iso8859_1);
    let source_writes = record_session_writes(&mut runtime, &sessions[0]);
    let latin1_writes = record_session_writes(&mut runtime, &sessions[1]);

    let projection = runtime
        .send_active_terminal_input("中😀")
        .expect("send partially unmappable text");
    assert_eq!(projection.status_kind, "terminal-input-unmappable");
    assert!(
        projection.status_text.contains("GBK"),
        "{}",
        projection.status_text
    );
    assert!(
        projection.status_text.contains("ISO-8859-1"),
        "{}",
        projection.status_text
    );
    assert_eq!(projection.status_text.matches("😀").count(), 2);
    assert_eq!(projection.status_param_2, "3");
    // Source GBK keeps 中 (D6 D0) and skips the emoji; Latin-1 cannot encode
    // either character and sends nothing at all.
    assert_eq!(written_batches(&source_writes), vec![vec![0xD6, 0xD0]]);
    assert_eq!(written_batches(&latin1_writes), Vec::<Vec<u8>>::new());
    assert!(runtime.input_sync.is_member(&tabs[1]));
}

#[test]
fn disconnected_encoding_target_is_dropped_without_receiving_reencoded_text() {
    let (_temp, mut runtime, tabs, sessions) = sync_setup(3);
    runtime.activate_tab(&tabs[0]).expect("activate source");
    for tab in &tabs {
        join_group(&mut runtime, tab);
    }
    set_session_encoding(&mut runtime, &sessions[0], Encoding::Utf8);
    set_session_encoding(&mut runtime, &sessions[1], Encoding::Gbk);
    set_session_encoding(&mut runtime, &sessions[2], Encoding::Gbk);
    let disconnected_writes = record_session_writes(&mut runtime, &sessions[1]);
    let live_writes = record_session_writes(&mut runtime, &sessions[2]);
    runtime
        .sessions
        .get_mut(&sessions[1])
        .expect("member session")
        .set_state(SessionState::Disconnected);

    let projection = runtime
        .send_active_terminal_input("中文")
        .expect("send to remaining member");

    assert_eq!(projection.input_sync_notice_kind_text, "member-removed");
    assert!(!runtime.input_sync.is_member(&tabs[1]));
    assert!(runtime.input_sync.is_member(&tabs[2]));
    assert_eq!(written_batches(&disconnected_writes), Vec::<Vec<u8>>::new());
    assert_eq!(
        written_batches(&live_writes),
        vec![vec![0xD6, 0xD0, 0xCE, 0xC4]]
    );
}

//! Active terminal input, resize, scroll and selection behaviour.

use tempfile::tempdir;

use super::*;

#[test]
fn active_terminal_input_flows_through_shell_boundary() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let projection = runtime
        .send_active_terminal_input("pwd\n")
        .expect("send input");

    // D4：正常输入不刷新状态栏。
    assert!(!projection.status_text.contains("Sent"));
    assert!(projection
        .terminal_body_text
        .contains("test-shell received input"));
}

#[test]
fn terminal_projection_exposes_grid_lines_and_cursor_position() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let projection = runtime
        .send_active_terminal_input("echo grid\n")
        .expect("send input");

    assert!(projection
        .terminal_visible_lines
        .iter()
        .any(|line| line.contains("test-shell received input")));
    assert!(projection.terminal_cursor_row >= 0);
    assert!(projection.terminal_cursor_column >= 0);
}

#[test]
fn reconnecting_clears_the_terminal_view() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    runtime
        .send_active_terminal_input("echo grid\n")
        .expect("send input");
    assert!(runtime
        .projection()
        .terminal_visible_lines
        .iter()
        .any(|line| line.contains("test-shell received input")));

    // 重连：旧连接的内容清空，新连接从干净屏幕开始。
    runtime.reconnect_active_session().expect("reconnect");
    assert!(!runtime
        .projection()
        .terminal_visible_lines
        .iter()
        .any(|line| line.contains("test-shell received input")));
}

#[test]
fn active_terminal_resize_flows_through_shell_boundary() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let projection = runtime
        .resize_active_terminal(100, 40)
        .expect("resize terminal");

    assert!(projection.status_text.contains("100x40"));
    assert!(projection.terminal_body_text.contains("test-shell resized"));
}

#[test]
fn passive_terminal_resize_skips_duplicate_dimensions() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let first = runtime
        .sync_active_terminal_size_passive(100, 40)
        .expect("first passive resize");
    assert!(first.is_some());

    let second = runtime
        .sync_active_terminal_size_passive(100, 40)
        .expect("second passive resize");
    assert!(second.is_none());
}

#[test]
fn ssh_connect_seeds_pty_size_from_viewport_hint_not_80x24() {
    use yshell_ssh::PtySize;

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    // Simulate a laid-out window before the user opens an SSH session.
    runtime.note_terminal_viewport_size(106, 40);
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_id.clone().expect("session");
    let size = runtime.sessions[&session_key].current_pty_size();
    assert_eq!(
        size,
        PtySize {
            columns: 106,
            rows: 40,
            pixel_width: 0,
            pixel_height: 0,
        },
        "SSH request_pty must follow the window, not PtySize::default() 80x24"
    );
}

#[test]
fn attach_resizes_to_viewport_before_draining_motd_so_banner_stays_on_screen() {
    use yshell_ssh::PtySize;

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime.note_terminal_viewport_size(80, 40);
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_id.clone().expect("session");

    // Worker opened at the default 80×24; MOTD is already buffered for that size.
    let mut stale_config = runtime.sessions[&session_key].ssh_config.clone();
    stale_config.pty.size = PtySize {
        columns: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
    };
    let mut shell =
        yshell_test_support::TestShellSession::open(&stale_config).expect("open stale shell");
    // Drop the short handshake banner; inject 26 lines that overflow a 24-row screen.
    shell.clear_pending_output();
    let mut banner = String::new();
    for index in 0..26 {
        banner.push_str(&format!("motd-line-{index}\n"));
    }
    shell.push_pending_output(banner.into_bytes());

    {
        let session = runtime.sessions.get_mut(&session_key).expect("session");
        // Mirror finish_shell_attach: resize to the window before the first drain.
        session.attach_shell_session(Box::new(shell));
        let _ = session
            .resize_shell_pty(80, 40)
            .expect("resize to viewport before drain");
        session.clear_pty_force_resync();
    }
    let session = &runtime.sessions[&session_key];
    assert_eq!(session.current_pty_size().rows, 40);
    assert_eq!(
        session.terminal_grid.scrollback_len(),
        0,
        "MOTD must land on the 40-row grid, not leave the top lines in scrollback"
    );
    let body = session.visible_text();
    assert!(
        body.contains("motd-line-0"),
        "top MOTD line visible: {body}"
    );
    assert!(
        body.contains("motd-line-25"),
        "bottom MOTD line visible: {body}"
    );
}

#[test]
fn attach_shell_forces_viewport_pty_resync_even_when_config_matches() {
    use yshell_ssh::PtySize;

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let session_key = runtime.active_session_id.clone().expect("session");

    // Simulate pre-attach viewport sync writing the desired size into config
    // while the connect job still opens the shell with a stale snapshot.
    runtime
        .sync_active_terminal_size_passive(100, 40)
        .expect("pre-attach sync")
        .expect("should resize config/grid");
    let mut stale_config = runtime.sessions[&session_key].ssh_config.clone();
    stale_config.pty.size = PtySize {
        columns: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
    };
    let shell =
        yshell_test_support::TestShellSession::open_boxed(&stale_config).expect("open stale shell");
    {
        let session = runtime.sessions.get_mut(&session_key).expect("session");
        // Config already at viewport size; live shell is 80x24.
        assert_eq!(session.current_pty_size().columns, 100);
        assert_eq!(session.current_pty_size().rows, 40);
        session.attach_shell_session(shell);
        assert!(session.needs_pty_viewport_resync());
    }

    // Without force-resync this would no-op (config already 100x40).
    let forced = runtime
        .sync_active_terminal_size_passive(100, 40)
        .expect("post-attach sync")
        .expect("must push resize onto live shell");
    assert!(forced
        .terminal_body_text
        .contains("test-shell resized to 100x40"));
    assert!(!runtime.sessions[&session_key].needs_pty_viewport_resync());

    let skipped = runtime
        .sync_active_terminal_size_passive(100, 40)
        .expect("steady-state sync");
    assert!(skipped.is_none());
}

#[test]
fn terminal_key_input_flows_through_the_shell_boundary() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let typed = runtime
        .send_active_terminal_key("x", false, false, false, false)
        .expect("send key");
    // D4：按键不写状态栏。
    assert!(!typed.status_text.contains("Sent"));
    assert!(typed
        .terminal_body_text
        .contains("test-shell received input: x"));

    let entered = runtime
        .send_active_terminal_key("\u{000a}", false, false, false, false)
        .expect("send enter");
    assert!(entered
        .terminal_body_text
        .contains("test-shell received input: \\r"));

    let control = runtime
        .send_active_terminal_key("c", true, false, false, false)
        .expect("send ctrl+c");
    assert!(!control.status_text.contains("Sent"));
}

#[test]
fn active_terminal_resize_keeps_the_render_grid_in_sync() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let projection = runtime.resize_active_terminal(50, 12).expect("resize");

    assert_eq!(projection.terminal_visible_lines.len(), 12);
    let metrics = runtime
        .active_terminal_viewport_metrics()
        .expect("viewport metrics");
    assert_eq!(metrics.columns, 50);
    assert_eq!(metrics.rows, 12);
}

#[test]
fn terminal_scroll_and_selection_round_trip_through_the_projection() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let _ = runtime
        .resize_active_terminal(24, 4)
        .expect("narrow the terminal");
    let _ = runtime
        .send_active_terminal_input("one\ntwo\nthree\nfour\nfive\n")
        .expect("feed output");
    let frame_before = runtime.projection().terminal_frame_id;
    assert!(
        runtime
            .active_terminal_viewport_metrics()
            .expect("metrics")
            .top_absolute_row
            > 0
    );

    let top = runtime
        .active_terminal_viewport_metrics()
        .expect("metrics")
        .top_absolute_row;
    let _ = runtime
        .begin_active_terminal_selection(0, u16::try_from(top).expect("row fits"))
        .expect("begin selection");
    let selected = runtime
        .update_active_terminal_selection(2, u16::try_from(top).expect("row fits"))
        .expect("extend selection");
    assert!(selected.terminal_selection_active);
    assert!(selected.terminal_frame_id > frame_before);

    let copied = runtime
        .copy_active_terminal_selection()
        .expect("copy selection");
    assert!(copied.status_text.contains("Copied"));
    assert!(runtime.terminal_clipboard_text().chars().count() >= 3);

    let scrolled = runtime.scroll_active_terminal(1).expect("scroll back");
    assert_eq!(scrolled.terminal_scroll_offset, 1);

    let all = runtime
        .select_all_active_terminal()
        .expect("select all terminal");
    assert!(all.terminal_selection_active);
    assert!(runtime.active_terminal_selection_text().contains("one"));

    let bottom = runtime
        .scroll_active_terminal_to_bottom()
        .expect("scroll to bottom");
    assert_eq!(bottom.terminal_scroll_offset, 0);
}

#[test]
fn terminal_scrollbar_projection_and_scroll_to_line_clamp_at_both_ends() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let _ = runtime
        .resize_active_terminal(24, 4)
        .expect("narrow the terminal");
    let _ = runtime
        .send_active_terminal_input("one\ntwo\nthree\nfour\nfive\n")
        .expect("feed output");

    let projection = runtime.projection();
    let rows = projection.terminal_viewport_rows;
    let total = projection.terminal_scrollback_lines;
    assert_eq!(rows, 4);
    assert!(total > rows, "expected scrollback lines, got {total} lines");
    let max_offset = total - rows;

    // Line 0 pins the viewport to the oldest line: the scroll offset is at its max.
    let top = runtime
        .scroll_active_terminal_to_line(0)
        .expect("scroll to top");
    assert_eq!(
        top.terminal_scroll_offset,
        u64::try_from(max_offset).expect("max offset fits")
    );
    assert_eq!(
        runtime
            .active_terminal_viewport_metrics()
            .expect("metrics")
            .top_absolute_row,
        0
    );

    // Past the top / past the bottom both clamp instead of wrapping around.
    let above_top = runtime
        .scroll_active_terminal_to_line(-5)
        .expect("clamp above the top");
    assert_eq!(above_top.terminal_scroll_offset, top.terminal_scroll_offset);
    let below_bottom = runtime
        .scroll_active_terminal_to_line(max_offset + 99)
        .expect("clamp below the bottom");
    assert_eq!(below_bottom.terminal_scroll_offset, 0);

    // The scrollbar's bottom-most line is the live view (offset 0).
    let last_line = runtime
        .scroll_active_terminal_to_line(max_offset)
        .expect("scroll to the last line");
    assert_eq!(last_line.terminal_scroll_offset, 0);

    // A line in the middle positions the viewport top exactly on it.
    let middle = max_offset / 2;
    let scrolled = runtime
        .scroll_active_terminal_to_line(middle)
        .expect("scroll to the middle line");
    assert_eq!(
        scrolled.terminal_scroll_offset,
        u64::try_from(max_offset - middle).expect("offset fits")
    );
    assert_eq!(
        runtime
            .active_terminal_viewport_metrics()
            .expect("metrics")
            .top_absolute_row,
        usize::try_from(middle).expect("line fits")
    );
    // The geometry projection keeps reporting the same content extent.
    assert_eq!(scrolled.terminal_scrollback_lines, total);
    assert_eq!(scrolled.terminal_viewport_rows, rows);
}

#[test]
fn copy_paste_clear_and_find_work_on_visible_terminal_text() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    runtime
        .send_active_terminal_input("echo secret\n")
        .expect("send input");

    let copied = runtime
        .copy_active_terminal_visible_text()
        .expect("copy visible terminal");
    assert!(copied.status_text.contains("Copied"));

    let found = runtime
        .find_in_active_terminal("secret")
        .expect("find in terminal");
    assert_eq!(found.terminal_search_kind_text, "found");
    assert_eq!(found.terminal_search_match_count, 1);
    assert_eq!(found.terminal_search_current_index, 1);
    assert_eq!(found.terminal_search_query_text, "secret");

    let next = runtime.select_next_terminal_match().expect("next match");
    assert_eq!(next.terminal_search_kind_text, "found");
    assert_eq!(next.terminal_search_current_index, 1);

    let previous = runtime
        .select_previous_terminal_match()
        .expect("previous match");
    assert_eq!(previous.terminal_search_kind_text, "found");
    assert_eq!(previous.terminal_search_current_index, 1);

    let cleared = runtime.clear_active_terminal().expect("clear terminal");
    assert!(cleared.status_text.contains("Cleared"));
    // D1：清空不会把应用内文案写进网格。
    assert!(!cleared.terminal_body_text.contains("Terminal view cleared"));

    let pasted = runtime.paste_terminal_clipboard().expect("paste clipboard");
    // D4：粘贴走同一条输入路径，不写状态栏；内容确实到达 shell。
    assert!(pasted.terminal_body_text.contains("echo secret"));
}

#[test]
fn poll_all_terminal_outputs_dirty_and_fast_terminal_helpers_work() {
    use yshell_ssh::PtySize;

    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");
    let _ = runtime
        .resize_active_terminal(24, 4)
        .expect("narrow terminal");
    let session_key = runtime.active_session_id.clone().expect("active session");

    assert!(
        !runtime
            .poll_all_terminal_outputs_dirty()
            .expect("idle dirty poll"),
        "idle session should not report dirty output"
    );

    let mut shell_config = runtime.sessions[&session_key].ssh_config.clone();
    shell_config.pty.size = PtySize {
        columns: 24,
        rows: 4,
        pixel_width: 0,
        pixel_height: 0,
    };
    let mut shell =
        yshell_test_support::TestShellSession::open(&shell_config).expect("open test shell");
    shell.clear_pending_output();
    shell.push_pending_output(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\n".to_vec());
    runtime
        .sessions
        .get_mut(&session_key)
        .expect("session")
        .attach_shell_session(Box::new(shell));

    assert!(
        runtime
            .poll_all_terminal_outputs_dirty()
            .expect("dirty poll after output"),
        "pending output should mark dirty"
    );
    assert!(
        !runtime
            .poll_all_terminal_outputs_dirty()
            .expect("clean poll after drain"),
        "already-drained output should not re-report dirty"
    );

    let frame_before = runtime.active_terminal_frame_id();
    let keyed = runtime
        .send_active_terminal_key_fast("z", false, false, false, false)
        .expect("key fast");
    assert!(keyed["frame_id"].as_u64().expect("frame_id") > frame_before);
    assert_eq!(keyed["scroll_offset"], 0);
    assert_eq!(keyed["viewport_rows"], 4);
    assert!(
        keyed["scrollback_lines"]
            .as_i64()
            .expect("scrollback_lines")
            > 4
    );
    assert_eq!(keyed["selection_active"], false);
    assert_eq!(keyed["has_selection"], false);
    assert_eq!(keyed["selection_characters"], 0);
    assert_eq!(keyed["selection_lines"], 0);

    let scrolled = runtime.scroll_active_terminal_fast(1).expect("scroll fast");
    assert_eq!(scrolled["scroll_offset"], 1);
    assert_eq!(scrolled["viewport_rows"], 4);

    let top = runtime
        .scroll_active_terminal_to_line_fast(0)
        .expect("scroll to top fast");
    assert!(top["scroll_offset"].as_i64().expect("top offset") > 0);

    let bottom = runtime
        .scroll_active_terminal_to_bottom_fast()
        .expect("scroll bottom fast");
    assert_eq!(bottom["scroll_offset"], 0);

    let metrics = runtime
        .active_terminal_viewport_metrics()
        .expect("viewport metrics");
    let top_row = u16::try_from(metrics.top_absolute_row).expect("row fits");

    let begun = runtime
        .begin_active_terminal_selection_fast(0, top_row)
        .expect("begin selection fast");
    assert_eq!(begun["selection_active"], false);

    let updated = runtime
        .update_active_terminal_selection_fast(2, top_row)
        .expect("update selection fast");
    assert_eq!(updated["selection_active"], true);
    assert_eq!(updated["has_selection"], true);
    let updated_chars = runtime.active_terminal_selection_text().chars().count();
    assert!(updated_chars > 0, "the drag must select real text");
    assert_eq!(
        updated["selection_characters"],
        serde_json::json!(updated_chars)
    );
    assert_eq!(updated["selection_lines"], 1);
    let selected_projection = runtime.projection();
    assert!(selected_projection.terminal_selection_active);
    assert_eq!(
        selected_projection.terminal_selection_characters,
        i32::try_from(updated_chars).expect("character count fits")
    );
    assert_eq!(selected_projection.terminal_selection_lines, 1);

    let finished = runtime
        .finish_active_terminal_selection_fast()
        .expect("finish selection fast");
    assert_eq!(finished["selection_active"], true);
    assert_eq!(finished["has_selection"], true);
    assert_eq!(
        finished["selection_characters"],
        serde_json::json!(updated_chars)
    );
    assert_eq!(finished["selection_lines"], 1);

    let word = runtime
        .select_word_in_active_terminal_fast(1, top_row)
        .expect("select word fast");
    assert_eq!(word["selection_active"], true);
    assert_eq!(word["has_selection"], true);
    assert!(word["frame_id"].as_u64().expect("word frame_id") > frame_before);
    assert!(word["selection_characters"].as_u64().expect("word chars") > 0);
    assert_eq!(word["selection_lines"], 1);

    // Triple-click (select whole line): the selection covers the full viewport
    // row under the point, not just the word, and reports the fast state.
    let line = runtime
        .select_line_in_active_terminal_fast(1, top_row)
        .expect("select line fast");
    assert_eq!(line["selection_active"], true);
    assert_eq!(line["has_selection"], true);
    assert!(line["frame_id"].as_u64().expect("line frame_id") > frame_before);
    let full_row = runtime
        .projection()
        .terminal_visible_lines
        .first()
        .cloned()
        .expect("visible row");
    assert_eq!(
        runtime.active_terminal_selection_text().trim_end(),
        full_row.trim_end(),
        "triple-click must select the whole line, not a word"
    );
    assert!(
        runtime
            .active_terminal_selection_text()
            .contains("received input")
            || runtime.active_terminal_selection_text().trim_end() == full_row.trim_end(),
        "line text comes from the terminal row"
    );

    // The non-fast entry point returns the full projection with the selection
    // flag set (used by the worker/IPC path for non-fast Host callers).
    let projection = runtime
        .select_line_in_active_terminal(1, top_row)
        .expect("select line projection");
    assert!(projection.terminal_selection_active);
    assert!(projection.terminal_has_selection);
    let line_chars = runtime.active_terminal_selection_text().chars().count();
    assert_eq!(
        projection.terminal_selection_characters,
        i32::try_from(line_chars).expect("line character count fits")
    );
    assert_eq!(projection.terminal_selection_lines, 1);

    // Select-all reports the whole buffer through the same Host projection and
    // no longer overwrites the primary Host status sentence with the old
    // characters-only message.
    let all = runtime
        .select_all_active_terminal()
        .expect("select all projection");
    let all_chars = runtime.active_terminal_selection_text().chars().count();
    assert_eq!(
        all.terminal_selection_characters,
        i32::try_from(all_chars).expect("all character count fits")
    );
    assert!(all.terminal_selection_lines > 1);
    assert_ne!(all.status_kind, "terminal-selected-all");
    assert!(!all.status_text.starts_with("Selected "));

    // Select Screen covers exactly the visible viewport rows (4 here) and
    // reports through the same projection fields without the old status.
    let screen = runtime
        .select_screen_active_terminal()
        .expect("select screen projection");
    assert_eq!(screen.terminal_selection_lines, 4);
    assert!(screen.terminal_selection_characters > 0);
    assert_ne!(screen.status_kind, "terminal-selected-screen");
    assert!(!screen.status_text.starts_with("Selected "));
}

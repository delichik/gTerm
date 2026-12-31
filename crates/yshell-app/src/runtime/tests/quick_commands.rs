//! Host-backed Quick Commands: persistence, CRUD dialog state, ordering and
//! run-into-active-terminal behavior. These tests drive the real runtime and
//! reload the config file from disk (no fake projection rows).

use tempfile::tempdir;
use yshell_config::ConfigStore;

use super::*;

fn reload_config(config_dir: &std::path::Path) -> ConfigDocument {
    ConfigStore::new(config_dir.to_path_buf())
        .load_or_recover()
        .expect("reload config")
        .document
}

#[test]
fn add_edit_delete_persist_in_config_and_survive_restart() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let initial = runtime.projection();
    assert!(initial.quick_command_rows.is_empty());
    assert_eq!(initial.quick_command_count, 0);
    assert!(!initial.quick_command_run_enabled);
    assert!(!initial.quick_command_editor_visible);
    assert!(!initial.quick_command_delete_visible);

    // Open the real add dialog, type into both fields, then save.
    let projection = runtime.open_quick_command_editor();
    assert!(projection.quick_command_editor_visible);
    assert!(projection.quick_command_editor_id_text.is_empty());
    assert!(projection.quick_command_editor_label_text.is_empty());
    assert!(projection.quick_command_editor_command_text.is_empty());
    let projection = runtime.update_quick_command_editor_field("label", "List files");
    assert_eq!(projection.quick_command_editor_label_text, "List files");
    let projection = runtime.update_quick_command_editor_field("command", "ls -la");
    assert_eq!(projection.quick_command_editor_command_text, "ls -la");
    let projection = runtime.save_quick_command("", "List files", "ls -la");

    assert!(!projection.quick_command_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-saved");
    assert!(projection.status_text.contains("List files"));
    assert_eq!(projection.quick_command_count, 1);
    assert_eq!(projection.quick_command_rows.len(), 1);
    let row = projection.quick_command_rows[0].clone();
    assert_eq!(row.label, "List files");
    assert_eq!(row.command, "ls -la");
    let id = row.id.clone();
    assert!(id.starts_with("quick-command-"));
    // Persisted immediately, not just in memory.
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_commands.len(), 1);
    assert_eq!(disk.quick_commands[0].id, id);
    assert_eq!(disk.quick_commands[0].label, "List files");
    assert_eq!(disk.quick_commands[0].command, "ls -la");
    let raw = std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml");
    assert!(raw.contains("[[quick_commands]]"), "{raw}");

    // Edit: the dialog is seeded from the stored row, saving keeps the id.
    let projection = runtime.edit_quick_command(&id);
    assert!(projection.quick_command_editor_visible);
    assert_eq!(projection.quick_command_editor_id_text, id);
    assert_eq!(projection.quick_command_editor_label_text, "List files");
    assert_eq!(projection.quick_command_editor_command_text, "ls -la");
    let projection = runtime.update_quick_command_editor_field("label", "List all");
    assert_eq!(projection.quick_command_editor_label_text, "List all");
    let projection = runtime.save_quick_command(&id, "List all", "ls -al");
    assert!(!projection.quick_command_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-updated");
    assert_eq!(projection.quick_command_rows.len(), 1);
    assert_eq!(projection.quick_command_rows[0].id, id);
    assert_eq!(projection.quick_command_rows[0].label, "List all");
    assert_eq!(projection.quick_command_rows[0].command, "ls -al");

    // Restart: a fresh runtime reads the edited row back from disk.
    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let restarted_projection = restarted.projection();
    assert_eq!(restarted_projection.quick_command_rows.len(), 1);
    assert_eq!(restarted_projection.quick_command_rows[0].id, id);
    assert_eq!(restarted_projection.quick_command_rows[0].label, "List all");
    assert_eq!(restarted_projection.quick_command_rows[0].command, "ls -al");

    // Delete requires the red confirmation: request shows it, cancel hides it
    // without touching the row, confirm deletes and persists.
    let projection = runtime.quick_command_request_delete(&id);
    assert!(projection.quick_command_delete_visible);
    assert_eq!(projection.quick_command_delete_id_text, id);
    assert_eq!(projection.quick_command_delete_label_text, "List all");
    assert_eq!(projection.quick_command_rows.len(), 1);
    let projection = runtime.quick_command_cancel_delete();
    assert!(!projection.quick_command_delete_visible);
    assert_eq!(projection.quick_command_rows.len(), 1);
    assert_eq!(reload_config(temp.path()).quick_commands.len(), 1);

    let projection = runtime.quick_command_request_delete(&id);
    assert!(projection.quick_command_delete_visible);
    let projection = runtime.quick_command_confirm_delete();
    assert!(!projection.quick_command_delete_visible);
    assert_eq!(projection.status_kind, "quick-command-deleted");
    assert!(projection.quick_command_rows.is_empty());
    assert_eq!(projection.quick_command_count, 0);
    assert!(reload_config(temp.path()).quick_commands.is_empty());
    let raw = std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml");
    assert!(!raw.contains("[[quick_commands]]"), "{raw}");

    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    assert!(restarted.projection().quick_command_rows.is_empty());
}

#[test]
fn invalid_input_keeps_editor_open_without_persisting_or_fake_success() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let _ = runtime.open_quick_command_editor();
    let _ = runtime.update_quick_command_editor_field("command", "ls -la");

    // Empty label.
    let projection = runtime.save_quick_command("", "   ", "ls -la");
    assert!(projection.quick_command_editor_visible);
    assert_eq!(
        projection.quick_command_editor_error_text,
        "A quick command name is required."
    );
    assert!(projection.quick_command_rows.is_empty());
    assert_eq!(projection.quick_command_count, 0);
    assert_ne!(projection.status_kind, "quick-command-saved");
    assert!(reload_config(temp.path()).quick_commands.is_empty());

    // Multi-line label.
    let projection = runtime.save_quick_command("", "Line\nBreak", "ls -la");
    assert!(projection.quick_command_editor_visible);
    assert_eq!(
        projection.quick_command_editor_error_text,
        "The quick command name must be a single line."
    );
    assert!(projection.quick_command_rows.is_empty());

    // Empty command.
    let projection = runtime.save_quick_command("", "List", "  ");
    assert!(projection.quick_command_editor_visible);
    assert_eq!(
        projection.quick_command_editor_error_text,
        "A command is required."
    );
    assert!(projection.quick_command_rows.is_empty());

    // Multi-line command.
    let projection = runtime.save_quick_command("", "List", "ls\npwd");
    assert!(projection.quick_command_editor_visible);
    assert_eq!(
        projection.quick_command_editor_error_text,
        "The command must be a single line."
    );

    // Too long label / command.
    let projection = runtime.save_quick_command("", &"x".repeat(81), "ls");
    assert!(projection.quick_command_editor_visible);
    assert!(projection
        .quick_command_editor_error_text
        .contains("maximum 80 characters"));
    let projection = runtime.save_quick_command("", "List", &"x".repeat(4097));
    assert!(projection.quick_command_editor_visible);
    assert!(projection
        .quick_command_editor_error_text
        .contains("maximum 4096 characters"));

    // Stale id: honest error, no phantom row, the submitted values stay in the
    // editor so the user can retry or cancel.
    let projection = runtime.save_quick_command("quick-command-99999999", "Ghost", "ls");
    assert!(projection.quick_command_editor_visible);
    assert_eq!(
        projection.quick_command_editor_error_text,
        "This quick command no longer exists."
    );
    assert_eq!(projection.quick_command_editor_label_text, "Ghost");
    assert_eq!(projection.quick_command_editor_command_text, "ls");
    assert!(projection.quick_command_rows.is_empty());

    // Editing a field clears the inline error.
    let projection = runtime.update_quick_command_editor_field("label", "Fixed");
    assert!(projection.quick_command_editor_error_text.is_empty());
    assert_eq!(projection.quick_command_editor_label_text, "Fixed");

    // Cancel closes without touching the list or config.
    let projection = runtime.quick_command_editor_cancel();
    assert!(!projection.quick_command_editor_visible);
    assert!(projection.quick_command_rows.is_empty());
    assert!(reload_config(temp.path()).quick_commands.is_empty());

    // Unknown ids on edit / delete / move never open a dialog or fake success.
    for projection in [
        runtime.edit_quick_command("quick-command-missing"),
        runtime.quick_command_request_delete("quick-command-missing"),
        runtime.move_quick_command("quick-command-missing", 1),
        runtime.run_quick_command("quick-command-missing"),
    ] {
        assert!(!projection.quick_command_editor_visible);
        assert!(!projection.quick_command_delete_visible);
        assert_eq!(projection.status_kind, "quick-command-missing");
        assert!(!projection.status_text.contains("Ran quick command"));
    }
}

#[test]
fn values_are_trimmed_and_reorder_is_persisted() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);

    let projection = runtime.save_quick_command("", "  First  ", "  echo first  ");
    assert_eq!(projection.status_kind, "quick-command-saved");
    let first = projection.quick_command_rows[0].clone();
    assert_eq!(first.label, "First");
    assert_eq!(first.command, "echo first");

    let projection = runtime.save_quick_command("", "Second", "echo second");
    let second = projection.quick_command_rows[1].clone();
    assert_eq!(second.label, "Second");
    assert_ne!(first.id, second.id);
    let projection = runtime.save_quick_command("", "Third", "echo third");
    assert_eq!(projection.quick_command_rows.len(), 3);

    // Move the last row up one position.
    let projection = runtime.move_quick_command(&second.id, 1);
    assert_eq!(projection.status_kind, "quick-command-reordered");
    let order: Vec<&str> = projection
        .quick_command_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(order, ["First", "Third", "Second"]);
    let disk = reload_config(temp.path());
    let disk_order: Vec<&str> = disk
        .quick_commands
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(disk_order, ["First", "Third", "Second"]);

    // Clamped at the bounds: moving the first row up or the last row down is a
    // no-op that keeps the stored order.
    let before = runtime.projection().quick_command_rows;
    let projection = runtime.move_quick_command(&first.id, -1);
    assert_eq!(projection.quick_command_rows, before);
    let projection = runtime.move_quick_command(&second.id, 99);
    assert_eq!(projection.quick_command_rows, before);
    let disk = reload_config(temp.path());
    let disk_order: Vec<&str> = disk
        .quick_commands
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(disk_order, ["First", "Third", "Second"]);

    // Move the first row down one position and verify the fresh runtime order.
    let _ = runtime.move_quick_command(&first.id, 1);
    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let labels: Vec<String> = restarted
        .projection()
        .quick_command_rows
        .iter()
        .map(|row| row.label.clone())
        .collect();
    assert_eq!(labels, ["Third", "First", "Second"]);
}

#[test]
fn run_requires_connected_terminal_and_sends_command_to_active_session() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 1);
    let _ = runtime.open_quick_command_editor();
    let projection = runtime.save_quick_command("", "Ping", "echo quick-ping");
    let id = projection.quick_command_rows[0].id.clone();
    assert!(!runtime.projection().quick_command_run_enabled);

    // No active terminal: honest status, no success claim, no session written.
    let projection = runtime.run_quick_command(&id);
    assert_eq!(projection.status_kind, "quick-command-no-active-terminal");
    assert!(projection.status_text.contains("Open a connected terminal"));
    assert!(!projection.status_text.contains("Ran quick command"));

    // Open a real (fixture) terminal session: Run becomes available and the
    // command text reaches that session's input with a trailing newline.
    let tab_id = open_saved_tab(&mut runtime, "saved-0");
    assert!(runtime.projection().quick_command_run_enabled);
    let session_key = runtime
        .tabs
        .iter()
        .find(|tab| tab.tab_id == tab_id)
        .and_then(|tab| tab.session_id())
        .expect("session key")
        .to_owned();
    let projection = runtime.run_quick_command(&id);
    assert_eq!(projection.status_kind, "quick-command-sent");
    assert!(projection.status_text.contains("Ping"));
    let visible = runtime.sessions[&session_key].visible_text();
    assert!(
        visible.contains("received input: echo quick-ping"),
        "expected fixture shell echo, got: {visible}"
    );

    // Disconnect: the remote runtime is replaced by a fallback local shell in
    // the same tab (the old remote shell handle is released).
    runtime
        .disconnect_session_by_key(&session_key)
        .expect("disconnect");
    let projection = runtime.projection();
    assert!(!runtime.sessions.contains_key(&session_key));
    let active_row = projection
        .tabs
        .iter()
        .find(|row| row.active)
        .expect("active tab");
    assert!(active_row.local_shell_fallback);
    assert_eq!(active_row.connection_badge, "disconnected");
    let fallback_key = runtime.active_session_key().expect("fallback local shell");
    assert!(runtime.sessions[&fallback_key].is_local());

    // The fallback local shell stands for a disconnected remote tab: Quick
    // Commands must stay disabled and must never send input into that shell.
    assert!(!runtime.projection().quick_command_run_enabled);
    let blocked = runtime.run_quick_command(&id);
    assert_eq!(blocked.status_kind, "quick-command-terminal-not-connected");
    assert!(!blocked.status_text.contains("Ran quick command"));
}

#[test]
fn wire_dispatch_routes_quick_command_methods_to_real_runtime_state() {
    use serde_json::json;

    // `AppRuntime` + the very large dispatch function need generous debug
    // stack frames; the body runs on an explicit thread like the other
    // `runtime_dispatch` tests.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let temp = tempdir().expect("tempdir");
            let mut runtime = tab_runtime(temp.path(), 0);
            let dispatch = crate::host::runtime_dispatch::dispatch;

            let value = dispatch(&mut runtime, "open_quick_command_editor", json!([]))
                .expect("open_quick_command_editor dispatch");
            assert_eq!(value["quick_command_editor_visible"], json!(true));
            let value = dispatch(
                &mut runtime,
                "update_quick_command_editor_field",
                json!(["label", "List"]),
            )
            .expect("update_quick_command_editor_field dispatch");
            assert_eq!(value["quick_command_editor_label_text"], json!("List"));

            let value = dispatch(
                &mut runtime,
                "save_quick_command",
                json!(["", "List files", "ls -la"]),
            )
            .expect("save_quick_command dispatch");
            assert_eq!(value["quick_command_editor_visible"], json!(false));
            assert_eq!(
                value["quick_command_rows"].as_array().map(Vec::len),
                Some(1)
            );
            assert_eq!(value["quick_command_rows"][0]["label"], json!("List files"));
            assert_eq!(value["quick_command_rows"][0]["command"], json!("ls -la"));
            assert_eq!(value["quick_command_count"], json!(1));
            // The persisted id is the real opaque id the projection carries.
            let id = value["quick_command_rows"][0]["id"]
                .as_str()
                .expect("row id")
                .to_owned();

            let value = dispatch(&mut runtime, "run_quick_command", json!([id]))
                .expect("run_quick_command dispatch");
            assert_eq!(
                value["status_kind"],
                json!("quick-command-no-active-terminal")
            );
            assert!(!value["status_text"]
                .as_str()
                .unwrap_or_default()
                .contains("Ran quick command"));

            let value = dispatch(&mut runtime, "quick_command_request_delete", json!([id]))
                .expect("request delete dispatch");
            assert_eq!(value["quick_command_delete_visible"], json!(true));
            assert_eq!(
                value["quick_command_delete_label_text"],
                json!("List files")
            );
            let value = dispatch(&mut runtime, "quick_command_confirm_delete", json!([]))
                .expect("confirm delete dispatch");
            assert_eq!(
                value["quick_command_rows"].as_array().map(Vec::len),
                Some(0)
            );
            assert_eq!(value["quick_command_count"], json!(0));
            assert_eq!(value["quick_command_delete_visible"], json!(false));
            assert_eq!(value["status_kind"], json!("quick-command-deleted"));

            // Duplicate dispatch: the new Host method persists a copy after
            // the source and returns the real projection (new id + Copy label).
            let value = dispatch(
                &mut runtime,
                "save_quick_command",
                json!(["", "Disk usage", "df -h"]),
            )
            .expect("save second quick command");
            let disk_id = value["quick_command_rows"][0]["id"]
                .as_str()
                .expect("disk row id")
                .to_owned();
            let value = dispatch(&mut runtime, "duplicate_quick_command", json!([disk_id]))
                .expect("duplicate_quick_command dispatch");
            assert_eq!(value["status_kind"], json!("quick-command-duplicated"));
            assert_eq!(
                value["quick_command_rows"].as_array().map(Vec::len),
                Some(2)
            );
            assert_eq!(value["quick_command_count"], json!(2));
            assert_eq!(value["quick_command_rows"][0]["id"], json!(disk_id));
            assert_eq!(value["quick_command_rows"][0]["label"], json!("Disk usage"));
            assert_eq!(
                value["quick_command_rows"][1]["label"],
                json!("Disk usage Copy")
            );
            assert_eq!(value["quick_command_rows"][1]["command"], json!("df -h"));
            assert_ne!(value["quick_command_rows"][1]["id"], json!(disk_id));
            assert_eq!(value["quick_command_editor_visible"], json!(false));
            assert_eq!(value["quick_command_delete_visible"], json!(false));

            // Malformed arguments are rejected instead of silently mutating state.
            assert!(dispatch(&mut runtime, "save_quick_command", json!(["only-id"])).is_err());
            assert!(dispatch(&mut runtime, "move_quick_command", json!(["x", "up"])).is_err());
            assert!(dispatch(&mut runtime, "duplicate_quick_command", json!([])).is_err());
        })
        .expect("spawn test thread")
        .join()
        .expect("join test thread");
}

#[test]
fn duplicate_inserts_a_persisted_copy_with_a_unique_label_and_survives_restart() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let projection = runtime.save_quick_command("", "List files", "ls -la");
    let first = projection.quick_command_rows[0].clone();
    let projection = runtime.save_quick_command("", "Disk usage", "df -h");
    let second = projection.quick_command_rows[1].clone();

    // Duplicate the first row: the copy is inserted directly after the source,
    // keeps the same single-line command, gets a new opaque id and a unique
    // `Copy` label. Nothing is patched locally: the projection is the Host's.
    let projection = runtime.duplicate_quick_command(&first.id);
    assert_eq!(projection.status_kind, "quick-command-duplicated");
    assert!(projection.status_text.contains("List files Copy"));
    assert_eq!(projection.quick_command_count, 3);
    let labels: Vec<&str> = projection
        .quick_command_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(labels, ["List files", "List files Copy", "Disk usage"]);
    assert_eq!(projection.quick_command_rows[1].command, "ls -la");
    let copy_id = projection.quick_command_rows[1].id.clone();
    assert!(copy_id.starts_with("quick-command-"));
    assert_ne!(copy_id, first.id);
    assert_ne!(copy_id, second.id);

    // Persisted immediately in config.toml and read back by a fresh runtime.
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_commands.len(), 3);
    assert_eq!(disk.quick_commands[1].id, copy_id);
    assert_eq!(disk.quick_commands[1].label, "List files Copy");
    assert_eq!(disk.quick_commands[1].command, "ls -la");
    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let rows = restarted.projection().quick_command_rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].id, copy_id);
    assert_eq!(rows[1].label, "List files Copy");

    // Duplicating the copy again never collides with existing labels: the next
    // free suffix (`Copy 2`, `Copy 3`, ...) is chosen and ids stay distinct.
    let projection = runtime.duplicate_quick_command(&copy_id);
    let labels: Vec<&str> = projection
        .quick_command_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "List files",
            "List files Copy",
            "List files Copy 2",
            "Disk usage"
        ]
    );
    let copy_two_id = projection.quick_command_rows[2].id.clone();
    let projection = runtime.duplicate_quick_command(&copy_id);
    let labels: Vec<&str> = projection
        .quick_command_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "List files",
            "List files Copy",
            "List files Copy 3",
            "List files Copy 2",
            "Disk usage"
        ]
    );
    let ids: std::collections::BTreeSet<&str> = projection
        .quick_command_rows
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(ids.len(), projection.quick_command_rows.len());
    assert_eq!(
        reload_config(temp.path()).quick_commands.len(),
        projection.quick_command_rows.len()
    );

    // A copy is an ordinary row: the existing edit dialog seeds from it, saves
    // under its own id, and the original is untouched.
    let projection = runtime.edit_quick_command(&copy_two_id);
    assert!(projection.quick_command_editor_visible);
    assert_eq!(projection.quick_command_editor_id_text, copy_two_id);
    assert_eq!(
        projection.quick_command_editor_label_text,
        "List files Copy 2"
    );
    assert_eq!(projection.quick_command_editor_command_text, "ls -la");
    let projection =
        runtime.save_quick_command(&copy_two_id, "List files Copy 2", "ls -la --color");
    assert_eq!(projection.status_kind, "quick-command-updated");
    let edited_copy = projection
        .quick_command_rows
        .iter()
        .find(|row| row.id == copy_two_id)
        .expect("edited copy row");
    assert_eq!(edited_copy.command, "ls -la --color");
    let original = projection
        .quick_command_rows
        .iter()
        .find(|row| row.id == first.id)
        .expect("original row");
    assert_eq!(original.command, "ls -la");

    // Unknown ids report an honest status and change nothing (no phantom row,
    // no persisted copy, no success claim).
    let before = runtime.projection().quick_command_rows;
    let projection = runtime.duplicate_quick_command("quick-command-missing");
    assert_eq!(projection.status_kind, "quick-command-missing");
    assert_eq!(projection.quick_command_rows, before);
    assert_eq!(
        reload_config(temp.path()).quick_commands.len(),
        before.len()
    );
}

#[test]
fn duplicate_copy_label_stays_within_the_host_limit_and_handles_long_stems() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let long_label = "x".repeat(80);
    let projection = runtime.save_quick_command("", &long_label, "echo long");
    assert_eq!(projection.status_kind, "quick-command-saved");
    let id = projection.quick_command_rows[0].id.clone();

    // `<80 x> Copy` would exceed 80 chars: the stem is truncated so the copy
    // still passes the Host label validation.
    let projection = runtime.duplicate_quick_command(&id);
    let copy = projection.quick_command_rows[1].clone();
    assert_eq!(copy.label.chars().count(), 80);
    assert!(copy.label.ends_with(" Copy"), "got `{}`", copy.label);
    assert_eq!(copy.command, "echo long");

    // The next duplicate takes the next free suffix and still fits the limit.
    let projection = runtime.duplicate_quick_command(&copy.id);
    let copy_two = projection.quick_command_rows[2].clone();
    assert_eq!(copy_two.label.chars().count(), 80);
    assert!(
        copy_two.label.ends_with(" Copy 2"),
        "got `{}`",
        copy_two.label
    );
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_commands.len(), 3);
    assert_eq!(disk.quick_commands[2].label, copy_two.label);
    // Every stored row is still single-line and within the Host limits.
    for row in &projection.quick_command_rows {
        assert!(row.label.chars().count() <= 80);
        assert!(!row.label.contains(['\n', '\r']));
        assert!(!row.command.contains(['\n', '\r']));
    }
}

// ---------------------------------------------------------------------------
// Stage E / E6: Quick Command groups
// ---------------------------------------------------------------------------

fn group_labels(projection: &AppProjection) -> Vec<String> {
    projection
        .quick_command_groups
        .iter()
        .map(|group| group.name.clone())
        .collect()
}

fn section_labels(projection: &AppProjection, group_id: &str) -> Vec<String> {
    projection
        .quick_command_rows
        .iter()
        .filter(|row| row.group_id == group_id)
        .map(|row| row.label.clone())
        .collect()
}

fn add_group(runtime: &mut AppRuntime, name: &str) -> (String, AppProjection) {
    let _ = runtime.open_quick_command_group_editor();
    let _ = runtime.update_quick_command_group_editor_field("name", name);
    let projection = runtime.save_quick_command_group("", name);
    let id = projection
        .quick_command_groups
        .iter()
        .find(|group| group.name == name)
        .map(|group| group.id.clone())
        .expect("saved group");
    (id, projection)
}

#[test]
fn group_add_rename_reorder_delete_persist_and_survive_restart() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    assert!(runtime.projection().quick_command_groups.is_empty());
    assert_eq!(runtime.projection().quick_command_group_count, 0);

    // Add through the Host-projected dialog: blank add dialog opens, typing
    // updates the draft, Save persists the group.
    let projection = runtime.open_quick_command_group_editor();
    assert!(projection.quick_command_group_editor_visible);
    assert!(projection.quick_command_group_editor_id_text.is_empty());
    assert!(projection.quick_command_group_editor_name_text.is_empty());
    let projection = runtime.update_quick_command_group_editor_field("name", "  Docker  ");
    assert_eq!(
        projection.quick_command_group_editor_name_text,
        "  Docker  "
    );
    let projection = runtime.save_quick_command_group("", "  Docker  ");
    assert!(!projection.quick_command_group_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-group-saved");
    assert_eq!(group_labels(&projection), ["Docker"]);
    assert_eq!(projection.quick_command_group_count, 1);
    let docker_id = projection.quick_command_groups[0].id.clone();
    assert!(docker_id.starts_with("quick-command-group-"));
    let raw = std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml");
    assert!(raw.contains("[[quick_command_groups]]"), "{raw}");
    assert!(raw.contains("name = \"Docker\""), "{raw}");
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_command_groups.len(), 1);
    assert_eq!(disk.quick_command_groups[0].name, "Docker");

    // Add a second group directly (toolbar "New group" path uses the same Host
    // method) and rename the first through the seeded edit dialog.
    let (logs_id, projection) = add_group(&mut runtime, "Logs");
    assert_eq!(group_labels(&projection), ["Docker", "Logs"]);
    let projection = runtime.edit_quick_command_group(&docker_id);
    assert!(projection.quick_command_group_editor_visible);
    assert_eq!(projection.quick_command_group_editor_id_text, docker_id);
    assert_eq!(projection.quick_command_group_editor_name_text, "Docker");
    let projection = runtime.update_quick_command_group_editor_field("name", "Containers");
    assert_eq!(
        projection.quick_command_group_editor_name_text,
        "Containers"
    );
    let projection = runtime.save_quick_command_group(&docker_id, "Containers");
    assert!(!projection.quick_command_group_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-group-updated");
    assert_eq!(group_labels(&projection), ["Containers", "Logs"]);
    assert_eq!(
        reload_config(temp.path()).quick_command_groups[0].name,
        "Containers"
    );

    // Reorder groups up/down; persisted order = display order.
    let projection = runtime.move_quick_command_group(&docker_id, 1);
    assert_eq!(projection.status_kind, "quick-command-group-reordered");
    assert_eq!(group_labels(&projection), ["Logs", "Containers"]);
    assert_eq!(
        reload_config(temp.path()).quick_command_groups[1].name,
        "Containers"
    );
    // Clamped at the end: no change, no new status.
    let projection = runtime.move_quick_command_group(&docker_id, 1);
    assert_eq!(group_labels(&projection), ["Logs", "Containers"]);
    let projection = runtime.move_quick_command_group(&docker_id, -1);
    assert_eq!(group_labels(&projection), ["Containers", "Logs"]);

    // Validation: blank / multi-line / over-long / duplicate names keep the
    // editor open with the Host inline error and change nothing.
    let before = runtime.projection().quick_command_groups;
    for (bad, needle) in [
        ("   ", "required"),
        ("Two\nLines", "single line"),
        (&"x".repeat(81), "too long"),
        ("logs", "already exists"),
    ] {
        let _ = runtime.open_quick_command_group_editor();
        let _ = runtime.update_quick_command_group_editor_field("name", bad);
        let projection = runtime.save_quick_command_group("", bad);
        assert!(projection.quick_command_group_editor_visible, "{bad:?}");
        assert!(
            projection
                .quick_command_group_editor_error_text
                .contains(needle),
            "{bad:?} -> {}",
            projection.quick_command_group_editor_error_text
        );
        assert_eq!(projection.quick_command_groups, before);
        let disk_groups = reload_config(temp.path()).quick_command_groups;
        assert_eq!(
            disk_groups
                .iter()
                .map(|group| (group.id.as_str(), group.name.as_str()))
                .collect::<Vec<_>>(),
            before
                .iter()
                .map(|group| (group.id.as_str(), group.name.as_str()))
                .collect::<Vec<_>>()
        );
    }
    // Renaming a group to its own name is allowed (not a duplicate of itself).
    let _ = runtime.edit_quick_command_group(&docker_id);
    let projection = runtime.save_quick_command_group(&docker_id, "Containers");
    assert_eq!(projection.status_kind, "quick-command-group-updated");
    assert_eq!(group_labels(&projection), ["Containers", "Logs"]);

    // Unknown group ids report an honest status and never open a phantom dialog.
    let missing = runtime.edit_quick_command_group("quick-command-group-missing");
    assert_eq!(missing.status_kind, "quick-command-group-missing");
    assert!(!missing.quick_command_group_editor_visible);
    let missing = runtime.move_quick_command_group("quick-command-group-missing", 1);
    assert_eq!(missing.status_kind, "quick-command-group-missing");
    let missing = runtime.quick_command_group_request_delete("quick-command-group-missing");
    assert_eq!(missing.status_kind, "quick-command-group-missing");
    assert!(!missing.quick_command_group_delete_visible);

    // Put one command into each group; deleting a group keeps its commands and
    // moves them to Ungrouped (explicit confirmation shows the count).
    let _ = runtime.open_quick_command_editor_in_group(&docker_id);
    let projection = runtime.save_quick_command("", "List containers", "docker ps -a");
    let container_cmd = projection
        .quick_command_rows
        .iter()
        .find(|row| row.label == "List containers")
        .expect("grouped command")
        .clone();
    assert_eq!(container_cmd.group_id, docker_id);
    let _ = runtime.open_quick_command_editor_in_group(&logs_id);
    let projection = runtime.save_quick_command("", "Tail syslog", "tail -f /var/log/syslog");
    let log_cmd = projection
        .quick_command_rows
        .iter()
        .find(|row| row.label == "Tail syslog")
        .expect("grouped command")
        .clone();
    assert_eq!(log_cmd.group_id, logs_id);

    let projection = runtime.quick_command_group_request_delete(&docker_id);
    assert!(projection.quick_command_group_delete_visible);
    assert_eq!(projection.quick_command_group_delete_id_text, docker_id);
    assert_eq!(
        projection.quick_command_group_delete_name_text,
        "Containers"
    );
    assert_eq!(projection.quick_command_group_delete_command_count, 1);
    let projection = runtime.quick_command_group_cancel_delete();
    assert!(!projection.quick_command_group_delete_visible);
    assert_eq!(group_labels(&projection), ["Containers", "Logs"]);

    let _ = runtime.quick_command_group_request_delete(&docker_id);
    let projection = runtime.quick_command_group_confirm_delete();
    assert!(!projection.quick_command_group_delete_visible);
    assert_eq!(projection.status_kind, "quick-command-group-deleted");
    assert_eq!(group_labels(&projection), ["Logs"]);
    assert_eq!(projection.quick_command_rows.len(), 2, "commands are kept");
    let kept = projection
        .quick_command_rows
        .iter()
        .find(|row| row.id == container_cmd.id)
        .expect("kept command");
    assert_eq!(
        kept.group_id, "",
        "commands of a deleted group become ungrouped"
    );
    assert_eq!(kept.command, "docker ps -a");
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_command_groups.len(), 1);
    assert_eq!(disk.quick_commands.len(), 2);
    assert!(disk
        .quick_commands
        .iter()
        .all(|row| row.id != container_cmd.id || row.group_id.is_empty()));

    // Restart: group order, names and command associations persist.
    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("restarted runtime");
    let projection = restarted.projection();
    assert_eq!(group_labels(&projection), ["Logs"]);
    assert_eq!(section_labels(&projection, &logs_id), ["Tail syslog"]);
    assert_eq!(section_labels(&projection, ""), ["List containers"]);
}

#[test]
fn group_cap_and_persist_failure_roll_back_groups() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let _ = runtime.save_quick_command_group("", "Base");
    let projection = runtime.save_quick_command_group("", "Second");
    assert_eq!(projection.status_kind, "quick-command-group-saved");
    let before = projection.quick_command_groups;
    assert_eq!(before.len(), 2);
    let target_id = before[0].id.clone();

    // Force every subsequent config save to fail: the config directory is
    // moved aside and its path is occupied by a plain file, so
    // `ConfigStore::save` cannot create the directory or write `config.toml`.
    // Group add / rename / reorder / delete must all roll back and report
    // `quick-command-group-persist-failed` without changing memory/disk.
    let backup_dir = temp.path().with_extension("groups-backup");
    std::fs::rename(temp.path(), &backup_dir).expect("move config dir aside");
    std::fs::write(temp.path(), b"blocker").expect("config dir path as file");
    let _ = runtime.open_quick_command_group_editor();
    let projection = runtime.save_quick_command_group("", "Doomed");
    assert!(projection.quick_command_group_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-group-persist-failed");
    assert_eq!(projection.quick_command_groups, before);
    let _ = runtime.edit_quick_command_group(&target_id);
    let projection = runtime.save_quick_command_group(&target_id, "Doomed rename");
    assert!(projection.quick_command_group_editor_visible);
    assert_eq!(projection.status_kind, "quick-command-group-persist-failed");
    assert_eq!(projection.quick_command_groups, before);
    let projection = runtime.move_quick_command_group(&target_id, 1);
    assert_eq!(projection.status_kind, "quick-command-group-persist-failed");
    assert_eq!(projection.quick_command_groups, before);
    let _ = runtime.quick_command_group_request_delete(&target_id);
    let projection = runtime.quick_command_group_confirm_delete();
    assert_eq!(projection.status_kind, "quick-command-group-persist-failed");
    assert_eq!(projection.quick_command_groups, before);
    assert!(
        projection.quick_command_group_delete_visible,
        "a failed delete keeps the confirmation open for an honest retry"
    );
    // Restore the config directory and confirm the rollback left disk unchanged.
    std::fs::remove_file(temp.path()).expect("remove blocking file");
    std::fs::rename(&backup_dir, temp.path()).expect("restore config dir");
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_command_groups.len(), before.len());
    assert_eq!(disk.quick_command_groups[0].name, before[0].name);

    // Group cap: fill to the maximum, then one more group is rejected inline
    // (editor stays open with the Host error, nothing persisted).
    for index in 2..yshell_config::QUICK_COMMAND_GROUPS_MAX {
        let projection = runtime.save_quick_command_group("", &format!("Group {index}"));
        assert_eq!(projection.status_kind, "quick-command-group-saved");
    }
    let capped = runtime.projection().quick_command_groups;
    assert_eq!(capped.len(), yshell_config::QUICK_COMMAND_GROUPS_MAX);
    let _ = runtime.open_quick_command_group_editor();
    let projection = runtime.save_quick_command_group("", "One too many");
    assert!(projection.quick_command_group_editor_visible);
    assert!(projection
        .quick_command_group_editor_error_text
        .contains("At most"));
    assert_eq!(projection.quick_command_groups, capped);
    assert_eq!(
        reload_config(temp.path()).quick_command_groups.len(),
        yshell_config::QUICK_COMMAND_GROUPS_MAX
    );
}

#[test]
fn move_command_between_groups_is_persisted_and_section_reorder_is_local() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = tab_runtime(temp.path(), 0);
    let (docker_id, _) = add_group(&mut runtime, "Docker");
    let (logs_id, _) = add_group(&mut runtime, "Logs");

    // A ungrouped, B ungrouped, C in Docker, D in Docker.
    let _ = runtime.save_quick_command("", "A", "echo a");
    let _ = runtime.save_quick_command("", "B", "echo b");
    let _ = runtime.open_quick_command_editor_in_group(&docker_id);
    let _ = runtime.save_quick_command("", "C", "echo c");
    let _ = runtime.open_quick_command_editor_in_group(&docker_id);
    let projection = runtime.save_quick_command("", "D", "echo d");
    let row_id = |projection: &AppProjection, label: &str| -> String {
        projection
            .quick_command_rows
            .iter()
            .find(|row| row.label == label)
            .unwrap_or_else(|| panic!("row `{label}`"))
            .id
            .clone()
    };
    let a_id = row_id(&projection, "A");
    let b_id = row_id(&projection, "B");
    let c_id = row_id(&projection, "C");
    let d_id = row_id(&projection, "D");
    assert_eq!(section_labels(&projection, ""), ["A", "B"]);
    assert_eq!(section_labels(&projection, &docker_id), ["C", "D"]);

    // Reorder inside a group: C down swaps with D only; ungrouped rows are
    // untouched (global order never jumps across sections).
    let projection = runtime.move_quick_command(&c_id, 1);
    assert_eq!(projection.status_kind, "quick-command-reordered");
    assert_eq!(section_labels(&projection, &docker_id), ["D", "C"]);
    assert_eq!(section_labels(&projection, ""), ["A", "B"]);
    let projection = runtime.move_quick_command(&c_id, 1);
    assert_eq!(section_labels(&projection, &docker_id), ["D", "C"]);
    let projection = runtime.move_quick_command(&c_id, -1);
    assert_eq!(section_labels(&projection, &docker_id), ["C", "D"]);
    let disk = reload_config(temp.path());
    let order: Vec<&str> = disk
        .quick_commands
        .iter()
        .filter(|row| row.group_id == docker_id)
        .map(|row| row.label.as_str())
        .collect();
    assert_eq!(order, ["C", "D"]);

    // Move picker: A -> Docker (appended as the last row of that section).
    let projection = runtime.open_quick_command_move_picker(&a_id);
    assert!(projection.quick_command_move_visible);
    assert_eq!(projection.quick_command_move_id_text, a_id);
    assert_eq!(projection.quick_command_move_label_text, "A");
    let projection = runtime.quick_command_confirm_move(&docker_id);
    assert!(!projection.quick_command_move_visible);
    assert_eq!(projection.status_kind, "quick-command-moved-to-group");
    assert_eq!(projection.status_param_2, "Docker");
    assert_eq!(section_labels(&projection, &docker_id), ["C", "D", "A"]);
    assert_eq!(section_labels(&projection, ""), ["B"]);
    assert_eq!(
        reload_config(temp.path())
            .quick_commands
            .iter()
            .find(|row| row.id == a_id)
            .expect("row A")
            .group_id,
        docker_id
    );

    // Move A -> Logs (first row of an empty target section), then B -> Logs
    // (appended after A), then B -> Ungrouped via the picker (empty group id).
    let projection = runtime.quick_command_move_to_group(&a_id, &logs_id);
    assert_eq!(projection.status_kind, "quick-command-moved-to-group");
    assert_eq!(section_labels(&projection, &logs_id), ["A"]);
    let projection = runtime.quick_command_move_to_group(&b_id, &logs_id);
    assert_eq!(section_labels(&projection, &logs_id), ["A", "B"]);
    assert!(section_labels(&projection, "").is_empty());
    let _ = runtime.open_quick_command_move_picker(&b_id);
    let projection = runtime.quick_command_confirm_move("");
    assert!(!projection.quick_command_move_visible);
    assert_eq!(projection.status_kind, "quick-command-moved-to-ungrouped");
    assert_eq!(section_labels(&projection, ""), ["B"]);
    assert_eq!(section_labels(&projection, &logs_id), ["A"]);

    // Already-in-group: closes the picker, writes nothing, honest status.
    let raw_before = std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml");
    let _ = runtime.open_quick_command_move_picker(&a_id);
    let projection = runtime.quick_command_confirm_move(&logs_id);
    assert!(!projection.quick_command_move_visible);
    assert_eq!(projection.status_kind, "quick-command-already-in-group");
    assert_eq!(section_labels(&projection, &logs_id), ["A"]);
    assert_eq!(
        std::fs::read_to_string(temp.path().join("config.toml")).expect("config.toml"),
        raw_before,
        "already-in-group must not rewrite the config"
    );

    // Unknown target group / vanished command: honest status, no change.
    let before = runtime.projection().quick_command_rows;
    let projection = runtime.quick_command_move_to_group(&a_id, "quick-command-group-missing");
    assert_eq!(projection.status_kind, "quick-command-group-missing");
    assert_eq!(projection.quick_command_rows, before);
    let projection = runtime.open_quick_command_move_picker("quick-command-missing");
    assert_eq!(projection.status_kind, "quick-command-missing");
    assert!(!projection.quick_command_move_visible);
    let projection = runtime.open_quick_command_editor_in_group("quick-command-group-missing");
    assert_eq!(projection.status_kind, "quick-command-group-missing");
    assert!(!projection.quick_command_editor_visible);

    // Duplicate keeps the source group and inserts the copy after the source.
    let projection = runtime.duplicate_quick_command(&c_id);
    let docker_labels = section_labels(&projection, &docker_id);
    assert_eq!(docker_labels, ["C", "C Copy", "D"]);
    let copy = projection
        .quick_command_rows
        .iter()
        .find(|row| row.label == "C Copy")
        .expect("copy");
    assert_eq!(copy.group_id, docker_id);
    assert_eq!(copy.command, "echo c");

    // Editing a grouped command keeps its group; Add from the toolbar (no
    // group seed) adds an ungrouped row.
    let projection = runtime.edit_quick_command(&d_id);
    assert!(projection.quick_command_editor_visible);
    let projection = runtime.save_quick_command(&d_id, "D renamed", "echo d2");
    assert_eq!(
        projection
            .quick_command_rows
            .iter()
            .find(|row| row.id == d_id)
            .expect("D")
            .group_id,
        docker_id
    );
    let projection = runtime.save_quick_command("", "E", "echo e");
    assert_eq!(
        projection
            .quick_command_rows
            .iter()
            .find(|row| row.label == "E")
            .expect("E")
            .group_id,
        ""
    );

    // Persistence failure on a move restores the previous rows (order + group)
    // and never reports success.
    let rows_before = runtime.projection().quick_command_rows;
    let groups_before = runtime.projection().quick_command_groups;
    let backup_dir = temp.path().with_extension("move-backup");
    std::fs::rename(temp.path(), &backup_dir).expect("move config dir aside");
    std::fs::write(temp.path(), b"blocker").expect("config dir path as file");
    let projection = runtime.quick_command_move_to_group(&d_id, &logs_id);
    assert_eq!(projection.status_kind, "quick-command-persist-failed");
    assert_eq!(projection.quick_command_rows, rows_before);
    assert_eq!(projection.quick_command_groups, groups_before);
    let projection = runtime.duplicate_quick_command(&c_id);
    assert_eq!(projection.status_kind, "quick-command-persist-failed");
    assert_eq!(projection.quick_command_rows, rows_before);
    let _ = runtime.quick_command_group_request_delete(&logs_id);
    let projection = runtime.quick_command_group_confirm_delete();
    assert_eq!(projection.status_kind, "quick-command-group-persist-failed");
    assert_eq!(projection.quick_command_rows, rows_before);
    assert_eq!(projection.quick_command_groups, groups_before);
    std::fs::remove_file(temp.path()).expect("remove blocking file");
    std::fs::rename(&backup_dir, temp.path()).expect("restore config dir");
    let disk = reload_config(temp.path());
    assert_eq!(disk.quick_commands.len(), rows_before.len());
    assert_eq!(disk.quick_command_groups.len(), groups_before.len());

    // Restart: assignments and section order survive.
    let restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("restarted runtime");
    let projection = restarted.projection();
    assert_eq!(group_labels(&projection), ["Docker", "Logs"]);
    assert_eq!(
        section_labels(&projection, &docker_id),
        ["C", "C Copy", "D renamed"]
    );
    assert_eq!(section_labels(&projection, &logs_id), ["A"]);
    assert_eq!(section_labels(&projection, ""), ["B", "E"]);
}

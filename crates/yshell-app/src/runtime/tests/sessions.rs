//! Saved-session CRUD and the sidebar session tree.

use tempfile::tempdir;

use super::*;

#[test]
fn save_active_session_persists_minimal_profile() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("alice@example.com:2200")
        .expect("quick connect");

    let projection = runtime.save_active_session().expect("save active session");

    assert!(projection
        .status_text
        .contains("Saved active runtime session"));
    assert_eq!(runtime.saved_session_profiles().len(), 1);
    assert_eq!(runtime.saved_session_profiles()[0].host, "example.com");
    assert_eq!(runtime.saved_session_profiles()[0].port, 2200);
    let session_name = &runtime.saved_session_profiles()[0].name;
    let session_file = runtime
        .config_store
        .sessions_dir()
        .join("Saved Sessions")
        .join(format!("{session_name}.toml"));
    assert!(
        session_file.exists(),
        "expected session file at {}",
        session_file.display()
    );
    let config_body = std::fs::read_to_string(runtime.config_store.config_file()).expect("config");
    assert!(
        !config_body.contains("[[folders]]"),
        "sessions must not be inlined into config.toml"
    );
}

#[test]
fn open_saved_session_reuses_saved_profile_path() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@saved.example.test:2222")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");

    let profile_id = runtime.saved_session_profiles()[0].id.clone();
    let projection = runtime
        .open_saved_session(&profile_id)
        .expect("open saved session");

    assert!(projection
        .active_session_name_text
        .contains("saved.example.test"));
    assert_eq!(projection.active_session_kind_text, "session");
    assert!(projection
        .terminal_body_text
        .contains("Test shell established"));
}

#[test]
fn saved_session_selection_rotates_and_opens_selected_profile() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@one.example.test:2222")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");
    runtime
        .handle_quick_connect("ops@two.example.test:2223")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");

    let initial = runtime.projection();
    assert_eq!(initial.saved_session_selection_kind_text, "profile");
    assert!(initial
        .saved_session_selection_name_text
        .contains("two.example.test"));

    let previous = runtime.select_previous_saved_session();
    assert!(previous
        .saved_session_selection_name_text
        .contains("one.example.test"));
    assert!(previous.saved_session_inventory_rows_text.contains("> "));
    assert!(previous
        .saved_session_inventory_rows_text
        .contains("[one.example.test:2222]"));

    let opened = runtime
        .open_selected_saved_session()
        .expect("open selected saved session");
    assert!(opened.active_session_name_text.contains("one.example.test"));
    assert!(!opened.recent_sessions_empty);
    assert!(opened
        .recent_sessions_rows_text
        .contains("one.example.test"));
}

#[test]
fn session_tree_flattens_folders_and_sessions_in_display_order() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let rows = runtime.projection().session_tree_rows;
    let outline = rows
        .iter()
        .map(|row| (row.kind.as_str(), row.depth, row.label.as_str()))
        .collect::<Vec<_>>();

    assert_eq!(
        outline,
        vec![
            ("folder", 0, SAVED_SESSIONS_FOLDER_NAME),
            ("session", 1, "One"),
            ("folder", 1, "Prod"),
            ("session", 2, "Cache"),
            ("session", 2, "Prod DB"),
        ]
    );
    // 文件夹 detail = 子树内可见会话数；会话 detail = user@host。
    assert_eq!(rows[0].detail, "3");
    assert_eq!(rows[2].detail, "2");
    assert_eq!(rows[1].detail, "one.example.test");
    assert_eq!(rows[4].detail, "ops@db.example.test");
    assert!(rows
        .iter()
        .filter(|row| row.kind == "folder")
        .all(|row| row.expanded));
    assert!(rows
        .iter()
        .filter(|row| row.kind == "session")
        .all(|row| !row.expanded));
    // hydrate 默认选中第一个已保存会话。
    assert!(rows.iter().any(|row| row.id == "saved-one" && row.selected));
}

#[test]
fn session_tree_collapse_hides_children_and_expand_restores_them() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let collapsed = runtime
        .toggle_saved_folder("folder-prod")
        .expect("toggle prod folder");
    assert_eq!(collapsed.session_tree_rows.len(), 3);
    let prod = collapsed
        .session_tree_rows
        .iter()
        .find(|row| row.id == "folder-prod")
        .expect("prod row");
    assert!(!prod.expanded);
    assert!(!collapsed
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-prod-db" || row.id == "saved-prod-cache"));

    let root_collapsed = runtime
        .toggle_saved_folder(SAVED_SESSIONS_FOLDER_ID)
        .expect("collapse root folder");
    assert_eq!(root_collapsed.session_tree_rows.len(), 1);
    assert_eq!(
        root_collapsed.session_tree_rows[0].id,
        SAVED_SESSIONS_FOLDER_ID
    );
    assert!(!root_collapsed.session_tree_rows[0].expanded);
    assert_eq!(root_collapsed.session_tree_rows[0].detail, "3");

    let root_expanded = runtime
        .toggle_saved_folder(SAVED_SESSIONS_FOLDER_ID)
        .expect("expand root folder");
    assert_eq!(root_expanded.session_tree_rows.len(), 3);
    let all_expanded = runtime
        .toggle_saved_folder("folder-prod")
        .expect("expand prod folder");
    assert_eq!(all_expanded.session_tree_rows.len(), 5);

    // 未知文件夹 id 报错，且不改变已有折叠状态。
    let missing = runtime
        .toggle_saved_folder("folder-missing")
        .expect_err("toggle missing folder");
    assert!(missing.message.contains("was not found"));

    // 折叠是内存态：不写回配置，重新加载后默认全部展开。
    let reloaded = AppRuntime::new(temp.path().to_path_buf()).expect("runtime reload");
    assert_eq!(reloaded.projection().session_tree_rows.len(), 5);
}

#[test]
fn session_tree_search_keeps_hit_chains_and_folder_subtrees() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    // 命中会话：只保留它的祖先文件夹链。
    let session_hit = runtime.update_session_search("db.example");
    let outline = session_hit
        .session_tree_rows
        .iter()
        .map(|row| (row.kind.as_str(), row.id.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        outline,
        vec![
            ("folder", SAVED_SESSIONS_FOLDER_ID),
            ("folder", "folder-prod"),
            ("session", "saved-prod-db"),
        ]
    );
    assert_eq!(session_hit.session_tree_rows[0].detail, "1");

    // 命中文件夹：整棵子树（含不匹配查询的子项）都显示。
    let folder_hit = runtime.update_session_search("Prod");
    let labels = folder_hit
        .session_tree_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        vec![SAVED_SESSIONS_FOLDER_NAME, "Prod", "Cache", "Prod DB"]
    );
    assert_eq!(folder_hit.session_tree_rows[0].detail, "2");

    // 进入搜索会展开全部：命中项不会藏在折叠的文件夹里。
    let collapsed = runtime
        .toggle_saved_folder(SAVED_SESSIONS_FOLDER_ID)
        .expect("collapse root folder");
    assert_eq!(collapsed.session_tree_rows.len(), 1);
    let _ = runtime.update_session_search("");
    let auto_expanded = runtime.update_session_search("Cache");
    assert!(auto_expanded
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-prod-cache"));

    let cleared = runtime.update_session_search("");
    assert_eq!(cleared.session_tree_rows.len(), 5);
}

#[test]
fn session_tree_selection_switches_between_folder_and_session() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let session_selected = runtime.select_saved_session_by_id("saved-prod-db");
    assert!(session_selected.has_saved_selection);
    assert!(session_selected
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-prod-db" && row.selected));
    assert!(!session_selected
        .session_tree_rows
        .iter()
        .any(|row| row.kind == "folder" && row.selected));

    let folder_selected = runtime.select_saved_session_by_id("folder-prod");
    assert!(!folder_selected.has_saved_selection);
    assert!(folder_selected
        .session_tree_rows
        .iter()
        .any(|row| row.id == "folder-prod" && row.selected));
    assert!(!folder_selected
        .session_tree_rows
        .iter()
        .any(|row| row.kind == "session" && row.selected));

    // 未知 id 不改变选择。
    let unknown = runtime.select_saved_session_by_id("saved-missing");
    assert!(unknown
        .session_tree_rows
        .iter()
        .any(|row| row.id == "folder-prod" && row.selected));

    // 双击文件夹 = 折叠；双击会话 = 选中并打开。
    let toggled = runtime
        .activate_saved_session_tree_node("folder-prod")
        .expect("activate folder");
    assert!(!toggled
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-prod-db"));

    let opened = runtime
        .activate_saved_session_tree_node("saved-one")
        .expect("activate session");
    assert_eq!(opened.active_session_name_text, "One");
    assert!(opened
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-one" && row.selected));

    let missing = runtime
        .activate_saved_session_tree_node("saved-missing")
        .expect_err("activate missing session");
    assert!(missing.message.contains("was not found"));
}

/// A9：清空会话树选择（会话/文件夹都回到无选中）。
#[test]
fn clear_saved_selection_drops_session_and_folder_selection() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let session_selected = runtime.select_saved_session_by_id("saved-prod-db");
    assert!(session_selected.has_saved_selection);
    let cleared = runtime.clear_saved_selection();
    assert!(!cleared.has_saved_selection);
    assert!(cleared.session_tree_rows.iter().all(|row| !row.selected));
    assert_eq!(runtime.saved_tree_context_kind_text(), "none");

    let folder_selected = runtime.select_saved_session_by_id("folder-prod");
    assert!(folder_selected
        .session_tree_rows
        .iter()
        .any(|row| row.kind == "folder" && row.selected));
    let cleared = runtime.clear_saved_selection();
    assert!(cleared.session_tree_rows.iter().all(|row| !row.selected));
    assert!(!cleared.has_saved_selection);
    assert_eq!(runtime.saved_tree_context_kind_text(), "none");
}

/// D12：会话树右键目标类型 + "在该文件夹下新建会话"。
#[test]
fn folder_context_menu_kind_and_new_session_in_folder() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_tree_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    assert_eq!(runtime.saved_tree_context_kind_text(), "session");
    let _ = runtime.select_saved_session_by_id("folder-prod");
    assert_eq!(runtime.saved_tree_context_kind_text(), "folder");
    let _ = runtime.select_saved_session_by_id("saved-one");
    assert_eq!(runtime.saved_tree_context_kind_text(), "session");

    let editor = runtime
        .start_new_saved_session_editor_in_folder("folder-prod")
        .expect("open editor in folder");
    assert!(editor.editor_modal_visible);
    assert_eq!(runtime.editor.target_folder_id, "folder-prod");
    // Projection must reflect the chosen folder (not the default root from init).
    assert_eq!(editor.editor_folder_id_text, "folder-prod");
    assert!(editor.editor_folder_known);
    assert!(
        editor.status_text.contains("selected folder"),
        "status should mention the folder target: {}",
        editor.status_text
    );

    let missing = runtime
        .start_new_saved_session_editor_in_folder("folder-missing")
        .expect_err("missing folder is rejected");
    assert!(missing.message.contains("was not found"));
}

#[test]
fn selected_saved_session_can_be_updated_and_deleted() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@one.example.test:2222")
        .expect("quick connect");
    let saved = runtime.save_active_session().expect("save active session");
    assert_eq!(saved.status_kind, "session-saved");
    assert!(
        saved.status_param_1.starts_with("saved-session-"),
        "unexpected saved session id: {}",
        saved.status_param_1
    );
    let first_id = saved.status_param_1.clone();
    assert_eq!(saved.status_param_2, "1");
    runtime
        .handle_quick_connect("ops@two.example.test:2223")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");

    let _ = runtime.select_previous_saved_session();
    runtime
        .handle_quick_connect("ops@updated.example.test:2299")
        .expect("quick connect updated");

    let updated = runtime
        .update_selected_saved_session_from_active()
        .expect("update selected saved");
    assert!(updated.status_text.contains("Updated saved session"));
    assert!(runtime
        .saved_session_profiles()
        .iter()
        .any(|profile| profile.host == "updated.example.test" && profile.port == 2299));

    let deleted = runtime
        .delete_selected_saved_session()
        .expect("delete selected saved");
    assert!(deleted.status_text.contains("Deleted saved session"));
    assert_eq!(deleted.status_kind, "session-deleted");
    assert_eq!(deleted.status_param_1, first_id);
    assert_eq!(runtime.saved_session_profiles().len(), 1);
}

#[test]
fn open_first_saved_session_uses_minimal_ui_path() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@saved.example.test:2222")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");

    let projection = runtime
        .open_first_saved_session()
        .expect("open first saved session");

    assert!(projection
        .active_session_name_text
        .contains("saved.example.test"));
    assert_eq!(projection.tab_state_text, "connected");
    assert!(!projection.recent_sessions_empty);
    assert!(projection
        .recent_sessions_rows_text
        .contains("saved.example.test"));
}

#[test]
fn duplicate_and_rename_saved_session_update_tree() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@dup.example.test:2222")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");
    let original_id = runtime.saved_session_profiles()[0].id.clone();

    let duplicated = runtime
        .duplicate_selected_saved_session()
        .expect("duplicate");
    assert_eq!(duplicated.status_kind, "session-duplicated");
    assert_eq!(runtime.saved_session_profiles().len(), 2);

    runtime.select_saved_session_by_id(&original_id);
    runtime
        .rename_saved_session(&original_id, "Renamed Edge")
        .expect("rename");
    let row = runtime
        .projection()
        .session_tree_rows
        .into_iter()
        .find(|row| row.id == original_id)
        .expect("renamed row");
    assert_eq!(row.label, "Renamed Edge");
}

#[test]
fn session_tree_row_includes_icon_name_from_profile() {
    let temp = tempdir().expect("tempdir");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    runtime
        .handle_quick_connect("ops@icon.example.test:2222")
        .expect("quick connect");
    runtime.save_active_session().expect("save active session");
    let profile_id = runtime.saved_session_profiles()[0].id.clone();
    let mut profile = runtime
        .config_document
        .find_session(&profile_id)
        .cloned()
        .expect("profile");
    profile.icon = Some("server".to_owned());
    runtime
        .config_store
        .session_tree()
        .update_session(&mut runtime.config_document.folders, profile)
        .expect("update icon");

    let row = runtime
        .projection()
        .session_tree_rows
        .into_iter()
        .find(|row| row.id == profile_id)
        .expect("tree row");
    assert_eq!(row.icon_name, "session-server");
}

/// Nested saved-session tree used by the drag-to-folder move tests.
///
/// ```text
/// Saved Sessions (saved-sessions)
/// ├── One (saved-one)
/// ├── Prod (folder-prod)
/// │   ├── Prod DB (saved-prod-db)
/// │   └── Nested (folder-nested)
/// │       └── Nested Box (saved-nested)
/// └── Staging (folder-staging)
/// ```
fn saved_session_move_store(config_dir: &Path) -> ConfigStore {
    let store = ConfigStore::new(config_dir);
    let mut document = ConfigDocument::default();
    let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    let mut one = SessionProfile::new("saved-one", "One", "one.example.test");
    one.username = Some("ops".to_owned());
    one.notes = Some("keep this profile intact".to_owned());
    one.tags = vec!["prod".to_owned()];
    root.sessions.push(one);
    let mut prod = FolderProfile::new("folder-prod", "Prod");
    prod.sessions.push(SessionProfile::new(
        "saved-prod-db",
        "Prod DB",
        "db.example.test",
    ));
    let mut nested = FolderProfile::new("folder-nested", "Nested");
    nested.sessions.push(SessionProfile::new(
        "saved-nested",
        "Nested Box",
        "nested.example.test",
    ));
    prod.folders.push(nested);
    root.folders.push(prod);
    root.folders
        .push(FolderProfile::new("folder-staging", "Staging"));
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    store
}

fn disk_session_exists(runtime: &AppRuntime, relative: &str) -> bool {
    runtime.config_store.sessions_dir().join(relative).exists()
}

#[test]
fn move_saved_session_to_folder_persists_and_projects_new_location() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_move_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let moved = runtime
        .move_saved_session_to_folder("saved-one", Some("folder-prod"))
        .expect("move session into folder");
    assert_eq!(moved.status_kind, "session-moved");
    assert_eq!(moved.status_param_2, "Prod");
    assert!(moved
        .status_text
        .contains("Moved saved session `One` to `Prod`."));
    // Host projection: appended to Prod's sessions, shown at depth 2.
    let outline = moved
        .session_tree_rows
        .iter()
        .map(|row| (row.id.as_str(), row.depth))
        .collect::<Vec<_>>();
    assert_eq!(
        outline,
        vec![
            ("saved-sessions", 0),
            ("folder-prod", 1),
            ("saved-prod-db", 2),
            ("saved-one", 2),
            ("folder-nested", 2),
            ("saved-nested", 3),
            ("folder-staging", 1),
        ]
    );
    assert!(moved
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-one" && row.selected));

    // SessionProfile fields survive the move untouched.
    let profile = runtime
        .config_document
        .find_session("saved-one")
        .expect("moved profile");
    assert_eq!(profile.name, "One");
    assert_eq!(profile.host, "one.example.test");
    assert_eq!(profile.username.as_deref(), Some("ops"));
    assert_eq!(profile.notes.as_deref(), Some("keep this profile intact"));
    assert_eq!(profile.tags, vec!["prod".to_owned()]);
    assert!(runtime
        .config_document
        .find_folder("saved-sessions")
        .expect("root")
        .sessions
        .iter()
        .all(|session| session.id != "saved-one"));
    assert_eq!(
        runtime
            .config_document
            .find_folder("folder-prod")
            .expect("prod")
            .sessions
            .last()
            .map(|session| session.id.as_str()),
        Some("saved-one")
    );

    // Disk: the old file is gone, the new one lives under Prod.
    assert!(!disk_session_exists(&runtime, "Saved Sessions/One.toml"));
    assert!(disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/One.toml"
    ));

    // Reload from disk: a fresh runtime sees the moved session under Prod.
    let reloaded = AppRuntime::new(temp.path().to_path_buf()).expect("runtime reload");
    let rows = reloaded.projection().session_tree_rows;
    let prod_index = rows
        .iter()
        .position(|row| row.id == "folder-prod")
        .expect("prod row");
    let nested_index = rows
        .iter()
        .position(|row| row.id == "folder-nested")
        .expect("nested row");
    let moved_index = rows
        .iter()
        .position(|row| row.id == "saved-one")
        .expect("moved row after reload");
    assert!(moved_index > prod_index && moved_index < nested_index);
    assert_eq!(rows[moved_index].depth, 2);
    assert!(reloaded
        .config_document
        .find_folder("folder-prod")
        .expect("prod after reload")
        .sessions
        .iter()
        .any(|session| session.id == "saved-one"));
}

#[test]
fn move_saved_session_to_folder_handles_nested_and_root_targets() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_move_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    // Cross-level: Prod's direct session -> its nested child folder.
    let nested = runtime
        .move_saved_session_to_folder("saved-prod-db", Some("folder-nested"))
        .expect("move into nested folder");
    assert!(nested
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-prod-db" && row.depth == 3));
    assert!(!disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/Prod DB.toml"
    ));
    assert!(disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/Nested/Prod DB.toml"
    ));

    // Nested -> root via `None`.
    let root = runtime
        .move_saved_session_to_folder("saved-nested", None)
        .expect("move nested session to root");
    let outline = root
        .session_tree_rows
        .iter()
        .map(|row| (row.id.as_str(), row.depth))
        .collect::<Vec<_>>();
    let nested_box = outline
        .iter()
        .position(|(id, _)| *id == "saved-nested")
        .expect("root session row");
    let prod = outline
        .iter()
        .position(|(id, _)| *id == "folder-prod")
        .expect("prod row");
    assert_eq!(outline[nested_box], ("saved-nested", 1));
    // Root sessions render before the root's child folders.
    assert!(nested_box < prod);
    assert!(disk_session_exists(
        &runtime,
        "Saved Sessions/Nested Box.toml"
    ));
    assert!(!disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/Nested/Nested Box.toml"
    ));
    assert!(runtime
        .config_document
        .find_folder("folder-nested")
        .expect("nested")
        .sessions
        .iter()
        .all(|session| session.id != "saved-nested"));

    // Any of None / "" / "saved-sessions" targets the built-in root.
    let _ = runtime
        .move_saved_session_to_folder("saved-one", Some("folder-prod"))
        .expect("move one to prod");
    let back = runtime
        .move_saved_session_to_folder("saved-one", Some(""))
        .expect("empty id targets root");
    assert!(back
        .session_tree_rows
        .iter()
        .any(|row| row.id == "saved-one" && row.depth == 1));
    let _ = runtime
        .move_saved_session_to_folder("saved-prod-db", Some("saved-sessions"))
        .expect("explicit root id");
    assert!(runtime
        .config_document
        .find_folder("saved-sessions")
        .expect("root")
        .sessions
        .iter()
        .any(|session| session.id == "saved-prod-db"));
    assert!(runtime
        .config_document
        .find_folder("folder-nested")
        .expect("nested")
        .sessions
        .is_empty());
}

#[test]
fn move_saved_session_to_folder_rejects_invalid_moves_without_mutating() {
    let temp = tempdir().expect("tempdir");
    let _store = saved_session_move_store(temp.path());
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
    let before_rows = runtime.projection().session_tree_rows;
    let before_status = runtime.projection().status_text;

    // Missing session.
    let missing_session = runtime
        .move_saved_session_to_folder("saved-missing", Some("folder-prod"))
        .expect_err("missing session");
    assert!(missing_session.message.contains("was not found"));
    // Missing target folder.
    let missing_folder = runtime
        .move_saved_session_to_folder("saved-one", Some("folder-missing"))
        .expect_err("missing folder");
    assert!(missing_folder.message.contains("was not found"));
    // A session id is not a folder target.
    let session_as_folder = runtime
        .move_saved_session_to_folder("saved-one", Some("saved-prod-db"))
        .expect_err("session id is not a folder");
    assert!(session_as_folder.message.contains("was not found"));
    // Empty session id.
    let empty = runtime
        .move_saved_session_to_folder("  ", Some("folder-prod"))
        .expect_err("empty session id");
    assert!(empty.message.contains("was not found"));

    let after_rows = runtime.projection().session_tree_rows;
    assert_eq!(
        before_rows, after_rows,
        "failed moves must not mutate the tree"
    );
    assert_eq!(runtime.projection().status_text, before_status);
    assert!(disk_session_exists(&runtime, "Saved Sessions/One.toml"));
    assert!(runtime
        .config_document
        .find_folder("saved-sessions")
        .expect("root")
        .sessions
        .iter()
        .any(|session| session.id == "saved-one"));

    // Same-folder move is an honest no-op: no rename, no status change.
    let noop = runtime
        .move_saved_session_to_folder("saved-prod-db", Some("folder-prod"))
        .expect("same-folder move");
    assert_eq!(noop.session_tree_rows, before_rows);
    assert_eq!(noop.status_text, before_status);
    assert_eq!(
        runtime
            .config_document
            .find_folder("folder-prod")
            .expect("prod")
            .sessions
            .iter()
            .map(|session| session.id.as_str())
            .collect::<Vec<_>>(),
        vec!["saved-prod-db"]
    );
}

#[test]
fn move_saved_session_to_folder_renames_on_sibling_collision() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    let mut moving = SessionProfile::new("saved-one", "One", "one.example.test");
    moving.username = Some("ops".to_owned());
    moving.notes = Some("keep me".to_owned());
    root.sessions.push(moving);
    let mut prod = FolderProfile::new("folder-prod", "Prod");
    prod.sessions.push(SessionProfile::new(
        "saved-prod-one",
        "One",
        "prod-one.example.test",
    ));
    root.folders.push(prod);
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    let mut runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");

    let moved = runtime
        .move_saved_session_to_folder("saved-one", Some("folder-prod"))
        .expect("collision move");
    assert_eq!(moved.status_kind, "session-moved");
    assert!(
        moved.status_text.contains("as `One 2`"),
        "{}",
        moved.status_text
    );
    let profile = runtime
        .config_document
        .find_session("saved-one")
        .expect("moved profile");
    assert_eq!(profile.name, "One 2");
    assert_eq!(profile.host, "one.example.test");
    assert_eq!(profile.username.as_deref(), Some("ops"));
    assert_eq!(profile.notes.as_deref(), Some("keep me"));
    // The existing sibling kept its name/file; both profiles survive on disk.
    assert_eq!(
        runtime
            .config_document
            .find_session("saved-prod-one")
            .map(|session| session.name.as_str()),
        Some("One")
    );
    assert!(disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/One.toml"
    ));
    assert!(disk_session_exists(
        &runtime,
        "Saved Sessions/Prod/One 2.toml"
    ));
    assert!(!disk_session_exists(&runtime, "Saved Sessions/One.toml"));
    let reloaded = AppRuntime::new(temp.path().to_path_buf()).expect("runtime reload");
    assert!(reloaded.config_document.find_session("saved-one").is_some());
    assert!(reloaded
        .config_document
        .find_session("saved-prod-one")
        .is_some());
    assert_eq!(reloaded.saved_session_profiles().len(), 2);
}

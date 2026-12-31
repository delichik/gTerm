//! Contract tests for the read-only projection slice.
//!
//! Fixtures mirror the JSON that Host `projection_json`
//! (`crates/yshell-app/src/host/shell_ipc.rs`, `serde_json::to_value`) emits from
//! `AppRuntime::projection()` at HEAD c3cc6a8. Field names/types are copied from
//! `crates/yshell-app/src/runtime/{projection,tabs,panels,quick_connect,sessions}.rs`.
//!
//! Real-world facts encoded below (and easy to get wrong from the old demo
//! fixtures):
//! - Every id (`TabData.id`, `active_tab_id`, `pane*_tab_id`, leaf `tab_id`,
//!   `SessionTreeRow.id`) is a JSON **string**. c3cc6a8 only changed the value
//!   format of newly generated ids to `tab-12345678` / `folder-12345678` /
//!   `saved-session-12345678`; persisted legacy ids (`saved-sessions`,
//!   `folder-prod`, `saved-one`, `tab-new-1`) still occur.
//! - `WorkspacePaneLeafProjection.quick_connect` is hardcoded `false` by Host
//!   `workspace_split_projection`; `pane0_quick_connect` / `pane1_quick_connect`
//!   are derived from it and are therefore also always `false`. A New Tab /
//!   Quick Connect leaf is identified by `mode_text == "new"`.
//! - `local_visible`, `layout.local_frame` and `layout.nav_rail_active` are
//!   currently always false/hidden on the Host (Local is fused into SFTP; the
//!   projected rail flag is hardcoded false). They stay in the slice only
//!   because the Host wire carries them.
//! - Real Host stripe buttons use `PanelId::as_str()`: `sessions`, `sftp`,
//!   `transfers`, `tunnels`, `quick_commands` (never `"commands"`).
//! - Split layout fields `splitters` and per-leaf `tabs` are modeled on
//!   `WorkspaceSplitProjection` / `WorkspacePaneLeaf` (the GPUI split view
//!   renders each leaf's own tab strip and uses `split_id` for ratio drags).
//!   Real fields the slice still does not model (`pane0_tabs`, `pane1_tabs`,
//!   leaf `sftp`, `layout_drag_scale_permille`, `split_handles`,
//!   `drag_indicator`, ...) are present in the fixtures to prove unknown
//!   fields are ignored; they are abbreviated where ignored.
//! - Tunnels dock data is `tunnel_rows: Vec<TunnelRowData>` plus
//!   `tunnels_summary_kind_text` (`no-active` / `none` / `rows`) and
//!   `tunnels_summary_rows_text`. The current Host never provisions forwards:
//!   rows are always `status_id: "idle"`, `can_start: false`, `can_stop: false`.
//! - Quick Commands has **no** row data and no Host empty-state text: only
//!   `commands_visible`, `layout.quick_commands_frame` and the stripe button.
//! - App theme/accent comes from the flat `settings_appearance_*` fields
//!   (`mode_index` 0 system / 1 light / 2 dark, `accent_index` 0..6,
//!   `active_accent_light/dark`, 7-swatch light/dark rows). The projection has
//!   no OS-dark flag and no app-chrome palette beyond these.
//! - `session_tree_rows` is complete as 9 fields (`session_type` was added for
//!   the SSH / Telnet / Serial session kinds); its string `id` is the click key
//!   for both folder rows (`toggle_saved_folder`) and session rows
//!   (`select_saved_session_by_id` / `activate_saved_session_tree_node`).

#![recursion_limit = "1024"]

use serde_json::{json, Value};
use yshell_gpui_wire::projection::{
    AppThemeView, DockVisibility, EditorEncodingOptionData, EditorInheritSourceData,
    EditorLoginStepRowData, EditorSessionTypeOptionData, EditorSshAlgorithmOptionData,
    EditorSshAlgorithmRowData, EditorTunnelRowData, FileCrumbData, FileRowData, HostKeyEntryData,
    HostKeyGroupData, LocalRowData, PrivateKeyRowData, ProxyProfileOptionData, ProxyRowData,
    QuickConnectFieldData, QuickConnectOptionData, QuickConnectView, SessionTreeRow, SftpCrumbData,
    SftpRowData, ShellProjection, TabProjection, ThemeManagerRowData, ThemePreviewFrame,
    TransferRowData, TriStateFieldData, TunnelRow, TunnelsView, WorkspaceSplitProjection,
    APP_WINDOW_TITLE, TERMINAL_TITLE_FALLBACK, TUNNELS_SUMMARY_KIND_NONE,
    TUNNELS_SUMMARY_KIND_NO_ACTIVE, TUNNELS_SUMMARY_KIND_ROWS,
};
// `TerminalFindAcrossRow` is imported from the crate root on purpose: the
// GPUI Find dialog consumes it via `use yshell_gpui_wire::{ShellProjection,
// TerminalFindAcrossRow};`, so the root re-export is part of the contract.
use yshell_gpui_wire::{AuthKeyOption, AuthPromptQuestion, TerminalFindAcrossRow};

const TAB_A: &str = "tab-12345678";
const TAB_B: &str = "tab-87654321";

/// One realistic `TabData` row (shape from `crates/yshell-app/src/runtime/tabs.rs`).
fn tab_row(id: &str, title: &str, mode: &str, connected: bool, active: bool) -> Value {
    let (state_text, connection_badge, icon_name) = match mode {
        "new" => ("", "", "connect"),
        "sftp" => ("connected", "connected", "upload"),
        _ if connected => ("connected", "connected", "terminal"),
        _ => ("", "failed", "terminal"),
    };
    json!({
        "id": id,
        "title": title,
        "state_text": state_text,
        "connection_badge": connection_badge,
        "mode_text": mode,
        "connected": connected,
        "active": active,
        "logging": false,
        "sync_role_text": "",
        "unread": if id == TAB_A { 3 } else { 0 },
        "icon_name": icon_name,
        "ai_origin": false
    })
}

/// A realistic Host projection: two tabs split right (terminal `web-01` on the
/// left, focused; New Tab on the right), Sessions + Tunnels + Quick Commands
/// panels open, all wire fields populated with real Host value shapes.
fn sample_projection() -> Value {
    // Host `tab_sync_role_text` emits "sync" for sync-group members, "" otherwise.
    let mut tab_a = tab_row(TAB_A, "web-01", "terminal", true, true);
    tab_a["sync_role_text"] = json!("sync");
    json!({
        // Unrelated real AppProjection fields the GPUI slice must ignore.
        "config_dir_text": "C:/Users/me/.yshell",
        "secret_store_kind_text": "os",
        "app_version_text": "0.9.0",
        "tabs": [
            tab_a,
            tab_row(TAB_B, "New Tab", "new", false, false)
        ],
        "active_tab_id": TAB_A,
        "active_tab_mode_text": "terminal",
        "tab_name_text": "web-01",
        "tab_state_text": "connected",
        "tab_has_session": true,
        "tab_count": 2,
        // Session / menu enablement: the focused runtime session is connected,
        // and a saved session is selected in the Sessions tree.
        "has_active_session": true,
        "active_session_connected": true,
        "has_saved_selection": true,
        // Close-tabs confirmation is idle in this sample; the real fields are
        // still present with their Host default values.
        "close_tabs_confirm_visible": false,
        "close_tabs_confirm_single": false,
        "close_tabs_confirm_name_text": "",
        "close_tabs_confirm_count": 0,
        "close_tabs_confirm_active_count": 0,
        "close_tabs_confirm_details": [],
        "close_tabs_confirm_note_text": "",
        // Tab context menu prepared for the right-clicked terminal tab (the
        // first tab of a two-tab pane): close-left is disabled; reconnect is
        // disabled because the tab is connected; move-to-main is disabled
        // because it already lives in the main window.
        "tab_menu_close_others_enabled": true,
        "tab_menu_close_left_enabled": false,
        "tab_menu_close_right_enabled": true,
        "tab_menu_close_all_enabled": true,
        "tab_menu_close_disconnected_enabled": true,
        "tab_menu_reconnect_enabled": false,
        "tab_menu_disconnect_enabled": true,
        "tab_menu_move_to_new_window_enabled": true,
        "tab_menu_move_to_main_window_enabled": false,
        "tab_menu_mode_text": "terminal",
        "tab_menu_switch_mode_enabled": true,
        "active_tab_can_switch_to_sftp": true,
        "tab_menu_split_enabled": true,
        "tab_menu_close_pane_enabled": true,
        "tab_menu_receive_key_input_enabled": true,
        "tab_menu_receives_key_input_checked": true,
        "tab_menu_receive_key_input_reason_text": "",
        // N7 window-close confirmation is idle (no pending close); the active
        // count still reports the one connected tab in this projection window.
        "close_window_confirm_visible": false,
        "close_window_confirm_active_count": 1,
        // Quit consequences are projected even while idle: 1 active session,
        // 2 workspace tabs and 3 configured tunnels in this sample.
        "quit_confirm_details": [
            "Disconnect 1 active SSH session(s).",
            "Close all workspace tabs (2).",
            "Stop 3 port forward(s) tied to those sessions."
        ],
        "quit_confirm_note_text": "Port forwards tied to those sessions stop with them (see Tunnels panel).",
        "terminal_title_name_text": "web-01",
        "terminal_title_has_session": true,
        "terminal_body_text": "",
        "terminal_body_kind_text": "no-output",
        "terminal_frame_id": 42,
        "terminal_viewport_columns": 132,
        "terminal_viewport_rows": 40,
        "terminal_selection_active": true,
        "terminal_has_selection": true,
        "terminal_has_scrollback": true,
        "terminal_has_screen_content": true,
        "terminal_scroll_offset": 0,
        "terminal_scrollback_lines": 40,
        // Terminal data-flow indicator: the sample is sending input, not
        // receiving output (real Host AppProjection booleans).
        "terminal_input_activity": true,
        "terminal_output_activity": false,
        // Tunnels dock for the active session: three configured forwards
        // (local / remote / dynamic). Current Host runtime never provisions
        // forwarding, so every row is idle with both actions disabled.
        "tunnels_summary_kind_text": "rows",
        "tunnels_summary_rows_text": "local 127.0.0.1:8080 -> db.internal:5432\nremote 127.0.0.1:9000 -> 127.0.0.1:22\ndynamic 127.0.0.1:1080",
        "tunnel_rows": [
            {"id": "local-127-0-0-1-8080", "name_text": "Local :8080",
             "kind_id": "local", "kind_text": "Local",
             "summary_text": "127.0.0.1:8080 → db.internal:5432",
             "status_id": "idle", "status_text": "Idle",
             "can_start": false, "can_stop": false, "future_row_field": 1},
            {"id": "remote-127-0-0-1-9000", "name_text": "Remote :9000",
             "kind_id": "remote", "kind_text": "Remote",
             "summary_text": "127.0.0.1:9000 → 127.0.0.1:22",
             "status_id": "idle", "status_text": "Idle",
             "can_start": false, "can_stop": false},
            {"id": "dynamic-127-0-0-1-1080", "name_text": "Dynamic :1080",
             "kind_id": "dynamic", "kind_text": "Dynamic",
             "summary_text": "127.0.0.1:1080",
             "status_id": "idle", "status_text": "Idle",
             "can_start": false, "can_stop": false}
        ],
        // App theme: follow system + the default blue accent, exactly the
        // real Host sample values (`settings_appearance_*`).
        "settings_appearance_mode_index": 0,
        "settings_appearance_accent_index": 0,
        "settings_appearance_active_accent_light": [0, 95, 184],
        "settings_appearance_active_accent_dark": [96, 205, 255],
        "settings_appearance_accent_light_swatches": [
            [255, 255, 255], [0, 95, 184], [3, 131, 135], [135, 100, 184],
            [16, 124, 16], [202, 80, 16], [194, 57, 179]
        ],
        "settings_appearance_accent_dark_swatches": [
            [32, 32, 32], [96, 205, 255], [76, 194, 196], [177, 153, 217],
            [108, 203, 95], [244, 160, 106], [227, 143, 224]
        ],
        // Settings/terminal-style palette fields belong to a different
        // concern; real Host JSON carries them and the wire ignores them.
        "settings_appearance_color_scheme_name_text": "gTerm Default",
        "status_text": "Connected to web-01",
        "status_kind": "connected",
        "status_param_1": "web-01",
        "status_param_2": "",
        "status_connection_state_text": "connected",
        "status_connection_target_text": "web-01",
        "status_connection_busy": false,
        // N9 input-sync status chip: one other member, group running.
        "input_sync_active": true,
        "input_sync_mode_text": "group",
        "input_sync_target_count": 1,
        // N6 REC chip: the active session is writing this log file.
        "logging_active": true,
        "logging_file_name_text": "web-01-20261105-101500.log",
        // Saved-session tree: flat rows in display order, mixed legacy/opaque
        // string ids and mixed folder/session rows.
        "session_tree_rows": [
            {"kind": "folder", "depth": 0, "label": "Saved Sessions", "detail": "3",
             "id": "saved-sessions", "expanded": true, "selected": false, "icon_name": ""},
            {"kind": "session", "depth": 1, "label": "One", "detail": "one.example.test",
             "id": "saved-one", "expanded": false, "selected": false, "icon_name": "terminal"},
            {"kind": "folder", "depth": 1, "label": "Prod", "detail": "2",
             "id": "folder-prod", "expanded": true, "selected": false, "icon_name": ""},
            {"kind": "session", "depth": 2, "label": "Prod DB", "detail": "ops@db.example.test",
             "id": "saved-session-12345678", "expanded": false, "selected": true,
             "icon_name": "globe"},
            {"kind": "session", "depth": 2, "label": "Cache", "detail": "cache.example.test",
             "id": "saved-prod-cache", "expanded": false, "selected": false,
             "icon_name": "terminal"}
        ],
        // Sessions query + selection id text: `Prod DB` is selected and
        // resolves to a profile, so the Host id text is "" (see
        // `saved_session_selection_parts`; non-empty only for folder/missing).
        "session_search_text": "prod",
        "saved_session_selection_id_text": "",
        // Dock panel visibility: Sessions (left), Tunnels + Quick Commands
        // (right). Local is fused into SFTP and never active.
        "sftp_visible": false,
        "tunnels_visible": true,
        "commands_visible": true,
        "sessions_visible": true,
        "local_visible": false,
        "transfers_visible": false,
        "layout": {
            "stripe_width_px": 36,
            "left_width_px": 260,
            "right_width_px": 300,
            "bottom_height_px": 180,
            "left_effective_width_px": 260,
            "right_effective_width_px": 300,
            "bottom_effective_height_px": 0,
            "sftp_docked_bottom": true,
            "nav_rail_active": false,
            "nav_rail_available": false,
            "dock_toggle_visible": false,
            "dock_auto_collapsed": false,
            "layout_drag_scale_permille": 1000,
            "sessions_frame": {"placement": "left", "collapsed": false, "visible": true,
                "x": 36, "y": 0, "width": 260, "height": 500},
            "local_frame": {"placement": "hidden", "collapsed": false, "visible": false,
                "x": 0, "y": 0, "width": 0, "height": 0},
            "sftp_frame": {"placement": "hidden", "collapsed": false, "visible": false,
                "x": 0, "y": 0, "width": 0, "height": 0},
            "tunnels_frame": {"placement": "right", "collapsed": false, "visible": true,
                "x": 464, "y": 0, "width": 300, "height": 247},
            "quick_commands_frame": {"placement": "right", "collapsed": false, "visible": true,
                "x": 464, "y": 253, "width": 300, "height": 247},
            "transfers_frame": {"placement": "hidden", "collapsed": false, "visible": false,
                "x": 0, "y": 0, "width": 0, "height": 0},
            // Legacy five-panel Host payload (before `plugins` joined
            // DOCKABLE_PANELS); ids are PanelId::as_str(), icons/labels come
            // from panels::panel_stripe_meta.
            "stripe_buttons": [
                {"panel_id": "sessions", "slot": "left_top", "icon": "sessions",
                 "label": "Sessions", "active": true},
                {"panel_id": "sftp", "slot": "bottom_left", "icon": "sftp",
                 "label": "SFTP", "active": false},
                {"panel_id": "transfers", "slot": "bottom_right", "icon": "transfers",
                 "label": "Transfers", "active": false},
                {"panel_id": "tunnels", "slot": "right_top", "icon": "tunnels",
                 "label": "Tunnels", "active": true},
                {"panel_id": "quick_commands", "slot": "right_bottom", "icon": "commands",
                 "label": "Quick Commands", "active": true}
            ],
            "split_handles": [],
            "drag_indicator": null
        },
        // Real Host split: two leaves, focused pane 0 (terminal `web-01`),
        // pane 1 is a New Tab leaf. Note quick_connect is false everywhere.
        "workspace_split": {
            "active": true,
            "orientation_text": "horizontal",
            "ratio": 0.5,
            "focused_pane": 0,
            "pane_count": 2,
            "pane0_tab_id": TAB_A,
            "pane0_title_text": "web-01",
            "pane0_empty": false,
            "pane0_quick_connect": false,
            "pane0_tabs": [tab_row(TAB_A, "web-01", "terminal", true, true)],
            "pane1_tab_id": TAB_B,
            "pane1_title_text": "New Tab",
            "pane1_empty": false,
            "pane1_quick_connect": false,
            "pane1_tabs": [tab_row(TAB_B, "New Tab", "new", false, true)],
            "can_split": true,
            "can_close_pane": true,
            "leaves": [
                {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0, "empty": false,
                 "focused": true, "quick_connect": false, "tab_id": TAB_A,
                 "title_text": "web-01", "mode_text": "terminal",
                 "quick_connect_input_text": "", "quick_connect_error_text": "",
                 "sftp": {"path_text": "/"},
                 "tabs": [tab_row(TAB_A, "web-01", "terminal", true, true)],
                 "sync_member": false, "sync_eligible": true},
                {"pane_id": 1, "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0, "empty": false,
                 "focused": false, "quick_connect": false, "tab_id": TAB_B,
                 "title_text": "New Tab", "mode_text": "new",
                 "quick_connect_input_text": "", "quick_connect_error_text": "",
                 "sftp": {"path_text": "/"},
                 "tabs": [tab_row(TAB_B, "New Tab", "new", false, true)],
                 "sync_member": false, "sync_eligible": false}
            ],
            "splitters": [{"split_id": 0, "vertical": true, "x": 400.0, "y": 0.0,
                "w": 6.0, "h": 500.0, "parent_x": 0.0, "parent_y": 0.0,
                "parent_w": 800.0, "parent_h": 500.0, "ratio": 0.5}]
        },
        // Quick Connect overlay state is driven by the active tab being a New
        // Tab; here the terminal tab is active so the overlay is hidden, but
        // the history rows/summary are still projected.
        "quick_connect_visible": false,
        "quick_connect_input_text": "",
        "quick_connect_error_text": "",
        "quick_connect_history_enabled": true,
        "quick_connect_summary_text": "2 recorded target(s); keep up to 20.",
        "quick_connect_summary_kind_text": "quick-connect-history",
        "quick_connect_summary_param_1_text": "2",
        "quick_connect_summary_param_2_text": "20",
        "quick_connect_rows": [
            {"kind": "saved", "title": "web-01", "target": "me@web-01:22",
             "last_used_text": "2m ago"},
            {"kind": "recent", "title": "ssh me@web-01", "target": "me@web-01:22",
             "last_used_text": "2m ago"}
        ],
        // Auth prompts are idle in this sample: no pending password / host-key
        // confirmation, so every text field is the Host's empty-string value.
        "password_prompt_visible": false,
        "password_prompt_host_text": "",
        "host_key_prompt_visible": false,
        "host_key_prompt_text": "",
        "host_key_prompt_target_text": "",
        "host_key_prompt_known_hosts_path_text": "",
        "host_key_prompt_algorithm_text": "",
        "host_key_prompt_fingerprint_text": "",
        "host_key_prompt_expected_algorithm_text": "",
        "host_key_prompt_expected_fingerprint_text": "",
        "host_key_prompt_mode_text": "",
        // Phase 6 Auth multi-method prompt is idle in this sample. These are the
        // real idle values from `auth_prompt_projection_parts()`: no prompt
        // visible, `has_usable_method` true, all three method flags true,
        // `selected_method` 0 and `selected_key_index` -1.
        "auth_prompt_visible": false,
        "auth_prompt_host_text": "",
        "auth_prompt_problem_text": "",
        "auth_prompt_has_usable_method": true,
        "auth_prompt_selected_method": 0,
        "auth_prompt_password_visible": true,
        "auth_prompt_publickey_visible": true,
        "auth_prompt_keyboard_visible": true,
        "auth_prompt_submit_enabled": false,
        "auth_prompt_password_text": "",
        "auth_prompt_remember_password": false,
        "auth_prompt_key_options": [],
        "auth_prompt_selected_key_index": -1,
        "auth_prompt_selected_key_label": "",
        "auth_prompt_passphrase_text": "",
        "auth_prompt_use_agent": false,
        "auth_prompt_publickey_submit_enabled": false,
        "auth_prompt_challenge_name": "",
        "auth_prompt_challenge_instruction": "",
        "auth_prompt_challenge_prompts": [],
        "auth_prompt_challenge_round": 0,
        "auth_prompt_challenge_round_total": 0,
        "auth_prompt_keyboard_final_round": false,
        "auth_prompt_keyboard_submit_enabled": false,
        // Settings v1: real Host sample values from `projection-after-activate`
        // (Appearance/SFTP/security cards are closed; persisted defaults).
        "settings_confirm_close_session": true,
        "settings_confirm_quit_app": true,
        "settings_debug_logging_enabled": false,
        "settings_language_text": "system",
        "settings_reduce_motion": false,
        "settings_appearance_visible": false,
        "settings_appearance_font_family_text": "DejaVu Sans Mono",
        "settings_appearance_font_options": ["Consolas", "DejaVu Sans Mono"],
        "settings_appearance_font_index": 1,
        "settings_appearance_font_size_text": "16",
        "settings_appearance_backup_font_text": "",
        "settings_appearance_status_text": "Changes apply to terminals opened after saving; open terminals keep their theme.",
        "settings_appearance_preview": null,
        "settings_appearance_preview_background": [0, 0, 0],
        "settings_terminal_middle_click_index": 0,
        "settings_terminal_right_click_index": 0,
        "settings_terminal_multi_line_paste_index": 0,
        "settings_terminal_auto_copy": false,
        "settings_terminal_wide_line_mode_index": 0,
        "settings_scrollback_lines_text": "10000",
        "settings_scrollback_max_cells_text": "2000000",
        "settings_sftp_show_hidden": true,
        "settings_sftp_conflict_index": 0,
        "settings_sftp_editor_options": ["system-default", "custom"],
        "settings_sftp_editor_index": 0,
        "settings_sftp_editor_custom_visible": false,
        "settings_sftp_editor_path_text": "",
        "settings_sftp_status_kind_text": "hint",
        "settings_sftp_status_text": "Defaults apply to new SFTP tabs.",
        "settings_master_password_set": false,
        "settings_master_password_locked": false,
        "settings_master_password_status_text": "Not set",
        "settings_master_password_unlock_visible": false,
        "settings_master_password_unlock_error_text": "",
        "settings_security_known_hosts_count": 1,
        "settings_security_private_keys_count": 0,
        "settings_security_proxies_count": 0,
        "settings_resident_in_tray": false,
        "settings_mcp_enabled": false,
        "settings_mcp_port_text": "18765",
        "settings_mcp_listen_lan": false,
        "settings_mcp_api_key_text": "",
        "settings_mcp_view_user_connections": false,
        "settings_mcp_control_user_connections": false,
        "settings_mcp_auto_approve_control": false,
        "settings_mcp_control_grant_minutes_text": "60",
        "settings_mcp_consent_timeout_secs_text": "60",
        "settings_mcp_consent_timeout_allow": false,
        "settings_mcp_status_text": "disabled",
        "settings_mcp_boundaries_text": "",
        "settings_mcp_host_config_text": "{\n  \"mcpServers\": {\n    \"gterm\": {\n      \"url\": \"http://127.0.0.1:18765/mcp\"\n    }\n  }\n}",
        // MCP control lock / consent dialog are idle in this sample.
        "mcp_controlling": false,
        "mcp_controlling_tab_id": "",
        "mcp_consent_visible": false,
        "mcp_controlling_agent_name": "",
        "mcp_controlling_agent_icon": "",
        "mcp_consent_agent_name": "",
        "mcp_consent_agent_icon": "",
        "mcp_consent_target_title": "",
        "mcp_consent_target_detail": "",
        "mcp_consent_kind": "",
        "mcp_control_grant_minutes": 60,
        "mcp_consent_timeout_secs": 60,
        "mcp_consent_timeout_allow": false,
        "some_future_field": {"nested": [1, 2, 3]},
        "unknown_modal_visible": true
    })
}

#[test]
fn real_shaped_projection_decodes_and_projects_render_fields() {
    let raw = serde_json::to_string(&sample_projection()).expect("serialize fixture");
    let projection = ShellProjection::from_json(&raw).expect("projection decodes");

    // Tabs: opaque ids stay strings, in display order, with their real flags.
    assert_eq!(projection.tabs.len(), 2);
    assert_eq!(projection.tabs[0].id, TAB_A);
    assert_eq!(projection.tabs[0].title, "web-01");
    assert!(projection.tabs[0].connected);
    assert_eq!(projection.tabs[0].connection_badge, "connected");
    assert_eq!(projection.tabs[0].mode_text, "terminal");
    assert_eq!(projection.tabs[0].unread, 3);
    assert_eq!(projection.tabs[0].sync_role_text, "sync");
    assert!(projection.tabs[0].active);
    assert_eq!(projection.tabs[1].id, TAB_B);
    assert!(projection.tabs[1].sync_role_text.is_empty());
    assert!(!projection.tabs[1].connected);
    assert_eq!(projection.tabs[1].icon_name, "connect");
    assert!(projection.tabs[1].is_quick_connect());
    assert!(!projection.tabs[0].is_quick_connect());

    let model = projection.read_model();
    assert_eq!(model.window_title, "gTerm");
    assert_eq!(model.window_title, APP_WINDOW_TITLE);
    assert_eq!(model.terminal_title, "Terminal: web-01");
    assert_eq!(model.active_tab_id, TAB_A);
    assert_eq!(
        model.active_tab.as_ref().map(|t| t.id.as_str()),
        Some(TAB_A)
    );
    assert_eq!(model.tabs.len(), 2);

    // Terminal viewport / selection fields (Host AppProjection i32/bool).
    let projection_again = ShellProjection::from_value(sample_projection()).expect("decodes");
    assert_eq!(projection_again.terminal_viewport_columns, 132);
    assert_eq!(projection_again.terminal_viewport_rows, 40);
    assert!(projection_again.terminal_selection_active);
    assert!(projection_again.terminal_has_selection);
    assert!(projection_again.terminal_input_activity);
    assert!(!projection_again.terminal_output_activity);
    assert_eq!(projection.terminal_frame_id, 42);
    assert_eq!(projection.terminal_body_kind_text, "no-output");

    // Dock visibility and frames.
    assert!(model.panels.sessions);
    assert!(!model.panels.sftp);
    assert!(model.panels.tunnels);
    assert!(model.panels.commands);
    assert!(!model.panels.local);
    assert!(!model.panels.transfers);
    assert!(!model.panels.plugins);
    assert!(model.panels.any_visible());
    // Real Host stripe ids: `quick_commands` (Quick Commands), plus legacy alias.
    assert_eq!(model.panels.get("sessions"), Some(true));
    assert_eq!(model.panels.get("tunnels"), Some(true));
    assert_eq!(model.panels.get("quick_commands"), Some(true));
    assert_eq!(model.panels.get("commands"), Some(true));
    assert_eq!(model.panels.get("local"), Some(false));
    assert_eq!(model.panels.get("plugins"), Some(false));
    assert_eq!(model.panels.get("nope"), None);
    // Every real stripe button id resolves to a known panel visibility flag.
    for button in &model.layout.stripe_buttons {
        assert!(
            model.panels.get(&button.panel_id).is_some(),
            "unmapped stripe panel_id {:?}",
            button.panel_id
        );
    }
    assert!(model.layout.left_open());
    assert!(model.layout.right_open());
    assert!(!model.layout.bottom_open());
    assert!(!model.layout.dock_auto_collapsed);
    assert!(!model.layout.nav_rail_active);
    assert_eq!(model.layout.left_effective_width_px, 260);
    assert_eq!(model.layout.right_effective_width_px, 300);
    assert_eq!(model.layout.sessions_frame.placement, "left");
    assert_eq!(model.layout.sessions_frame.width, 260);
    assert!(model.layout.sessions_frame.visible);
    assert_eq!(model.layout.quick_commands_frame.placement, "right");
    assert!(model.layout.quick_commands_frame.visible);
    assert_eq!(model.layout.local_frame.placement, "hidden");
    assert!(!model.layout.local_frame.visible);
    assert_eq!(model.layout.stripe_buttons.len(), 5);
    assert_eq!(model.layout.stripe_buttons[0].panel_id, "sessions");
    assert_eq!(model.layout.stripe_buttons[0].icon, "sessions");
    assert!(model.layout.stripe_buttons[0].active);
    let quick_commands = model
        .layout
        .stripe_buttons
        .iter()
        .find(|b| b.panel_id == "quick_commands")
        .expect("quick_commands stripe button");
    assert_eq!(quick_commands.icon, "commands");
    assert_eq!(quick_commands.label, "Quick Commands");
    assert_eq!(quick_commands.slot, "right_bottom");
    assert!(quick_commands.active);

    // Saved-session tree rows (flat, in display order).
    assert_eq!(projection.session_tree_rows.len(), 5);
    let tree = &projection.session_tree_rows;
    assert_eq!(
        tree.iter()
            .map(|r| (r.kind.as_str(), r.depth, r.label.as_str(), r.id.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("folder", 0, "Saved Sessions", "saved-sessions"),
            ("session", 1, "One", "saved-one"),
            ("folder", 1, "Prod", "folder-prod"),
            ("session", 2, "Prod DB", "saved-session-12345678"),
            ("session", 2, "Cache", "saved-prod-cache"),
        ]
    );
    assert_eq!(tree[0].detail, "3");
    assert_eq!(tree[0].icon_name, "");
    assert!(tree[0].expanded && !tree[0].selected);
    assert_eq!(tree[2].detail, "2");
    assert_eq!(tree[3].detail, "ops@db.example.test");
    assert_eq!(tree[3].icon_name, "globe");
    assert!(tree[3].selected && !tree[3].expanded);
    assert!(tree
        .iter()
        .filter(|row| row.kind == "session")
        .all(|row| !row.expanded));
    assert!(tree[2].expanded);

    // Quick Connect state (overlay hidden; history rows still present).
    let qc = &model.quick_connect;
    assert!(!qc.visible);
    assert!(qc.input_text.is_empty());
    assert!(qc.error_text.is_empty());
    assert!(qc.history_enabled);
    assert_eq!(qc.summary_text, "2 recorded target(s); keep up to 20.");
    assert_eq!(qc.summary_kind_text, "quick-connect-history");
    assert_eq!(qc.summary_param_1_text, "2");
    assert_eq!(qc.summary_param_2_text, "20");
    assert_eq!(qc.rows.len(), 2);
    assert_eq!(qc.rows[0].kind, "saved");
    assert_eq!(qc.rows[0].title, "web-01");
    assert_eq!(qc.rows[0].target, "me@web-01:22");
    assert_eq!(qc.rows[0].last_used_text, "2m ago");
    assert_eq!(qc.rows[1].kind, "recent");
    assert_eq!(qc, &projection.quick_connect());

    // Split presence, focused leaf and per-leaf terminal mode.
    let split = &model.split;
    assert!(split.active);
    assert!(split.is_split());
    assert_eq!(split.orientation_text, "horizontal");
    assert_eq!(split.pane_count, 2);
    assert_eq!(split.focused_pane, 0);
    assert_eq!(split.leaves.len(), 2);
    assert_eq!(split.focused_mode_text(), Some("terminal"));
    let focused = split.focused_leaf.as_ref().expect("focused leaf");
    assert_eq!(focused.pane_id, 0);
    assert!(focused.is_terminal());
    assert!(!focused.is_new_tab());
    assert!(
        !focused.quick_connect,
        "Host hardcodes leaf quick_connect=false"
    );
    assert_eq!(focused.tab_id, TAB_A);
    // Real split shape: the non-focused New Tab leaf has quick_connect=false as
    // well; the real signal is mode_text == "new".
    let new_tab_leaf = &split.leaves[1];
    assert!(!new_tab_leaf.focused);
    assert!(new_tab_leaf.is_new_tab());
    assert!(
        !new_tab_leaf.quick_connect,
        "demo-only true must not be expected from real Host JSON"
    );
    assert!(!projection.workspace_split.pane0_quick_connect);
    assert!(!projection.workspace_split.pane1_quick_connect);
    assert_eq!(new_tab_leaf.tab_id, TAB_B);
    assert_eq!((focused.x, focused.w, focused.h), (0.0, 0.5, 1.0));
    assert_eq!((new_tab_leaf.x, new_tab_leaf.w), (0.5, 0.5));

    // Split handles + per-leaf tab strips (GPUI split view): the fixture
    // carries one vertical handle (split_id 0, normalized parent 0..0.5) and
    // each leaf's own `TabData` rows with `active` relative to that leaf.
    assert_eq!(split.splitters.len(), 1);
    let handle = &split.splitters[0];
    assert_eq!(handle.split_id, 0);
    assert!(handle.vertical);
    assert_eq!(
        (handle.x, handle.y, handle.w, handle.h),
        (400.0, 0.0, 6.0, 500.0)
    );
    assert_eq!(
        (
            handle.parent_x,
            handle.parent_y,
            handle.parent_w,
            handle.parent_h
        ),
        (0.0, 0.0, 800.0, 500.0)
    );
    assert_eq!(handle.ratio, 0.5);
    assert_eq!(split.splitters, projection.workspace_split.splitters);
    assert_eq!(
        focused.tabs,
        vec![TabProjection {
            id: TAB_A.to_owned(),
            title: "web-01".to_owned(),
            state_text: "connected".to_owned(),
            connection_badge: "connected".to_owned(),
            mode_text: "terminal".to_owned(),
            connected: true,
            active: true,
            logging: false,
            sync_role_text: String::new(),
            unread: 3,
            icon_name: "terminal".to_owned(),
            ai_origin: false,
            local_shell_fallback: false,
        }]
    );
    assert_eq!(new_tab_leaf.tabs.len(), 1);
    assert_eq!(new_tab_leaf.tabs[0].id, TAB_B);
    assert!(new_tab_leaf.tabs[0].active);
    assert_eq!(new_tab_leaf.tabs[0].mode_text, "new");
    // Every leaf carries only its own tabs, not the window-wide list.
    assert!(focused.tabs.iter().all(|tab| tab.id != TAB_B));
    assert!(new_tab_leaf.tabs.iter().all(|tab| tab.id != TAB_A));
    assert_eq!(
        projection.workspace_split.leaves[0].tabs, focused.tabs,
        "wire leaf keeps panes' tabs verbatim from the Host payload"
    );

    // Tunnels dock: three configured forwards of the active session, all idle
    // and not startable/stoppable on the current runtime; the summary kind is
    // `rows` and the summary text is the first-four-lines Host payload.
    let tunnels = &model.tunnels;
    assert_eq!(tunnels, &projection.tunnels());
    assert!(tunnels.visible);
    assert!(!tunnels.is_empty());
    assert_eq!(tunnels.summary_kind_text, "rows");
    assert_eq!(tunnels.summary_kind_text, TUNNELS_SUMMARY_KIND_ROWS);
    assert_eq!(
        tunnels.summary_rows_text.lines().collect::<Vec<_>>(),
        vec![
            "local 127.0.0.1:8080 -> db.internal:5432",
            "remote 127.0.0.1:9000 -> 127.0.0.1:22",
            "dynamic 127.0.0.1:1080",
        ]
    );
    assert_eq!(tunnels.rows.len(), 3);
    let local_tunnel = &tunnels.rows[0];
    assert_eq!(local_tunnel.id, "local-127-0-0-1-8080");
    assert_eq!(local_tunnel.name_text, "Local :8080");
    assert_eq!(local_tunnel.kind_id, "local");
    assert_eq!(local_tunnel.kind_text, "Local");
    assert_eq!(
        local_tunnel.summary_text,
        "127.0.0.1:8080 → db.internal:5432"
    );
    assert_eq!(local_tunnel.status_id, "idle");
    assert_eq!(local_tunnel.status_text, "Idle");
    assert!(!local_tunnel.can_start && !local_tunnel.can_stop);
    assert!(local_tunnel.is_idle() && !local_tunnel.is_active() && !local_tunnel.is_error());
    let remote_tunnel = &tunnels.rows[1];
    assert_eq!(remote_tunnel.kind_id, "remote");
    assert_eq!(remote_tunnel.name_text, "Remote :9000");
    assert_eq!(remote_tunnel.summary_text, "127.0.0.1:9000 → 127.0.0.1:22");
    let dynamic_tunnel = &tunnels.rows[2];
    assert_eq!(dynamic_tunnel.kind_id, "dynamic");
    assert_eq!(dynamic_tunnel.name_text, "Dynamic :1080");
    assert_eq!(dynamic_tunnel.summary_text, "127.0.0.1:1080");
    assert!(!tunnels.shows_no_active_session());
    assert!(!tunnels.shows_no_configured_tunnels());

    // App theme: follow system + blue preset, with the real Host active accent
    // RGB pairs and 7-swatch light/dark rows.
    let theme = &model.app_theme;
    assert_eq!(theme, &projection.app_theme());
    assert_eq!(theme.mode_index, 0);
    assert_eq!(theme.accent_index, 0);
    assert!(theme.follows_system());
    assert_eq!(theme.active_accent_light, [0, 95, 184]);
    assert_eq!(theme.active_accent_dark, [96, 205, 255]);
    assert_eq!(theme.accent_light_swatches.len(), 7);
    assert_eq!(theme.accent_dark_swatches.len(), 7);
    assert_eq!(theme.accent_light_swatches[1], [0, 95, 184]);
    assert_eq!(theme.accent_dark_swatches[1], [96, 205, 255]);
    // Mode 0 follows the caller's OS appearance; it is not carried by the Host.
    assert!(!theme.is_dark(false));
    assert!(theme.is_dark(true));
    assert_eq!(theme.accent_rgb(false), [0, 95, 184]);
    assert_eq!(theme.accent_rgb(true), [96, 205, 255]);

    // Status.
    assert_eq!(model.status.text, "Connected to web-01");
    assert_eq!(model.status.kind, "connected");
    assert_eq!(model.status.param_1, "web-01");
    assert_eq!(model.status.connection_state_text, "connected");
    assert_eq!(model.status.connection_target_text, "web-01");
    assert!(!model.status.connection_busy);
    assert_eq!(model.app_version_text, "0.9.0");
    assert_eq!(model.terminal_title, projection.terminal_title());
    assert_eq!(projection.window_title(), "gTerm");
}

/// Split view model: tolerantly defaulted split layout fields and populated
/// ones. Host payloads from older builds omit `splitters` and leaf `tabs`;
/// those must decode to empty lists rather than fail. Wrong-typed present
/// values still fail (serde(default) only covers missing fields).
#[test]
fn split_splitters_and_leaf_tabs_default_tolerantly_and_decode_populated() {
    let legacy = ShellProjection::from_value(json!({
        "workspace_split": {
            "active": true,
            "orientation_text": "vertical",
            "ratio": 0.5,
            "focused_pane": 1,
            "pane_count": 2,
            "can_split": true,
            "can_close_pane": true,
            "leaves": [
                {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.5, "h": 0.5, "focused": false,
                 "tab_id": "a", "title_text": "A", "mode_text": "terminal"},
                {"pane_id": 1, "x": 0.5, "y": 0.0, "w": 0.5, "h": 0.5, "focused": true,
                 "tab_id": "b", "title_text": "B", "mode_text": "terminal"}
            ]
        }
    }))
    .expect("split payload without splitters/leaf tabs decodes");
    assert!(legacy.workspace_split.splitters.is_empty());
    assert!(legacy.workspace_split.leaves[0].tabs.is_empty());
    assert!(legacy.workspace_split.leaves[1].tabs.is_empty());
    let view = legacy.read_model().split;
    assert!(view.is_split());
    assert!(view.splitters.is_empty());
    assert_eq!(view.focused_pane, 1);
    let focused = view.focused_leaf.as_ref().expect("focused leaf");
    assert_eq!(focused.pane_id, 1);
    assert!(focused.tabs.is_empty());

    // Populated: a vertical split (up/down) with a horizontal handle and leaf
    // tabs whose `active` flags are relative to each leaf.
    let populated = ShellProjection::from_value(json!({
        "tabs": [
            {"id": "t-a", "title": "A", "mode_text": "terminal", "connected": true, "active": true},
            {"id": "t-b", "title": "B", "mode_text": "terminal", "connected": true, "active": false}
        ],
        "active_tab_id": "t-a",
        "workspace_split": {
            "active": true,
            "orientation_text": "vertical",
            "ratio": 0.3,
            "focused_pane": 0,
            "pane_count": 2,
            "can_split": true,
            "can_close_pane": true,
            "leaves": [
                {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 1.0, "h": 0.3, "focused": true,
                 "tab_id": "t-a", "title_text": "A", "mode_text": "terminal",
                 "tabs": [
                     {"id": "t-a", "title": "A", "mode_text": "terminal", "connected": true,
                      "active": true, "sync_role_text": "sync"}
                 ]},
                {"pane_id": 1, "x": 0.0, "y": 0.3, "w": 1.0, "h": 0.7, "focused": false,
                 "tab_id": "t-b", "title_text": "B", "mode_text": "terminal",
                 "tabs": [
                     {"id": "t-b", "title": "B", "mode_text": "terminal", "connected": true,
                      "active": true}
                 ]}
            ],
            "splitters": [
                {"split_id": 7, "vertical": false, "x": 0.0, "y": 0.3, "w": 1.0, "h": 0.005,
                 "parent_x": 0.0, "parent_y": 0.0, "parent_w": 1.0, "parent_h": 1.0,
                 "ratio": 0.3}
            ]
        }
    }))
    .expect("populated split layout decodes");
    let split = &populated.read_model().split;
    assert_eq!(split.splitters.len(), 1);
    let handle = &split.splitters[0];
    assert_eq!(handle.split_id, 7);
    assert!(!handle.vertical);
    assert_eq!((handle.y, handle.h), (0.3, 0.005));
    assert_eq!(
        (handle.parent_w, handle.parent_h, handle.ratio),
        (1.0, 1.0, 0.3)
    );
    assert_eq!(split.leaves[0].tabs[0].sync_role_text, "sync");
    assert!(split.leaves[1].tabs[0].active);
    assert_eq!(split.leaves[0].tabs[0].active, split.leaves[0].focused);

    // Present wrong-typed splitter / leaf-tab fields fail loudly.
    for bad in [
        json!({"workspace_split": {"splitters": {"split_id": 0}}}),
        json!({"workspace_split": {"splitters": [{"split_id": "0"}]}}),
        json!({"workspace_split": {"splitters": [{"vertical": "true"}]}}),
        json!({"workspace_split": {"leaves": [{"tabs": {"id": "t-a"}}]}}),
        json!({"workspace_split": {"leaves": [{"tabs": [{"active": "true"}]}]}}),
    ] {
        assert!(
            ShellProjection::from_value(bad.clone()).is_err(),
            "wrong-typed split payload must fail: {bad}"
        );
    }
}

#[test]
fn active_new_tab_projection_exposes_quick_connect_and_title_fallback() {
    // Same real Host projection, but focus the New Tab leaf instead: Host then
    // reports quick_connect_visible=true, the typed input, no focused terminal
    // (title fallback, viewport 0x0, no selection) and terminal tab state idle.
    let mut raw = sample_projection();
    raw["active_tab_id"] = json!(TAB_B);
    raw["active_tab_mode_text"] = json!("new");
    raw["tab_name_text"] = json!("New Tab");
    raw["tab_state_text"] = json!("idle");
    raw["tab_has_session"] = json!(false);
    raw["tabs"][0]["active"] = json!(false);
    raw["tabs"][1]["active"] = json!(true);
    raw["quick_connect_visible"] = json!(true);
    raw["quick_connect_input_text"] = json!("ssh me@host");
    raw["terminal_title_has_session"] = json!(false);
    raw["terminal_title_name_text"] = json!("");
    raw["terminal_body_kind_text"] = json!("ready");
    raw["terminal_viewport_columns"] = json!(0);
    raw["terminal_viewport_rows"] = json!(0);
    raw["terminal_selection_active"] = json!(false);
    raw["terminal_has_selection"] = json!(false);
    raw["terminal_input_activity"] = json!(false);
    raw["terminal_output_activity"] = json!(false);
    raw["workspace_split"]["focused_pane"] = json!(1);
    raw["workspace_split"]["leaves"][0]["focused"] = json!(false);
    raw["workspace_split"]["leaves"][1]["focused"] = json!(true);
    raw["workspace_split"]["leaves"][1]["quick_connect_input_text"] = json!("ssh me@host");

    let projection = ShellProjection::from_value(raw).expect("projection decodes");
    let model = projection.read_model();

    assert_eq!(model.active_tab_id, TAB_B);
    let active = model.active_tab.as_ref().expect("active tab");
    assert_eq!(active.id, TAB_B);
    assert!(active.is_quick_connect());
    assert_eq!(model.terminal_title, TERMINAL_TITLE_FALLBACK);
    assert_eq!(model.terminal_title, "gTerm terminal");
    assert!(model.quick_connect.visible);
    assert_eq!(model.quick_connect.input_text, "ssh me@host");
    assert_eq!(model.quick_connect.rows.len(), 2);
    assert_eq!(projection.terminal_viewport_columns, 0);
    assert_eq!(projection.terminal_viewport_rows, 0);
    assert!(!projection.terminal_selection_active);
    assert!(!projection.terminal_has_selection);
    assert!(!projection.terminal_input_activity);
    assert!(!projection.terminal_output_activity);
    let focused = model.split.focused_leaf.as_ref().expect("focused leaf");
    assert_eq!(focused.pane_id, 1);
    assert!(focused.is_new_tab());
    assert!(!focused.quick_connect);
    assert_eq!(focused.quick_connect_input_text, "ssh me@host");
    assert_eq!(model.split.focused_mode_text(), Some("new"));
}

#[test]
fn missing_fields_use_defaults_and_unknown_fields_are_ignored() {
    // Empty object: no tabs, default layout, no split, hidden quick connect.
    let projection = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(projection.tabs.is_empty());
    assert_eq!(projection.active_tab_id, "");
    assert!(projection.active_tab().is_none());
    assert!(projection.session_tree_rows.is_empty());
    // Tunnels defaults: no rows, empty summary kind; the Slint panel rule
    // treats an absent kind as the no-active-session copy.
    assert!(projection.tunnel_rows.is_empty());
    assert_eq!(projection.tunnels_summary_kind_text, "");
    assert_eq!(projection.tunnels_summary_rows_text, "");
    assert!(projection.tunnels().is_empty());
    assert!(!projection.tunnels().visible);
    assert!(projection.tunnels().shows_no_active_session());
    assert!(!projection.tunnels().shows_no_configured_tunnels());
    // App theme defaults: mode 0 (follow system), accent index 0, zero RGB.
    assert_eq!(projection.settings_appearance_mode_index, 0);
    assert_eq!(projection.settings_appearance_accent_index, 0);
    assert_eq!(
        projection.settings_appearance_active_accent_light,
        [0, 0, 0]
    );
    assert_eq!(projection.settings_appearance_active_accent_dark, [0, 0, 0]);
    assert!(projection
        .settings_appearance_accent_light_swatches
        .is_empty());
    assert!(projection
        .settings_appearance_accent_dark_swatches
        .is_empty());
    let default_theme = projection.app_theme();
    assert!(default_theme.follows_system());
    assert!(!default_theme.is_dark(false));
    assert!(default_theme.is_dark(true));
    assert_eq!(default_theme.accent_rgb(false), [0, 0, 0]);
    assert!(projection.quick_connect().rows.is_empty());
    assert!(!projection.quick_connect().visible);
    assert!(!projection.workspace_split.active);
    assert!(projection.workspace_split.leaves.is_empty());
    assert!(projection.workspace_split.splitters.is_empty());
    assert_eq!(projection.terminal_viewport_columns, 0);
    assert_eq!(projection.terminal_viewport_rows, 0);
    assert!(!projection.terminal_selection_active);
    assert!(!projection.terminal_has_selection);
    // Terminal data-flow defaults: both arrows are idle when the Host does not
    // report activity (or reports a non-terminal active tab).
    assert!(!projection.terminal_input_activity);
    assert!(!projection.terminal_output_activity);
    // Phase 6 Auth prompt defaults: hidden/idle. Missing fields take the wire
    // defaults (all bools false, numbers 0, strings empty, vecs empty); note
    // the real Host idle projection sends `has_usable_method: true` and
    // `selected_key_index: -1`, which are covered by the real-shape test.
    assert!(!projection.auth_prompt_visible);
    assert_eq!(projection.auth_prompt_host_text, "");
    assert_eq!(projection.auth_prompt_problem_text, "");
    assert!(!projection.auth_prompt_has_usable_method);
    assert_eq!(projection.auth_prompt_selected_method, 0);
    assert!(!projection.auth_prompt_password_visible);
    assert!(!projection.auth_prompt_publickey_visible);
    assert!(!projection.auth_prompt_keyboard_visible);
    assert!(!projection.auth_prompt_submit_enabled);
    assert_eq!(projection.auth_prompt_password_text, "");
    assert!(!projection.auth_prompt_remember_password);
    assert!(projection.auth_prompt_key_options.is_empty());
    assert_eq!(projection.auth_prompt_selected_key_index, 0);
    assert_eq!(projection.auth_prompt_selected_key_label, "");
    assert_eq!(projection.auth_prompt_passphrase_text, "");
    assert!(!projection.auth_prompt_use_agent);
    assert!(!projection.auth_prompt_publickey_submit_enabled);
    assert_eq!(projection.auth_prompt_challenge_name, "");
    assert_eq!(projection.auth_prompt_challenge_instruction, "");
    assert!(projection.auth_prompt_challenge_prompts.is_empty());
    assert_eq!(projection.auth_prompt_challenge_round, 0);
    assert_eq!(projection.auth_prompt_challenge_round_total, 0);
    assert!(!projection.auth_prompt_keyboard_final_round);
    assert!(!projection.auth_prompt_keyboard_submit_enabled);
    // Phase 6 Session Editor v1 defaults: closed, clean, nothing selected.
    assert!(!projection.editor_modal_visible);
    assert!(!projection.editor_discard_dialog_visible);
    assert!(!projection.editor_is_dirty);
    assert!(!projection.editor_target_editing);
    assert_eq!(projection.editor_target_session_id_text, "");
    assert_eq!(projection.editor_name_text, "");
    assert_eq!(projection.editor_host_text, "");
    assert_eq!(projection.editor_port_text, "");
    assert_eq!(projection.editor_username_text, "");
    assert_eq!(projection.editor_auth_method_text, "");
    assert_eq!(projection.editor_password_text, "");
    assert_eq!(projection.editor_passphrase_text, "");
    assert!(!projection.editor_has_stored_password);
    assert_eq!(projection.editor_selected_key_index, 0);
    assert!(projection.editor_key_options.is_empty());
    assert_eq!(projection.editor_section_text, "");
    assert!(!projection.editor_selected_key_missing);
    assert_eq!(projection.editor_legacy_key_path_text, "");
    assert!(!projection.editor_legacy_key_has_passphrase);
    assert_eq!(projection.editor_folder_label_text, "");
    assert_eq!(projection.editor_folder_id_text, "");
    assert!(!projection.editor_folder_known);
    // Phase 7 Find dialog defaults: empty query, nothing found, no across rows.
    // Note the Host always sends `-1` for "no selected across row"; an absent
    // field takes the wire default `0` (the real-shape test covers `-1`).
    assert_eq!(projection.terminal_search_query_text, "");
    assert!(!projection.terminal_search_case_sensitive);
    assert!(!projection.terminal_search_whole_word);
    assert!(!projection.terminal_search_regex);
    assert_eq!(projection.terminal_search_error_text, "");
    assert_eq!(projection.terminal_search_kind_text, "");
    assert_eq!(projection.terminal_search_match_count, 0);
    assert_eq!(projection.terminal_search_current_index, 0);
    assert!(!projection.terminal_search_across);
    assert!(projection.terminal_find_across_rows.is_empty());
    assert_eq!(projection.terminal_find_across_selected_index, 0);
    // Phase 7 N6 terminal logging defaults: closed dialog, no active log, no
    // menu actions enabled. All bools false (including `timestamps`; the Host
    // always sends `true` for that one, see the real-shape test).
    assert!(!projection.logging_active);
    assert_eq!(projection.logging_mode_text, "");
    assert_eq!(projection.logging_path_text, "");
    assert_eq!(projection.logging_file_name_text, "");
    assert!(!projection.terminal_logging_start_enabled);
    assert!(!projection.terminal_logging_stop_enabled);
    assert!(!projection.terminal_logging_open_file_enabled);
    assert!(!projection.terminal_logging_open_folder_enabled);
    assert!(!projection.logging_dialog_visible);
    assert_eq!(projection.logging_dialog_session_text, "");
    assert_eq!(projection.logging_dialog_directory_text, "");
    assert_eq!(projection.logging_dialog_file_name_text, "");
    assert_eq!(projection.logging_dialog_file_name_error_text, "");
    assert_eq!(projection.logging_dialog_path_error_text, "");
    assert!(!projection.logging_dialog_file_exists);
    assert!(!projection.logging_dialog_raw_format);
    assert!(!projection.logging_dialog_timestamps);
    assert!(!projection.logging_dialog_include_input);
    assert!(!projection.logging_dialog_input_confirmed);
    assert!(!projection.logging_dialog_overwrite_confirmed);
    // Nested wire rows default field-by-field too.
    assert_eq!(
        AuthKeyOption::default(),
        AuthKeyOption {
            id: String::new(),
            label: String::new(),
            detail: String::new(),
        }
    );
    assert_eq!(
        AuthPromptQuestion::default(),
        AuthPromptQuestion {
            text: String::new(),
            echo: false,
            answer: String::new(),
        }
    );
    assert_eq!(
        TerminalFindAcrossRow::default(),
        TerminalFindAcrossRow {
            tab_id: String::new(),
            title: String::new(),
            snippet: String::new(),
            match_count: 0,
        }
    );
    let model = projection.read_model();
    assert_eq!(model.window_title, "gTerm");
    assert_eq!(model.terminal_title, TERMINAL_TITLE_FALLBACK);
    assert_eq!(model.terminal_title, "gTerm terminal");
    assert_eq!(model.active_tab_id, "");
    assert!(model.active_tab.is_none());
    assert!(!model.split.is_split());
    assert!(model.split.focused_leaf.is_none());
    assert!(!model.panels.any_visible());
    assert!(!model.layout.left_open());
    assert!(!model.layout.right_open());
    assert!(!model.layout.bottom_open());
    assert_eq!(model.layout.sessions_frame.placement, "hidden");
    assert!(model.layout.stripe_buttons.is_empty());

    // A tiny hand-built subset is enough for the first shell; all other
    // projection fields (preferred, saves decode cost) may be absent.
    let tiny = json!({
        "tabs": [
            {"id": "tab-11111111", "title": "alpha", "connected": true, "state_text": "connected"},
            {"id": "tab-22222222", "title": "beta", "mode_text": "new", "active": true}
        ],
        "active_tab_id": "tab-11111111",
        "quick_connect_visible": false,
        "sessions_visible": true,
        "layout": {"left_effective_width_px": 100},
        "workspace_split": {"active": false},
        "future_top_level_field": 123
    });
    let projection = ShellProjection::from_value(tiny).expect("tiny projection decodes");
    let model = projection.read_model();
    assert_eq!(model.tabs.len(), 2);
    assert_eq!(model.tabs[0].title, "alpha");
    assert_eq!(model.tabs[0].state_text, "connected");
    assert!(!model.tabs[0].active);
    assert_eq!(model.tabs[1].mode_text, "new");
    assert_eq!(model.active_tab_id, "tab-11111111");
    assert_eq!(model.active_tab.map(|t| t.title), Some("alpha".to_owned()));
    assert!(!model.split.is_split());
    assert_eq!(model.split.pane_count, 0);
    // Rows are not synthesized from pane0/1 summary fields or tabs.
    assert!(model.split.leaves.is_empty());
    assert_eq!(model.layout.sessions_frame.placement, "hidden");

    // active_tab_id falls back to the tab flagged `active` when the id is
    // absent/stale, and vice versa when no tab is flagged.
    let by_flag = ShellProjection::from_value(json!({"tabs": [
        {"id": "tab-11111111", "title": "alpha"},
        {"id": "tab-22222222", "title": "beta", "active": true}
    ]}))
    .expect("by flag");
    assert_eq!(by_flag.read_model().active_tab_id, "tab-22222222");
    let by_id = ShellProjection::from_value(json!({"tabs": [
        {"id": "tab-11111111", "title": "alpha", "active": true},
        {"id": "tab-22222222", "title": "beta"}
    ], "active_tab_id": "tab-22222222"}))
    .expect("by id");
    assert_eq!(by_id.read_model().active_tab_id, "tab-22222222");
    assert_eq!(
        by_id.read_model().active_tab.map(|t| t.title),
        Some("beta".to_owned())
    );
}

#[test]
fn backward_compatible_projection_encodings() {
    // Older/simpler encodings still decode: a layout with only the fields the
    // first shell reads, and an empty tab list with active id pointing nowhere.
    let raw = json!({
        "tabs": [],
        "active_tab_id": "gone",
        "terminal_title_has_session": false,
        "terminal_title_name_text": "",
        "layout": {
            "left_effective_width_px": 0,
            "right_effective_width_px": 240,
            "bottom_effective_height_px": 0,
            "dock_toggle_visible": true
        }
    });
    let projection = ShellProjection::from_value(raw).expect("tolerant decode");
    let model = projection.read_model();
    assert!(model.active_tab.is_none());
    assert_eq!(model.active_tab_id, "gone");
    assert_eq!(model.terminal_title, "gTerm terminal");
    assert!(model.layout.right_open());
    assert!(!model.layout.left_open());
    assert_eq!(model.layout.sessions_frame.placement, "hidden");

    // Persisted legacy ids remain plain strings and compare like any other id.
    let legacy = ShellProjection::from_value(json!({
        "tabs": [{"id": "tab-new-1", "title": "legacy", "active": true, "mode_text": "new"}],
        "active_tab_id": "tab-new-1",
        "workspace_split": {
            "active": true,
            "pane_count": 1,
            "leaves": [{"pane_id": 0, "focused": true, "tab_id": "tab-new-1",
                        "mode_text": "new", "quick_connect": false}]
        }
    }))
    .expect("legacy ids decode");
    assert_eq!(legacy.tabs[0].id, "tab-new-1");
    assert_eq!(
        legacy.read_model().active_tab.map(|t| t.id),
        Some("tab-new-1".to_owned())
    );
    assert_eq!(legacy.workspace_split.leaves[0].tab_id, "tab-new-1");
}

#[test]
fn opaque_ids_are_json_strings_and_numeric_ids_are_rejected() {
    // c3cc6a8 opaque ids are strings like `tab-12345678`, never JSON numbers.
    let host_shaped = json!({
        "tabs": [{"id": "tab-12345678", "title": "opaque", "active": true}],
        "active_tab_id": "tab-12345678",
        "session_tree_rows": [
            {"kind": "folder", "depth": 0, "label": "Prod", "detail": "1",
             "id": "folder-12345678", "expanded": true, "selected": false, "icon_name": ""},
            {"kind": "session", "depth": 1, "label": "DB", "detail": "db.example.test",
             "id": "saved-session-87654321", "expanded": false, "selected": true,
             "icon_name": "terminal"}
        ],
        "workspace_split": {
            "active": true, "pane_count": 1, "pane0_tab_id": "tab-12345678",
            "leaves": [{"pane_id": 0, "focused": true, "tab_id": "tab-12345678",
                        "mode_text": "terminal", "quick_connect": false}]
        }
    });
    let projection = ShellProjection::from_value(host_shaped).expect("string ids decode");
    assert_eq!(projection.tabs[0].id, "tab-12345678");
    assert_eq!(projection.active_tab_id, "tab-12345678");
    assert_eq!(projection.session_tree_rows[0].id, "folder-12345678");
    assert_eq!(projection.session_tree_rows[1].id, "saved-session-87654321");
    assert_eq!(projection.workspace_split.leaves[0].tab_id, "tab-12345678");

    // The numeric payload is NOT coerced: if the Host ever switched these ids
    // to JSON numbers, decoding must fail loudly instead of mincing the id.
    let numeric_tab = json!({"tabs": [{"id": 12345678, "title": "numeric"}]});
    let error = ShellProjection::from_value(numeric_tab)
        .expect_err("numeric TabData.id must not decode into String");
    assert!(
        error.to_string().contains("invalid type: integer"),
        "unexpected error: {error}"
    );
    let numeric_active = json!({"tabs": [], "active_tab_id": 12345678});
    assert!(ShellProjection::from_value(numeric_active).is_err());
    let numeric_tree_id = json!({"session_tree_rows": [
        {"kind": "session", "id": 12345678}
    ]});
    assert!(ShellProjection::from_value(numeric_tree_id).is_err());
    let numeric_leaf_tab = json!({"workspace_split": {
        "leaves": [{"pane_id": 0, "tab_id": 12345678}]
    }});
    assert!(ShellProjection::from_value(numeric_leaf_tab).is_err());
}

#[test]
fn present_fields_with_wrong_json_types_error_instead_of_defaulting() {
    // `#[serde(default)]` only fills *missing* fields; a present field with the
    // wrong JSON type must fail, not silently become its default.
    let bad_payloads = [
        json!({"sessions_visible": "true"}),
        json!({"terminal_frame_id": "42"}),
        json!({"terminal_viewport_columns": "132"}),
        json!({"terminal_selection_active": 1}),
        json!({"layout": {"left_effective_width_px": "100"}}),
        json!({"layout": {"stripe_buttons": {}}}),
        json!({"tabs": {}}),
        json!({"workspace_split": {"ratio": "0.5"}}),
        json!({"quick_connect_rows": {"kind": "recent"}}),
        json!({"session_tree_rows": {"kind": "folder"}}),
        json!({"session_tree_rows": [{"depth": "0"}]}),
        // Tunnels: row list / row field / flag / status / id types are strict.
        json!({"tunnel_rows": {"id": "local-127-0-0-1-8080"}}),
        json!({"tunnel_rows": [{"can_start": "false"}]}),
        json!({"tunnel_rows": [{"id": 8080}]}),
        json!({"tunnel_rows": [{"kind_id": 1}]}),
        json!({"tunnels_summary_rows_text": ["local"]}),
        // App theme: indexes are ints, accent RGB is a 3-element u8 array.
        json!({"settings_appearance_mode_index": "dark"}),
        json!({"settings_appearance_accent_index": 1.5}),
        json!({"settings_appearance_active_accent_light": [0, 95]}),
        json!({"settings_appearance_active_accent_dark": "96,205,255"}),
        json!({"settings_appearance_accent_light_swatches": [[0, 0, 0], "bad"]}),
        json!({"settings_appearance_accent_dark_swatches": {"0": [0, 0, 0]}}),
        // Phase 3 shell v2 fields: strict bools / i32 counts / Strings /
        // Vec<String>, never silently coerced.
        json!({"has_active_session": "true"}),
        json!({"active_session_connected": 1}),
        json!({"has_saved_selection": "false"}),
        json!({"terminal_has_scrollback": "true"}),
        json!({"terminal_has_screen_content": 1}),
        json!({"tab_menu_close_others_enabled": "true"}),
        json!({"tab_menu_mode_text": 1}),
        json!({"tab_menu_split_enabled": "yes"}),
        json!({"tab_menu_receives_key_input_checked": "false"}),
        json!({"tab_menu_receive_key_input_reason_text": 1}),
        json!({"active_tab_can_switch_to_sftp": "true"}),
        json!({"input_sync_active": "false"}),
        json!({"input_sync_mode_text": true}),
        json!({"input_sync_target_count": "1"}),
        json!({"logging_active": "true"}),
        json!({"logging_file_name_text": 1}),
        json!({"close_window_confirm_visible": "true"}),
        json!({"close_window_confirm_active_count": "1"}),
        json!({"quit_confirm_details": "Disconnect 1 active SSH session(s)."}),
        json!({"quit_confirm_note_text": ["Port forwards stop."]}),
        json!({"session_search_text": ["prod"]}),
        json!({"saved_session_selection_id_text": 12345678}),
        // Phase 4 auth prompts: strict bools / Strings (never coerced).
        json!({"password_prompt_visible": "true"}),
        json!({"password_prompt_host_text": 2200}),
        json!({"host_key_prompt_visible": 1}),
        json!({"host_key_prompt_text": ["First-time host key for alice@example.com:2222."]}),
        json!({"host_key_prompt_target_text": 123}),
        json!({"host_key_prompt_known_hosts_path_text": ["known_hosts.toml"]}),
        json!({"host_key_prompt_algorithm_text": 1}),
        json!({"host_key_prompt_fingerprint_text": false}),
        json!({"host_key_prompt_expected_algorithm_text": 1}),
        json!({"host_key_prompt_expected_fingerprint_text": true}),
        json!({"host_key_prompt_mode_text": 0}),
        // Phase 4 Settings v1: general + appearance font row.
        json!({"settings_confirm_close_session": "true"}),
        json!({"settings_confirm_quit_app": 1}),
        json!({"settings_debug_logging_enabled": "false"}),
        json!({"settings_language_text": ["system"]}),
        json!({"settings_reduce_motion": "true"}),
        json!({"settings_appearance_visible": "true"}),
        json!({"settings_appearance_font_family_text": 1}),
        json!({"settings_appearance_font_options": "Consolas"}),
        json!({"settings_appearance_font_options": ["Consolas", 1]}),
        json!({"settings_appearance_font_index": "1"}),
        json!({"settings_appearance_font_size_text": 16}),
        json!({"settings_appearance_backup_font_text": false}),
        json!({"settings_appearance_status_text": ["saved"]}),
        json!({"settings_appearance_preview": "frame"}),
        json!({"settings_appearance_preview_background": "black"}),
        json!({"settings_appearance_preview_background": [1, 2]}),
        // Phase 4 Settings v1: terminal interaction + scrollback text.
        json!({"settings_terminal_middle_click_index": "0"}),
        json!({"settings_terminal_right_click_index": 1.5}),
        json!({"settings_terminal_multi_line_paste_index": "ask"}),
        json!({"settings_terminal_auto_copy": "false"}),
        json!({"settings_terminal_wide_line_mode_index": true}),
        json!({"settings_scrollback_lines_text": 10000}),
        json!({"settings_scrollback_max_cells_text": 2000000}),
        // Phase 4 Settings v1: SFTP defaults draft.
        json!({"settings_sftp_show_hidden": 1}),
        json!({"settings_sftp_conflict_index": "ask"}),
        json!({"settings_sftp_editor_options": "system-default"}),
        json!({"settings_sftp_editor_options": ["system-default", 1]}),
        json!({"settings_sftp_editor_index": "0"}),
        json!({"settings_sftp_editor_custom_visible": "false"}),
        json!({"settings_sftp_editor_path_text": 1}),
        json!({"settings_sftp_status_kind_text": 0}),
        json!({"settings_sftp_status_text": ["Defaults apply to new SFTP tabs."]}),
        // Phase 4 Settings v1: master password + security counts.
        json!({"settings_master_password_set": "true"}),
        json!({"settings_master_password_locked": 0}),
        json!({"settings_master_password_status_text": false}),
        json!({"settings_master_password_unlock_visible": "false"}),
        json!({"settings_master_password_unlock_error_text": 1}),
        json!({"settings_security_known_hosts_count": "1"}),
        json!({"settings_security_private_keys_count": 1.5}),
        json!({"settings_security_proxies_count": false}),
        // Phase 4 Settings v1: MCP.
        json!({"settings_resident_in_tray": "true"}),
        json!({"settings_mcp_enabled": "true"}),
        json!({"settings_mcp_port_text": 18765}),
        json!({"settings_mcp_listen_lan": "false"}),
        json!({"settings_mcp_api_key_text": 1}),
        json!({"settings_mcp_view_user_connections": 1}),
        json!({"settings_mcp_control_user_connections": "true"}),
        json!({"settings_mcp_auto_approve_control": 0}),
        json!({"settings_mcp_control_grant_minutes_text": 60}),
        json!({"settings_mcp_consent_timeout_secs_text": 60}),
        json!({"settings_mcp_consent_timeout_allow": "false"}),
        json!({"settings_mcp_status_text": ["disabled"]}),
        json!({"settings_mcp_boundaries_text": 1}),
        json!({"settings_mcp_host_config_text": {"mcpServers": {}}}),
        json!({"mcp_controlling": 1}),
        json!({"mcp_controlling_tab_id": 1}),
        json!({"mcp_consent_visible": "true"}),
        json!({"mcp_controlling_agent_name": 1}),
        json!({"mcp_controlling_agent_icon": false}),
        json!({"mcp_consent_agent_name": ["Agent"]}),
        json!({"mcp_consent_agent_icon": 2}),
        json!({"mcp_consent_target_title": true}),
        json!({"mcp_consent_target_detail": 3}),
        json!({"mcp_consent_kind": ["control"]}),
        json!({"mcp_control_grant_minutes": "60"}),
        json!({"mcp_consent_timeout_secs": "60"}),
        json!({"mcp_consent_timeout_allow": "false"}),
        // Phase 6 Auth multi-method prompt: strict bools / i32 / Strings /
        // Vec<AuthKeyOption> / Vec<AuthPromptQuestion>, never coerced.
        json!({"auth_prompt_visible": "true"}),
        json!({"auth_prompt_host_text": 2200}),
        json!({"auth_prompt_problem_text": ["denied"]}),
        json!({"auth_prompt_has_usable_method": 1}),
        json!({"auth_prompt_selected_method": "0"}),
        json!({"auth_prompt_password_visible": 1}),
        json!({"auth_prompt_publickey_visible": "false"}),
        json!({"auth_prompt_keyboard_visible": 0}),
        json!({"auth_prompt_submit_enabled": "true"}),
        json!({"auth_prompt_password_text": 123}),
        json!({"auth_prompt_remember_password": "true"}),
        json!({"auth_prompt_key_options": {"id": "key-1"}}),
        json!({"auth_prompt_key_options": [{"id": 1}]}),
        json!({"auth_prompt_key_options": [{"label": false}]}),
        json!({"auth_prompt_key_options": [{"detail": ["sha"]}]}),
        json!({"auth_prompt_selected_key_index": "0"}),
        json!({"auth_prompt_selected_key_label": 1}),
        json!({"auth_prompt_passphrase_text": false}),
        json!({"auth_prompt_use_agent": "true"}),
        json!({"auth_prompt_publickey_submit_enabled": 0}),
        json!({"auth_prompt_challenge_name": 1}),
        json!({"auth_prompt_challenge_instruction": ["code"]}),
        json!({"auth_prompt_challenge_prompts": {"text": "Code:"}}),
        json!({"auth_prompt_challenge_prompts": [{"text": 1}]}),
        json!({"auth_prompt_challenge_prompts": [{"echo": "false"}]}),
        json!({"auth_prompt_challenge_prompts": [{"answer": 123}]}),
        json!({"auth_prompt_challenge_round": "1"}),
        json!({"auth_prompt_challenge_round_total": "2"}),
        json!({"auth_prompt_keyboard_final_round": "true"}),
        json!({"auth_prompt_keyboard_submit_enabled": 1}),
        // Phase 6 Session Editor v1: strict bools / i32 / Strings /
        // Vec<AuthKeyOption>, never coerced.
        json!({"editor_modal_visible": "true"}),
        json!({"editor_discard_dialog_visible": 1}),
        json!({"editor_is_dirty": "false"}),
        json!({"editor_target_editing": 0}),
        json!({"editor_target_session_id_text": 12345678}),
        json!({"editor_name_text": ["Prod Web"]}),
        json!({"editor_host_text": false}),
        json!({"editor_port_text": 2222}),
        json!({"editor_username_text": 1}),
        json!({"editor_auth_method_text": ["private_key"]}),
        json!({"editor_password_text": 1}),
        json!({"editor_passphrase_text": false}),
        json!({"editor_has_stored_password": "true"}),
        json!({"editor_selected_key_index": "0"}),
        json!({"editor_key_options": {"id": "key-1"}}),
        json!({"editor_key_options": [{"id": 7}]}),
        json!({"editor_key_options": [{"label": 1}]}),
        json!({"editor_key_options": [{"detail": true}]}),
        json!({"editor_section_text": 1}),
        json!({"editor_selected_key_missing": "false"}),
        json!({"editor_legacy_key_path_text": 1}),
        json!({"editor_legacy_key_has_passphrase": "true"}),
        json!({"editor_folder_label_text": 1}),
        json!({"editor_folder_id_text": 1}),
        json!({"editor_folder_known": "true"}),
        // Phase 7 Find dialog: strict Strings / bools / i32 /
        // Vec<TerminalFindAcrossRow>, never coerced.
        json!({"terminal_search_query_text": 1}),
        json!({"terminal_search_query_text": ["error"]}),
        json!({"terminal_search_case_sensitive": "true"}),
        json!({"terminal_search_whole_word": 1}),
        json!({"terminal_search_regex": "false"}),
        json!({"terminal_search_error_text": ["Invalid regex"]}),
        json!({"terminal_search_kind_text": 0}),
        json!({"terminal_search_match_count": "3"}),
        json!({"terminal_search_match_count": 1.5}),
        json!({"terminal_search_current_index": true}),
        json!({"terminal_search_across": "true"}),
        json!({"terminal_find_across_rows": {"tab_id": TAB_A}}),
        json!({"terminal_find_across_rows": [{"tab_id": 12345678}]}),
        json!({"terminal_find_across_rows": [{"title": 1}]}),
        json!({"terminal_find_across_rows": [{"snippet": ["ERROR"]}]}),
        json!({"terminal_find_across_rows": [{"match_count": "3"}]}),
        json!({"terminal_find_across_selected_index": "1"}),
        // Phase 7 N6 terminal logging: strict Strings / bools, never coerced.
        json!({"logging_mode_text": 1}),
        json!({"logging_mode_text": ["manual"]}),
        json!({"logging_path_text": ["C:\\logs\\a.log"]}),
        json!({"terminal_logging_start_enabled": "true"}),
        json!({"terminal_logging_stop_enabled": 1}),
        json!({"terminal_logging_open_file_enabled": "false"}),
        json!({"terminal_logging_open_folder_enabled": 0}),
        json!({"logging_dialog_visible": "true"}),
        json!({"logging_dialog_session_text": 123}),
        json!({"logging_dialog_directory_text": ["C:\\logs"]}),
        json!({"logging_dialog_file_name_text": 1}),
        json!({"logging_dialog_file_name_error_text": ["Enter a file name."]}),
        json!({"logging_dialog_path_error_text": 1}),
        json!({"logging_dialog_file_exists": "true"}),
        json!({"logging_dialog_raw_format": "false"}),
        json!({"logging_dialog_timestamps": 0}),
        json!({"logging_dialog_include_input": "true"}),
        json!({"logging_dialog_input_confirmed": 1}),
        json!({"logging_dialog_overwrite_confirmed": "false"}),
        // Session Editor advanced (wave 2-B): strict Strings / bools / i32 /
        // f32-less nested rows, never coerced.
        json!({"editor_auth_test_kind_text": 1}),
        json!({"editor_auth_test_host_text": ["deploy@prod.example.test:2222"]}),
        json!({"editor_auth_test_backend_text": 1}),
        json!({"editor_auth_test_startup_text": ["Linux 6.8"]}),
        json!({"editor_auth_test_error_text": false}),
        json!({"editor_proxy_mode_text": 0}),
        json!({"editor_proxy_options": {"id": "proxy-12345678"}}),
        json!({"editor_proxy_options": [{"id": 1}]}),
        json!({"editor_proxy_options": [{"label": false}]}),
        json!({"editor_proxy_options": [{"detail": ["SOCKS5"]}]}),
        json!({"editor_selected_proxy_index": "0"}),
        json!({"editor_proxy_selected_detail_text": 1}),
        json!({"editor_proxy_legacy_text": ["type=socks5"]}),
        json!({"editor_proxy_selected_missing": "false"}),
        json!({"editor_tunnel_summary_kind_text": 1}),
        json!({"editor_tunnel_summary_rows_text": ["local 127.0.0.1:8080 -> 10.0.0.5:80"]}),
        json!({"editor_tunnel_summary_count": "2"}),
        json!({"editor_appearance_fields": {"key": "appearance.color_scheme"}}),
        json!({"editor_appearance_fields": [{"key": 1}]}),
        json!({"editor_appearance_fields": [{"label": 1}]}),
        json!({"editor_appearance_fields": [{"hint": 1}]}),
        json!({"editor_appearance_fields": [{"kind": ["choice"]}]}),
        json!({"editor_appearance_fields": [{"state": 0}]}),
        json!({"editor_appearance_fields": [{"value": false}]}),
        json!({"editor_appearance_fields": [{"source_kind": 1}]}),
        json!({"editor_appearance_fields": [{"source_param": 1}]}),
        json!({"editor_appearance_fields": [{"options": "gTerm Default"}]}),
        json!({"editor_appearance_fields": [{"options": ["gTerm Default", 1]}]}),
        json!({"editor_appearance_fields": [{"selected": "0"}]}),
        json!({"editor_appearance_fields": [{"swatches": {"0": [0, 0, 0]}}]}),
        json!({"editor_appearance_fields": [{"swatches": [[0, 0, 0], "bad"]}]}),
        json!({"editor_appearance_fields": [{"swatches": [[0, 95]]}]}),
        json!({"editor_terminal_fields": {"key": "terminal.scrollback_lines"}}),
        json!({"editor_terminal_fields": [{"key": 1}]}),
        json!({"editor_tunnel_kind_text": 1}),
        json!({"editor_tunnel_bind_host_text": 2}),
        json!({"editor_tunnel_bind_port_text": 2}),
        json!({"editor_tunnel_target_host_text": false}),
        json!({"editor_tunnel_target_port_text": 22}),
        json!({"editor_icon_index": "0"}),
        json!({"editor_icon_custom_text": 1}),
        json!({"editor_notes_text": ["note"]}),
        json!({"editor_inherit_auth": "true"}),
        json!({"editor_inherit_login_script": 0}),
        json!({"editor_inherit_proxy": "false"}),
        json!({"editor_inherit_tunnels": 1}),
        json!({"editor_inherit_terminal_style": "true"}),
        json!({"editor_inherit_sources": {"kind": "global"}}),
        json!({"editor_inherit_sources": [{"kind": 1}]}),
        json!({"editor_inherit_sources": [{"param": ["Ops"]}]}),
        json!({"editor_parent_auth_summary_text": 1}),
        json!({"editor_parent_proxy_summary_text": ["SOCKS5"]}),
        json!({"editor_parent_terminal_style_text": 1}),
        json!({"editor_parent_login_step_count": "2"}),
        json!({"editor_parent_tunnel_count": "1"}),
        json!({"editor_login_steps": {"kind": "wait"}}),
        json!({"editor_login_steps": [{"kind": 1}]}),
        json!({"editor_login_steps": [{"name": 1}]}),
        json!({"editor_login_steps": [{"detail": ["500 ms"]}]}),
        json!({"editor_selected_login_step": "0"}),
        json!({"editor_login_step_dialog_visible": "true"}),
        json!({"editor_login_step_is_edit": 0}),
        json!({"editor_login_step_kind_text": 1}),
        json!({"editor_login_step_name_text": 1}),
        json!({"editor_login_step_keys_text": 1}),
        json!({"editor_login_step_tokens": "false"}),
        json!({"editor_login_step_millis_text": 500}),
        json!({"editor_tunnels": {"kind": "local"}}),
        json!({"editor_tunnels": [{"kind": 1}]}),
        json!({"editor_tunnels": [{"name": 1}]}),
        json!({"editor_tunnels": [{"route": 1}]}),
        json!({"editor_selected_tunnel": "0"}),
        json!({"editor_tunnel_dialog_visible": 1}),
        json!({"editor_tunnel_is_edit": "true"}),
        json!({"editor_tunnel_name_text": 1}),
        json!({"editor_tunnel_dialog_kind_text": 1}),
        json!({"editor_tunnel_dialog_bind_host_text": 1}),
        json!({"editor_tunnel_dialog_bind_port_text": 8080}),
        json!({"editor_tunnel_dialog_target_host_text": 1}),
        json!({"editor_tunnel_dialog_target_port_text": 80}),
        json!({"editor_tunnel_enabled": "true"}),
        json!({"editor_scheme_options": "gTerm Default"}),
        json!({"editor_scheme_options": ["gTerm Default", 1]}),
        json!({"editor_scheme_index": "0"}),
        json!({"editor_proxy_option_labels": "no-proxy"}),
        json!({"editor_proxy_option_labels": ["no-proxy", 1]}),
        json!({"editor_proxy_option_index": "0"}),
        // SFTP workspace: strict Strings / bools / i32 / f32 / rows / crumbs.
        json!({"sftp_available": "true"}),
        json!({"sftp_path_text": 1}),
        json!({"sftp_column_ratio": "0.42"}),
        json!({"sftp_listing_kind_text": 1}),
        json!({"sftp_listing_rows_text": 1}),
        json!({"sftp_listing_session_key_text": 1}),
        json!({"sftp_listing_path_text": 1}),
        json!({"sftp_listing_error_text": ["permission denied"]}),
        json!({"sftp_local_path_text": 1}),
        json!({"sftp_remote_target_text": 1}),
        json!({"sftp_secondary_target_text": 1}),
        json!({"sftp_permissions_text": 1}),
        json!({"sftp_session_status_kind_text": 1}),
        json!({"sftp_session_status_reason_text": 1}),
        json!({"sftp_session_status_detail_text": 1}),
        json!({"sftp_session_status_session_key_text": 1}),
        json!({"sftp_remote_edit_remote_path_text": 1}),
        json!({"sftp_remote_edit_local_path_text": 1}),
        json!({"sftp_rows": {"name": "a.txt"}}),
        json!({"sftp_rows": [{"name": 1}]}),
        json!({"sftp_rows": [{"path_text": 1}]}),
        json!({"sftp_rows": [{"kind_text": 1}]}),
        json!({"sftp_rows": [{"size_text": 1}]}),
        json!({"sftp_rows": [{"modified_text": 1}]}),
        json!({"sftp_rows": [{"permissions_text": 1}]}),
        json!({"sftp_rows": [{"is_dir": "true"}]}),
        json!({"sftp_rows": [{"is_symlink": "false"}]}),
        json!({"sftp_rows": [{"is_parent": 0}]}),
        json!({"sftp_rows": [{"selected": "true"}]}),
        json!({"sftp_rows": [{"name_head": 1}]}),
        json!({"sftp_rows": [{"name_tail": 1}]}),
        json!({"sftp_crumbs": {"label": "/"}}),
        json!({"sftp_crumbs": [{"label": 1}]}),
        json!({"sftp_crumbs": [{"path": 1}]}),
        json!({"sftp_selected_index": "0"}),
        json!({"sftp_sort_column_text": 1}),
        json!({"sftp_sort_ascending": "true"}),
        json!({"sftp_show_hidden": "false"}),
        json!({"sftp_item_summary_text": 1}),
        json!({"sftp_item_count": "2"}),
        json!({"sftp_dir_count": "1"}),
        json!({"sftp_empty_text": 1}),
        json!({"sftp_selected_name_text": 1}),
        json!({"sftp_selected_path_text": 1}),
        json!({"sftp_selected_permissions_text": 1}),
        json!({"sftp_remote_edit_active": "false"}),
        json!({"sftp_remote_edit_loading": 1}),
        json!({"sftp_remote_edit_loading_text": 1}),
        json!({"sftp_spinner_phase": "0"}),
        json!({"sftp_selection_key_text": 1}),
        json!({"sftp_selected_count": "1"}),
        json!({"sftp_menu_target_kind_text": 1}),
        json!({"sftp_selection_single_file": "true"}),
        // Local pane + transfers + conflict/properties/chmod + clipboard.
        json!({"local_path_text": 1}),
        json!({"local_rows": {"name": "a.txt"}}),
        json!({"local_rows": [{"name": 1}]}),
        json!({"local_rows": [{"is_dir": "true"}]}),
        json!({"local_crumbs": {"label": "C:"}}),
        json!({"local_crumbs": [{"path": 1}]}),
        json!({"local_path_separator": 1}),
        json!({"local_sort_column_text": 1}),
        json!({"local_sort_ascending": "true"}),
        json!({"local_show_hidden": "false"}),
        json!({"local_item_count": "1"}),
        json!({"local_dir_count": "0"}),
        json!({"local_empty_text": 1}),
        json!({"local_error_text": ["failed"]}),
        json!({"local_error_kind_text": 1}),
        json!({"local_error_retryable": "true"}),
        json!({"local_selected_count": "1"}),
        json!({"local_collapsed": "false"}),
        json!({"local_selected_name_text": 1}),
        json!({"local_selection_key_text": 1}),
        json!({"transfer_rows": {"id": "transfer-1"}}),
        json!({"transfer_rows": [{"id": 1}]}),
        json!({"transfer_rows": [{"direction_id": 1}]}),
        json!({"transfer_rows": [{"direction_text": 1}]}),
        json!({"transfer_rows": [{"file_name_text": 1}]}),
        json!({"transfer_rows": [{"source_text": 1}]}),
        json!({"transfer_rows": [{"destination_text": 1}]}),
        json!({"transfer_rows": [{"status_id": 1}]}),
        json!({"transfer_rows": [{"status_text": 1}]}),
        json!({"transfer_rows": [{"progress_text": 1}]}),
        json!({"transfer_rows": [{"progress_percent": "50"}]}),
        json!({"transfer_rows": [{"error_text": 1}]}),
        json!({"transfer_rows": [{"retry_count": "0"}]}),
        json!({"transfer_rows": [{"max_retries": "3"}]}),
        json!({"transfer_rows": [{"can_pause": "true"}]}),
        json!({"transfer_rows": [{"can_resume": 1}]}),
        json!({"transfer_rows": [{"can_retry": "false"}]}),
        json!({"transfer_rows": [{"can_cancel": 0}]}),
        json!({"transfer_rows": [{"can_remove": "true"}]}),
        json!({"transfer_rows": [{"is_active": 1}]}),
        json!({"transfer_rows": [{"is_failed": "false"}]}),
        json!({"transfer_rows": [{"is_completed": 0}]}),
        json!({"transfer_drawer_expanded": "true"}),
        json!({"transfer_total_count": "1"}),
        json!({"transfer_active_count": "0"}),
        json!({"transfer_paused_count": "0"}),
        json!({"transfer_failed_count": "0"}),
        json!({"transfer_completed_count": "1"}),
        json!({"transfer_retryable_count": "0"}),
        json!({"transfer_queue_empty": "false"}),
        json!({"transfer_queue_rows_text": ["transfer-1 upload"]}),
        json!({"sftp_conflict_visible": "true"}),
        json!({"sftp_conflict_source_text": 1}),
        json!({"sftp_conflict_destination_text": 1}),
        json!({"sftp_conflict_count": "1"}),
        json!({"sftp_conflict_paths_text": ["/srv/a.txt"]}),
        json!({"sftp_properties_visible": "true"}),
        json!({"sftp_properties_name_text": 1}),
        json!({"sftp_properties_path_text": 1}),
        json!({"sftp_properties_kind_text": 1}),
        json!({"sftp_properties_size_text": 1}),
        json!({"sftp_properties_modified_text": 1}),
        json!({"sftp_properties_permissions_text": 1}),
        json!({"sftp_chmod_visible": "true"}),
        json!({"sftp_chmod_path_text": 1}),
        json!({"sftp_chmod_mode_text": 755}),
        json!({"sftp_chmod_error_text": 1}),
        json!({"clipboard_side_text": 1}),
        json!({"clipboard_count": "1"}),
        json!({"clipboard_cut": "true"}),
        // Settings: debug log directory path.
        json!({"settings_debug_log_dir_text": ["C:\\Users\\me\\.yshell\\logs"]}),
        // Phase 12: master-password sub-dialog fields (`settings_master_password_dialog_*`).
        json!({"settings_master_password_dialog_visible": "true"}),
        json!({"settings_master_password_dialog_kind_text": 1}),
        json!({"settings_master_password_dialog_error_text": false}),
        json!({"settings_master_password_dialog_current_visible": 1}),
        json!({"settings_master_password_dialog_new_visible": "false"}),
        // Phase 12: Folder Editor flat fields + tri-state row slices.
        json!({"folder_editor_visible": "true"}),
        json!({"folder_editor_name_text": 1}),
        json!({"folder_editor_path_text": ["Ops"]}),
        json!({"folder_editor_status_text": 1}),
        json!({"folder_editor_status_kind_text": 1}),
        json!({"folder_editor_status_param_1_text": 1}),
        json!({"folder_editor_status_param_2_text": 1}),
        json!({"folder_editor_appearance_fields": {"key": "appearance.color_scheme"}}),
        json!({"folder_editor_terminal_fields": {"key": "terminal.scrollback_lines"}}),
        json!({"folder_editor_logging_fields": {"key": "logging.format"}}),
        json!({"folder_editor_appearance_fields": [{"key": 1}]}),
        json!({"folder_editor_appearance_fields": [{"swatches": [[0, 95]]}]}),
        json!({"folder_editor_terminal_fields": [{"selected": "0"}]}),
        json!({"folder_editor_logging_fields": [{"options": ["raw", 1]}]}),
        json!({"folder_editor_logging_fields": [{"state": 0}]}),
        json!({"folder_editor_logging_fields": [{"value": false}]}),
        // Phase 13: Known Hosts manager + Add / Import / Export dialog fields.
        json!({"host_keys_modal_visible": "true"}),
        json!({"host_keys_groups": {"host": "example.test"}}),
        json!({"host_keys_groups": [{"host": 1}]}),
        json!({"host_keys_groups": [{"port": "22"}]}),
        json!({"host_keys_groups": [{"port": 70000}]}),
        json!({"host_keys_groups": [{"port": -1}]}),
        json!({"host_keys_groups": [{"entries": {"algorithm": "ssh-ed25519"}}]}),
        json!({"host_keys_groups": [{"entries": [{"algorithm": 1}]}]}),
        json!({"host_keys_groups": [{"entries": [{"fingerprint": false}]}]}),
        json!({"host_keys_groups": [{"entries": [{"key_line": ["ssh-ed25519 AAAA"]}]}]}),
        json!({"host_keys_selected_group": "0"}),
        json!({"host_keys_selected_entry": false}),
        json!({"host_keys_key_count": "1"}),
        json!({"host_keys_details_text": 1}),
        json!({"host_keys_detail_host_text": 1}),
        json!({"host_keys_detail_port_text": 22}),
        json!({"host_keys_detail_algorithm_text": false}),
        json!({"host_keys_detail_fingerprint_text": 1}),
        json!({"host_keys_detail_path_text": ["C:/known_hosts.toml"]}),
        json!({"host_keys_path_text": 1}),
        json!({"host_keys_status_text": 1}),
        json!({"host_keys_status_kind_text": false}),
        json!({"host_keys_status_param_1_text": 1}),
        json!({"host_keys_status_param_2_text": []}),
        json!({"host_keys_import_visible": "false"}),
        json!({"host_keys_import_text": 1}),
        json!({"hosts_add_visible": "true"}),
        json!({"hosts_add_text": 1}),
        json!({"hosts_add_error_text": false}),
        json!({"hosts_add_edit_mode": 1}),
        json!({"hosts_import_path_text": 1}),
        json!({"hosts_import_error_text": false}),
        json!({"hosts_export_visible": "true"}),
        json!({"hosts_export_path_text": 1}),
        json!({"hosts_export_error_text": false}),
        // Phase 14: Proxies manager (`proxies_*`) + ProxyRowData rows.
        json!({"proxies_modal_visible": "true"}),
        json!({"proxies_editor_visible": 1}),
        json!({"proxies_editor_error_text": 1}),
        json!({"proxies_editor_session_seq": "7"}),
        json!({"proxies_rows": {"id": "proxy-12345678"}}),
        json!({"proxies_rows": [{"id": 1}]}),
        json!({"proxies_rows": [{"id": null}]}),
        json!({"proxies_rows": [{"name": false}]}),
        json!({"proxies_rows": [{"protocol": 1}]}),
        json!({"proxies_rows": [{"address": ["proxy.example.test:1080"]}]}),
        json!({"proxies_rows": [{"username": 1}]}),
        json!({"proxies_rows": [{"password_stored": "true"}]}),
        json!({"proxies_rows": [{"dns_by_proxy": "false"}]}),
        json!({"proxies_rows": [{"used_by": 1}]}),
        json!({"proxies_rows": [{"selected": 1}]}),
        json!({"proxies_selected_index": "0"}),
        json!({"proxies_summary_text": 1}),
        json!({"proxies_status_text": false}),
        json!({"proxies_status_kind_text": 1}),
        json!({"proxies_status_param_1_text": 1}),
        json!({"proxies_status_param_2_text": false}),
        json!({"proxies_test_result_text": 1}),
        json!({"proxies_remove_confirm_visible": "true"}),
        json!({"proxies_remove_blocked": 1}),
        json!({"proxies_referencing_text": 1}),
        json!({"proxies_editor_is_new": "false"}),
        json!({"proxies_editor_id_text": 1}),
        json!({"proxies_editor_name_text": 1}),
        json!({"proxies_editor_protocol_index": "2"}),
        json!({"proxies_editor_host_text": 1}),
        json!({"proxies_editor_port_text": 1080}),
        json!({"proxies_editor_username_text": 1}),
        json!({"proxies_editor_password_text": 1}),
        json!({"proxies_editor_dns_by_proxy": "true"}),
        json!({"proxies_editor_password_stored": 1}),
        json!({"proxies_editor_save_enabled": "true"}),
        json!({"proxies_test_in_flight": 1}),
        // Phase 14: Terminal Styles manager (`theme_manager_*`) + rows.
        json!({"theme_manager_visible": "true"}),
        json!({"theme_manager_rows": {"id": "dracula"}}),
        json!({"theme_manager_rows": [{"id": 1}]}),
        json!({"theme_manager_rows": [{"name": 1}]}),
        json!({"theme_manager_rows": [{"swatches": "000000"}]}),
        json!({"theme_manager_rows": [{"swatches": [[0, 0, 0], "bad"]}]}),
        json!({"theme_manager_rows": [{"swatches": [[0, 95]]}]}),
        json!({"theme_manager_rows": [{"swatches": [[0, 0, 256]]}]}),
        json!({"theme_manager_rows": [{"swatches": [["#282a36"]]}]}),
        json!({"theme_manager_rows": [{"builtin": "true"}]}),
        json!({"theme_manager_rows": [{"selected": 1}]}),
        json!({"theme_manager_rows": [{"current": "false"}]}),
        json!({"theme_manager_selected_index": "0"}),
        json!({"theme_manager_default_name_text": 1}),
        json!({"theme_manager_selected_is_default": "true"}),
        json!({"theme_manager_builtin_count": "3"}),
        json!({"theme_manager_user_count": 1.5}),
        // Preview: Option<ThemePreviewFrame>, never a string / number / bool,
        // and present frame fields are strict u32 / Vec<u8> (the Host's unknown
        // `surface_background` object is ignored, not rejected).
        json!({"theme_manager_preview": "frame"}),
        json!({"theme_manager_preview": 7}),
        json!({"theme_manager_preview": true}),
        json!({"theme_manager_preview": {"width": "738"}}),
        json!({"theme_manager_preview": {"height": -1}}),
        json!({"theme_manager_preview": {"cell_width": "8"}}),
        json!({"theme_manager_preview": {"cell_height": 1.5}}),
        json!({"theme_manager_preview": {"rgba": "!!!"}}),
        json!({"theme_manager_preview": {"rgba": [256]}}),
        json!({"theme_manager_preview": {"rgba": [-1]}}),
        json!({"theme_manager_preview_background": "12,14,20"}),
        json!({"theme_manager_preview_background": [0, 95]}),
        json!({"theme_manager_preview_background": [0, 0, 0, 0]}),
        json!({"theme_manager_preview_background": [0, 0, 256]}),
        json!({"theme_manager_remove_confirm_visible": "true"}),
        json!({"theme_manager_remove_name_text": 1}),
        json!({"theme_manager_remove_reference_count": "2"}),
        // Phase 14: Terminal Styles editor (`theme_editor_*`).
        json!({"theme_editor_open": "true"}),
        json!({"theme_editor_builtin": 1}),
        json!({"theme_editor_id": 1}),
        json!({"theme_editor_name": 1}),
        json!({"theme_editor_foreground": 1}),
        json!({"theme_editor_background": 1}),
        json!({"theme_editor_cursor": 1}),
        json!({"theme_editor_selection": 1}),
        json!({"theme_editor_ansi": "#ff5555"}),
        json!({"theme_editor_ansi": [1]}),
        json!({"theme_editor_ansi": ["#ff5555", 1]}),
        // Phase 15: Private Keys manager (`private_keys_*`) + rows.
        json!({"private_keys_modal_visible": "true"}),
        json!({"private_keys_rows": {"id": "key-12345678"}}),
        json!({"private_keys_rows": [{"id": 1}]}),
        json!({"private_keys_rows": [{"label": 1}]}),
        json!({"private_keys_rows": [{"algorithm": false}]}),
        json!({"private_keys_rows": [{"fingerprint": ["SHA256:abc"]}]}),
        json!({"private_keys_rows": [{"passphrase_stored": "true"}]}),
        json!({"private_keys_rows": [{"material_present": 1}]}),
        json!({"private_keys_rows": [{"used_by": ["web-01"]}]}),
        json!({"private_keys_rows": [{"selected": "false"}]}),
        json!({"private_keys_selected_index": "-1"}),
        json!({"private_keys_selected_index": 1.5}),
        json!({"private_keys_summary_text": 1}),
        json!({"private_keys_details_text": ["Label: legacy-rsa"]}),
        json!({"private_keys_public_key_text": 1}),
        json!({"private_keys_test_result_text": false}),
        json!({"private_keys_status_text": ["Ready"]}),
        json!({"private_keys_status_kind_text": 1}),
        json!({"private_keys_status_param_1_text": 1}),
        json!({"private_keys_status_param_2_text": false}),
        json!({"private_keys_remove_confirm_visible": "true"}),
        json!({"private_keys_deploy_confirm_visible": 1}),
        json!({"private_keys_deploy_command_text": ["ssh web-01"]}),
        json!({"private_keys_deploy_summary_text": 1}),
        json!({"private_keys_remove_warning_text": true}),
        json!({"private_keys_import_label_text": 1}),
        json!({"private_keys_import_path_text": ["C:\\key"]}),
        json!({"private_keys_import_passphrase_text": 1}),
        json!({"private_keys_remember_import_passphrase": "true"}),
        json!({"private_keys_import_enabled": 1}),
        json!({"private_keys_passphrase_text": false}),
        json!({"private_keys_passphrase_stored": "true"}),
        json!({"private_keys_passphrase_manage_enabled": 0}),
        // Phase 15: Private Keys Generate sub-dialog (`keys_generate_*`).
        json!({"keys_generate_visible": "true"}),
        json!({"keys_generate_result_visible": 1}),
        json!({"keys_generate_algorithm_index": "0"}),
        json!({"keys_generate_algorithm_index": 1.5}),
        json!({"keys_generate_algorithm_options": "ED25519"}),
        json!({"keys_generate_algorithm_options": ["ED25519", 1]}),
        json!({"keys_generate_label_text": 1}),
        json!({"keys_generate_comment_text": false}),
        json!({"keys_generate_passphrase_text": 1}),
        json!({"keys_generate_confirm_text": 1}),
        json!({"keys_generate_error_text": ["Label is required."]}),
        json!({"keys_generate_public_key_text": 1}),
        json!({"keys_generate_fingerprint_text": true}),
        json!({"keys_generate_result_label_text": 1}),
        // Phase 15: Private Keys Import sub-dialog (`keys_import_*`).
        json!({"keys_import_visible": "true"}),
        json!({"keys_import_tab": "1"}),
        json!({"keys_import_tab": 1.5}),
        json!({"keys_import_paste_text": 1}),
        json!({"keys_import_error_text": ["Passphrase is required."]}),
        // Phase 15: Private Keys Export sub-dialog (`keys_export_*`).
        json!({"keys_export_visible": "true"}),
        json!({"keys_export_path_text": 1}),
        json!({"keys_export_public_key_text": false}),
        json!({"keys_export_error_text": 1}),
        // Phase 15: Private Keys Deploy sub-dialog (`keys_deploy_*`).
        json!({"keys_deploy_target_options": "web-01"}),
        json!({"keys_deploy_target_options": ["web-01", 1]}),
        json!({"keys_deploy_target_index": "0"}),
        json!({"keys_deploy_target_index": 1.5}),
        json!({"keys_deploy_key_label_text": 1}),
        json!({"keys_deploy_error_text": ["Open a session first."]}),
        // Phase 16: Sync Input (`terminal_sync_*` flags + input-sync source /
        // notice fields). Bools, Strings and i32 are never coerced.
        json!({"terminal_sync_all_enabled": "true"}),
        json!({"terminal_sync_all_enabled": 1}),
        json!({"terminal_sync_visible_enabled": "false"}),
        json!({"terminal_sync_stop_enabled": "true"}),
        json!({"terminal_sync_stop_enabled": 0}),
        json!({"input_sync_source_name_text": 1}),
        json!({"input_sync_source_name_text": ["Session 1"]}),
        json!({"input_sync_notice_kind_text": true}),
        json!({"input_sync_notice_param_text": ["Ctrl+C"]}),
    ];
    for payload in bad_payloads {
        let result = ShellProjection::from_value(payload.clone());
        assert!(
            result.is_err(),
            "wrong-typed present field silently decoded: {payload}"
        );
    }
}

#[test]
fn dock_visibility_lookup_uses_real_host_panel_ids() {
    // DockVisibility::get must map what Host puts in StripeButtonData.panel_id
    // (PanelId::as_str): sessions / sftp / transfers / tunnels / quick_commands.
    let visibility = DockVisibility {
        sessions: false,
        sftp: true,
        tunnels: false,
        commands: true,
        local: false,
        transfers: true,
        plugins: true,
    };
    assert_eq!(visibility.get("sessions"), Some(false));
    assert_eq!(visibility.get("sftp"), Some(true));
    assert_eq!(visibility.get("transfers"), Some(true));
    assert_eq!(visibility.get("tunnels"), Some(false));
    // Real Host id for Quick Commands:
    assert_eq!(visibility.get("quick_commands"), Some(true));
    // Legacy wire alias (matches the AppProjection field name `commands_visible`):
    assert_eq!(visibility.get("commands"), Some(true));
    assert_eq!(visibility.get("local"), Some(false));
    assert_eq!(visibility.get("plugins"), Some(true));
    assert_eq!(visibility.get("bogus"), None);
    assert!(visibility.any_visible());

    // Only the dockable panels get stripe buttons; `local` is fused into SFTP
    // and is never active on the current Host.
    assert_eq!(visibility.get("local"), Some(false));
    let empty = DockVisibility::default();
    assert!(!empty.any_visible());
    assert_eq!(empty.get("quick_commands"), Some(false));
    assert_eq!(empty.get("commands"), Some(false));
    assert_eq!(empty.get("plugins"), Some(false));
}

#[test]
fn session_tree_rows_decode_flat_host_rows() {
    // Host `SessionTreeRow`: flattened in display order, no parent field.
    let rows = vec![
        SessionTreeRow {
            kind: "folder".to_owned(),
            depth: 0,
            label: "Saved Sessions".to_owned(),
            detail: "1".to_owned(),
            id: "saved-sessions".to_owned(),
            expanded: true,
            selected: false,
            icon_name: String::new(),
            session_type: String::new(),
        },
        SessionTreeRow {
            kind: "session".to_owned(),
            depth: 1,
            label: "Prod DB".to_owned(),
            detail: "ops@db.example.test".to_owned(),
            id: "saved-session-12345678".to_owned(),
            expanded: false,
            selected: true,
            icon_name: "globe".to_owned(),
            session_type: "ssh".to_owned(),
        },
    ];
    let projection = ShellProjection::from_value(json!({
        "session_tree_rows": serde_json::to_value(&rows).expect("rows serialize")
    }))
    .expect("tree rows decode");
    assert_eq!(projection.session_tree_rows, rows);

    // Session rows ignore the `expanded` flag; folder rows carry the count in
    // `detail`; a collapsed folder simply has no emitted child rows.
    let collapsed = ShellProjection::from_value(json!({
        "session_tree_rows": [
            {"kind": "folder", "depth": 0, "label": "Saved Sessions", "detail": "2",
             "id": "saved-sessions", "expanded": false, "selected": true, "icon_name": ""}
        ]
    }))
    .expect("collapsed tree decodes");
    assert_eq!(collapsed.session_tree_rows.len(), 1);
    assert!(!collapsed.session_tree_rows[0].expanded);
    assert!(collapsed.session_tree_rows[0].selected);
    assert!(collapsed.session_tree_rows[0].icon_name.is_empty());

    // Row order is the display order (indent is driven by `depth`).
    assert!(rows[0].depth == 0 && rows[1].depth == 1);
    assert_eq!(rows[0].kind, "folder");
    assert_eq!(rows[1].kind, "session");
}

#[test]
fn tunnel_rows_decode_real_host_shape_and_cover_empty_and_control_states() {
    // Full real Host shape: local / remote / dynamic rows, the current runtime
    // always reports idle + disabled actions. Unknown extra row fields are
    // ignored; `summary_rows_text` is raw Host text (one line per tunnel).
    let sample = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    let view = sample.tunnels();
    assert_eq!(view, sample.read_model().tunnels);
    assert_eq!(view.summary_kind_text, TUNNELS_SUMMARY_KIND_ROWS);
    assert_eq!(view.rows.len(), 3);
    assert!(view.rows.iter().all(|row| row.is_idle()));
    assert!(view
        .rows
        .iter()
        .all(|row| !row.is_active() && !row.is_error()));
    assert!(view
        .rows
        .iter()
        .all(|row| !row.can_start && !row.can_stop && row.status_text == "Idle"));
    assert_eq!(
        view.rows
            .iter()
            .map(|row| (row.kind_id.as_str(), row.kind_text.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("local", "Local"),
            ("remote", "Remote"),
            ("dynamic", "Dynamic")
        ]
    );
    // The summary text is the Host's first-four-lines text, not derived from
    // `tunnel_rows` by the wire; the two formats differ on purpose.
    assert_eq!(
        view.rows[0].summary_text,
        "127.0.0.1:8080 → db.internal:5432"
    );
    assert!(view
        .summary_rows_text
        .contains("local 127.0.0.1:8080 -> db.internal:5432"));

    // Empty states: the Host projects BOTH as `tunnel_rows: []`; only
    // `tunnels_summary_kind_text` distinguishes them.
    let no_active = ShellProjection::from_value(json!({
        "tunnels_visible": true,
        "tunnels_summary_kind_text": "no-active",
        "tunnels_summary_rows_text": "",
        "tunnel_rows": []
    }))
    .expect("no-active tunnels decode");
    let no_active_view = no_active.tunnels();
    assert!(no_active_view.visible);
    assert!(no_active_view.is_empty());
    assert_eq!(
        no_active_view.summary_kind_text,
        TUNNELS_SUMMARY_KIND_NO_ACTIVE
    );
    assert!(no_active_view.shows_no_active_session());
    assert!(!no_active_view.shows_no_configured_tunnels());
    assert!(no_active_view.rows.is_empty());

    let none_configured = ShellProjection::from_value(json!({
        "tunnels_visible": true,
        "tunnels_summary_kind_text": "none",
        "tunnels_summary_rows_text": "",
        "tunnel_rows": []
    }))
    .expect("none tunnels decode");
    let none_view = none_configured.tunnels();
    assert!(none_view.is_empty());
    assert_eq!(none_view.summary_kind_text, TUNNELS_SUMMARY_KIND_NONE);
    assert!(none_view.shows_no_configured_tunnels());
    assert!(!none_view.shows_no_active_session());
    // An unknown kind with no rows falls back to the no-active copy, like Slint.
    let unknown_kind = ShellProjection::from_value(json!({
        "tunnels_summary_kind_text": "future-kind",
        "tunnel_rows": []
    }))
    .expect("unknown kind decodes");
    assert!(unknown_kind.tunnels().shows_no_active_session());
    assert!(!unknown_kind.tunnels().shows_no_configured_tunnels());

    // Future forwarder shape: active / error rows and enabled actions decode;
    // the wire does not clamp these to the current idle/disabled values.
    let future = ShellProjection::from_value(json!({
        "tunnels_visible": false,
        "tunnels_summary_kind_text": "rows",
        "tunnels_summary_rows_text": "local 0.0.0.0:443 -> web:443",
        "tunnel_rows": [
            {"id": "local-0-0-0-0-443", "name_text": "Local :443", "kind_id": "local",
             "kind_text": "Local", "summary_text": "0.0.0.0:443 → web:443",
             "status_id": "active", "status_text": "Active",
             "can_start": false, "can_stop": true},
            {"id": "local-0-0-0-0-444", "name_text": "Local :444", "kind_id": "local",
             "kind_text": "Local", "summary_text": "0.0.0.0:444 → web:444",
             "status_id": "error", "status_text": "Error",
             "can_start": true, "can_stop": false, "extra": [1, 2, 3]}
        ]
    }))
    .expect("future tunnel states decode");
    let future_view = future.tunnels();
    assert!(!future_view.visible);
    assert!(!future_view.is_empty());
    assert!(!future_view.shows_no_active_session());
    assert!(!future_view.shows_no_configured_tunnels());
    assert!(future_view.rows[0].is_active());
    assert!(!future_view.rows[0].can_start && future_view.rows[0].can_stop);
    assert!(future_view.rows[1].is_error());
    assert!(future_view.rows[1].can_start && !future_view.rows[1].can_stop);

    // Row-level defaults: a partial row decodes with empty strings / false
    // flags (and therefore is neither idle nor active nor error).
    let partial = ShellProjection::from_value(json!({
        "tunnel_rows": [{"id": "saved-tunnel"}]
    }))
    .expect("partial tunnel row decodes");
    let row = &partial.tunnel_rows[0];
    assert_eq!(row.id, "saved-tunnel");
    assert_eq!(
        (
            row.name_text.as_str(),
            row.kind_id.as_str(),
            row.kind_text.as_str(),
            row.summary_text.as_str(),
            row.status_id.as_str(),
            row.status_text.as_str()
        ),
        ("", "", "", "", "", "")
    );
    assert!(!row.can_start && !row.can_stop);
    assert!(!row.is_idle() && !row.is_active() && !row.is_error());

    // TunnelsView is serializable and round-trips the same fields.
    let roundtrip: TunnelsView = serde_json::from_value(
        serde_json::to_value(sample.tunnels()).expect("tunnels view serializes"),
    )
    .expect("tunnels view round-trips");
    assert_eq!(roundtrip, sample.tunnels());

    // TunnelRow is a plain data mirror: constructing/equality works and the
    // Host's row field names are exactly those on the struct.
    let built = TunnelRow {
        id: "local-127-0-0-1-8080".to_owned(),
        name_text: "Local :8080".to_owned(),
        kind_id: "local".to_owned(),
        kind_text: "Local".to_owned(),
        summary_text: "127.0.0.1:8080 → db.internal:5432".to_owned(),
        status_id: "idle".to_owned(),
        status_text: "Idle".to_owned(),
        detail_text: String::new(),
        can_start: false,
        can_stop: false,
    };
    assert_eq!(built, sample.tunnel_rows[0]);
}

#[test]
fn app_theme_decodes_real_shape_and_resolves_mode_accent() {
    let sample = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    let theme = sample.app_theme();
    assert_eq!(theme, sample.read_model().app_theme);
    // The real sample is mode 0 (follow system) + accent 0 (follow system →
    // blue preset) with the Host-resolved light/dark accent RGB pairs.
    assert_eq!(theme.mode_index, 0);
    assert_eq!(theme.accent_index, 0);
    assert!(theme.follows_system());
    assert_eq!(theme.active_accent_light, [0, 95, 184]);
    assert_eq!(theme.active_accent_dark, [96, 205, 255]);
    assert_eq!(
        theme.accent_light_swatches,
        vec![
            [255, 255, 255],
            [0, 95, 184],
            [3, 131, 135],
            [135, 100, 184],
            [16, 124, 16],
            [202, 80, 16],
            [194, 57, 179],
        ]
    );
    assert_eq!(
        theme.accent_dark_swatches,
        vec![
            [32, 32, 32],
            [96, 205, 255],
            [76, 194, 196],
            [177, 153, 217],
            [108, 203, 95],
            [244, 160, 106],
            [227, 143, 224],
        ]
    );
    // Mode 0 follows the OS dark flag supplied by the Shell; the Host
    // projection carries no OS appearance value.
    assert!(!theme.is_dark(false));
    assert!(theme.is_dark(true));
    assert_eq!(theme.accent_rgb(false), [0, 95, 184]);
    assert_eq!(theme.accent_rgb(true), [96, 205, 255]);

    // Explicit light (1) and dark (2) modes ignore the OS flag.
    let mut light = sample_projection();
    light["settings_appearance_mode_index"] = json!(1);
    light["settings_appearance_accent_index"] = json!(2);
    light["settings_appearance_active_accent_light"] = json!([3, 131, 135]);
    light["settings_appearance_active_accent_dark"] = json!([76, 194, 196]);
    let light_theme = ShellProjection::from_value(light)
        .expect("light theme decodes")
        .app_theme();
    assert!(!light_theme.follows_system());
    assert_eq!(light_theme.accent_index, 2);
    assert!(!light_theme.is_dark(false));
    assert!(!light_theme.is_dark(true));
    assert_eq!(light_theme.accent_rgb(false), [3, 131, 135]);
    assert_eq!(light_theme.accent_rgb(true), [3, 131, 135]);
    // The selected preset (index 2) is the third swatch entry.
    assert_eq!(light_theme.accent_light_swatches[2], [3, 131, 135]);
    assert_eq!(light_theme.accent_dark_swatches[2], [76, 194, 196]);

    let mut dark = sample_projection();
    dark["settings_appearance_mode_index"] = json!(2);
    dark["settings_appearance_accent_index"] = json!(3);
    dark["settings_appearance_active_accent_light"] = json!([135, 100, 184]);
    dark["settings_appearance_active_accent_dark"] = json!([177, 153, 217]);
    let dark_theme = ShellProjection::from_value(dark)
        .expect("dark theme decodes")
        .app_theme();
    assert!(!dark_theme.follows_system());
    assert!(dark_theme.is_dark(false));
    assert!(dark_theme.is_dark(true));
    assert_eq!(dark_theme.accent_rgb(false), [177, 153, 217]);
    assert_eq!(dark_theme.accent_rgb(true), [177, 153, 217]);
    assert_eq!(dark_theme.accent_dark_swatches[3], [177, 153, 217]);

    // Unknown mode values render light (Slint: only 2 is explicit dark), and
    // an unknown accent index is passed through untouched (no clamping).
    let mut odd = sample_projection();
    odd["settings_appearance_mode_index"] = json!(9);
    odd["settings_appearance_accent_index"] = json!(42);
    let odd_theme = ShellProjection::from_value(odd)
        .expect("unknown indexes still decode")
        .app_theme();
    assert!(!odd_theme.follows_system());
    assert!(!odd_theme.is_dark(true));
    assert_eq!(odd_theme.accent_index, 42);

    // AppThemeView is serializable and round-trips the same fields.
    let roundtrip: AppThemeView = serde_json::from_value(
        serde_json::to_value(sample.app_theme()).expect("app theme serializes"),
    )
    .expect("app theme round-trips");
    assert_eq!(roundtrip, sample.app_theme());
}

/// Close-tabs confirmation (`close_tabs_confirm_*`): the Host's single/batch
/// flags, tab name/counts, consequence bullets (`Vec<String>`) and note decode
/// verbatim; the idle default and omitted-field tolerance stay intact.
#[test]
fn close_tabs_confirm_fields_decode_single_batch_and_idle_shapes() {
    // Idle sample: every field present with the Host's "nothing pending" values.
    let idle = ShellProjection::from_value(sample_projection()).expect("idle sample decodes");
    assert!(!idle.close_tabs_confirm_visible);
    assert!(!idle.close_tabs_confirm_single);
    assert_eq!(idle.close_tabs_confirm_name_text, "");
    assert_eq!(idle.close_tabs_confirm_count, 0);
    assert_eq!(idle.close_tabs_confirm_active_count, 0);
    assert!(idle.close_tabs_confirm_details.is_empty());
    assert_eq!(idle.close_tabs_confirm_note_text, "");

    // Single connected tab: real Host shapes (name/count/active_count = 1,
    // bullet lines from close_tabs_consequences, note only when tunnels exist).
    let mut single = sample_projection();
    single["close_tabs_confirm_visible"] = json!(true);
    single["close_tabs_confirm_single"] = json!(true);
    single["close_tabs_confirm_name_text"] = json!("web-01");
    single["close_tabs_confirm_count"] = json!(1);
    single["close_tabs_confirm_active_count"] = json!(1);
    single["close_tabs_confirm_details"] = json!([
        "Disconnect 1 active SSH session(s) on the closing tab(s).",
        "Unsaved terminal buffer content is not preserved."
    ]);
    single["close_tabs_confirm_note_text"] =
        json!("Port forwards tied to those sessions stop with them (see Tunnels panel).");
    let decoded = ShellProjection::from_value(single).expect("single confirm decodes");
    assert!(decoded.close_tabs_confirm_visible);
    assert!(decoded.close_tabs_confirm_single);
    assert_eq!(decoded.close_tabs_confirm_name_text, "web-01");
    assert_eq!(decoded.close_tabs_confirm_count, 1);
    assert_eq!(decoded.close_tabs_confirm_active_count, 1);
    assert_eq!(
        decoded.close_tabs_confirm_details,
        vec![
            "Disconnect 1 active SSH session(s) on the closing tab(s).".to_owned(),
            "Unsaved terminal buffer content is not preserved.".to_owned(),
        ]
    );
    assert_eq!(
        decoded.close_tabs_confirm_note_text,
        "Port forwards tied to those sessions stop with them (see Tunnels panel)."
    );
    // The rest of the projection still decodes alongside the dialog state.
    assert_eq!(decoded.tabs.len(), 2);
    assert_eq!(decoded.tabs[0].id, TAB_A);

    // Batch: no single name, count/active_count > 1, multiple consequence rows
    // and no note (empty note is the Host's "nothing to add" signal).
    let mut batch = sample_projection();
    batch["close_tabs_confirm_visible"] = json!(true);
    batch["close_tabs_confirm_single"] = json!(false);
    batch["close_tabs_confirm_name_text"] = json!("");
    batch["close_tabs_confirm_count"] = json!(3);
    batch["close_tabs_confirm_active_count"] = json!(2);
    batch["close_tabs_confirm_details"] = json!([
        "Disconnect 2 active SSH session(s) on the closing tab(s).",
        "Stop the SFTP panel on 1 closing tab(s).",
        "Unsaved terminal buffer content is not preserved."
    ]);
    batch["close_tabs_confirm_note_text"] = json!("");
    let decoded = ShellProjection::from_value(batch).expect("batch confirm decodes");
    assert!(decoded.close_tabs_confirm_visible);
    assert!(!decoded.close_tabs_confirm_single);
    assert_eq!(decoded.close_tabs_confirm_name_text, "");
    assert_eq!(decoded.close_tabs_confirm_count, 3);
    assert_eq!(decoded.close_tabs_confirm_active_count, 2);
    assert_eq!(decoded.close_tabs_confirm_details.len(), 3);
    assert_eq!(decoded.close_tabs_confirm_note_text, "");

    // Omitted fields keep serde defaults (older Host builds without the
    // details/note closeout fields still decode; the dialog state is idle).
    let legacy = json!({
        "tabs": [tab_row(TAB_A, "web-01", "terminal", true, true)],
        "active_tab_id": TAB_A,
        "close_tabs_confirm_visible": true,
        "close_tabs_confirm_single": true,
        "close_tabs_confirm_name_text": "web-01",
        "close_tabs_confirm_count": 1,
        "close_tabs_confirm_active_count": 1
    });
    let decoded = ShellProjection::from_value(legacy).expect("legacy confirm decodes");
    assert!(decoded.close_tabs_confirm_visible);
    assert_eq!(decoded.close_tabs_confirm_name_text, "web-01");
    assert!(decoded.close_tabs_confirm_details.is_empty());
    assert_eq!(decoded.close_tabs_confirm_note_text, "");
    // Completely absent close fields are the idle state.
    let minimal = ShellProjection::from_value(json!({})).expect("empty projection decodes");
    assert!(!minimal.close_tabs_confirm_visible);
    assert!(minimal.close_tabs_confirm_details.is_empty());
}

/// Phase 3 shell v2: session/menu enablement, tab context-menu flags, status-bar
/// chips (input sync + logging), window-close/quit consequences and Sessions
/// query/selection fields mirror the flat Host `AppProjection` names/types
/// (`crates/yshell-app/src/runtime/projection.rs`), as a `from_value` view of
/// [`sample_projection`].
#[test]
fn shell_v2_menu_status_and_close_fields_decode_real_shapes() {
    // ---- Full real-shaped sample -----------------------------------------
    let sample = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(sample.has_active_session);
    assert!(sample.active_session_connected);
    assert!(sample.has_saved_selection);
    assert!(sample.terminal_has_scrollback);
    assert!(sample.terminal_has_screen_content);
    assert_eq!(sample.session_search_text, "prod");
    assert_eq!(sample.saved_session_selection_id_text, "");

    // Tab context menu (`tab_menu_*`), computed by the Host for the
    // right-clicked tab.
    assert!(sample.tab_menu_close_others_enabled);
    assert!(!sample.tab_menu_close_left_enabled);
    assert!(sample.tab_menu_close_right_enabled);
    assert!(sample.tab_menu_close_all_enabled);
    assert!(sample.tab_menu_close_disconnected_enabled);
    assert!(!sample.tab_menu_reconnect_enabled);
    assert!(sample.tab_menu_disconnect_enabled);
    assert!(sample.tab_menu_move_to_new_window_enabled);
    assert!(!sample.tab_menu_move_to_main_window_enabled);
    assert_eq!(sample.tab_menu_mode_text, "terminal");
    assert!(sample.tab_menu_switch_mode_enabled);
    assert!(sample.active_tab_can_switch_to_sftp);
    assert!(sample.tab_menu_split_enabled);
    assert!(sample.tab_menu_close_pane_enabled);
    assert!(sample.tab_menu_receive_key_input_enabled);
    assert!(sample.tab_menu_receives_key_input_checked);
    assert_eq!(sample.tab_menu_receive_key_input_reason_text, "");

    // Window-close / quit confirmation.
    assert!(!sample.close_window_confirm_visible);
    assert_eq!(sample.close_window_confirm_active_count, 1);
    assert_eq!(
        sample.quit_confirm_details,
        vec![
            "Disconnect 1 active SSH session(s).".to_owned(),
            "Close all workspace tabs (2).".to_owned(),
            "Stop 3 port forward(s) tied to those sessions.".to_owned(),
        ]
    );
    assert_eq!(
        sample.quit_confirm_note_text,
        "Port forwards tied to those sessions stop with them (see Tunnels panel)."
    );

    // Status-bar chips.
    assert!(sample.input_sync_active);
    assert_eq!(sample.input_sync_mode_text, "group");
    assert_eq!(sample.input_sync_target_count, 1);
    assert!(sample.logging_active);
    assert_eq!(sample.logging_file_name_text, "web-01-20261105-101500.log");

    // Round-trip keeps the real JSON scalar shapes: bools stay bools, `i32`
    // counts stay numbers, `String`s stay strings and `quit_confirm_details`
    // stays an array of strings.
    let encoded = serde_json::to_value(&sample).expect("sample serializes");
    assert_eq!(encoded["input_sync_target_count"], json!(1));
    assert_eq!(encoded["close_window_confirm_active_count"], json!(1));
    assert_eq!(encoded["tab_menu_mode_text"], json!("terminal"));
    assert_eq!(encoded["input_sync_mode_text"], json!("group"));
    assert_eq!(
        encoded["quit_confirm_details"],
        json!([
            "Disconnect 1 active SSH session(s).",
            "Close all workspace tabs (2).",
            "Stop 3 port forward(s) tied to those sessions."
        ])
    );
    let roundtrip = ShellProjection::from_value(encoded).expect("round-trip decodes");
    assert_eq!(roundtrip, sample);

    // ---- Pending window close + alternative enabled/paused shapes ----------
    let mut busy = sample_projection();
    busy["close_window_confirm_visible"] = json!(true);
    busy["close_window_confirm_active_count"] = json!(2);
    busy["tab_menu_mode_text"] = json!("sftp");
    busy["tab_menu_reconnect_enabled"] = json!(true);
    busy["tab_menu_disconnect_enabled"] = json!(false);
    busy["tab_menu_receive_key_input_enabled"] = json!(false);
    busy["tab_menu_receives_key_input_checked"] = json!(false);
    busy["tab_menu_receive_key_input_reason_text"] = json!("not-connected");
    busy["input_sync_active"] = json!(true);
    busy["input_sync_mode_text"] = json!("paused");
    busy["input_sync_target_count"] = json!(0);
    busy["logging_active"] = json!(false);
    busy["logging_file_name_text"] = json!("");
    busy["quit_confirm_details"] = json!(["Close all workspace tabs (2)."]);
    busy["quit_confirm_note_text"] = json!("");
    busy["saved_session_selection_id_text"] = json!("folder-prod");
    let busy = ShellProjection::from_value(busy).expect("pending-close shape decodes");
    assert!(busy.close_window_confirm_visible);
    assert_eq!(busy.close_window_confirm_active_count, 2);
    assert_eq!(busy.tab_menu_mode_text, "sftp");
    assert!(busy.tab_menu_reconnect_enabled);
    assert!(!busy.tab_menu_disconnect_enabled);
    assert!(!busy.tab_menu_receive_key_input_enabled);
    assert!(!busy.tab_menu_receives_key_input_checked);
    assert_eq!(busy.tab_menu_receive_key_input_reason_text, "not-connected");
    assert!(busy.input_sync_active);
    assert_eq!(busy.input_sync_mode_text, "paused");
    assert_eq!(busy.input_sync_target_count, 0);
    assert!(!busy.logging_active);
    assert_eq!(busy.logging_file_name_text, "");
    assert_eq!(
        busy.quit_confirm_details,
        vec!["Close all workspace tabs (2).".to_owned()]
    );
    assert_eq!(busy.quit_confirm_note_text, "");
    assert_eq!(busy.saved_session_selection_id_text, "folder-prod");

    // `quit_confirm_visible` does not exist on the real Host `AppProjection`
    // (Slint's `quit_dialog_visible` is Shell-local); the wire must not invent
    // it. An extra payload field is ignored by serde and never re-serialized.
    let mut with_quit_visible = sample_projection();
    with_quit_visible["quit_confirm_visible"] = json!(true);
    let decoded = ShellProjection::from_value(with_quit_visible).expect("unknown field ignored");
    assert_eq!(decoded.quit_confirm_details.len(), 3);
    assert_eq!(
        decoded.quit_confirm_note_text,
        sample.quit_confirm_note_text
    );
    let re_encoded = serde_json::to_value(&decoded).expect("decoded serializes");
    assert!(
        re_encoded.get("quit_confirm_visible").is_none(),
        "wire must not fabricate a quit_confirm_visible field"
    );

    // ---- Missing / partial fields take serde defaults ----------------------
    let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
    for flag in [
        empty.has_active_session,
        empty.active_session_connected,
        empty.has_saved_selection,
        empty.terminal_has_scrollback,
        empty.terminal_has_screen_content,
        empty.tab_menu_close_others_enabled,
        empty.tab_menu_close_left_enabled,
        empty.tab_menu_close_right_enabled,
        empty.tab_menu_close_all_enabled,
        empty.tab_menu_close_disconnected_enabled,
        empty.tab_menu_reconnect_enabled,
        empty.tab_menu_disconnect_enabled,
        empty.tab_menu_move_to_new_window_enabled,
        empty.tab_menu_move_to_main_window_enabled,
        empty.tab_menu_switch_mode_enabled,
        empty.active_tab_can_switch_to_sftp,
        empty.tab_menu_split_enabled,
        empty.tab_menu_close_pane_enabled,
        empty.tab_menu_receive_key_input_enabled,
        empty.tab_menu_receives_key_input_checked,
        empty.close_window_confirm_visible,
        empty.input_sync_active,
        empty.logging_active,
    ] {
        assert!(!flag);
    }
    assert_eq!(empty.tab_menu_mode_text, "");
    assert_eq!(empty.tab_menu_receive_key_input_reason_text, "");
    assert_eq!(empty.session_search_text, "");
    assert_eq!(empty.saved_session_selection_id_text, "");
    assert_eq!(empty.close_window_confirm_active_count, 0);
    assert_eq!(empty.input_sync_target_count, 0);
    assert_eq!(empty.input_sync_mode_text, "");
    assert_eq!(empty.logging_file_name_text, "");
    assert!(empty.quit_confirm_details.is_empty());
    assert_eq!(empty.quit_confirm_note_text, "");

    // Older host builds / hand-built subsets: only the supplied fields are set;
    // every other new field falls back to its default.
    let partial = ShellProjection::from_value(json!({
        "has_active_session": true,
        "active_session_connected": false,
        "terminal_has_scrollback": true,
        "terminal_has_screen_content": false,
        "session_search_text": "web",
        "saved_session_selection_id_text": "saved-session-12345678",
        "tab_menu_mode_text": "new",
        "tab_menu_receive_key_input_reason_text": "local-terminal",
        "tab_menu_split_enabled": true,
        "input_sync_mode_text": "paused",
        "input_sync_target_count": 2,
        "logging_file_name_text": "partial.log",
        "close_window_confirm_visible": true,
        "close_window_confirm_active_count": 3,
        "quit_confirm_details": ["Close all workspace tabs (1)."],
        "quit_confirm_note_text": "Some note."
    }))
    .expect("partial shell v2 payload decodes");
    assert!(partial.has_active_session);
    assert!(!partial.active_session_connected);
    assert!(!partial.has_saved_selection);
    assert!(partial.terminal_has_scrollback);
    assert!(!partial.terminal_has_screen_content);
    assert_eq!(partial.session_search_text, "web");
    assert_eq!(
        partial.saved_session_selection_id_text,
        "saved-session-12345678"
    );
    assert_eq!(partial.tab_menu_mode_text, "new");
    assert_eq!(
        partial.tab_menu_receive_key_input_reason_text,
        "local-terminal"
    );
    assert!(partial.tab_menu_split_enabled);
    assert!(!partial.tab_menu_close_others_enabled);
    assert!(!partial.tab_menu_disconnect_enabled);
    assert!(!partial.tab_menu_receive_key_input_enabled);
    assert!(!partial.tab_menu_receives_key_input_checked);
    assert!(!partial.input_sync_active);
    assert_eq!(partial.input_sync_mode_text, "paused");
    assert_eq!(partial.input_sync_target_count, 2);
    assert!(!partial.logging_active);
    assert_eq!(partial.logging_file_name_text, "partial.log");
    assert!(partial.close_window_confirm_visible);
    assert_eq!(partial.close_window_confirm_active_count, 3);
    assert_eq!(
        partial.quit_confirm_details,
        vec!["Close all workspace tabs (1).".to_owned()]
    );
    assert_eq!(partial.quit_confirm_note_text, "Some note.");
}

/// Phase 4 wire: auth prompt fields (password / host-key confirmation /
/// master-password unlock) and Settings v1 form fields mirror the flat Host
/// `AppProjection` names/types (`crates/yshell-app/src/runtime/projection.rs`).
///
/// The idle values below are the real Host sample values from
/// `projection-after-activate.json`; the pending prompt shapes are copied from
/// `runtime/tests/{projection,trust_and_secrets}.rs` (`host_key_prompt_parts`,
/// `PendingPasswordPrompt::host_text`, `HostKeyPromptMode`).
#[test]
fn auth_prompts_and_settings_v1_fields_decode_real_shapes() {
    // ---- Real-shaped idle sample -----------------------------------------
    let sample = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    // Auth prompts are idle: visibility false and every text field empty.
    assert!(!sample.password_prompt_visible);
    assert_eq!(sample.password_prompt_host_text, "");
    assert!(!sample.host_key_prompt_visible);
    assert_eq!(sample.host_key_prompt_text, "");
    assert_eq!(sample.host_key_prompt_target_text, "");
    assert_eq!(sample.host_key_prompt_known_hosts_path_text, "");
    assert_eq!(sample.host_key_prompt_algorithm_text, "");
    assert_eq!(sample.host_key_prompt_fingerprint_text, "");
    assert_eq!(sample.host_key_prompt_expected_algorithm_text, "");
    assert_eq!(sample.host_key_prompt_expected_fingerprint_text, "");
    assert_eq!(sample.host_key_prompt_mode_text, "");

    // Settings v1, exactly as the real Host sample projects them.
    assert!(sample.settings_confirm_close_session);
    assert!(sample.settings_confirm_quit_app);
    assert!(!sample.settings_debug_logging_enabled);
    assert_eq!(sample.settings_language_text, "system");
    assert!(!sample.settings_reduce_motion);
    assert!(!sample.settings_appearance_visible);
    assert_eq!(
        sample.settings_appearance_font_family_text,
        "DejaVu Sans Mono"
    );
    assert_eq!(
        sample.settings_appearance_font_options,
        vec!["Consolas".to_owned(), "DejaVu Sans Mono".to_owned()]
    );
    assert_eq!(sample.settings_appearance_font_index, 1);
    assert_eq!(sample.settings_appearance_font_size_text, "16");
    assert_eq!(sample.settings_appearance_backup_font_text, "");
    assert_eq!(
        sample.settings_appearance_status_text,
        "Changes apply to terminals opened after saving; open terminals keep their theme."
    );
    assert!(sample.settings_appearance_preview.is_none());
    assert_eq!(sample.settings_appearance_preview_background, [0, 0, 0]);
    assert_eq!(sample.settings_terminal_middle_click_index, 0);
    assert_eq!(sample.settings_terminal_right_click_index, 0);
    assert_eq!(sample.settings_terminal_multi_line_paste_index, 0);
    assert!(!sample.settings_terminal_auto_copy);
    assert_eq!(sample.settings_terminal_wide_line_mode_index, 0);
    assert_eq!(sample.settings_scrollback_lines_text, "10000");
    assert_eq!(sample.settings_scrollback_max_cells_text, "2000000");
    assert!(sample.settings_sftp_show_hidden);
    assert_eq!(sample.settings_sftp_conflict_index, 0);
    assert_eq!(
        sample.settings_sftp_editor_options,
        vec!["system-default".to_owned(), "custom".to_owned()]
    );
    assert_eq!(sample.settings_sftp_editor_index, 0);
    assert!(!sample.settings_sftp_editor_custom_visible);
    assert_eq!(sample.settings_sftp_editor_path_text, "");
    assert_eq!(sample.settings_sftp_status_kind_text, "hint");
    assert_eq!(
        sample.settings_sftp_status_text,
        "Defaults apply to new SFTP tabs."
    );
    assert!(!sample.settings_master_password_set);
    assert!(!sample.settings_master_password_locked);
    assert_eq!(sample.settings_master_password_status_text, "Not set");
    assert!(!sample.settings_master_password_unlock_visible);
    assert_eq!(sample.settings_master_password_unlock_error_text, "");
    assert_eq!(sample.settings_security_known_hosts_count, 1);
    assert_eq!(sample.settings_security_private_keys_count, 0);
    assert_eq!(sample.settings_security_proxies_count, 0);
    assert!(!sample.settings_resident_in_tray);
    assert!(!sample.settings_mcp_enabled);
    assert_eq!(sample.settings_mcp_port_text, "18765");
    assert!(!sample.settings_mcp_listen_lan);
    assert_eq!(sample.settings_mcp_api_key_text, "");
    assert!(!sample.settings_mcp_view_user_connections);
    assert!(!sample.settings_mcp_control_user_connections);
    assert!(!sample.settings_mcp_auto_approve_control);
    assert_eq!(sample.settings_mcp_control_grant_minutes_text, "60");
    assert_eq!(sample.settings_mcp_consent_timeout_secs_text, "60");
    assert!(!sample.settings_mcp_consent_timeout_allow);
    assert_eq!(sample.settings_mcp_status_text, "disabled");
    assert_eq!(sample.settings_mcp_boundaries_text, "");
    assert!(sample.settings_mcp_host_config_text.contains("mcpServers"));
    assert!(!sample.mcp_controlling);
    assert_eq!(sample.mcp_controlling_tab_id, "");
    assert!(!sample.mcp_consent_visible);
    assert_eq!(sample.mcp_controlling_agent_name, "");
    assert_eq!(sample.mcp_controlling_agent_icon, "");
    assert_eq!(sample.mcp_consent_agent_name, "");
    assert_eq!(sample.mcp_consent_agent_icon, "");
    assert_eq!(sample.mcp_consent_target_title, "");
    assert_eq!(sample.mcp_consent_target_detail, "");
    assert_eq!(sample.mcp_consent_kind, "");
    assert_eq!(sample.mcp_control_grant_minutes, 60);
    assert_eq!(sample.mcp_consent_timeout_secs, 60);
    assert!(!sample.mcp_consent_timeout_allow);

    // Round-trip keeps the real JSON scalar shapes: bools stay bools, `i32`
    // stays a number, strings stay strings, `Vec<String>` stays an array of
    // strings (font/editor dropdown models are real JSON arrays, not objects).
    let encoded = serde_json::to_value(&sample).expect("sample serializes");
    assert_eq!(encoded["password_prompt_visible"], json!(false));
    assert_eq!(encoded["host_key_prompt_mode_text"], json!(""));
    assert_eq!(encoded["settings_confirm_close_session"], json!(true));
    assert_eq!(encoded["settings_language_text"], json!("system"));
    assert_eq!(encoded["settings_reduce_motion"], json!(false));
    assert_eq!(
        encoded["settings_appearance_font_options"],
        json!(["Consolas", "DejaVu Sans Mono"])
    );
    assert_eq!(encoded["settings_appearance_font_index"], json!(1));
    assert_eq!(encoded["settings_terminal_middle_click_index"], json!(0));
    assert_eq!(
        encoded["settings_sftp_editor_options"],
        json!(["system-default", "custom"])
    );
    assert_eq!(encoded["settings_security_known_hosts_count"], json!(1));
    assert_eq!(encoded["settings_mcp_port_text"], json!("18765"));
    assert_eq!(
        encoded["settings_mcp_control_grant_minutes_text"],
        json!("60")
    );
    assert_eq!(
        encoded["settings_mcp_consent_timeout_secs_text"],
        json!("60")
    );
    assert_eq!(encoded["settings_mcp_consent_timeout_allow"], json!(false));
    assert_eq!(encoded["mcp_controlling_agent_name"], json!(""));
    assert_eq!(encoded["mcp_controlling_agent_icon"], json!(""));
    assert_eq!(encoded["mcp_consent_agent_name"], json!(""));
    assert_eq!(encoded["mcp_consent_agent_icon"], json!(""));
    assert_eq!(encoded["mcp_consent_target_title"], json!(""));
    assert_eq!(encoded["mcp_consent_target_detail"], json!(""));
    assert_eq!(encoded["mcp_consent_kind"], json!(""));
    assert_eq!(encoded["mcp_control_grant_minutes"], json!(60));
    assert_eq!(encoded["mcp_consent_timeout_secs"], json!(60));
    assert_eq!(encoded["mcp_consent_timeout_allow"], json!(false));
    assert_eq!(
        encoded["settings_mcp_host_config_text"],
        sample.settings_mcp_host_config_text
    );
    let roundtrip = ShellProjection::from_value(encoded).expect("round-trip decodes");
    assert_eq!(roundtrip, sample);

    // ---- Pending password prompt (Host `user@host:port` text) -------------
    let mut password = sample_projection();
    password["password_prompt_visible"] = json!(true);
    password["password_prompt_host_text"] = json!("alice@example.com:2200");
    let password_state = ShellProjection::from_value(password).expect("password prompt decodes");
    assert!(password_state.password_prompt_visible);
    assert_eq!(
        password_state.password_prompt_host_text,
        "alice@example.com:2200"
    );
    // The host-key prompt is independent and stays idle.
    assert!(!password_state.host_key_prompt_visible);
    assert_eq!(password_state.host_key_prompt_text, "");
    assert_eq!(password_state.host_key_prompt_mode_text, "");

    // ---- Host-key prompt, `changed` mode (split fields + full body) --------
    let known_hosts_path = "C:\\Users\\me\\.yshell\\known_hosts.toml";
    let changed_text = "Host key changed for alice@example.com:2222.\nKnown hosts: C:\\Users\\me\\.yshell\\known_hosts.toml\nExpected: ssh-ed25519 0011 2233 4455 6677\nPresented: ecdsa-sha2-nistp256 aabb ccdd eeff 0011\nChoose Trust Once or Replace and Trust.";
    let mut changed = sample_projection();
    changed["host_key_prompt_visible"] = json!(true);
    changed["host_key_prompt_text"] = json!(changed_text);
    changed["host_key_prompt_target_text"] = json!("alice@example.com:2222");
    changed["host_key_prompt_known_hosts_path_text"] = json!(known_hosts_path);
    changed["host_key_prompt_algorithm_text"] = json!("ecdsa-sha2-nistp256");
    changed["host_key_prompt_fingerprint_text"] = json!("aabb ccdd eeff 0011");
    changed["host_key_prompt_expected_algorithm_text"] = json!("ssh-ed25519");
    changed["host_key_prompt_expected_fingerprint_text"] = json!("0011 2233 4455 6677");
    changed["host_key_prompt_mode_text"] = json!("changed");
    let changed_state = ShellProjection::from_value(changed).expect("changed prompt decodes");
    assert!(changed_state.host_key_prompt_visible);
    assert_eq!(changed_state.host_key_prompt_text, changed_text);
    assert_eq!(
        changed_state.host_key_prompt_target_text,
        "alice@example.com:2222"
    );
    assert_eq!(
        changed_state.host_key_prompt_known_hosts_path_text,
        known_hosts_path
    );
    assert_eq!(
        changed_state.host_key_prompt_algorithm_text,
        "ecdsa-sha2-nistp256"
    );
    assert_eq!(
        changed_state.host_key_prompt_fingerprint_text,
        "aabb ccdd eeff 0011"
    );
    assert_eq!(
        changed_state.host_key_prompt_expected_algorithm_text,
        "ssh-ed25519"
    );
    assert_eq!(
        changed_state.host_key_prompt_expected_fingerprint_text,
        "0011 2233 4455 6677"
    );
    assert_eq!(changed_state.host_key_prompt_mode_text, "changed");
    assert!(!changed_state.password_prompt_visible);
    assert_eq!(changed_state.password_prompt_host_text, "");
    // Round-trip keeps the multi-line body and grouped fingerprints verbatim.
    let redecoded = ShellProjection::from_value(
        serde_json::to_value(&changed_state).expect("changed prompt serializes"),
    )
    .expect("changed prompt round-trips");
    assert_eq!(redecoded, changed_state);

    // ---- Host-key prompt, `first-trust` mode: expected side is empty -------
    let mut first_trust = sample_projection();
    first_trust["host_key_prompt_visible"] = json!(true);
    first_trust["host_key_prompt_text"] =
        json!("First-time host key for alice@example.com:2222.\nKnown hosts: C:\\Users\\me\\.yshell\\known_hosts.toml\nPresented: ssh-ed25519 0011 2233 4455 6677\nChoose Trust Once or Trust and Save.");
    first_trust["host_key_prompt_target_text"] = json!("alice@example.com:2222");
    first_trust["host_key_prompt_known_hosts_path_text"] = json!(known_hosts_path);
    first_trust["host_key_prompt_algorithm_text"] = json!("ssh-ed25519");
    first_trust["host_key_prompt_fingerprint_text"] = json!("0011 2233 4455 6677");
    first_trust["host_key_prompt_expected_algorithm_text"] = json!("");
    first_trust["host_key_prompt_expected_fingerprint_text"] = json!("");
    first_trust["host_key_prompt_mode_text"] = json!("first-trust");
    let first_trust_state =
        ShellProjection::from_value(first_trust).expect("first-trust prompt decodes");
    assert!(first_trust_state.host_key_prompt_visible);
    assert_eq!(first_trust_state.host_key_prompt_mode_text, "first-trust");
    assert_eq!(
        first_trust_state.host_key_prompt_algorithm_text,
        "ssh-ed25519"
    );
    assert_eq!(
        first_trust_state.host_key_prompt_fingerprint_text,
        "0011 2233 4455 6677"
    );
    assert_eq!(
        first_trust_state.host_key_prompt_expected_algorithm_text,
        ""
    );
    assert_eq!(
        first_trust_state.host_key_prompt_expected_fingerprint_text,
        ""
    );

    // ---- Settings → Appearance live draft (mode/accent + font row) --------
    let mut appearance = sample_projection();
    appearance["settings_appearance_visible"] = json!(true);
    appearance["settings_appearance_mode_index"] = json!(2);
    appearance["settings_appearance_accent_index"] = json!(3);
    appearance["settings_appearance_active_accent_light"] = json!([135, 100, 184]);
    appearance["settings_appearance_active_accent_dark"] = json!([177, 153, 217]);
    appearance["settings_appearance_font_family_text"] = json!("Consolas");
    appearance["settings_appearance_font_options"] =
        json!(["Consolas", "DejaVu Sans Mono", "C:/Fonts/MyMono.ttf"]);
    appearance["settings_appearance_font_index"] = json!(2);
    appearance["settings_appearance_font_size_text"] = json!("18");
    appearance["settings_appearance_backup_font_text"] = json!("C:/Fonts/Fallback.ttf");
    appearance["settings_appearance_status_text"] = json!("Applied to new terminals.");
    appearance["settings_appearance_preview"] = json!({
        "width": 2,
        "height": 1,
        "cell_width": 8,
        "cell_height": 16,
        "rgba": [1, 2, 3, 255, 4, 5, 6, 255]
    });
    appearance["settings_appearance_preview_background"] = json!([16, 32, 48]);
    let appearance_state =
        ShellProjection::from_value(appearance).expect("appearance draft decodes");
    assert!(appearance_state.settings_appearance_visible);
    // The app-theme view reads the same flat fields (live draft, not OS state).
    let theme = appearance_state.app_theme();
    assert_eq!(theme.mode_index, 2);
    assert_eq!(theme.accent_index, 3);
    assert_eq!(theme.active_accent_light, [135, 100, 184]);
    assert_eq!(theme.active_accent_dark, [177, 153, 217]);
    assert!(theme.is_dark(false));
    assert_eq!(
        appearance_state.settings_appearance_font_family_text,
        "Consolas"
    );
    assert_eq!(
        appearance_state.settings_appearance_font_options,
        vec![
            "Consolas".to_owned(),
            "DejaVu Sans Mono".to_owned(),
            "C:/Fonts/MyMono.ttf".to_owned()
        ]
    );
    assert_eq!(appearance_state.settings_appearance_font_index, 2);
    assert_eq!(appearance_state.settings_appearance_font_size_text, "18");
    assert_eq!(
        appearance_state.settings_appearance_backup_font_text,
        "C:/Fonts/Fallback.ttf"
    );
    assert_eq!(
        appearance_state.settings_appearance_status_text,
        "Applied to new terminals."
    );
    assert_eq!(
        appearance_state.settings_appearance_preview,
        Some(ThemePreviewFrame {
            width: 2,
            height: 1,
            cell_width: 8,
            cell_height: 16,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        })
    );
    assert_eq!(
        appearance_state.settings_appearance_preview_background,
        [16, 32, 48]
    );
    // Unrelated settings stay at the sample values.
    assert!(appearance_state.settings_confirm_close_session);
    assert!(!appearance_state.settings_terminal_auto_copy);

    // ---- Settings → Terminal interaction / scrollback ----------------------
    let mut terminal = sample_projection();
    terminal["settings_terminal_middle_click_index"] = json!(1);
    terminal["settings_terminal_right_click_index"] = json!(2);
    terminal["settings_terminal_multi_line_paste_index"] = json!(1);
    terminal["settings_terminal_auto_copy"] = json!(true);
    terminal["settings_terminal_wide_line_mode_index"] = json!(1);
    terminal["settings_scrollback_lines_text"] = json!("5000");
    terminal["settings_scrollback_max_cells_text"] = json!("1000000");
    let terminal_state = ShellProjection::from_value(terminal).expect("terminal draft decodes");
    assert_eq!(terminal_state.settings_terminal_middle_click_index, 1);
    assert_eq!(terminal_state.settings_terminal_right_click_index, 2);
    assert_eq!(terminal_state.settings_terminal_multi_line_paste_index, 1);
    assert!(terminal_state.settings_terminal_auto_copy);
    assert_eq!(terminal_state.settings_terminal_wide_line_mode_index, 1);
    assert_eq!(terminal_state.settings_scrollback_lines_text, "5000");
    assert_eq!(terminal_state.settings_scrollback_max_cells_text, "1000000");

    // ---- Settings → SFTP defaults draft (custom editor selected + saved) ---
    let mut sftp = sample_projection();
    sftp["settings_sftp_show_hidden"] = json!(false);
    sftp["settings_sftp_conflict_index"] = json!(1);
    sftp["settings_sftp_editor_options"] =
        json!(["system-default", "Visual Studio Code", "custom"]);
    sftp["settings_sftp_editor_index"] = json!(2);
    sftp["settings_sftp_editor_custom_visible"] = json!(true);
    sftp["settings_sftp_editor_path_text"] = json!("C:/Program Files/Notepad++/notepad++.exe");
    sftp["settings_sftp_status_kind_text"] = json!("saved");
    sftp["settings_sftp_status_text"] = json!("Saved the SFTP defaults.");
    let sftp_state = ShellProjection::from_value(sftp).expect("sftp draft decodes");
    assert!(!sftp_state.settings_sftp_show_hidden);
    assert_eq!(sftp_state.settings_sftp_conflict_index, 1);
    assert_eq!(
        sftp_state.settings_sftp_editor_options,
        vec![
            "system-default".to_owned(),
            "Visual Studio Code".to_owned(),
            "custom".to_owned()
        ]
    );
    assert_eq!(sftp_state.settings_sftp_editor_index, 2);
    assert!(sftp_state.settings_sftp_editor_custom_visible);
    assert_eq!(
        sftp_state.settings_sftp_editor_path_text,
        "C:/Program Files/Notepad++/notepad++.exe"
    );
    assert_eq!(sftp_state.settings_sftp_status_kind_text, "saved");
    assert_eq!(
        sftp_state.settings_sftp_status_text,
        "Saved the SFTP defaults."
    );

    // ---- Settings → Security: locked card + unlock dialog error ------------
    let mut security = sample_projection();
    security["settings_master_password_set"] = json!(true);
    security["settings_master_password_locked"] = json!(true);
    security["settings_master_password_status_text"] = json!("Set");
    security["settings_master_password_unlock_visible"] = json!(true);
    security["settings_master_password_unlock_error_text"] = json!("wrong-current");
    security["settings_security_known_hosts_count"] = json!(7);
    security["settings_security_private_keys_count"] = json!(3);
    security["settings_security_proxies_count"] = json!(2);
    let security_state = ShellProjection::from_value(security).expect("security state decodes");
    assert!(security_state.settings_master_password_set);
    assert!(security_state.settings_master_password_locked);
    assert_eq!(security_state.settings_master_password_status_text, "Set");
    assert!(security_state.settings_master_password_unlock_visible);
    assert_eq!(
        security_state.settings_master_password_unlock_error_text,
        "wrong-current"
    );
    assert_eq!(security_state.settings_security_known_hosts_count, 7);
    assert_eq!(security_state.settings_security_private_keys_count, 3);
    assert_eq!(security_state.settings_security_proxies_count, 2);
    // Unlock succeeds: the dialog closes and the inline error id is cleared.
    let mut unlocked = sample_projection();
    unlocked["settings_master_password_set"] = json!(true);
    unlocked["settings_master_password_locked"] = json!(false);
    unlocked["settings_master_password_status_text"] = json!("Set");
    unlocked["settings_master_password_unlock_visible"] = json!(false);
    unlocked["settings_master_password_unlock_error_text"] = json!("");
    let unlocked_state = ShellProjection::from_value(unlocked).expect("unlocked state decodes");
    assert!(unlocked_state.settings_master_password_set);
    assert!(!unlocked_state.settings_master_password_locked);
    assert!(!unlocked_state.settings_master_password_unlock_visible);
    assert_eq!(
        unlocked_state.settings_master_password_unlock_error_text,
        ""
    );

    // ---- Settings → MCP (enabled + ready, LAN listen, detail = host:port) --
    let mcp_host_config = "{\n  \"mcpServers\": {\n    \"gterm\": {\n      \"url\": \"http://0.0.0.0:18766/mcp\"\n    }\n  }\n}";
    let mut mcp = sample_projection();
    mcp["settings_resident_in_tray"] = json!(true);
    mcp["settings_mcp_enabled"] = json!(true);
    mcp["settings_mcp_port_text"] = json!("18766");
    mcp["settings_mcp_listen_lan"] = json!(true);
    mcp["settings_mcp_api_key_text"] = json!("sk-local-test-key");
    mcp["settings_mcp_view_user_connections"] = json!(true);
    mcp["settings_mcp_control_user_connections"] = json!(true);
    mcp["settings_mcp_auto_approve_control"] = json!(true);
    mcp["settings_mcp_control_grant_minutes_text"] = json!("15");
    mcp["settings_mcp_consent_timeout_secs_text"] = json!("30");
    mcp["settings_mcp_consent_timeout_allow"] = json!(true);
    mcp["settings_mcp_status_text"] = json!("ready");
    mcp["settings_mcp_boundaries_text"] = json!("0.0.0.0:18766");
    mcp["settings_mcp_host_config_text"] = json!(mcp_host_config);
    let mcp_state = ShellProjection::from_value(mcp).expect("mcp state decodes");
    assert!(mcp_state.settings_resident_in_tray);
    assert!(mcp_state.settings_mcp_enabled);
    assert_eq!(mcp_state.settings_mcp_port_text, "18766");
    assert!(mcp_state.settings_mcp_listen_lan);
    assert_eq!(mcp_state.settings_mcp_api_key_text, "sk-local-test-key");
    assert!(mcp_state.settings_mcp_view_user_connections);
    assert!(mcp_state.settings_mcp_control_user_connections);
    assert!(mcp_state.settings_mcp_auto_approve_control);
    assert_eq!(mcp_state.settings_mcp_control_grant_minutes_text, "15");
    assert_eq!(mcp_state.settings_mcp_consent_timeout_secs_text, "30");
    assert!(mcp_state.settings_mcp_consent_timeout_allow);
    assert_eq!(mcp_state.settings_mcp_status_text, "ready");
    assert_eq!(mcp_state.settings_mcp_boundaries_text, "0.0.0.0:18766");
    assert_eq!(mcp_state.settings_mcp_host_config_text, mcp_host_config);
    // Round-trip keeps the JSON-in-a-string host config verbatim.
    let mcp_roundtrip = ShellProjection::from_value(
        serde_json::to_value(&mcp_state).expect("mcp state serializes"),
    )
    .expect("mcp state round-trips");
    assert_eq!(mcp_roundtrip, mcp_state);

    // ---- MCP control lock + pending consent dialog -------------------------
    // The Host flips both booleans; the GPUI shell reads them for the consent
    // dialog and the status-bar / terminal "AI controlling" indicators.
    let mut controlling = sample_projection();
    controlling["mcp_controlling"] = json!(true);
    controlling["mcp_consent_visible"] = json!(false);
    controlling["mcp_controlling_agent_name"] = json!("Claude");
    controlling["mcp_controlling_agent_icon"] = json!("claude");
    controlling["mcp_control_grant_minutes"] = json!(15);
    controlling["mcp_consent_timeout_secs"] = json!(30);
    controlling["mcp_consent_timeout_allow"] = json!(false);
    let controlling_state =
        ShellProjection::from_value(controlling).expect("controlling state decodes");
    assert!(controlling_state.mcp_controlling);
    assert!(!controlling_state.mcp_consent_visible);
    assert_eq!(controlling_state.mcp_controlling_agent_name, "Claude");
    assert_eq!(controlling_state.mcp_controlling_agent_icon, "claude");
    assert_eq!(controlling_state.mcp_control_grant_minutes, 15);
    assert_eq!(controlling_state.mcp_consent_timeout_secs, 30);
    assert!(!controlling_state.mcp_consent_timeout_allow);

    let mut asking = sample_projection();
    asking["mcp_controlling"] = json!(false);
    asking["mcp_consent_visible"] = json!(true);
    asking["mcp_consent_agent_name"] = json!("Codex");
    asking["mcp_consent_agent_icon"] = json!("codex");
    asking["mcp_consent_target_title"] = json!("web-01");
    asking["mcp_consent_target_detail"] = json!("root@example.com:22");
    asking["mcp_consent_kind"] = json!("control");
    asking["mcp_consent_timeout_allow"] = json!(true);
    let asking_state = ShellProjection::from_value(asking).expect("consent state decodes");
    assert!(!asking_state.mcp_controlling);
    assert!(asking_state.mcp_consent_visible);
    assert_eq!(asking_state.mcp_consent_agent_name, "Codex");
    assert_eq!(asking_state.mcp_consent_agent_icon, "codex");
    assert_eq!(asking_state.mcp_consent_target_title, "web-01");
    assert_eq!(
        asking_state.mcp_consent_target_detail,
        "root@example.com:22"
    );
    assert_eq!(asking_state.mcp_consent_kind, "control");
    assert!(asking_state.mcp_consent_timeout_allow);
    let asking_roundtrip = ShellProjection::from_value(
        serde_json::to_value(&asking_state).expect("consent state serializes"),
    )
    .expect("consent state round-trips");
    assert_eq!(asking_roundtrip, asking_state);

    // ---- Missing fields take serde defaults --------------------------------
    let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(empty.settings_appearance_preview.is_none());
    assert_eq!(empty.settings_appearance_preview_background, [0, 0, 0]);
    for flag in [
        empty.password_prompt_visible,
        empty.host_key_prompt_visible,
        empty.settings_confirm_close_session,
        empty.settings_confirm_quit_app,
        empty.settings_debug_logging_enabled,
        empty.settings_appearance_visible,
        empty.settings_terminal_auto_copy,
        empty.settings_sftp_show_hidden,
        empty.settings_sftp_editor_custom_visible,
        empty.settings_master_password_set,
        empty.settings_master_password_locked,
        empty.settings_master_password_unlock_visible,
        empty.settings_resident_in_tray,
        empty.settings_mcp_enabled,
        empty.settings_mcp_listen_lan,
        empty.settings_mcp_view_user_connections,
        empty.settings_mcp_control_user_connections,
        empty.settings_mcp_auto_approve_control,
        empty.settings_mcp_consent_timeout_allow,
        empty.mcp_controlling,
        empty.mcp_consent_visible,
        empty.mcp_consent_timeout_allow,
    ] {
        assert!(!flag);
    }
    for text in [
        &empty.password_prompt_host_text,
        &empty.host_key_prompt_text,
        &empty.host_key_prompt_target_text,
        &empty.host_key_prompt_known_hosts_path_text,
        &empty.host_key_prompt_algorithm_text,
        &empty.host_key_prompt_fingerprint_text,
        &empty.host_key_prompt_expected_algorithm_text,
        &empty.host_key_prompt_expected_fingerprint_text,
        &empty.host_key_prompt_mode_text,
        &empty.settings_language_text,
        &empty.settings_appearance_font_family_text,
        &empty.settings_appearance_font_size_text,
        &empty.settings_appearance_backup_font_text,
        &empty.settings_appearance_status_text,
        &empty.settings_scrollback_lines_text,
        &empty.settings_scrollback_max_cells_text,
        &empty.settings_sftp_editor_path_text,
        &empty.settings_sftp_status_kind_text,
        &empty.settings_sftp_status_text,
        &empty.settings_master_password_status_text,
        &empty.settings_master_password_unlock_error_text,
        &empty.settings_mcp_port_text,
        &empty.settings_mcp_api_key_text,
        &empty.settings_mcp_status_text,
        &empty.settings_mcp_boundaries_text,
        &empty.settings_mcp_host_config_text,
        &empty.settings_mcp_control_grant_minutes_text,
        &empty.settings_mcp_consent_timeout_secs_text,
        &empty.mcp_controlling_agent_name,
        &empty.mcp_controlling_agent_icon,
        &empty.mcp_consent_agent_name,
        &empty.mcp_consent_agent_icon,
        &empty.mcp_consent_target_title,
        &empty.mcp_consent_target_detail,
        &empty.mcp_consent_kind,
    ] {
        assert_eq!(text, "");
    }
    for index in [
        empty.settings_appearance_font_index,
        empty.settings_terminal_middle_click_index,
        empty.settings_terminal_right_click_index,
        empty.settings_terminal_multi_line_paste_index,
        empty.settings_terminal_wide_line_mode_index,
        empty.settings_sftp_conflict_index,
        empty.settings_sftp_editor_index,
        empty.settings_security_known_hosts_count,
        empty.settings_security_private_keys_count,
        empty.settings_security_proxies_count,
    ] {
        assert_eq!(index, 0);
    }
    assert_eq!(empty.mcp_control_grant_minutes, 0);
    assert_eq!(empty.mcp_consent_timeout_secs, 0);
    assert!(empty.settings_appearance_font_options.is_empty());
    assert!(empty.settings_sftp_editor_options.is_empty());

    // Older Host builds / hand-built subsets: only supplied fields are set,
    // every other new field falls back to its default, and unknown (including
    // future `settings_*`) fields are ignored and never re-serialized.
    let partial = ShellProjection::from_value(json!({
        "password_prompt_visible": true,
        "password_prompt_host_text": "alice@example.com:2200",
        "settings_language_text": "zh-CN",
        "settings_appearance_visible": true,
        "settings_appearance_font_options": ["Consolas"],
        "settings_appearance_font_index": 0,
        "settings_sftp_editor_options": ["system-default", "custom"],
        "settings_mcp_enabled": true,
        "settings_mcp_port_text": "18765",
        "settings_future_field": 1
    }))
    .expect("partial settings payload decodes");
    assert!(partial.password_prompt_visible);
    assert_eq!(partial.password_prompt_host_text, "alice@example.com:2200");
    assert!(!partial.host_key_prompt_visible);
    assert_eq!(partial.host_key_prompt_mode_text, "");
    assert_eq!(partial.settings_language_text, "zh-CN");
    assert!(partial.settings_appearance_visible);
    assert_eq!(
        partial.settings_appearance_font_options,
        vec!["Consolas".to_owned()]
    );
    assert_eq!(partial.settings_appearance_font_index, 0);
    assert_eq!(partial.settings_appearance_font_family_text, "");
    assert!(!partial.settings_confirm_quit_app);
    assert!(!partial.settings_mcp_listen_lan);
    assert_eq!(partial.settings_mcp_port_text, "18765");
    assert_eq!(partial.settings_mcp_api_key_text, "");
    assert_eq!(partial.settings_mcp_control_grant_minutes_text, "");
    assert_eq!(partial.settings_mcp_consent_timeout_secs_text, "");
    assert!(!partial.settings_mcp_consent_timeout_allow);
    assert_eq!(partial.mcp_controlling_agent_name, "");
    assert_eq!(partial.mcp_controlling_agent_icon, "");
    assert_eq!(partial.mcp_consent_agent_name, "");
    assert_eq!(partial.mcp_consent_agent_icon, "");
    assert_eq!(partial.mcp_consent_target_title, "");
    assert_eq!(partial.mcp_consent_target_detail, "");
    assert_eq!(partial.mcp_consent_kind, "");
    assert_eq!(partial.mcp_control_grant_minutes, 0);
    assert_eq!(partial.mcp_consent_timeout_secs, 0);
    assert!(!partial.mcp_consent_timeout_allow);
    assert_eq!(partial.settings_security_known_hosts_count, 0);
    assert_eq!(
        partial.settings_sftp_editor_options,
        vec!["system-default".to_owned(), "custom".to_owned()]
    );
    assert!(!partial.settings_sftp_editor_custom_visible);
    assert_eq!(partial.settings_sftp_editor_index, 0);
    let re_encoded = serde_json::to_value(&partial).expect("partial serializes");
    assert!(
        re_encoded.get("settings_future_field").is_none(),
        "unknown settings_* field must be ignored, not re-serialized"
    );
    assert!(
        re_encoded.get("quit_confirm_visible").is_none(),
        "wire must not fabricate fields the Host does not project"
    );
}

/// Real Host evidence: the GPUI e2e run writes the full live `AppProjection`
/// JSON to `%TEMP%\yshell-gpui-e2e\out\projection-after-activate.json`
/// (read-only; from the current branch's real Host + SSH fixture). The sample
/// is machine-local, so this test is a no-op when it is absent and never fails
/// on clean machines. Set `YSHELL_GPUI_WIRE_PROJECTION_SAMPLE` to point at
/// another real sample; run with `--nocapture` to print the decoded summary.
#[test]
fn real_host_projection_sample_decodes_when_available() {
    use std::path::PathBuf;

    let path = std::env::var_os("YSHELL_GPUI_WIRE_PROJECTION_SAMPLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let temp = std::env::var_os("TEMP")
                .or_else(|| std::env::var_os("TMP"))
                .unwrap_or_default();
            PathBuf::from(temp)
                .join("yshell-gpui-e2e")
                .join("out")
                .join("projection-after-activate.json")
        });
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!(
            "skipping real Host sample decode: {} is not present",
            path.display()
        );
        return;
    };
    let projection = ShellProjection::from_slice(&bytes).unwrap_or_else(|error| {
        panic!(
            "real Host projection sample {} must decode: {error}",
            path.display()
        )
    });
    let model = projection.read_model();

    // Tabs + active tab: real Host opaque string ids.
    assert!(!projection.app_version_text.is_empty());
    assert!(!projection.tabs.is_empty());
    // Shell v2 fields, when present in the live sample, obey the Host's
    // value domains (older samples without them simply decode as defaults).
    assert!(
        ["", "group", "paused"].contains(&projection.input_sync_mode_text.as_str()),
        "unexpected input_sync_mode_text: {:?}",
        projection.input_sync_mode_text
    );
    assert!(
        !projection.input_sync_active || !projection.input_sync_mode_text.is_empty(),
        "an active sync group must carry a non-empty mode id"
    );
    assert!(projection.input_sync_target_count >= 0);
    assert!(
        !projection.active_session_connected || projection.has_active_session,
        "a connected focused session implies has_active_session"
    );
    assert!(
        !projection.logging_active || projection.has_active_session,
        "logging is derived from the focused session"
    );
    assert!(
        ["", "no-session", "not-connected", "local-terminal"]
            .contains(&projection.tab_menu_receive_key_input_reason_text.as_str()),
        "unexpected tab sync disabled reason: {:?}",
        projection.tab_menu_receive_key_input_reason_text
    );
    assert!(
        projection.tab_menu_receive_key_input_enabled
            || !projection.tab_menu_receive_key_input_reason_text.is_empty(),
        "a disabled tab sync item carries a reason id"
    );
    assert!(projection.close_window_confirm_active_count >= 0);
    assert!(projection
        .quit_confirm_details
        .iter()
        .all(|line| !line.is_empty()));
    assert!(
        !projection.logging_file_name_text.contains(['/', '\\']),
        "logging_file_name_text is a bare file name, never a path"
    );
    // Phase 7 Find fields: the real sample carries the full group; value
    // domains follow Host `terminal_search_summary_parts`.
    assert!(
        ["", "prompt", "invalid", "empty", "found"]
            .contains(&projection.terminal_search_kind_text.as_str()),
        "unexpected terminal_search_kind_text: {:?}",
        projection.terminal_search_kind_text
    );
    assert!(projection.terminal_search_match_count >= 0);
    assert!(projection.terminal_search_current_index >= 0);
    assert!(projection.terminal_find_across_selected_index >= -1);
    assert!(
        projection.terminal_find_across_rows.is_empty() || projection.terminal_search_across,
        "across rows only exist while searching across"
    );
    for row in &projection.terminal_find_across_rows {
        assert!(!row.tab_id.is_empty());
        assert!(!row.title.is_empty());
        assert!(row.match_count > 0);
    }
    if projection.terminal_search_kind_text == "found" {
        assert!(projection.terminal_search_match_count > 0);
        assert!(projection.terminal_search_current_index >= 1);
        assert!(projection.terminal_search_current_index <= projection.terminal_search_match_count);
    }
    // Phase 7 N6 logging fields: mode id domain + Host-derived invariants.
    assert!(
        ["", "off", "auto", "manual"].contains(&projection.logging_mode_text.as_str()),
        "unexpected logging_mode_text: {:?}",
        projection.logging_mode_text
    );
    assert_eq!(
        projection.terminal_logging_stop_enabled, projection.logging_active,
        "stop is enabled exactly while the active session is logging"
    );
    assert!(
        !projection.terminal_logging_stop_enabled || projection.terminal_logging_start_enabled,
        "logging can only be active when there is an active session"
    );
    assert!(
        !projection.logging_dialog_input_confirmed || projection.logging_dialog_include_input,
        "input confirmation implies recording input"
    );
    assert!(
        projection.logging_dialog_file_name_error_text.is_empty()
            || !projection.logging_dialog_file_exists,
        "an invalid file name cannot resolve to an existing target"
    );
    assert!(
        !projection.terminal_logging_open_file_enabled || !projection.logging_path_text.is_empty(),
        "opening the log file requires a projected path"
    );
    let active = model
        .active_tab
        .as_ref()
        .expect("real sample has an active tab");
    assert_eq!(active.id, projection.active_tab_id);
    assert!(!active.id.is_empty());
    assert!(!active.title.is_empty());

    // Saved-session tree: real rows decode with all 8 fields; ids are the
    // click keys (string, non-empty).
    assert!(!projection.session_tree_rows.is_empty());
    for row in &projection.session_tree_rows {
        assert!(
            row.kind == "folder" || row.kind == "session",
            "unexpected tree row kind: {}",
            row.kind
        );
        assert!(!row.id.is_empty());
        assert!(!row.label.is_empty());
        assert!(row.depth >= 0);
        if row.kind == "folder" {
            assert!(
                row.detail.parse::<i32>().is_ok(),
                "folder detail is a count"
            );
        } else {
            assert!(!row.expanded);
            assert!(!row.detail.is_empty());
            assert!(!row.icon_name.is_empty());
        }
    }
    assert!(projection
        .session_tree_rows
        .iter()
        .any(|row| row.kind == "folder"));
    assert!(projection
        .session_tree_rows
        .iter()
        .any(|row| row.kind == "session"));

    // Tunnels: the complete schema decodes even when the active session has
    // no forwards; the allowed summary kinds and row/kind invariants hold.
    let tunnels = &model.tunnels;
    assert!(
        [
            TUNNELS_SUMMARY_KIND_NO_ACTIVE,
            TUNNELS_SUMMARY_KIND_NONE,
            TUNNELS_SUMMARY_KIND_ROWS,
        ]
        .contains(&tunnels.summary_kind_text.as_str()),
        "unexpected tunnels summary kind: {:?}",
        tunnels.summary_kind_text
    );
    assert_eq!(tunnels.visible, projection.tunnels_visible);
    if tunnels.is_empty() {
        assert_ne!(tunnels.summary_kind_text, TUNNELS_SUMMARY_KIND_ROWS);
        assert!(tunnels.summary_rows_text.is_empty());
        assert!(tunnels.shows_no_active_session() ^ tunnels.shows_no_configured_tunnels());
        assert!(
            tunnels.shows_no_active_session()
                == (tunnels.summary_kind_text == TUNNELS_SUMMARY_KIND_NO_ACTIVE)
        );
    } else {
        assert_eq!(tunnels.summary_kind_text, TUNNELS_SUMMARY_KIND_ROWS);
        assert!(!tunnels.summary_rows_text.is_empty());
        assert!(tunnels.summary_rows_text.lines().count() <= 4);
        assert!(!tunnels.shows_no_active_session());
        assert!(!tunnels.shows_no_configured_tunnels());
        for row in &tunnels.rows {
            assert!(!row.id.is_empty());
            assert!(!row.name_text.is_empty());
            assert!(!row.summary_text.is_empty());
            assert!(["idle", "active", "error"].contains(&row.status_id.as_str()));
            assert!(!row.status_text.is_empty());
            assert!(["local", "remote", "dynamic"].contains(&row.kind_id.as_str()));
        }
    }

    // Quick Commands: only visibility/frame exist on the real projection; the
    // wire models no command rows and the flag matches the dock lookup.
    assert_eq!(
        model.panels.get("quick_commands"),
        Some(projection.commands_visible)
    );
    assert_eq!(
        projection.layout.quick_commands_frame.visible,
        projection.commands_visible
    );

    // App theme: real projection carries mode/accent index + resolved colors.
    let theme = &model.app_theme;
    assert!((0..=2).contains(&theme.mode_index));
    assert!((0..=6).contains(&theme.accent_index));
    assert_eq!(theme.accent_light_swatches.len(), 7);
    assert_eq!(theme.accent_dark_swatches.len(), 7);
    assert_ne!(theme.active_accent_light, [0, 0, 0]);
    assert_ne!(theme.active_accent_dark, [0, 0, 0]);
    assert_eq!(
        theme.is_dark(false),
        theme.mode_index == 2,
        "explicit dark vs. light/follow-system"
    );
    assert_eq!(
        theme.accent_rgb(false),
        if theme.is_dark(false) {
            theme.active_accent_dark
        } else {
            theme.active_accent_light
        }
    );

    // Phase 4: auth prompt + Settings v1 fields from the live projection obey
    // the Host's value domains; an idle prompt carries empty text.
    assert!(
        ["", "first-trust", "changed"].contains(&projection.host_key_prompt_mode_text.as_str()),
        "unexpected host_key_prompt_mode_text: {:?}",
        projection.host_key_prompt_mode_text
    );
    assert!(
        !projection.host_key_prompt_visible || !projection.host_key_prompt_target_text.is_empty(),
        "a visible host-key prompt must carry a target"
    );
    assert!(
        !projection.password_prompt_visible || !projection.password_prompt_host_text.is_empty(),
        "a visible password prompt must carry a host text"
    );
    assert!(
        ["system", "zh-CN", "en-US"].contains(&projection.settings_language_text.as_str()),
        "unexpected settings_language_text: {:?}",
        projection.settings_language_text
    );
    assert!(
        !projection.settings_appearance_font_family_text.is_empty(),
        "the real Host always projects a font family"
    );
    assert!(!projection.settings_appearance_font_options.is_empty());
    assert!(
        (0..projection.settings_appearance_font_options.len() as i32)
            .contains(&projection.settings_appearance_font_index),
        "font index {} out of range for {:?}",
        projection.settings_appearance_font_index,
        projection.settings_appearance_font_options
    );
    assert!((0..=1).contains(&projection.settings_terminal_middle_click_index));
    assert!((0..=2).contains(&projection.settings_terminal_right_click_index));
    assert!((0..=2).contains(&projection.settings_terminal_multi_line_paste_index));
    assert!((0..=1).contains(&projection.settings_terminal_wide_line_mode_index));
    assert!(projection
        .settings_scrollback_lines_text
        .parse::<u32>()
        .is_ok());
    assert!(projection
        .settings_scrollback_max_cells_text
        .parse::<u64>()
        .is_ok());
    assert!((0..=3).contains(&projection.settings_sftp_conflict_index));
    assert!(!projection.settings_sftp_editor_options.is_empty());
    assert!(
        (0..projection.settings_sftp_editor_options.len() as i32)
            .contains(&projection.settings_sftp_editor_index),
        "sftp editor index {} out of range for {:?}",
        projection.settings_sftp_editor_index,
        projection.settings_sftp_editor_options
    );
    assert!(
        !projection.settings_sftp_editor_custom_visible
            || projection.settings_sftp_editor_index
                == projection.settings_sftp_editor_options.len() as i32 - 1,
        "the Custom editor row is the last dropdown entry"
    );
    assert!(
        ["hint", "custom-editor-path-required", "saved"]
            .contains(&projection.settings_sftp_status_kind_text.as_str()),
        "unexpected settings_sftp_status_kind_text: {:?}",
        projection.settings_sftp_status_kind_text
    );
    assert!(
        !projection.settings_master_password_locked || projection.settings_master_password_set,
        "a locked master password must be configured"
    );
    assert!(
        [
            "",
            "too-short",
            "mismatch",
            "current-required",
            "wrong-current",
            "not-set"
        ]
        .contains(
            &projection
                .settings_master_password_unlock_error_text
                .as_str()
        ),
        "unexpected master-password unlock error id: {:?}",
        projection.settings_master_password_unlock_error_text
    );
    assert!(projection.settings_security_known_hosts_count >= 0);
    assert!(projection.settings_security_private_keys_count >= 0);
    assert!(projection.settings_security_proxies_count >= 0);
    assert!(
        [
            "disabled",
            "starting",
            "ready",
            "failed",
            "controlling",
            "awaiting-consent"
        ]
        .contains(&projection.settings_mcp_status_text.as_str()),
        "unexpected settings_mcp_status_text: {:?}",
        projection.settings_mcp_status_text
    );
    assert!(
        projection.settings_mcp_port_text.parse::<u16>().is_ok(),
        "settings_mcp_port_text is decimal text: {:?}",
        projection.settings_mcp_port_text
    );
    assert!(
        projection
            .settings_mcp_host_config_text
            .contains("mcpServers"),
        "MCP host config snippet carries the stdio server entry"
    );

    // Decoded highlights for the report (`cargo test ... -- --nocapture`).
    eprintln!(
        "real Host projection decoded: path={} app_version={} tabs={} active_tab={:?} ({})",
        path.display(),
        projection.app_version_text,
        projection.tabs.len(),
        active.id,
        active.title
    );
    eprintln!(
        "  session_tree_rows={} -> {}",
        projection.session_tree_rows.len(),
        projection
            .session_tree_rows
            .iter()
            .map(|row| format!(
                "{}:{} label={:?} detail={:?} expanded={} selected={} icon={:?}",
                row.kind, row.id, row.label, row.detail, row.expanded, row.selected, row.icon_name
            ))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    eprintln!(
        "  tunnels: visible={} summary_kind={:?} summary_rows_text={:?} rows={}",
        tunnels.visible,
        tunnels.summary_kind_text,
        tunnels.summary_rows_text,
        tunnels.rows.len()
    );
    eprintln!(
        "  quick_commands: commands_visible={} frame_visible={} frame_placement={:?} rows_modeled=0 (Host projects none)",
        projection.commands_visible,
        projection.layout.quick_commands_frame.visible,
        projection.layout.quick_commands_frame.placement
    );
    eprintln!(
        "  app_theme: mode_index={} accent_index={} active_accent_light={:?} active_accent_dark={:?} swatches={}/{} (is_dark follow-system: system_light={}, system_dark={})",
        theme.mode_index,
        theme.accent_index,
        theme.active_accent_light,
        theme.active_accent_dark,
        theme.accent_light_swatches.len(),
        theme.accent_dark_swatches.len(),
        theme.is_dark(false),
        theme.is_dark(true),
    );
    eprintln!(
        "  shell_v2: has_active_session={} active_session_connected={} has_saved_selection={} scrollback={} screen_content={} input_sync=({},{:?},{}) logging=({},{:?}) tab_menu=(mode={:?}, split={}, receive_key={}/{}/{:?}) close_window=({},{}) quit_details={} quit_note={:?} session_search={:?} selection_id={:?}",
        projection.has_active_session,
        projection.active_session_connected,
        projection.has_saved_selection,
        projection.terminal_has_scrollback,
        projection.terminal_has_screen_content,
        projection.input_sync_active,
        projection.input_sync_mode_text,
        projection.input_sync_target_count,
        projection.logging_active,
        projection.logging_file_name_text,
        projection.tab_menu_mode_text,
        projection.tab_menu_split_enabled,
        projection.tab_menu_receive_key_input_enabled,
        projection.tab_menu_receives_key_input_checked,
        projection.tab_menu_receive_key_input_reason_text,
        projection.close_window_confirm_visible,
        projection.close_window_confirm_active_count,
        projection.quit_confirm_details.len(),
        projection.quit_confirm_note_text,
        projection.session_search_text,
        projection.saved_session_selection_id_text,
    );
    eprintln!(
        "  phase4: auth=(password={}/{}, host_key={}/{}/{:?}/{:?}/{:?}) unlock=({}/{:?}) settings=(lang={:?}, close_confirm={}, quit_confirm={}, debug_log={}) appearance=(visible={}, font={:?}, index={}/{}, size={:?}, backup={:?}, status={:?}) terminal=(indices={}/{}/{}/{}, auto_copy={}, scrollback={:?}/{:?}) sftp=(hidden={}, conflict={}, editor={}/{}, custom_visible={}, path={:?}, status={}/{:?}) security=(set={}, locked={}, status={:?}, counts={}/{}/{}) mcp=(resident={}, enabled={}, port={:?}, lan={}, view={}, control={}, auto={}, status={:?}, detail={:?}, host_config_chars={})",
        projection.password_prompt_visible,
        projection.password_prompt_host_text,
        projection.host_key_prompt_visible,
        projection.host_key_prompt_target_text,
        projection.host_key_prompt_mode_text,
        projection.host_key_prompt_algorithm_text,
        projection.host_key_prompt_fingerprint_text,
        projection.settings_master_password_unlock_visible,
        projection.settings_master_password_unlock_error_text,
        projection.settings_language_text,
        projection.settings_confirm_close_session,
        projection.settings_confirm_quit_app,
        projection.settings_debug_logging_enabled,
        projection.settings_appearance_visible,
        projection.settings_appearance_font_family_text,
        projection.settings_appearance_font_index,
        projection.settings_appearance_font_options.len(),
        projection.settings_appearance_font_size_text,
        projection.settings_appearance_backup_font_text,
        projection.settings_appearance_status_text,
        projection.settings_terminal_middle_click_index,
        projection.settings_terminal_right_click_index,
        projection.settings_terminal_multi_line_paste_index,
        projection.settings_terminal_wide_line_mode_index,
        projection.settings_terminal_auto_copy,
        projection.settings_scrollback_lines_text,
        projection.settings_scrollback_max_cells_text,
        projection.settings_sftp_show_hidden,
        projection.settings_sftp_conflict_index,
        projection.settings_sftp_editor_index,
        projection.settings_sftp_editor_options.len(),
        projection.settings_sftp_editor_custom_visible,
        projection.settings_sftp_editor_path_text,
        projection.settings_sftp_status_kind_text,
        projection.settings_sftp_status_text,
        projection.settings_master_password_set,
        projection.settings_master_password_locked,
        projection.settings_master_password_status_text,
        projection.settings_security_known_hosts_count,
        projection.settings_security_private_keys_count,
        projection.settings_security_proxies_count,
        projection.settings_resident_in_tray,
        projection.settings_mcp_enabled,
        projection.settings_mcp_port_text,
        projection.settings_mcp_listen_lan,
        projection.settings_mcp_view_user_connections,
        projection.settings_mcp_control_user_connections,
        projection.settings_mcp_auto_approve_control,
        projection.settings_mcp_status_text,
        projection.settings_mcp_boundaries_text,
        projection.settings_mcp_host_config_text.chars().count(),
    );
}

#[test]
fn split_defaults_when_only_partial_fields_exist() {
    let split = WorkspaceSplitProjection::default();
    assert!(!split.active);
    assert_eq!(split.ratio, 0.0);
    assert_eq!(split.pane_count, 0);
    assert!(!split.can_split && !split.can_close_pane);
    let view = yshell_gpui_wire::SplitView::from_projection(&split);
    assert!(!view.is_split());
    assert!(view.focused_mode_text().is_none());

    // active=true with a single pane is not a multi-pane split.
    let single = WorkspaceSplitProjection {
        active: true,
        pane_count: 1,
        ..Default::default()
    };
    assert!(!yshell_gpui_wire::SplitView::from_projection(&single).is_split());
}

/// Phase 6 wire: the Auth multi-method prompt. 24 flat `auth_prompt_*` Host
/// fields copied 1:1 from `crates/yshell-app/src/runtime/projection.rs`
/// L2625-2648 (`AppRuntime::auth_prompt_projection_parts`), plus the nested
/// `AuthKeyOption` (`runtime/connection.rs` L2183) and `AuthPromptQuestion`
/// (L2191) rows.
///
/// Idle values are the Host's real idle output (`visible=false`,
/// `has_usable_method=true`, all three method flags `true`, `selected_method=0`,
/// `selected_key_index=-1`). The password / public-key / keyboard-interactive
/// states are the real shapes that `auth_prompt_projection_parts` emits while a
/// `PendingAuthPrompt` is active. Secret inputs (`auth_prompt_password_text`,
/// `auth_prompt_passphrase_text`) are always `""` on the wire.
#[test]
fn auth_prompt_multimethod_fields_decode_real_shapes() {
    // ---- Idle (no pending prompt) ------------------------------------------
    let idle = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!idle.auth_prompt_visible);
    assert_eq!(idle.auth_prompt_host_text, "");
    assert_eq!(idle.auth_prompt_problem_text, "");
    assert!(idle.auth_prompt_has_usable_method);
    assert_eq!(idle.auth_prompt_selected_method, 0);
    assert!(idle.auth_prompt_password_visible);
    assert!(idle.auth_prompt_publickey_visible);
    assert!(idle.auth_prompt_keyboard_visible);
    assert!(!idle.auth_prompt_submit_enabled);
    assert_eq!(idle.auth_prompt_password_text, "");
    assert!(!idle.auth_prompt_remember_password);
    assert!(idle.auth_prompt_key_options.is_empty());
    assert_eq!(idle.auth_prompt_selected_key_index, -1);
    assert_eq!(idle.auth_prompt_selected_key_label, "");
    assert_eq!(idle.auth_prompt_passphrase_text, "");
    assert!(!idle.auth_prompt_use_agent);
    assert!(!idle.auth_prompt_publickey_submit_enabled);
    assert_eq!(idle.auth_prompt_challenge_name, "");
    assert_eq!(idle.auth_prompt_challenge_instruction, "");
    assert!(idle.auth_prompt_challenge_prompts.is_empty());
    assert_eq!(idle.auth_prompt_challenge_round, 0);
    assert_eq!(idle.auth_prompt_challenge_round_total, 0);
    assert!(!idle.auth_prompt_keyboard_final_round);
    assert!(!idle.auth_prompt_keyboard_submit_enabled);

    // ---- Password selected; server offers password + public key ------------
    let mut password = sample_projection();
    password["auth_prompt_visible"] = json!(true);
    password["auth_prompt_host_text"] = json!("alice@example.com:2200");
    password["auth_prompt_problem_text"] =
        json!("Authentication failed: invalid credentials. Check the password and try again.");
    password["auth_prompt_has_usable_method"] = json!(true);
    password["auth_prompt_selected_method"] = json!(0);
    password["auth_prompt_password_visible"] = json!(true);
    password["auth_prompt_publickey_visible"] = json!(true);
    password["auth_prompt_keyboard_visible"] = json!(false);
    password["auth_prompt_submit_enabled"] = json!(true);
    password["auth_prompt_password_text"] = json!("");
    password["auth_prompt_remember_password"] = json!(true);
    password["auth_prompt_key_options"] = json!([
        {"id": "key-12345678", "label": "Work key", "detail": "ssh-ed25519 SHA256:abc123"}
    ]);
    password["auth_prompt_selected_key_index"] = json!(-1);
    password["auth_prompt_selected_key_label"] = json!("");
    password["auth_prompt_passphrase_text"] = json!("");
    password["auth_prompt_use_agent"] = json!(false);
    password["auth_prompt_publickey_submit_enabled"] = json!(false);
    password["auth_prompt_challenge_name"] = json!("");
    password["auth_prompt_challenge_instruction"] = json!("");
    password["auth_prompt_challenge_prompts"] = json!([]);
    password["auth_prompt_challenge_round"] = json!(0);
    password["auth_prompt_challenge_round_total"] = json!(0);
    password["auth_prompt_keyboard_final_round"] = json!(false);
    password["auth_prompt_keyboard_submit_enabled"] = json!(false);
    let password_state =
        ShellProjection::from_value(password).expect("password auth prompt decodes");
    assert!(password_state.auth_prompt_visible);
    assert_eq!(
        password_state.auth_prompt_host_text,
        "alice@example.com:2200"
    );
    assert_eq!(
        password_state.auth_prompt_problem_text,
        "Authentication failed: invalid credentials. Check the password and try again."
    );
    assert!(password_state.auth_prompt_has_usable_method);
    assert_eq!(password_state.auth_prompt_selected_method, 0);
    assert!(password_state.auth_prompt_password_visible);
    assert!(password_state.auth_prompt_publickey_visible);
    assert!(!password_state.auth_prompt_keyboard_visible);
    assert!(password_state.auth_prompt_submit_enabled);
    assert_eq!(password_state.auth_prompt_password_text, "");
    assert!(password_state.auth_prompt_remember_password);
    assert_eq!(
        password_state.auth_prompt_key_options,
        vec![AuthKeyOption {
            id: "key-12345678".to_owned(),
            label: "Work key".to_owned(),
            detail: "ssh-ed25519 SHA256:abc123".to_owned(),
        }]
    );
    assert_eq!(password_state.auth_prompt_selected_key_index, -1);
    assert_eq!(password_state.auth_prompt_selected_key_label, "");
    assert_eq!(password_state.auth_prompt_passphrase_text, "");
    assert!(!password_state.auth_prompt_use_agent);
    assert!(!password_state.auth_prompt_publickey_submit_enabled);
    assert_eq!(password_state.auth_prompt_challenge_name, "");
    assert_eq!(password_state.auth_prompt_challenge_instruction, "");
    assert!(password_state.auth_prompt_challenge_prompts.is_empty());
    assert_eq!(password_state.auth_prompt_challenge_round, 0);
    assert_eq!(password_state.auth_prompt_challenge_round_total, 0);
    assert!(!password_state.auth_prompt_keyboard_final_round);
    assert!(!password_state.auth_prompt_keyboard_submit_enabled);
    let password_json = serde_json::to_value(&password_state).expect("password prompt serializes");
    assert_eq!(password_json["auth_prompt_visible"], json!(true));
    assert_eq!(password_json["auth_prompt_selected_method"], json!(0));
    assert_eq!(password_json["auth_prompt_selected_key_index"], json!(-1));
    assert_eq!(password_json["auth_prompt_submit_enabled"], json!(true));
    assert_eq!(
        password_json["auth_prompt_key_options"],
        json!([{"id": "key-12345678", "label": "Work key", "detail": "ssh-ed25519 SHA256:abc123"}])
    );
    assert_eq!(
        ShellProjection::from_value(password_json).expect("password prompt round-trips"),
        password_state
    );

    // ---- Public key selected: managed key rows + agent / passphrase flags ---
    let mut publickey = sample_projection();
    publickey["auth_prompt_visible"] = json!(true);
    publickey["auth_prompt_host_text"] = json!("deploy@prod.example.test:2222");
    publickey["auth_prompt_problem_text"] = json!("");
    publickey["auth_prompt_has_usable_method"] = json!(true);
    publickey["auth_prompt_selected_method"] = json!(1);
    publickey["auth_prompt_password_visible"] = json!(false);
    publickey["auth_prompt_publickey_visible"] = json!(true);
    publickey["auth_prompt_keyboard_visible"] = json!(false);
    publickey["auth_prompt_submit_enabled"] = json!(false);
    publickey["auth_prompt_password_text"] = json!("");
    publickey["auth_prompt_remember_password"] = json!(false);
    publickey["auth_prompt_key_options"] = json!([
        {"id": "key-12345678", "label": "Work key", "detail": "ssh-ed25519 SHA256:abc123"},
        {"id": "key-87654321", "label": "Personal key", "detail": "ssh-rsa SHA256:def456"}
    ]);
    publickey["auth_prompt_selected_key_index"] = json!(1);
    publickey["auth_prompt_selected_key_label"] = json!("Personal key ssh-rsa");
    publickey["auth_prompt_passphrase_text"] = json!("");
    publickey["auth_prompt_use_agent"] = json!(true);
    publickey["auth_prompt_publickey_submit_enabled"] = json!(true);
    publickey["auth_prompt_challenge_name"] = json!("");
    publickey["auth_prompt_challenge_instruction"] = json!("");
    publickey["auth_prompt_challenge_prompts"] = json!([]);
    publickey["auth_prompt_challenge_round"] = json!(0);
    publickey["auth_prompt_challenge_round_total"] = json!(0);
    publickey["auth_prompt_keyboard_final_round"] = json!(false);
    publickey["auth_prompt_keyboard_submit_enabled"] = json!(false);
    let publickey_state =
        ShellProjection::from_value(publickey).expect("public-key auth prompt decodes");
    assert!(publickey_state.auth_prompt_visible);
    assert_eq!(
        publickey_state.auth_prompt_host_text,
        "deploy@prod.example.test:2222"
    );
    assert_eq!(publickey_state.auth_prompt_problem_text, "");
    assert!(publickey_state.auth_prompt_has_usable_method);
    assert_eq!(publickey_state.auth_prompt_selected_method, 1);
    assert!(!publickey_state.auth_prompt_password_visible);
    assert!(publickey_state.auth_prompt_publickey_visible);
    assert!(!publickey_state.auth_prompt_keyboard_visible);
    assert!(!publickey_state.auth_prompt_submit_enabled);
    assert_eq!(publickey_state.auth_prompt_password_text, "");
    assert!(!publickey_state.auth_prompt_remember_password);
    assert_eq!(
        publickey_state.auth_prompt_key_options,
        vec![
            AuthKeyOption {
                id: "key-12345678".to_owned(),
                label: "Work key".to_owned(),
                detail: "ssh-ed25519 SHA256:abc123".to_owned(),
            },
            AuthKeyOption {
                id: "key-87654321".to_owned(),
                label: "Personal key".to_owned(),
                detail: "ssh-rsa SHA256:def456".to_owned(),
            },
        ]
    );
    assert_eq!(publickey_state.auth_prompt_selected_key_index, 1);
    assert_eq!(
        publickey_state.auth_prompt_selected_key_label,
        "Personal key ssh-rsa"
    );
    assert_eq!(publickey_state.auth_prompt_passphrase_text, "");
    assert!(publickey_state.auth_prompt_use_agent);
    assert!(publickey_state.auth_prompt_publickey_submit_enabled);
    assert_eq!(publickey_state.auth_prompt_challenge_name, "");
    assert!(publickey_state.auth_prompt_challenge_prompts.is_empty());
    assert_eq!(publickey_state.auth_prompt_challenge_round, 0);
    assert_eq!(publickey_state.auth_prompt_challenge_round_total, 0);
    assert!(!publickey_state.auth_prompt_keyboard_final_round);
    assert!(!publickey_state.auth_prompt_keyboard_submit_enabled);
    let publickey_json =
        serde_json::to_value(&publickey_state).expect("public-key prompt serializes");
    assert_eq!(publickey_json["auth_prompt_selected_method"], json!(1));
    assert_eq!(publickey_json["auth_prompt_use_agent"], json!(true));
    assert_eq!(publickey_json["auth_prompt_selected_key_index"], json!(1));
    assert_eq!(
        publickey_json["auth_prompt_key_options"][1],
        json!({"id": "key-87654321", "label": "Personal key", "detail": "ssh-rsa SHA256:def456"})
    );
    assert_eq!(
        ShellProjection::from_value(publickey_json).expect("public-key prompt round-trips"),
        publickey_state
    );

    // ---- Keyboard-interactive selected: round 1 of 2, mixed echo prompts ----
    let mut keyboard = sample_projection();
    keyboard["auth_prompt_visible"] = json!(true);
    keyboard["auth_prompt_host_text"] = json!("alice@example.com:2200");
    keyboard["auth_prompt_problem_text"] = json!("");
    keyboard["auth_prompt_has_usable_method"] = json!(true);
    keyboard["auth_prompt_selected_method"] = json!(2);
    keyboard["auth_prompt_password_visible"] = json!(false);
    keyboard["auth_prompt_publickey_visible"] = json!(false);
    keyboard["auth_prompt_keyboard_visible"] = json!(true);
    keyboard["auth_prompt_submit_enabled"] = json!(false);
    keyboard["auth_prompt_password_text"] = json!("");
    keyboard["auth_prompt_remember_password"] = json!(false);
    keyboard["auth_prompt_key_options"] = json!([]);
    keyboard["auth_prompt_selected_key_index"] = json!(-1);
    keyboard["auth_prompt_selected_key_label"] = json!("");
    keyboard["auth_prompt_passphrase_text"] = json!("");
    keyboard["auth_prompt_use_agent"] = json!(false);
    keyboard["auth_prompt_publickey_submit_enabled"] = json!(false);
    keyboard["auth_prompt_challenge_name"] = json!("OTP");
    keyboard["auth_prompt_challenge_instruction"] =
        json!("Enter the one-time code from your authenticator.");
    keyboard["auth_prompt_challenge_prompts"] = json!([
        {"text": "Verification code:", "echo": false, "answer": ""},
        {"text": "Device name:", "echo": true, "answer": "laptop"}
    ]);
    keyboard["auth_prompt_challenge_round"] = json!(1);
    keyboard["auth_prompt_challenge_round_total"] = json!(2);
    keyboard["auth_prompt_keyboard_final_round"] = json!(false);
    keyboard["auth_prompt_keyboard_submit_enabled"] = json!(true);
    let keyboard_state =
        ShellProjection::from_value(keyboard).expect("keyboard-interactive auth prompt decodes");
    assert!(keyboard_state.auth_prompt_visible);
    assert_eq!(
        keyboard_state.auth_prompt_host_text,
        "alice@example.com:2200"
    );
    assert!(keyboard_state.auth_prompt_has_usable_method);
    assert_eq!(keyboard_state.auth_prompt_selected_method, 2);
    assert!(!keyboard_state.auth_prompt_password_visible);
    assert!(!keyboard_state.auth_prompt_publickey_visible);
    assert!(keyboard_state.auth_prompt_keyboard_visible);
    assert!(!keyboard_state.auth_prompt_submit_enabled);
    assert!(keyboard_state.auth_prompt_key_options.is_empty());
    assert_eq!(keyboard_state.auth_prompt_selected_key_index, -1);
    assert!(!keyboard_state.auth_prompt_use_agent);
    assert!(!keyboard_state.auth_prompt_publickey_submit_enabled);
    assert_eq!(keyboard_state.auth_prompt_challenge_name, "OTP");
    assert_eq!(
        keyboard_state.auth_prompt_challenge_instruction,
        "Enter the one-time code from your authenticator."
    );
    assert_eq!(
        keyboard_state.auth_prompt_challenge_prompts,
        vec![
            AuthPromptQuestion {
                text: "Verification code:".to_owned(),
                echo: false,
                answer: String::new(),
            },
            AuthPromptQuestion {
                text: "Device name:".to_owned(),
                echo: true,
                answer: "laptop".to_owned(),
            },
        ]
    );
    assert_eq!(keyboard_state.auth_prompt_challenge_round, 1);
    assert_eq!(keyboard_state.auth_prompt_challenge_round_total, 2);
    assert!(!keyboard_state.auth_prompt_keyboard_final_round);
    assert!(keyboard_state.auth_prompt_keyboard_submit_enabled);
    let keyboard_json = serde_json::to_value(&keyboard_state).expect("keyboard prompt serializes");
    assert_eq!(keyboard_json["auth_prompt_selected_method"], json!(2));
    assert_eq!(keyboard_json["auth_prompt_challenge_round"], json!(1));
    assert_eq!(keyboard_json["auth_prompt_challenge_round_total"], json!(2));
    assert_eq!(
        keyboard_json["auth_prompt_challenge_prompts"],
        json!([
            {"text": "Verification code:", "echo": false, "answer": ""},
            {"text": "Device name:", "echo": true, "answer": "laptop"}
        ])
    );
    assert_eq!(
        ShellProjection::from_value(keyboard_json).expect("keyboard prompt round-trips"),
        keyboard_state
    );

    // ---- Keyboard-interactive final round (2 of 2) --------------------------
    let mut final_round = sample_projection();
    final_round["auth_prompt_visible"] = json!(true);
    final_round["auth_prompt_host_text"] = json!("alice@example.com:2200");
    final_round["auth_prompt_has_usable_method"] = json!(true);
    final_round["auth_prompt_selected_method"] = json!(2);
    final_round["auth_prompt_keyboard_visible"] = json!(true);
    final_round["auth_prompt_challenge_name"] = json!("Confirm");
    final_round["auth_prompt_challenge_instruction"] = json!("Confirm the login.");
    final_round["auth_prompt_challenge_prompts"] =
        json!([{"text": "Continue? (yes/no)", "echo": true, "answer": "yes"}]);
    final_round["auth_prompt_challenge_round"] = json!(2);
    final_round["auth_prompt_challenge_round_total"] = json!(2);
    final_round["auth_prompt_keyboard_final_round"] = json!(true);
    final_round["auth_prompt_keyboard_submit_enabled"] = json!(true);
    let final_state = ShellProjection::from_value(final_round).expect("final round decodes");
    assert_eq!(final_state.auth_prompt_selected_method, 2);
    assert_eq!(final_state.auth_prompt_challenge_name, "Confirm");
    assert_eq!(final_state.auth_prompt_challenge_round, 2);
    assert_eq!(final_state.auth_prompt_challenge_round_total, 2);
    assert!(final_state.auth_prompt_keyboard_final_round);
    assert!(final_state.auth_prompt_keyboard_submit_enabled);
    assert_eq!(
        final_state.auth_prompt_challenge_prompts,
        vec![AuthPromptQuestion {
            text: "Continue? (yes/no)".to_owned(),
            echo: true,
            answer: "yes".to_owned(),
        }]
    );

    // ---- No usable method: Host still shows the prompt with a problem ------
    let mut blocked = sample_projection();
    blocked["auth_prompt_visible"] = json!(true);
    blocked["auth_prompt_host_text"] = json!("alice@example.com:2200");
    blocked["auth_prompt_problem_text"] =
        json!("The server does not accept any available authentication method.");
    blocked["auth_prompt_has_usable_method"] = json!(false);
    blocked["auth_prompt_password_visible"] = json!(false);
    blocked["auth_prompt_publickey_visible"] = json!(false);
    blocked["auth_prompt_keyboard_visible"] = json!(false);
    let blocked_state = ShellProjection::from_value(blocked).expect("blocked prompt decodes");
    assert!(blocked_state.auth_prompt_visible);
    assert!(!blocked_state.auth_prompt_has_usable_method);
    assert!(!blocked_state.auth_prompt_password_visible);
    assert!(!blocked_state.auth_prompt_publickey_visible);
    assert!(!blocked_state.auth_prompt_keyboard_visible);
    assert!(!blocked_state.auth_prompt_submit_enabled);
    assert_eq!(
        blocked_state.auth_prompt_problem_text,
        "The server does not accept any available authentication method."
    );

    // ---- `serde(default)` tolerance inside nested rows ---------------------
    // Missing nested fields default (empty strings / false); only a present
    // field with the wrong JSON type errors (covered by the wrong-type test).
    let partial_rows = ShellProjection::from_value(json!({
        "auth_prompt_visible": true,
        "auth_prompt_key_options": [{"id": "key-12345678"}],
        "auth_prompt_challenge_prompts": [{"text": "Verification code:"}]
    }))
    .expect("partial nested rows decode");
    assert_eq!(
        partial_rows.auth_prompt_key_options,
        vec![AuthKeyOption {
            id: "key-12345678".to_owned(),
            label: String::new(),
            detail: String::new(),
        }]
    );
    assert_eq!(
        partial_rows.auth_prompt_challenge_prompts,
        vec![AuthPromptQuestion {
            text: "Verification code:".to_owned(),
            echo: false,
            answer: String::new(),
        }]
    );
}

/// Phase 6 wire: Session Editor v1 flat `editor_*` fields copied 1:1 from
/// `crates/yshell-app/src/runtime/projection.rs` (`AppProjection` L2042-2062,
/// L2194-2197, L2209). Real flows come from `runtime/tests/editor.rs`:
/// clean open, dirty close with the discard dialog, editing an existing session
/// with managed keys, and the legacy-key / missing-key / unknown-folder shape.
///
/// `editor_password_text` / `editor_passphrase_text` are always `""` on the
/// wire. The Host has no `editor_status_text`; the wire does not invent one.
#[test]
fn session_editor_v1_fields_decode_real_shapes() {
    // ---- Clean open of a new session (Host `start_new_saved_session_editor`) -
    let mut clean = sample_projection();
    clean["editor_modal_visible"] = json!(true);
    clean["editor_discard_dialog_visible"] = json!(false);
    clean["editor_is_dirty"] = json!(false);
    clean["editor_target_editing"] = json!(false);
    clean["editor_target_session_id_text"] = json!("");
    clean["editor_name_text"] = json!("New Session");
    clean["editor_host_text"] = json!("");
    clean["editor_port_text"] = json!("22");
    clean["editor_username_text"] = json!("");
    clean["editor_auth_method_text"] = json!("password");
    clean["editor_password_text"] = json!("");
    clean["editor_passphrase_text"] = json!("");
    clean["editor_has_stored_password"] = json!(false);
    clean["editor_selected_key_index"] = json!(-1);
    clean["editor_key_options"] = json!([]);
    clean["editor_section_text"] = json!("general");
    clean["editor_selected_key_missing"] = json!(false);
    clean["editor_legacy_key_path_text"] = json!("");
    clean["editor_legacy_key_has_passphrase"] = json!(false);
    clean["editor_folder_label_text"] = json!("Saved Sessions");
    clean["editor_folder_id_text"] = json!("saved-sessions");
    clean["editor_folder_known"] = json!(true);
    let clean_state = ShellProjection::from_value(clean).expect("clean editor decodes");
    assert!(clean_state.editor_modal_visible);
    assert!(!clean_state.editor_discard_dialog_visible);
    assert!(!clean_state.editor_is_dirty);
    assert!(!clean_state.editor_target_editing);
    assert_eq!(clean_state.editor_target_session_id_text, "");
    assert_eq!(clean_state.editor_name_text, "New Session");
    assert_eq!(clean_state.editor_host_text, "");
    assert_eq!(clean_state.editor_port_text, "22");
    assert_eq!(clean_state.editor_username_text, "");
    assert_eq!(clean_state.editor_auth_method_text, "password");
    assert_eq!(clean_state.editor_password_text, "");
    assert_eq!(clean_state.editor_passphrase_text, "");
    assert!(!clean_state.editor_has_stored_password);
    assert_eq!(clean_state.editor_selected_key_index, -1);
    assert!(clean_state.editor_key_options.is_empty());
    assert_eq!(clean_state.editor_section_text, "general");
    assert!(!clean_state.editor_selected_key_missing);
    assert_eq!(clean_state.editor_legacy_key_path_text, "");
    assert!(!clean_state.editor_legacy_key_has_passphrase);
    assert_eq!(clean_state.editor_folder_label_text, "Saved Sessions");
    assert_eq!(clean_state.editor_folder_id_text, "saved-sessions");
    assert!(clean_state.editor_folder_known);
    let clean_json = serde_json::to_value(&clean_state).expect("clean editor serializes");
    assert_eq!(clean_json["editor_modal_visible"], json!(true));
    assert_eq!(clean_json["editor_is_dirty"], json!(false));
    assert_eq!(clean_json["editor_selected_key_index"], json!(-1));
    assert_eq!(clean_json["editor_port_text"], json!("22"));
    assert_eq!(clean_json["editor_folder_known"], json!(true));
    assert!(clean_json.get("editor_status_text").is_none());
    assert_eq!(
        ShellProjection::from_value(clean_json).expect("clean editor round-trips"),
        clean_state
    );

    // ---- Editing an existing session; dirty close shows the discard dialog --
    // (`request_close_session_editor_modal` keeps `editor_modal_visible` true
    // and sets `editor_discard_dialog_visible` + `editor_is_dirty`).
    let mut dirty = sample_projection();
    dirty["editor_modal_visible"] = json!(true);
    dirty["editor_discard_dialog_visible"] = json!(true);
    dirty["editor_is_dirty"] = json!(true);
    dirty["editor_target_editing"] = json!(true);
    dirty["editor_target_session_id_text"] = json!("saved-session-12345678");
    dirty["editor_name_text"] = json!("Prod Web");
    dirty["editor_host_text"] = json!("prod.example.test");
    dirty["editor_port_text"] = json!("2222");
    dirty["editor_username_text"] = json!("deploy");
    dirty["editor_auth_method_text"] = json!("private_key");
    dirty["editor_password_text"] = json!("");
    dirty["editor_passphrase_text"] = json!("");
    dirty["editor_has_stored_password"] = json!(true);
    dirty["editor_selected_key_index"] = json!(0);
    dirty["editor_key_options"] = json!([
        {"id": "key-12345678", "label": "Work key", "detail": "ssh-ed25519 SHA256:abc123"}
    ]);
    dirty["editor_section_text"] = json!("authentication");
    dirty["editor_selected_key_missing"] = json!(false);
    dirty["editor_legacy_key_path_text"] = json!("");
    dirty["editor_legacy_key_has_passphrase"] = json!(false);
    dirty["editor_folder_label_text"] = json!("Ops / Prod");
    dirty["editor_folder_id_text"] = json!("folder-prod");
    dirty["editor_folder_known"] = json!(true);
    let dirty_state = ShellProjection::from_value(dirty).expect("dirty editor decodes");
    assert!(dirty_state.editor_modal_visible);
    assert!(dirty_state.editor_discard_dialog_visible);
    assert!(dirty_state.editor_is_dirty);
    assert!(dirty_state.editor_target_editing);
    assert_eq!(
        dirty_state.editor_target_session_id_text,
        "saved-session-12345678"
    );
    assert_eq!(dirty_state.editor_name_text, "Prod Web");
    assert_eq!(dirty_state.editor_host_text, "prod.example.test");
    assert_eq!(dirty_state.editor_port_text, "2222");
    assert_eq!(dirty_state.editor_username_text, "deploy");
    assert_eq!(dirty_state.editor_auth_method_text, "private_key");
    assert_eq!(dirty_state.editor_password_text, "");
    assert_eq!(dirty_state.editor_passphrase_text, "");
    assert!(dirty_state.editor_has_stored_password);
    assert_eq!(dirty_state.editor_selected_key_index, 0);
    assert_eq!(
        dirty_state.editor_key_options,
        vec![AuthKeyOption {
            id: "key-12345678".to_owned(),
            label: "Work key".to_owned(),
            detail: "ssh-ed25519 SHA256:abc123".to_owned(),
        }]
    );
    assert_eq!(dirty_state.editor_section_text, "authentication");
    assert!(!dirty_state.editor_selected_key_missing);
    assert_eq!(dirty_state.editor_legacy_key_path_text, "");
    assert!(!dirty_state.editor_legacy_key_has_passphrase);
    assert_eq!(dirty_state.editor_folder_label_text, "Ops / Prod");
    assert_eq!(dirty_state.editor_folder_id_text, "folder-prod");
    assert!(dirty_state.editor_folder_known);
    let dirty_json = serde_json::to_value(&dirty_state).expect("dirty editor serializes");
    assert_eq!(dirty_json["editor_discard_dialog_visible"], json!(true));
    assert_eq!(dirty_json["editor_is_dirty"], json!(true));
    assert_eq!(dirty_json["editor_target_editing"], json!(true));
    assert_eq!(dirty_json["editor_selected_key_index"], json!(0));
    assert_eq!(
        dirty_json["editor_key_options"],
        json!([{"id": "key-12345678", "label": "Work key", "detail": "ssh-ed25519 SHA256:abc123"}])
    );
    assert_eq!(dirty_json["editor_auth_method_text"], json!("private_key"));
    assert_eq!(dirty_json["editor_folder_id_text"], json!("folder-prod"));
    assert!(dirty_json.get("editor_status_text").is_none());
    assert_eq!(
        ShellProjection::from_value(dirty_json).expect("dirty editor round-trips"),
        dirty_state
    );

    // ---- Legacy path-only key, deleted selected key, unknown folder ---------
    let mut legacy = sample_projection();
    legacy["editor_modal_visible"] = json!(true);
    legacy["editor_target_editing"] = json!(true);
    legacy["editor_auth_method_text"] = json!("private_key");
    legacy["editor_selected_key_index"] = json!(-1);
    legacy["editor_key_options"] = json!([]);
    legacy["editor_selected_key_missing"] = json!(true);
    legacy["editor_legacy_key_path_text"] = json!("C:\\Users\\me\\.ssh\\id_ed25519");
    legacy["editor_legacy_key_has_passphrase"] = json!(true);
    legacy["editor_folder_label_text"] = json!("Ops / Old");
    legacy["editor_folder_id_text"] = json!("folder-gone");
    legacy["editor_folder_known"] = json!(false);
    let legacy_state = ShellProjection::from_value(legacy).expect("legacy editor decodes");
    assert!(legacy_state.editor_modal_visible);
    assert!(legacy_state.editor_target_editing);
    assert_eq!(legacy_state.editor_auth_method_text, "private_key");
    assert_eq!(legacy_state.editor_selected_key_index, -1);
    assert!(legacy_state.editor_key_options.is_empty());
    assert!(legacy_state.editor_selected_key_missing);
    assert_eq!(
        legacy_state.editor_legacy_key_path_text,
        "C:\\Users\\me\\.ssh\\id_ed25519"
    );
    assert!(legacy_state.editor_legacy_key_has_passphrase);
    assert_eq!(legacy_state.editor_folder_label_text, "Ops / Old");
    assert_eq!(legacy_state.editor_folder_id_text, "folder-gone");
    assert!(!legacy_state.editor_folder_known);
}

/// Host Find dialog fields (`terminal_search_*` / `terminal_find_across_*`;
/// `crates/yshell-app/src/runtime/projection.rs` L2393-2405 and
/// `TerminalFindAcrossRow` L2026). Value domains and index conventions come
/// from `runtime/keys.rs::terminal_search_summary_parts`,
/// `refresh_terminal_search_across_sessions` and
/// `terminal_search_snippet_from_line`.
#[test]
fn terminal_find_fields_decode_real_shapes() {
    // ---- Prompt: empty query, nothing searched (Host idle projection). -----
    let mut prompt = sample_projection();
    prompt["terminal_search_query_text"] = json!("");
    prompt["terminal_search_case_sensitive"] = json!(false);
    prompt["terminal_search_whole_word"] = json!(false);
    prompt["terminal_search_regex"] = json!(false);
    prompt["terminal_search_error_text"] = json!("");
    prompt["terminal_search_kind_text"] = json!("prompt");
    prompt["terminal_search_match_count"] = json!(0);
    prompt["terminal_search_current_index"] = json!(0);
    prompt["terminal_search_across"] = json!(false);
    prompt["terminal_find_across_rows"] = json!([]);
    prompt["terminal_find_across_selected_index"] = json!(-1);
    let prompt_state = ShellProjection::from_value(prompt).expect("prompt find state decodes");
    assert_eq!(prompt_state.terminal_search_query_text, "");
    assert!(!prompt_state.terminal_search_case_sensitive);
    assert!(!prompt_state.terminal_search_whole_word);
    assert!(!prompt_state.terminal_search_regex);
    assert_eq!(prompt_state.terminal_search_error_text, "");
    assert_eq!(prompt_state.terminal_search_kind_text, "prompt");
    assert_eq!(prompt_state.terminal_search_match_count, 0);
    assert_eq!(prompt_state.terminal_search_current_index, 0);
    assert!(!prompt_state.terminal_search_across);
    assert!(prompt_state.terminal_find_across_rows.is_empty());
    assert_eq!(prompt_state.terminal_find_across_selected_index, -1);

    // ---- Found in the visible terminal: 3 matches, second one current. -----
    let mut found = sample_projection();
    found["terminal_search_query_text"] = json!("error");
    found["terminal_search_case_sensitive"] = json!(false);
    found["terminal_search_whole_word"] = json!(true);
    found["terminal_search_regex"] = json!(false);
    found["terminal_search_error_text"] = json!("");
    found["terminal_search_kind_text"] = json!("found");
    found["terminal_search_match_count"] = json!(3);
    found["terminal_search_current_index"] = json!(2);
    found["terminal_search_across"] = json!(false);
    found["terminal_find_across_rows"] = json!([]);
    found["terminal_find_across_selected_index"] = json!(-1);
    let found_state = ShellProjection::from_value(found).expect("found find state decodes");
    assert_eq!(found_state.terminal_search_query_text, "error");
    assert!(!found_state.terminal_search_case_sensitive);
    assert!(found_state.terminal_search_whole_word);
    assert!(!found_state.terminal_search_regex);
    assert_eq!(found_state.terminal_search_error_text, "");
    assert_eq!(found_state.terminal_search_kind_text, "found");
    assert_eq!(found_state.terminal_search_match_count, 3);
    assert_eq!(found_state.terminal_search_current_index, 2);
    assert!(!found_state.terminal_search_across);
    assert!(found_state.terminal_find_across_rows.is_empty());
    assert_eq!(found_state.terminal_find_across_selected_index, -1);
    let found_json = serde_json::to_value(&found_state).expect("found state serializes");
    assert_eq!(found_json["terminal_search_kind_text"], json!("found"));
    assert_eq!(found_json["terminal_search_match_count"], json!(3));
    assert_eq!(found_json["terminal_search_current_index"], json!(2));
    assert_eq!(found_json["terminal_find_across_rows"], json!([]));
    assert_eq!(found_json["terminal_find_across_selected_index"], json!(-1));
    // Find-dialog visibility is Shell-local; the Host projection has no such
    // field and the wire must not invent one.
    assert!(found_json.get("terminal_find_visible").is_none());
    assert_eq!(
        ShellProjection::from_value(found_json).expect("found state round-trips"),
        found_state
    );

    // ---- No match in the visible terminal: kind `empty`, zeroed counts. ----
    let mut empty = sample_projection();
    empty["terminal_search_query_text"] = json!("needle");
    empty["terminal_search_regex"] = json!(true);
    empty["terminal_search_kind_text"] = json!("empty");
    empty["terminal_search_match_count"] = json!(0);
    empty["terminal_search_current_index"] = json!(0);
    empty["terminal_find_across_selected_index"] = json!(-1);
    let empty_state = ShellProjection::from_value(empty).expect("empty find state decodes");
    assert_eq!(empty_state.terminal_search_query_text, "needle");
    assert!(empty_state.terminal_search_regex);
    assert_eq!(empty_state.terminal_search_kind_text, "empty");
    assert_eq!(empty_state.terminal_search_match_count, 0);
    assert_eq!(empty_state.terminal_search_current_index, 0);
    assert!(empty_state.terminal_search_error_text.is_empty());
    assert_eq!(empty_state.terminal_find_across_selected_index, -1);

    // ---- Invalid regex: error text carried verbatim, kind `invalid`. -------
    let mut invalid = sample_projection();
    invalid["terminal_search_query_text"] = json!("([");
    invalid["terminal_search_regex"] = json!(true);
    invalid["terminal_search_error_text"] =
        json!("Invalid regex: regex parse error:\n    ([\n    ^\nerror: unclosed character class");
    invalid["terminal_search_kind_text"] = json!("invalid");
    invalid["terminal_search_match_count"] = json!(0);
    invalid["terminal_search_current_index"] = json!(0);
    invalid["terminal_find_across_selected_index"] = json!(-1);
    let invalid_state = ShellProjection::from_value(invalid).expect("invalid find state decodes");
    assert_eq!(invalid_state.terminal_search_query_text, "([");
    assert!(invalid_state.terminal_search_regex);
    assert!(invalid_state
        .terminal_search_error_text
        .starts_with("Invalid regex: "));
    assert_eq!(invalid_state.terminal_search_kind_text, "invalid");
    assert_eq!(invalid_state.terminal_search_match_count, 0);
    assert_eq!(invalid_state.terminal_search_current_index, 0);

    // ---- Find Across SSH: one row per matching tab, 2nd row selected. ------
    // `terminal_search_match_count` counts rows (2) and
    // `terminal_search_current_index` is the 1-based selected row (2);
    // `terminal_find_across_selected_index` is the 0-based row index (1).
    // The first snippet mirrors Host `terminal_search_snippet_from_line`:
    // 24 characters of context around the hit on the first matching line.
    let across_rows = json!([
        {
            "tab_id": TAB_A,
            "title": "web-01",
            "snippet": "2026-12-19 10:15:00 ERROR upstream request fail…",
            "match_count": 3
        },
        {
            "tab_id": TAB_B,
            "title": "api-02",
            "snippet": "ERROR: connection reset by peer",
            "match_count": 1
        }
    ]);
    let mut across = sample_projection();
    across["terminal_search_query_text"] = json!("error");
    across["terminal_search_case_sensitive"] = json!(true);
    across["terminal_search_whole_word"] = json!(false);
    across["terminal_search_regex"] = json!(false);
    across["terminal_search_error_text"] = json!("");
    across["terminal_search_kind_text"] = json!("found");
    across["terminal_search_match_count"] = json!(2);
    across["terminal_search_current_index"] = json!(2);
    across["terminal_search_across"] = json!(true);
    across["terminal_find_across_rows"] = across_rows.clone();
    across["terminal_find_across_selected_index"] = json!(1);
    let across_state = ShellProjection::from_value(across).expect("across find state decodes");
    assert_eq!(across_state.terminal_search_query_text, "error");
    assert!(across_state.terminal_search_case_sensitive);
    assert!(!across_state.terminal_search_whole_word);
    assert!(!across_state.terminal_search_regex);
    assert_eq!(across_state.terminal_search_error_text, "");
    assert_eq!(across_state.terminal_search_kind_text, "found");
    assert_eq!(across_state.terminal_search_match_count, 2);
    assert_eq!(across_state.terminal_search_current_index, 2);
    assert!(across_state.terminal_search_across);
    assert_eq!(
        across_state.terminal_find_across_rows,
        vec![
            TerminalFindAcrossRow {
                tab_id: TAB_A.to_owned(),
                title: "web-01".to_owned(),
                snippet: "2026-12-19 10:15:00 ERROR upstream request fail…".to_owned(),
                match_count: 3,
            },
            TerminalFindAcrossRow {
                tab_id: TAB_B.to_owned(),
                title: "api-02".to_owned(),
                snippet: "ERROR: connection reset by peer".to_owned(),
                match_count: 1,
            },
        ]
    );
    assert_eq!(across_state.terminal_find_across_selected_index, 1);
    let across_json = serde_json::to_value(&across_state).expect("across state serializes");
    assert_eq!(across_json["terminal_find_across_rows"], across_rows);
    assert_eq!(across_json["terminal_search_across"], json!(true));
    assert_eq!(across_json["terminal_find_across_selected_index"], json!(1));
    assert_eq!(
        ShellProjection::from_value(across_json).expect("across state round-trips"),
        across_state
    );

    // ---- Find Across with no hits anywhere: kind `empty`, no selected row. -
    let mut across_empty = sample_projection();
    across_empty["terminal_search_query_text"] = json!("zzz");
    across_empty["terminal_search_kind_text"] = json!("empty");
    across_empty["terminal_search_across"] = json!(true);
    across_empty["terminal_find_across_rows"] = json!([]);
    across_empty["terminal_find_across_selected_index"] = json!(-1);
    let across_empty_state =
        ShellProjection::from_value(across_empty).expect("empty across state decodes");
    assert!(across_empty_state.terminal_search_across);
    assert_eq!(across_empty_state.terminal_search_kind_text, "empty");
    assert_eq!(across_empty_state.terminal_search_match_count, 0);
    assert_eq!(across_empty_state.terminal_search_current_index, 0);
    assert!(across_empty_state.terminal_find_across_rows.is_empty());
    assert_eq!(across_empty_state.terminal_find_across_selected_index, -1);
}

/// Fixture for the flat N6 terminal logging field group
/// (`crates/yshell-app/src/runtime/projection.rs` L2651-2675), in the Host's
/// closed-dialog / no-active-session shape. `logging_dialog_timestamps` is
/// `true` even while closed because Host projects
/// `LoggingDialogState::default().timestamps`.
fn logging_projection(overrides: Value) -> Value {
    let mut state = sample_projection();
    let mut fields = json!({
        "logging_active": false,
        "logging_mode_text": "off",
        "logging_path_text": "",
        "logging_file_name_text": "",
        "terminal_logging_start_enabled": false,
        "terminal_logging_stop_enabled": false,
        "terminal_logging_open_file_enabled": false,
        "terminal_logging_open_folder_enabled": false,
        "logging_dialog_visible": false,
        "logging_dialog_session_text": "",
        "logging_dialog_directory_text": "",
        "logging_dialog_file_name_text": "",
        "logging_dialog_file_name_error_text": "",
        "logging_dialog_path_error_text": "",
        "logging_dialog_file_exists": false,
        "logging_dialog_raw_format": false,
        "logging_dialog_timestamps": true,
        "logging_dialog_include_input": false,
        "logging_dialog_input_confirmed": false,
        "logging_dialog_overwrite_confirmed": false,
    });
    for (key, value) in overrides.as_object().expect("overrides are an object") {
        assert!(
            fields.get(key.as_str()).is_some(),
            "unknown logging override key: {key}"
        );
        fields[key.as_str()] = value.clone();
    }
    for (key, value) in fields.as_object().expect("fields are an object") {
        state[key.as_str()] = value.clone();
    }
    state
}

/// Host N6 terminal logging fields (`logging_*` / `logging_dialog_*` /
/// `terminal_logging_*`; `crates/yshell-app/src/runtime/projection.rs`
/// L2651-2675). Value domains and defaults come from `runtime/logging.rs`
/// (`LoggingDialogState::default`, `open_logging_dialog`,
/// `refresh_logging_dialog_file_state`, `set_logging_dialog_options`,
/// `validate_log_file_name`), `runtime/menus.rs::terminal_logging_menu_flags`
/// and `SessionLoggingMode::id`.
#[test]
fn logging_fields_decode_real_shapes() {
    let round_trip = |state: &ShellProjection| {
        let json = serde_json::to_value(state).expect("logging state serializes");
        assert_eq!(
            ShellProjection::from_value(json).expect("logging state round-trips"),
            *state
        );
    };

    // ---- Idle: no active session, dialog closed (Host projection defaults).
    let idle = ShellProjection::from_value(logging_projection(json!({})))
        .expect("idle logging state decodes");
    assert!(!idle.logging_active);
    assert_eq!(idle.logging_mode_text, "off");
    assert_eq!(idle.logging_path_text, "");
    assert_eq!(idle.logging_file_name_text, "");
    assert!(!idle.terminal_logging_start_enabled);
    assert!(!idle.terminal_logging_stop_enabled);
    assert!(!idle.terminal_logging_open_file_enabled);
    assert!(!idle.terminal_logging_open_folder_enabled);
    assert!(!idle.logging_dialog_visible);
    assert_eq!(idle.logging_dialog_session_text, "");
    assert_eq!(idle.logging_dialog_directory_text, "");
    assert_eq!(idle.logging_dialog_file_name_text, "");
    assert_eq!(idle.logging_dialog_file_name_error_text, "");
    assert_eq!(idle.logging_dialog_path_error_text, "");
    assert!(!idle.logging_dialog_file_exists);
    assert!(!idle.logging_dialog_raw_format);
    // Host's closed-dialog projection still sends `timestamps: true`
    // (`LoggingDialogState::default`), unlike the wire default for an absent
    // field (covered in the defaults test).
    assert!(idle.logging_dialog_timestamps);
    assert!(!idle.logging_dialog_include_input);
    assert!(!idle.logging_dialog_input_confirmed);
    assert!(!idle.logging_dialog_overwrite_confirmed);
    round_trip(&idle);

    // ---- Dialog open on the start form (open_logging_dialog defaults). -----
    // Default directory = configured logs dir; default file name =
    // `{session}-{timestamp}.log`; sanitized + timestamps on + input off.
    let dialog = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
    })))
    .expect("open logging dialog decodes");
    assert!(!dialog.logging_active);
    assert_eq!(dialog.logging_mode_text, "off");
    assert_eq!(dialog.logging_path_text, "");
    assert_eq!(dialog.logging_file_name_text, "");
    assert!(dialog.terminal_logging_start_enabled);
    assert!(!dialog.terminal_logging_stop_enabled);
    assert!(!dialog.terminal_logging_open_file_enabled);
    assert!(!dialog.terminal_logging_open_folder_enabled);
    assert!(dialog.logging_dialog_visible);
    assert_eq!(dialog.logging_dialog_session_text, "web-01");
    assert_eq!(
        dialog.logging_dialog_directory_text,
        "C:\\Users\\me\\.yshell\\logs"
    );
    assert_eq!(
        dialog.logging_dialog_file_name_text,
        "web-01-1766110500.log"
    );
    assert_eq!(dialog.logging_dialog_file_name_error_text, "");
    assert_eq!(dialog.logging_dialog_path_error_text, "");
    assert!(!dialog.logging_dialog_file_exists);
    assert!(!dialog.logging_dialog_raw_format);
    assert!(dialog.logging_dialog_timestamps);
    assert!(!dialog.logging_dialog_include_input);
    assert!(!dialog.logging_dialog_input_confirmed);
    assert!(!dialog.logging_dialog_overwrite_confirmed);
    let dialog_json = serde_json::to_value(&dialog).expect("open dialog serializes");
    assert_eq!(dialog_json["logging_dialog_visible"], json!(true));
    assert_eq!(
        dialog_json["logging_dialog_directory_text"],
        json!("C:\\Users\\me\\.yshell\\logs")
    );
    assert_eq!(dialog_json["logging_dialog_timestamps"], json!(true));
    round_trip(&dialog);

    // ---- File-name validation errors (validate_log_file_name). ------------
    // `file_exists` is only computed for a valid name; an invalid name keeps
    // the dialog open and blocks starting.
    let bad_name = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "bad/name.log",
        "logging_dialog_file_name_error_text": "The file name cannot contain `/`.",
    })))
    .expect("bad file name decodes");
    assert!(bad_name.logging_dialog_visible);
    assert_eq!(bad_name.logging_dialog_file_name_text, "bad/name.log");
    assert_eq!(
        bad_name.logging_dialog_file_name_error_text,
        "The file name cannot contain `/`."
    );
    assert_eq!(bad_name.logging_dialog_path_error_text, "");
    assert!(!bad_name.logging_dialog_file_exists);
    assert!(!bad_name.terminal_logging_stop_enabled);
    round_trip(&bad_name);

    let empty_name = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "   ",
        "logging_dialog_file_name_error_text": "Enter a file name.",
    })))
    .expect("empty file name decodes");
    // The Host projects the raw input (untrimmed) plus the validation message.
    assert_eq!(empty_name.logging_dialog_file_name_text, "   ");
    assert_eq!(
        empty_name.logging_dialog_file_name_error_text,
        "Enter a file name."
    );
    assert!(!empty_name.logging_dialog_file_exists);

    // ---- Path errors: empty directory, then session gone while dialog open.
    let no_folder = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
        "logging_dialog_path_error_text": "Choose a folder for the log file.",
    })))
    .expect("empty directory decodes");
    assert!(no_folder.logging_dialog_visible);
    assert_eq!(no_folder.logging_dialog_directory_text, "");
    assert_eq!(no_folder.logging_dialog_file_name_error_text, "");
    assert_eq!(
        no_folder.logging_dialog_path_error_text,
        "Choose a folder for the log file."
    );
    assert!(!no_folder.logging_dialog_file_exists);
    round_trip(&no_folder);

    let session_gone = ShellProjection::from_value(logging_projection(json!({
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
        "logging_dialog_path_error_text":
            "The session is no longer available. Close the dialog and try again.",
    })))
    .expect("session-gone dialog decodes");
    assert!(session_gone.logging_dialog_visible);
    // No active session left: start is disabled and nothing is logging.
    assert!(!session_gone.terminal_logging_start_enabled);
    assert!(!session_gone.terminal_logging_stop_enabled);
    assert!(!session_gone.logging_active);
    assert_eq!(
        session_gone.logging_dialog_path_error_text,
        "The session is no longer available. Close the dialog and try again."
    );
    round_trip(&session_gone);

    // ---- Target file already exists: overwrite confirmation required. ------
    let exists = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
        "logging_dialog_file_exists": true,
    })))
    .expect("existing-file dialog decodes");
    assert!(exists.logging_dialog_file_exists);
    assert_eq!(exists.logging_dialog_file_name_error_text, "");
    assert_eq!(exists.logging_dialog_path_error_text, "");
    assert!(!exists.logging_dialog_overwrite_confirmed);
    assert!(!exists.logging_dialog_raw_format);
    assert!(exists.logging_dialog_timestamps);
    assert!(!exists.logging_dialog_include_input);
    assert!(!exists.logging_dialog_input_confirmed);
    round_trip(&exists);

    // Options snapshot (set_logging_dialog_options): raw format, timestamps
    // off, recording input requested but NOT yet confirmed -> the Host
    // projects `input_confirmed = include_input && input_confirmed` (false);
    // overwrite confirmed for the existing file.
    let unconfirmed_input = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
        "logging_dialog_file_exists": true,
        "logging_dialog_raw_format": true,
        "logging_dialog_timestamps": false,
        "logging_dialog_include_input": true,
        "logging_dialog_input_confirmed": false,
        "logging_dialog_overwrite_confirmed": true,
    })))
    .expect("unconfirmed input options decode");
    assert!(unconfirmed_input.logging_dialog_raw_format);
    assert!(!unconfirmed_input.logging_dialog_timestamps);
    assert!(unconfirmed_input.logging_dialog_include_input);
    assert!(!unconfirmed_input.logging_dialog_input_confirmed);
    assert!(unconfirmed_input.logging_dialog_overwrite_confirmed);
    assert!(unconfirmed_input.logging_dialog_file_exists);
    round_trip(&unconfirmed_input);

    let confirmed_input = ShellProjection::from_value(logging_projection(json!({
        "terminal_logging_start_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110500.log",
        "logging_dialog_file_exists": true,
        "logging_dialog_raw_format": true,
        "logging_dialog_timestamps": false,
        "logging_dialog_include_input": true,
        "logging_dialog_input_confirmed": true,
        "logging_dialog_overwrite_confirmed": true,
    })))
    .expect("confirmed input options decode");
    assert!(confirmed_input.logging_dialog_include_input);
    assert!(confirmed_input.logging_dialog_input_confirmed);
    assert!(confirmed_input.logging_dialog_overwrite_confirmed);
    round_trip(&confirmed_input);

    // ---- Active manual logging, dialog closed (REC chip + menu flags). -----
    let manual = ShellProjection::from_value(logging_projection(json!({
        "logging_active": true,
        "logging_mode_text": "manual",
        "logging_path_text": "C:\\Users\\me\\.yshell\\logs\\web-01-1766110500.log",
        "logging_file_name_text": "web-01-1766110500.log",
        "terminal_logging_start_enabled": true,
        "terminal_logging_stop_enabled": true,
        "terminal_logging_open_file_enabled": true,
        "terminal_logging_open_folder_enabled": true,
    })))
    .expect("active manual logging decodes");
    assert!(manual.logging_active);
    assert_eq!(manual.logging_mode_text, "manual");
    assert_eq!(
        manual.logging_path_text,
        "C:\\Users\\me\\.yshell\\logs\\web-01-1766110500.log"
    );
    assert_eq!(manual.logging_file_name_text, "web-01-1766110500.log");
    assert!(!manual.logging_file_name_text.contains(['/', '\\']));
    assert!(manual.terminal_logging_start_enabled);
    assert!(manual.terminal_logging_stop_enabled);
    assert!(manual.terminal_logging_open_file_enabled);
    assert!(manual.terminal_logging_open_folder_enabled);
    // Closed dialog: Host projects the default (hidden) dialog fields.
    assert!(!manual.logging_dialog_visible);
    assert_eq!(manual.logging_dialog_session_text, "");
    assert_eq!(manual.logging_dialog_directory_text, "");
    assert_eq!(manual.logging_dialog_file_name_text, "");
    assert!(manual.logging_dialog_timestamps);
    round_trip(&manual);

    // ---- Stop prompt: dialog open while the session is logging. ------------
    // The stop view renders `logging_path_text` (active-path-text) and
    // `logging_active`; the start-form inputs are still projected (reset to
    // the next default target) and must not be mistaken for the active file.
    let stop_prompt = ShellProjection::from_value(logging_projection(json!({
        "logging_active": true,
        "logging_mode_text": "manual",
        "logging_path_text": "C:\\Users\\me\\.yshell\\logs\\web-01-1766110500.log",
        "logging_file_name_text": "web-01-1766110500.log",
        "terminal_logging_start_enabled": true,
        "terminal_logging_stop_enabled": true,
        "terminal_logging_open_file_enabled": true,
        "terminal_logging_open_folder_enabled": true,
        "logging_dialog_visible": true,
        "logging_dialog_session_text": "web-01",
        "logging_dialog_directory_text": "C:\\Users\\me\\.yshell\\logs",
        "logging_dialog_file_name_text": "web-01-1766110600.log",
    })))
    .expect("stop prompt decodes");
    assert!(stop_prompt.logging_dialog_visible);
    assert!(stop_prompt.logging_active);
    assert_eq!(stop_prompt.logging_mode_text, "manual");
    assert_eq!(
        stop_prompt.logging_path_text,
        "C:\\Users\\me\\.yshell\\logs\\web-01-1766110500.log"
    );
    assert_eq!(
        stop_prompt.logging_dialog_file_name_text,
        "web-01-1766110600.log"
    );
    assert!(stop_prompt.terminal_logging_stop_enabled);
    assert!(stop_prompt.terminal_logging_open_file_enabled);
    round_trip(&stop_prompt);

    // ---- Active automatic logging: auto mode, file may not exist yet. ------
    let auto = ShellProjection::from_value(logging_projection(json!({
        "logging_active": true,
        "logging_mode_text": "auto",
        "logging_path_text": "C:\\Users\\me\\.yshell\\logs\\web-01\\terminal-1766110500.log",
        "logging_file_name_text": "terminal-1766110500.log",
        "terminal_logging_start_enabled": true,
        "terminal_logging_stop_enabled": true,
        "terminal_logging_open_file_enabled": false,
        "terminal_logging_open_folder_enabled": true,
    })))
    .expect("active auto logging decodes");
    assert!(auto.logging_active);
    assert_eq!(auto.logging_mode_text, "auto");
    assert_eq!(auto.logging_file_name_text, "terminal-1766110500.log");
    assert!(auto.terminal_logging_stop_enabled);
    // The directory exists (open folder) while the log file itself does not.
    assert!(!auto.terminal_logging_open_file_enabled);
    assert!(auto.terminal_logging_open_folder_enabled);
    round_trip(&auto);

    // ---- Inactive, but a recent log path is still projected. ---------------
    // `session_logging_path_text` falls back to `last_logging_path`, so the
    // status bar can still open the previous file; stop stays disabled.
    let recent = ShellProjection::from_value(logging_projection(json!({
        "logging_active": false,
        "logging_mode_text": "off",
        "logging_path_text": "C:\\Users\\me\\.yshell\\logs\\web-01-1766110500.log",
        "logging_file_name_text": "web-01-1766110500.log",
        "terminal_logging_start_enabled": true,
        "terminal_logging_stop_enabled": false,
        "terminal_logging_open_file_enabled": true,
        "terminal_logging_open_folder_enabled": true,
    })))
    .expect("recent inactive log decodes");
    assert!(!recent.logging_active);
    assert_eq!(recent.logging_mode_text, "off");
    assert_eq!(recent.logging_file_name_text, "web-01-1766110500.log");
    assert!(!recent.terminal_logging_stop_enabled);
    assert!(recent.terminal_logging_open_file_enabled);
    assert!(recent.terminal_logging_open_folder_enabled);
    round_trip(&recent);
}

/// Wire defaults for the advanced Session Editor, SFTP workspace, Local pane,
/// Transfers drawer, conflict / properties / chmod / clipboard groups, the
/// Settings debug-log directory and every new nested row struct. Unknown JSON
/// fields are ignored; present wrong types are covered by
/// `present_fields_with_wrong_json_types_error_instead_of_defaulting`.
#[test]
fn advanced_projection_groups_default_when_absent() {
    let projection = ShellProjection::from_json("{}").expect("empty projection decodes");
    // The whole slice defaults (serde defaults); per-field checks follow so a
    // future non-default initializer cannot hide behind the equality.
    assert_eq!(projection, ShellProjection::default());

    // Advanced Session Editor defaults. Note the Host's closed-editor
    // projection still sends non-wire-default values for some fields (e.g.
    // `editor_login_step_kind_text: "keys"`, `editor_login_step_millis_text:
    // "500"`, `editor_tunnel_dialog_kind_text: "local"`,
    // `editor_tunnel_dialog_bind_host_text: "127.0.0.1"`,
    // `editor_tunnel_enabled: true`); those are covered in the populated test.
    assert_eq!(projection.editor_auth_test_kind_text, "");
    assert_eq!(projection.editor_auth_test_host_text, "");
    assert_eq!(projection.editor_auth_test_backend_text, "");
    assert_eq!(projection.editor_auth_test_startup_text, "");
    assert_eq!(projection.editor_auth_test_error_text, "");
    assert_eq!(projection.editor_proxy_mode_text, "");
    assert!(projection.editor_proxy_options.is_empty());
    assert_eq!(projection.editor_selected_proxy_index, 0);
    assert_eq!(projection.editor_proxy_selected_detail_text, "");
    assert_eq!(projection.editor_proxy_legacy_text, "");
    assert!(!projection.editor_proxy_selected_missing);
    assert_eq!(projection.editor_tunnel_summary_kind_text, "");
    assert_eq!(projection.editor_tunnel_summary_rows_text, "");
    assert_eq!(projection.editor_tunnel_summary_count, 0);
    assert!(projection.editor_appearance_fields.is_empty());
    assert!(projection.editor_terminal_fields.is_empty());
    assert_eq!(projection.editor_tunnel_kind_text, "");
    assert_eq!(projection.editor_tunnel_bind_host_text, "");
    assert_eq!(projection.editor_tunnel_bind_port_text, "");
    assert_eq!(projection.editor_tunnel_target_host_text, "");
    assert_eq!(projection.editor_tunnel_target_port_text, "");
    assert_eq!(projection.editor_icon_index, 0);
    assert_eq!(projection.editor_icon_custom_text, "");
    assert_eq!(projection.editor_notes_text, "");
    assert!(!projection.editor_inherit_auth);
    assert!(!projection.editor_inherit_login_script);
    assert!(!projection.editor_inherit_proxy);
    assert!(!projection.editor_inherit_tunnels);
    assert!(!projection.editor_inherit_terminal_style);
    assert!(projection.editor_inherit_sources.is_empty());
    assert_eq!(projection.editor_parent_auth_summary_text, "");
    assert_eq!(projection.editor_parent_proxy_summary_text, "");
    assert_eq!(projection.editor_parent_terminal_style_text, "");
    assert_eq!(projection.editor_parent_login_step_count, 0);
    assert_eq!(projection.editor_parent_tunnel_count, 0);
    assert!(projection.editor_login_steps.is_empty());
    assert_eq!(projection.editor_selected_login_step, 0);
    assert!(!projection.editor_login_step_dialog_visible);
    assert!(!projection.editor_login_step_is_edit);
    assert_eq!(projection.editor_login_step_kind_text, "");
    assert_eq!(projection.editor_login_step_name_text, "");
    assert_eq!(projection.editor_login_step_keys_text, "");
    assert!(!projection.editor_login_step_tokens);
    assert_eq!(projection.editor_login_step_millis_text, "");
    assert!(projection.editor_tunnels.is_empty());
    assert_eq!(projection.editor_selected_tunnel, 0);
    assert!(!projection.editor_tunnel_dialog_visible);
    assert!(!projection.editor_tunnel_is_edit);
    assert_eq!(projection.editor_tunnel_name_text, "");
    assert_eq!(projection.editor_tunnel_dialog_kind_text, "");
    assert_eq!(projection.editor_tunnel_dialog_bind_host_text, "");
    assert_eq!(projection.editor_tunnel_dialog_bind_port_text, "");
    assert_eq!(projection.editor_tunnel_dialog_target_host_text, "");
    assert_eq!(projection.editor_tunnel_dialog_target_port_text, "");
    assert!(!projection.editor_tunnel_enabled);
    assert!(projection.editor_scheme_options.is_empty());
    assert_eq!(projection.editor_scheme_index, 0);
    assert!(projection.editor_proxy_option_labels.is_empty());
    assert_eq!(projection.editor_proxy_option_index, 0);

    // SFTP workspace defaults.
    assert!(!projection.sftp_available);
    assert_eq!(projection.sftp_path_text, "");
    assert_eq!(projection.sftp_column_ratio, 0.0);
    assert_eq!(projection.sftp_listing_kind_text, "");
    assert_eq!(projection.sftp_listing_rows_text, "");
    assert_eq!(projection.sftp_listing_session_key_text, "");
    assert_eq!(projection.sftp_listing_path_text, "");
    assert_eq!(projection.sftp_listing_error_text, "");
    assert_eq!(projection.sftp_local_path_text, "");
    assert_eq!(projection.sftp_remote_target_text, "");
    assert_eq!(projection.sftp_secondary_target_text, "");
    assert_eq!(projection.sftp_permissions_text, "");
    assert_eq!(projection.sftp_session_status_kind_text, "");
    assert_eq!(projection.sftp_session_status_reason_text, "");
    assert_eq!(projection.sftp_session_status_detail_text, "");
    assert_eq!(projection.sftp_session_status_session_key_text, "");
    assert_eq!(projection.sftp_remote_edit_remote_path_text, "");
    assert_eq!(projection.sftp_remote_edit_local_path_text, "");
    assert!(projection.sftp_rows.is_empty());
    assert!(projection.sftp_crumbs.is_empty());
    assert_eq!(projection.sftp_selected_index, 0);
    assert_eq!(projection.sftp_sort_column_text, "");
    assert!(!projection.sftp_sort_ascending);
    assert!(!projection.sftp_show_hidden);
    assert_eq!(projection.sftp_item_summary_text, "");
    assert_eq!(projection.sftp_item_count, 0);
    assert_eq!(projection.sftp_dir_count, 0);
    assert_eq!(projection.sftp_empty_text, "");
    assert_eq!(projection.sftp_selected_name_text, "");
    assert_eq!(projection.sftp_selected_path_text, "");
    assert_eq!(projection.sftp_selected_permissions_text, "");
    assert!(!projection.sftp_remote_edit_active);
    assert!(!projection.sftp_remote_edit_loading);
    assert_eq!(projection.sftp_remote_edit_loading_text, "");
    assert_eq!(projection.sftp_spinner_phase, 0);
    assert_eq!(projection.sftp_selection_key_text, "");
    assert_eq!(projection.sftp_selected_count, 0);
    assert_eq!(projection.sftp_menu_target_kind_text, "");
    assert!(!projection.sftp_selection_single_file);

    // Local pane defaults.
    assert_eq!(projection.local_path_text, "");
    assert!(projection.local_rows.is_empty());
    assert!(projection.local_crumbs.is_empty());
    assert_eq!(projection.local_path_separator, "");
    assert_eq!(projection.local_sort_column_text, "");
    assert!(!projection.local_sort_ascending);
    assert!(!projection.local_show_hidden);
    assert_eq!(projection.local_item_count, 0);
    assert_eq!(projection.local_dir_count, 0);
    assert_eq!(projection.local_empty_text, "");
    assert_eq!(projection.local_error_text, "");
    assert_eq!(projection.local_error_kind_text, "");
    assert!(!projection.local_error_retryable);
    assert_eq!(projection.local_selected_count, 0);
    assert!(!projection.local_collapsed);
    assert_eq!(projection.local_selected_name_text, "");
    assert_eq!(projection.local_selection_key_text, "");

    // Transfers drawer defaults.
    assert!(projection.transfer_rows.is_empty());
    assert!(!projection.transfer_drawer_expanded);
    assert_eq!(projection.transfer_total_count, 0);
    assert_eq!(projection.transfer_active_count, 0);
    assert_eq!(projection.transfer_paused_count, 0);
    assert_eq!(projection.transfer_failed_count, 0);
    assert_eq!(projection.transfer_completed_count, 0);
    assert_eq!(projection.transfer_retryable_count, 0);
    assert!(!projection.transfer_queue_empty);
    assert_eq!(projection.transfer_queue_rows_text, "");

    // Conflict / properties / chmod / clipboard defaults.
    assert!(!projection.sftp_conflict_visible);
    assert_eq!(projection.sftp_conflict_source_text, "");
    assert_eq!(projection.sftp_conflict_destination_text, "");
    assert_eq!(projection.sftp_conflict_count, 0);
    assert_eq!(projection.sftp_conflict_paths_text, "");
    assert!(!projection.sftp_properties_visible);
    assert_eq!(projection.sftp_properties_name_text, "");
    assert_eq!(projection.sftp_properties_path_text, "");
    assert_eq!(projection.sftp_properties_kind_text, "");
    assert_eq!(projection.sftp_properties_size_text, "");
    assert_eq!(projection.sftp_properties_modified_text, "");
    assert_eq!(projection.sftp_properties_permissions_text, "");
    assert!(!projection.sftp_chmod_visible);
    assert_eq!(projection.sftp_chmod_path_text, "");
    assert_eq!(projection.sftp_chmod_mode_text, "");
    assert_eq!(projection.sftp_chmod_error_text, "");
    assert_eq!(projection.clipboard_side_text, "");
    assert_eq!(projection.clipboard_count, 0);
    assert!(!projection.clipboard_cut);
    // Settings debug log directory.
    assert_eq!(projection.settings_debug_log_dir_text, "");

    // Nested row structs default field-by-field.
    assert_eq!(
        ProxyProfileOptionData::default(),
        ProxyProfileOptionData {
            id: String::new(),
            label: String::new(),
            detail: String::new(),
        }
    );
    assert_eq!(
        EditorInheritSourceData::default(),
        EditorInheritSourceData {
            kind: String::new(),
            param: String::new(),
        }
    );
    assert_eq!(
        EditorLoginStepRowData::default(),
        EditorLoginStepRowData {
            kind: String::new(),
            name: String::new(),
            detail: String::new(),
        }
    );
    assert_eq!(
        EditorTunnelRowData::default(),
        EditorTunnelRowData {
            kind: String::new(),
            name: String::new(),
            route: String::new(),
        }
    );
    assert_eq!(
        FileCrumbData::default(),
        FileCrumbData {
            label: String::new(),
            path: String::new(),
        }
    );
    let tri = TriStateFieldData::default();
    assert_eq!(tri.key, "");
    assert_eq!(tri.label, "");
    assert_eq!(tri.hint, "");
    assert_eq!(tri.kind, "");
    assert_eq!(tri.state, "");
    assert_eq!(tri.value, "");
    assert_eq!(tri.source_kind, "");
    assert_eq!(tri.source_param, "");
    assert!(tri.options.is_empty());
    assert_eq!(tri.selected, 0);
    assert!(tri.swatches.is_empty());
    let row = FileRowData::default();
    assert_eq!(row.name, "");
    assert_eq!(row.path_text, "");
    assert_eq!(row.kind_text, "");
    assert_eq!(row.size_text, "");
    assert_eq!(row.modified_text, "");
    assert_eq!(row.permissions_text, "");
    assert!(!row.is_dir);
    assert!(!row.is_symlink);
    assert!(!row.is_parent);
    assert!(!row.selected);
    assert_eq!(row.name_head, "");
    assert_eq!(row.name_tail, "");
    let transfer = TransferRowData::default();
    assert_eq!(transfer.id, "");
    assert_eq!(transfer.direction_id, "");
    assert_eq!(transfer.direction_text, "");
    assert_eq!(transfer.file_name_text, "");
    assert_eq!(transfer.source_text, "");
    assert_eq!(transfer.destination_text, "");
    assert_eq!(transfer.status_id, "");
    assert_eq!(transfer.status_text, "");
    assert_eq!(transfer.progress_text, "");
    assert_eq!(transfer.progress_percent, 0);
    assert_eq!(transfer.error_text, "");
    assert_eq!(transfer.retry_count, 0);
    assert_eq!(transfer.max_retries, 0);
    assert!(!transfer.can_pause);
    assert!(!transfer.can_resume);
    assert!(!transfer.can_retry);
    assert!(!transfer.can_cancel);
    assert!(!transfer.can_remove);
    assert!(!transfer.is_active);
    assert!(!transfer.is_failed);
    assert!(!transfer.is_completed);

    // Host aliases are the same row types.
    let _: SftpRowData = FileRowData::default();
    let _: LocalRowData = FileRowData::default();
    let _: SftpCrumbData = FileCrumbData::default();

    // Minimal / unknown fields: every row decodes from `{}`, and unknown
    // top-level and row fields are ignored.
    let minimal = ShellProjection::from_value(json!({
        "editor_proxy_options": [{}],
        "editor_inherit_sources": [{}],
        "editor_login_steps": [{}],
        "editor_tunnels": [{}],
        "editor_appearance_fields": [{}],
        "editor_terminal_fields": [{}],
        "sftp_rows": [{}],
        "sftp_crumbs": [{}],
        "local_rows": [{}],
        "local_crumbs": [{}],
        "transfer_rows": [{}],
        "future_sftp_field": {"nested": [1, 2, 3]},
        "editor_future_field": "ignored",
        "sftp_rows_future": true
    }))
    .expect("minimal rows decode with unknown fields ignored");
    assert_eq!(
        minimal.editor_proxy_options,
        vec![ProxyProfileOptionData::default()]
    );
    assert_eq!(
        minimal.editor_inherit_sources,
        vec![EditorInheritSourceData::default()]
    );
    assert_eq!(
        minimal.editor_login_steps,
        vec![EditorLoginStepRowData::default()]
    );
    assert_eq!(minimal.editor_tunnels, vec![EditorTunnelRowData::default()]);
    assert_eq!(
        minimal.editor_appearance_fields,
        vec![TriStateFieldData::default()]
    );
    assert_eq!(
        minimal.editor_terminal_fields,
        vec![TriStateFieldData::default()]
    );
    assert_eq!(minimal.sftp_rows, vec![FileRowData::default()]);
    assert_eq!(minimal.sftp_crumbs, vec![FileCrumbData::default()]);
    assert_eq!(minimal.local_rows, vec![FileRowData::default()]);
    assert_eq!(minimal.local_crumbs, vec![FileCrumbData::default()]);
    assert_eq!(minimal.transfer_rows, vec![TransferRowData::default()]);
    let minimal_json = serde_json::to_value(&minimal).expect("minimal projection serializes");
    assert!(minimal_json.get("future_sftp_field").is_none());
    assert!(minimal_json.get("editor_future_field").is_none());
    assert!(minimal_json.get("sftp_rows_future").is_none());
    assert_eq!(
        ShellProjection::from_value(minimal_json).expect("minimal projection round-trips"),
        minimal
    );
}

/// Phase 15: Private Keys manager slice (`private_keys_*`, with
/// `PrivateKeyRowData` rows), copied 1:1 from Host `AppProjection`
/// (`crates/yshell-app/src/runtime/projection.rs`) and `runtime/auth.rs`.
///
/// Facts encoded here mirror the Host:
/// - `private_keys_rows` follows the managed-key order (`private_key_entries`).
/// - `used_by` is the Host display label (`PrivateKeyEntryInfo::used_by_label`):
///   `"no saved session"` when unused, otherwise the referencing session names
///   joined with `", "`.
/// - `private_keys_selected_index` is the index of the row flagged `selected`;
///   the Host sends `-1` when none, while an absent wire field defaults to `0`.
/// - `private_keys_import_enabled` is
///   `!private_keys_import_path.trim().is_empty()`.
/// - `private_keys_passphrase_stored` mirrors the selected key's flag and
///   `private_keys_passphrase_manage_enabled` is true iff a key is selected.
/// - `private_keys_passphrase_text` and `private_keys_import_passphrase_text`
///   are always `""` on the Host (secret inputs never cross the wire).
#[test]
fn private_keys_manager_fields_decode_real_shapes() {
    // --- Absent from a minimal projection: false / 0 / "" / no rows. -------
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(idle, ShellProjection::default());
    assert!(!idle.private_keys_modal_visible);
    assert!(idle.private_keys_rows.is_empty());
    assert_eq!(idle.private_keys_selected_index, 0);
    assert_eq!(idle.private_keys_summary_text, "");
    assert_eq!(idle.private_keys_details_text, "");
    assert_eq!(idle.private_keys_public_key_text, "");
    assert_eq!(idle.private_keys_test_result_text, "");
    assert_eq!(idle.private_keys_status_text, "");
    assert_eq!(idle.private_keys_status_kind_text, "");
    assert_eq!(idle.private_keys_status_param_1_text, "");
    assert_eq!(idle.private_keys_status_param_2_text, "");
    assert!(!idle.private_keys_remove_confirm_visible);
    assert!(!idle.private_keys_deploy_confirm_visible);
    assert_eq!(idle.private_keys_deploy_command_text, "");
    assert_eq!(idle.private_keys_deploy_summary_text, "");
    assert_eq!(idle.private_keys_remove_warning_text, "");
    assert_eq!(idle.private_keys_import_label_text, "");
    assert_eq!(idle.private_keys_import_path_text, "");
    assert_eq!(idle.private_keys_import_passphrase_text, "");
    assert!(!idle.private_keys_remember_import_passphrase);
    assert!(!idle.private_keys_import_enabled);
    assert_eq!(idle.private_keys_passphrase_text, "");
    assert!(!idle.private_keys_passphrase_stored);
    assert!(!idle.private_keys_passphrase_manage_enabled);

    // A realistic baseline fixture that does not carry the new keys keeps the
    // same defaults (they are simply absent from the Host Idle projection).
    let baseline = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!baseline.private_keys_modal_visible);
    assert!(baseline.private_keys_rows.is_empty());
    assert_eq!(baseline.private_keys_selected_index, 0);
    assert_eq!(baseline.private_keys_summary_text, "");
    assert_eq!(baseline.private_keys_deploy_command_text, "");
    assert!(!baseline.private_keys_import_enabled);
    assert!(!baseline.private_keys_passphrase_manage_enabled);

    // --- Populated manager: 3 rows, second selected, passphrase saved. -----
    let mut open = sample_projection();
    open["private_keys_modal_visible"] = json!(true);
    open["private_keys_rows"] = json!([
        {
            "id": "key-12345678",
            "label": "deploy-ed25519",
            "algorithm": "ssh-ed25519",
            "fingerprint": "SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA",
            "passphrase_stored": true,
            "material_present": true,
            "used_by": "web-01, db-01",
            "selected": false
        },
        {
            "id": "key-87654321",
            "label": "legacy-rsa",
            "algorithm": "ssh-rsa",
            "fingerprint": "SHA256:abc123",
            "passphrase_stored": true,
            "material_present": true,
            "used_by": "no saved session",
            "selected": true
        },
        {
            "id": "key-11223344",
            "label": "broken-key",
            "algorithm": "ssh-ed25519",
            "fingerprint": "SHA256:def456",
            "passphrase_stored": false,
            "material_present": false,
            "used_by": "no saved session",
            "selected": false
        }
    ]);
    open["private_keys_selected_index"] = json!(1);
    open["private_keys_summary_text"] =
        json!("3 key(s) · 2 passphrase saved · 1 referenced by saved sessions");
    open["private_keys_details_text"] = json!(
        "Label: legacy-rsa\nAlgorithm: ssh-rsa\nFingerprint: SHA256:abc123\nSecret ref: keyring:key-87654321\nMaterial: stored\nPassphrase: saved\nUsed by: no saved session"
    );
    open["private_keys_public_key_text"] =
        json!("ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example");
    open["private_keys_test_result_text"] = json!("Key test succeeded (public key matches).");
    open["private_keys_status_text"] = json!("Imported private key `legacy-rsa`.");
    open["private_keys_status_kind_text"] = json!("private-key-imported");
    open["private_keys_status_param_1_text"] = json!("legacy-rsa");
    open["private_keys_status_param_2_text"] = json!("");
    open["private_keys_remove_confirm_visible"] = json!(true);
    open["private_keys_deploy_confirm_visible"] = json!(false);
    open["private_keys_deploy_command_text"] = json!(
        "printf '%s\\n' 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example' >> ~/.ssh/authorized_keys"
    );
    open["private_keys_deploy_summary_text"] = json!(
        "Add the public key to ~/.ssh/authorized_keys on web-01. Safe to repeat; fixes permissions."
    );
    open["private_keys_remove_warning_text"] = json!(
        "Removing `legacy-rsa` deletes its key and passphrase from the secret store. Used by: no saved session."
    );
    open["private_keys_import_label_text"] = json!("imported-legacy-rsa");
    open["private_keys_import_path_text"] = json!("C:\\Users\\me\\.ssh\\legacy-rsa");
    open["private_keys_import_passphrase_text"] = json!("");
    open["private_keys_remember_import_passphrase"] = json!(true);
    open["private_keys_import_enabled"] = json!(true);
    open["private_keys_passphrase_text"] = json!("");
    open["private_keys_passphrase_stored"] = json!(true);
    open["private_keys_passphrase_manage_enabled"] = json!(true);
    let state = ShellProjection::from_value(open).expect("private keys manager decodes");

    assert!(state.private_keys_modal_visible);
    assert_eq!(
        state.private_keys_rows,
        vec![
            PrivateKeyRowData {
                id: "key-12345678".to_owned(),
                label: "deploy-ed25519".to_owned(),
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA".to_owned(),
                passphrase_stored: true,
                material_present: true,
                used_by: "web-01, db-01".to_owned(),
                selected: false,
            },
            PrivateKeyRowData {
                id: "key-87654321".to_owned(),
                label: "legacy-rsa".to_owned(),
                algorithm: "ssh-rsa".to_owned(),
                fingerprint: "SHA256:abc123".to_owned(),
                passphrase_stored: true,
                material_present: true,
                used_by: "no saved session".to_owned(),
                selected: true,
            },
            PrivateKeyRowData {
                id: "key-11223344".to_owned(),
                label: "broken-key".to_owned(),
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:def456".to_owned(),
                passphrase_stored: false,
                material_present: false,
                used_by: "no saved session".to_owned(),
                selected: false,
            },
        ]
    );
    assert_eq!(state.private_keys_rows.len(), 3);
    assert_eq!(state.private_keys_selected_index, 1);
    assert_eq!(
        state.private_keys_rows[state.private_keys_selected_index as usize].label,
        "legacy-rsa"
    );
    assert_eq!(
        state.private_keys_summary_text,
        "3 key(s) · 2 passphrase saved · 1 referenced by saved sessions"
    );
    assert_eq!(
        state.private_keys_details_text,
        "Label: legacy-rsa\nAlgorithm: ssh-rsa\nFingerprint: SHA256:abc123\nSecret ref: keyring:key-87654321\nMaterial: stored\nPassphrase: saved\nUsed by: no saved session"
    );
    assert_eq!(
        state.private_keys_public_key_text,
        "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example"
    );
    assert_eq!(
        state.private_keys_test_result_text,
        "Key test succeeded (public key matches)."
    );
    assert_eq!(
        state.private_keys_status_text,
        "Imported private key `legacy-rsa`."
    );
    assert_eq!(state.private_keys_status_kind_text, "private-key-imported");
    assert_eq!(state.private_keys_status_param_1_text, "legacy-rsa");
    assert_eq!(state.private_keys_status_param_2_text, "");
    assert!(state.private_keys_remove_confirm_visible);
    assert!(!state.private_keys_deploy_confirm_visible);
    assert_eq!(
        state.private_keys_deploy_command_text,
        "printf '%s\\n' 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example' >> ~/.ssh/authorized_keys"
    );
    assert_eq!(
        state.private_keys_deploy_summary_text,
        "Add the public key to ~/.ssh/authorized_keys on web-01. Safe to repeat; fixes permissions."
    );
    assert_eq!(
        state.private_keys_remove_warning_text,
        "Removing `legacy-rsa` deletes its key and passphrase from the secret store. Used by: no saved session."
    );
    assert_eq!(state.private_keys_import_label_text, "imported-legacy-rsa");
    assert_eq!(
        state.private_keys_import_path_text,
        "C:\\Users\\me\\.ssh\\legacy-rsa"
    );
    assert_eq!(state.private_keys_import_passphrase_text, "");
    assert!(state.private_keys_remember_import_passphrase);
    assert!(state.private_keys_import_enabled);
    assert_eq!(state.private_keys_passphrase_text, "");
    assert!(state.private_keys_passphrase_stored);
    assert!(state.private_keys_passphrase_manage_enabled);

    // Round-trip: every manager key serializes under its exact Host name and
    // decodes back to the identical projection.
    let round_trip = serde_json::to_value(&state).expect("private keys projection serializes");
    assert_eq!(round_trip["private_keys_modal_visible"], json!(true));
    assert_eq!(
        round_trip["private_keys_rows"][0]["id"],
        json!("key-12345678")
    );
    assert_eq!(
        round_trip["private_keys_rows"][0]["label"],
        json!("deploy-ed25519")
    );
    assert_eq!(
        round_trip["private_keys_rows"][0]["algorithm"],
        json!("ssh-ed25519")
    );
    assert_eq!(
        round_trip["private_keys_rows"][1]["fingerprint"],
        json!("SHA256:abc123")
    );
    assert_eq!(
        round_trip["private_keys_rows"][1]["passphrase_stored"],
        json!(true)
    );
    assert_eq!(
        round_trip["private_keys_rows"][1]["material_present"],
        json!(true)
    );
    assert_eq!(
        round_trip["private_keys_rows"][1]["used_by"],
        json!("no saved session")
    );
    assert_eq!(round_trip["private_keys_rows"][1]["selected"], json!(true));
    assert_eq!(
        round_trip["private_keys_rows"][2]["material_present"],
        json!(false)
    );
    assert_eq!(round_trip["private_keys_selected_index"], json!(1));
    assert_eq!(
        round_trip["private_keys_summary_text"],
        json!("3 key(s) · 2 passphrase saved · 1 referenced by saved sessions")
    );
    assert_eq!(
        round_trip["private_keys_deploy_command_text"],
        json!(
            "printf '%s\\n' 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example' >> ~/.ssh/authorized_keys"
        )
    );
    assert_eq!(
        round_trip["private_keys_remove_warning_text"],
        json!(
            "Removing `legacy-rsa` deletes its key and passphrase from the secret store. Used by: no saved session."
        )
    );
    assert_eq!(
        round_trip["private_keys_status_kind_text"],
        json!("private-key-imported")
    );
    assert_eq!(round_trip["private_keys_passphrase_stored"], json!(true));
    assert_eq!(
        round_trip["private_keys_passphrase_manage_enabled"],
        json!(true)
    );
    assert_eq!(round_trip["private_keys_import_enabled"], json!(true));
    assert_eq!(
        round_trip["private_keys_remember_import_passphrase"],
        json!(true)
    );
    let serialized_keys = round_trip
        .as_object()
        .expect("projection serializes as an object");
    assert_eq!(
        serialized_keys
            .keys()
            .filter(|key| key.starts_with("private_keys_"))
            .count(),
        24
    );
    assert_eq!(
        ShellProjection::from_value(round_trip).expect("private keys projection round-trips"),
        state
    );

    // --- Empty manager: no saved keys, Host projects -1 selection + 0. -----
    let mut empty = sample_projection();
    empty["private_keys_modal_visible"] = json!(true);
    empty["private_keys_rows"] = json!([]);
    empty["private_keys_selected_index"] = json!(-1);
    empty["private_keys_summary_text"] =
        json!("0 key(s) · 0 passphrase saved · 0 referenced by saved sessions");
    empty["private_keys_details_text"] = json!("");
    empty["private_keys_public_key_text"] = json!("");
    empty["private_keys_test_result_text"] = json!("");
    empty["private_keys_remove_warning_text"] = json!("Select a managed key to remove.");
    empty["private_keys_deploy_summary_text"] =
        json!("Connect to the target host first. The key is added safely; permissions are fixed.");
    empty["private_keys_deploy_command_text"] = json!("");
    empty["private_keys_import_path_text"] = json!("  ");
    empty["private_keys_import_enabled"] = json!(false);
    empty["private_keys_passphrase_stored"] = json!(false);
    empty["private_keys_passphrase_manage_enabled"] = json!(false);
    let empty_state =
        ShellProjection::from_value(empty).expect("empty private keys manager decodes");
    assert!(empty_state.private_keys_modal_visible);
    assert!(empty_state.private_keys_rows.is_empty());
    assert_eq!(empty_state.private_keys_selected_index, -1);
    assert_eq!(
        empty_state.private_keys_summary_text,
        "0 key(s) · 0 passphrase saved · 0 referenced by saved sessions"
    );
    assert_eq!(empty_state.private_keys_details_text, "");
    assert_eq!(empty_state.private_keys_public_key_text, "");
    assert_eq!(empty_state.private_keys_test_result_text, "");
    assert_eq!(
        empty_state.private_keys_remove_warning_text,
        "Select a managed key to remove."
    );
    assert_eq!(
        empty_state.private_keys_deploy_summary_text,
        "Connect to the target host first. The key is added safely; permissions are fixed."
    );
    assert_eq!(empty_state.private_keys_deploy_command_text, "");
    assert_eq!(empty_state.private_keys_import_path_text, "  ");
    assert!(!empty_state.private_keys_import_enabled);
    assert!(!empty_state.private_keys_passphrase_stored);
    assert!(!empty_state.private_keys_passphrase_manage_enabled);
}

/// Phase 15: Private Keys Generate / Import / Export / Deploy dialog slices
/// (`keys_generate_*`, `keys_import_*`, `keys_export_*`, `keys_deploy_*`),
/// copied 1:1 from Host `AppProjection`
/// (`crates/yshell-app/src/runtime/projection.rs`).
///
/// Facts encoded here mirror the Host:
/// - `keys_generate_algorithm_options` is `PRIVATE_KEY_GENERATE_ALGORITHMS`
///   (`["ED25519", "RSA"]`) and is projected even while the dialog is closed.
/// - `keys_generate_algorithm_index` indexes that dropdown (`0` ED25519 /
///   `1` RSA; out-of-range updates are ignored by the Host).
/// - `keys_generate_passphrase_text`, `keys_generate_confirm_text` and
///   `keys_import_paste_text` are always `""` on the Host (secret inputs).
/// - `keys_import_tab` is `0` (file) or `1` (paste); the Host normalizes any
///   other requested tab to `0`.
/// - `keys_export_public_key_text` and `keys_deploy_key_label_text` follow the
///   selected managed key (`""` when none is selected).
/// - `keys_deploy_target_options` are active connected session labels; the
///   selected `keys_deploy_target_index` indexes them.
/// - `keys_*_error_text` is the dialog-scoped error mirror; `""` when clean.
#[test]
fn private_keys_dialogs_fields_decode_real_shapes() {
    // --- Absent from a minimal projection: false / 0 / "" / no options. -----
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(idle, ShellProjection::default());
    assert!(!idle.keys_generate_visible);
    assert!(!idle.keys_generate_result_visible);
    assert_eq!(idle.keys_generate_algorithm_index, 0);
    assert!(idle.keys_generate_algorithm_options.is_empty());
    assert_eq!(idle.keys_generate_label_text, "");
    assert_eq!(idle.keys_generate_comment_text, "");
    assert_eq!(idle.keys_generate_passphrase_text, "");
    assert_eq!(idle.keys_generate_confirm_text, "");
    assert_eq!(idle.keys_generate_error_text, "");
    assert_eq!(idle.keys_generate_public_key_text, "");
    assert_eq!(idle.keys_generate_fingerprint_text, "");
    assert_eq!(idle.keys_generate_result_label_text, "");
    assert!(!idle.keys_import_visible);
    assert_eq!(idle.keys_import_tab, 0);
    assert_eq!(idle.keys_import_paste_text, "");
    assert_eq!(idle.keys_import_error_text, "");
    assert!(!idle.keys_export_visible);
    assert_eq!(idle.keys_export_path_text, "");
    assert_eq!(idle.keys_export_public_key_text, "");
    assert_eq!(idle.keys_export_error_text, "");
    assert!(idle.keys_deploy_target_options.is_empty());
    assert_eq!(idle.keys_deploy_target_index, 0);
    assert_eq!(idle.keys_deploy_key_label_text, "");
    assert_eq!(idle.keys_deploy_error_text, "");

    // The realistic baseline fixture carries none of these keys.
    let baseline = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!baseline.keys_generate_visible);
    assert!(!baseline.keys_generate_result_visible);
    assert!(baseline.keys_generate_algorithm_options.is_empty());
    assert!(!baseline.keys_import_visible);
    assert_eq!(baseline.keys_import_tab, 0);
    assert!(!baseline.keys_export_visible);
    assert!(baseline.keys_deploy_target_options.is_empty());
    assert_eq!(baseline.keys_deploy_target_index, 0);

    // --- Generate form: dialog open, RSA selected, inputs filled. ----------
    let mut form = sample_projection();
    form["keys_generate_visible"] = json!(true);
    form["keys_generate_result_visible"] = json!(false);
    form["keys_generate_algorithm_index"] = json!(1);
    form["keys_generate_algorithm_options"] = json!(["ED25519", "RSA"]);
    form["keys_generate_label_text"] = json!("new-deploy-key");
    form["keys_generate_comment_text"] = json!("created for web-01");
    form["keys_generate_passphrase_text"] = json!("");
    form["keys_generate_confirm_text"] = json!("");
    form["keys_generate_error_text"] = json!("");
    form["keys_generate_public_key_text"] = json!("");
    form["keys_generate_fingerprint_text"] = json!("");
    form["keys_generate_result_label_text"] = json!("");
    let form_state = ShellProjection::from_value(form).expect("generate form decodes");
    assert!(form_state.keys_generate_visible);
    assert!(!form_state.keys_generate_result_visible);
    assert_eq!(form_state.keys_generate_algorithm_index, 1);
    assert_eq!(
        form_state.keys_generate_algorithm_options,
        vec!["ED25519".to_owned(), "RSA".to_owned()]
    );
    assert_eq!(form_state.keys_generate_label_text, "new-deploy-key");
    assert_eq!(form_state.keys_generate_comment_text, "created for web-01");
    assert_eq!(form_state.keys_generate_passphrase_text, "");
    assert_eq!(form_state.keys_generate_confirm_text, "");
    assert_eq!(form_state.keys_generate_error_text, "");
    assert_eq!(form_state.keys_generate_public_key_text, "");
    assert_eq!(form_state.keys_generate_fingerprint_text, "");
    assert_eq!(form_state.keys_generate_result_label_text, "");
    assert!(!form_state.keys_import_visible);
    assert!(!form_state.keys_export_visible);

    // --- Generate validation error: result page still hidden. --------------
    let mut form_error = sample_projection();
    form_error["keys_generate_visible"] = json!(true);
    form_error["keys_generate_result_visible"] = json!(false);
    form_error["keys_generate_algorithm_index"] = json!(0);
    form_error["keys_generate_algorithm_options"] = json!(["ED25519", "RSA"]);
    form_error["keys_generate_label_text"] = json!("   ");
    form_error["keys_generate_error_text"] = json!("Label is required.");
    let form_error_state = ShellProjection::from_value(form_error).expect("generate error decodes");
    assert!(form_error_state.keys_generate_visible);
    assert!(!form_error_state.keys_generate_result_visible);
    assert_eq!(form_error_state.keys_generate_algorithm_index, 0);
    assert_eq!(form_error_state.keys_generate_label_text, "   ");
    assert_eq!(
        form_error_state.keys_generate_error_text,
        "Label is required."
    );

    // --- Generate result page: generated public key + fingerprint. ----------
    let mut result = sample_projection();
    result["keys_generate_visible"] = json!(true);
    result["keys_generate_result_visible"] = json!(true);
    result["keys_generate_algorithm_index"] = json!(0);
    result["keys_generate_algorithm_options"] = json!(["ED25519", "RSA"]);
    result["keys_generate_label_text"] = json!("new-deploy-key");
    result["keys_generate_comment_text"] = json!("created for web-01");
    result["keys_generate_passphrase_text"] = json!("");
    result["keys_generate_confirm_text"] = json!("");
    result["keys_generate_error_text"] = json!("");
    result["keys_generate_public_key_text"] =
        json!("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAInewdeploykey new-deploy-key");
    result["keys_generate_fingerprint_text"] = json!("SHA256:newdeploykeyfingerprint");
    result["keys_generate_result_label_text"] = json!("new-deploy-key");
    let result_state = ShellProjection::from_value(result).expect("generate result decodes");
    assert!(result_state.keys_generate_visible);
    assert!(result_state.keys_generate_result_visible);
    assert_eq!(result_state.keys_generate_algorithm_index, 0);
    assert_eq!(
        result_state.keys_generate_public_key_text,
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAInewdeploykey new-deploy-key"
    );
    assert_eq!(
        result_state.keys_generate_fingerprint_text,
        "SHA256:newdeploykeyfingerprint"
    );
    assert_eq!(
        result_state.keys_generate_result_label_text,
        "new-deploy-key"
    );
    assert_eq!(result_state.keys_generate_error_text, "");
    let result_round_trip = serde_json::to_value(&result_state).expect("result serializes");
    assert_eq!(
        result_round_trip["keys_generate_public_key_text"],
        json!("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAInewdeploykey new-deploy-key")
    );
    assert_eq!(
        result_round_trip["keys_generate_fingerprint_text"],
        json!("SHA256:newdeploykeyfingerprint")
    );
    assert_eq!(
        result_round_trip["keys_generate_result_label_text"],
        json!("new-deploy-key")
    );
    assert_eq!(
        ShellProjection::from_value(result_round_trip).expect("generate result round-trips"),
        result_state
    );

    // --- Import dialog: file tab (0) with path + remember passphrase. ------
    let mut import_file = sample_projection();
    import_file["keys_import_visible"] = json!(true);
    import_file["keys_import_tab"] = json!(0);
    import_file["keys_import_paste_text"] = json!("");
    import_file["keys_import_error_text"] = json!("");
    import_file["private_keys_modal_visible"] = json!(true);
    import_file["private_keys_import_label_text"] = json!("imported-legacy-rsa");
    import_file["private_keys_import_path_text"] = json!("C:\\Users\\me\\.ssh\\legacy-rsa");
    import_file["private_keys_import_passphrase_text"] = json!("");
    import_file["private_keys_remember_import_passphrase"] = json!(true);
    import_file["private_keys_import_enabled"] = json!(true);
    let import_file_state =
        ShellProjection::from_value(import_file).expect("import file tab decodes");
    assert!(import_file_state.keys_import_visible);
    assert_eq!(import_file_state.keys_import_tab, 0);
    assert_eq!(import_file_state.keys_import_paste_text, "");
    assert_eq!(import_file_state.keys_import_error_text, "");
    assert_eq!(
        import_file_state.private_keys_import_label_text,
        "imported-legacy-rsa"
    );
    assert_eq!(
        import_file_state.private_keys_import_path_text,
        "C:\\Users\\me\\.ssh\\legacy-rsa"
    );
    assert_eq!(import_file_state.private_keys_import_passphrase_text, "");
    assert!(import_file_state.private_keys_remember_import_passphrase);
    assert!(import_file_state.private_keys_import_enabled);

    // --- Import dialog: paste tab (1); paste text is never projected. ------
    let mut import_paste = sample_projection();
    import_paste["keys_import_visible"] = json!(true);
    import_paste["keys_import_tab"] = json!(1);
    import_paste["keys_import_paste_text"] = json!("");
    import_paste["keys_import_error_text"] =
        json!("Paste an OpenSSH private key or choose a file.");
    import_paste["private_keys_import_path_text"] = json!("");
    import_paste["private_keys_import_enabled"] = json!(false);
    import_paste["private_keys_remember_import_passphrase"] = json!(false);
    let import_paste_state =
        ShellProjection::from_value(import_paste).expect("import paste tab decodes");
    assert!(import_paste_state.keys_import_visible);
    assert_eq!(import_paste_state.keys_import_tab, 1);
    assert_eq!(import_paste_state.keys_import_paste_text, "");
    assert_eq!(
        import_paste_state.keys_import_error_text,
        "Paste an OpenSSH private key or choose a file."
    );
    assert_eq!(import_paste_state.private_keys_import_path_text, "");
    assert!(!import_paste_state.private_keys_import_enabled);
    assert!(!import_paste_state.private_keys_remember_import_passphrase);

    // --- Export dialog: path filled, selected key's public key exposed. -----
    let mut export = sample_projection();
    export["keys_export_visible"] = json!(true);
    export["keys_export_path_text"] = json!("C:\\Users\\me\\Documents\\legacy-rsa.pub");
    export["keys_export_public_key_text"] =
        json!("ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example");
    export["keys_export_error_text"] = json!("");
    let export_state = ShellProjection::from_value(export).expect("export dialog decodes");
    assert!(export_state.keys_export_visible);
    assert_eq!(
        export_state.keys_export_path_text,
        "C:\\Users\\me\\Documents\\legacy-rsa.pub"
    );
    assert_eq!(
        export_state.keys_export_public_key_text,
        "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example"
    );
    assert_eq!(export_state.keys_export_error_text, "");
    assert!(!export_state.keys_import_visible);
    assert!(!export_state.keys_generate_visible);

    // --- Export error: empty path, dialog scoped error text. ----------------
    let mut export_error = sample_projection();
    export_error["keys_export_visible"] = json!(true);
    export_error["keys_export_path_text"] = json!("");
    export_error["keys_export_public_key_text"] =
        json!("ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example");
    export_error["keys_export_error_text"] = json!("Export path is required.");
    let export_error_state =
        ShellProjection::from_value(export_error).expect("export error decodes");
    assert!(export_error_state.keys_export_visible);
    assert_eq!(export_error_state.keys_export_path_text, "");
    assert_eq!(
        export_error_state.keys_export_error_text,
        "Export path is required."
    );

    // --- Deploy dialog: two targets, second selected, selected key label. ---
    let mut deploy = sample_projection();
    deploy["keys_deploy_target_options"] = json!(["web-01", "db-01 (alice@db-01:2222)"]);
    deploy["keys_deploy_target_index"] = json!(1);
    deploy["keys_deploy_key_label_text"] = json!("legacy-rsa");
    deploy["keys_deploy_error_text"] = json!("");
    deploy["private_keys_deploy_confirm_visible"] = json!(true);
    deploy["private_keys_deploy_command_text"] = json!(
        "printf '%s\\n' 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example' >> ~/.ssh/authorized_keys"
    );
    deploy["private_keys_deploy_summary_text"] = json!(
        "Add the public key to ~/.ssh/authorized_keys on db-01. Safe to repeat; fixes permissions."
    );
    let deploy_state = ShellProjection::from_value(deploy).expect("deploy dialog decodes");
    assert_eq!(
        deploy_state.keys_deploy_target_options,
        vec!["web-01".to_owned(), "db-01 (alice@db-01:2222)".to_owned()]
    );
    assert_eq!(deploy_state.keys_deploy_target_index, 1);
    assert_eq!(
        deploy_state.keys_deploy_target_options[deploy_state.keys_deploy_target_index as usize],
        "db-01 (alice@db-01:2222)"
    );
    assert_eq!(deploy_state.keys_deploy_key_label_text, "legacy-rsa");
    assert_eq!(deploy_state.keys_deploy_error_text, "");
    assert!(deploy_state.private_keys_deploy_confirm_visible);
    assert_eq!(
        deploy_state.private_keys_deploy_command_text,
        "printf '%s\\n' 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQlegacy test@example' >> ~/.ssh/authorized_keys"
    );
    assert_eq!(
        deploy_state.private_keys_deploy_summary_text,
        "Add the public key to ~/.ssh/authorized_keys on db-01. Safe to repeat; fixes permissions."
    );
    let deploy_round_trip = serde_json::to_value(&deploy_state).expect("deploy serializes");
    assert_eq!(
        deploy_round_trip["keys_deploy_target_options"],
        json!(["web-01", "db-01 (alice@db-01:2222)"])
    );
    assert_eq!(deploy_round_trip["keys_deploy_target_index"], json!(1));
    assert_eq!(
        deploy_round_trip["keys_deploy_key_label_text"],
        json!("legacy-rsa")
    );
    assert_eq!(deploy_round_trip["keys_deploy_error_text"], json!(""));
    assert_eq!(
        ShellProjection::from_value(deploy_round_trip).expect("deploy round-trips"),
        deploy_state
    );

    // --- Deploy error: no connected target, empty key label. ----------------
    let mut deploy_error = sample_projection();
    deploy_error["keys_deploy_target_options"] = json!([]);
    deploy_error["keys_deploy_target_index"] = json!(0);
    deploy_error["keys_deploy_key_label_text"] = json!("");
    deploy_error["keys_deploy_error_text"] = json!("Open a session to the target host first.");
    deploy_error["private_keys_deploy_confirm_visible"] = json!(false);
    let deploy_error_state =
        ShellProjection::from_value(deploy_error).expect("deploy error decodes");
    assert!(deploy_error_state.keys_deploy_target_options.is_empty());
    assert_eq!(deploy_error_state.keys_deploy_target_index, 0);
    assert_eq!(deploy_error_state.keys_deploy_key_label_text, "");
    assert_eq!(
        deploy_error_state.keys_deploy_error_text,
        "Open a session to the target host first."
    );
    assert!(!deploy_error_state.private_keys_deploy_confirm_visible);

    // Census: the serialized dialog groups carry exactly the Host field counts.
    let round_trip = serde_json::to_value(&result_state).expect("dialog projection serializes");
    let serialized_keys = round_trip
        .as_object()
        .expect("projection serializes as an object");
    let count = |prefix: &str| {
        serialized_keys
            .keys()
            .filter(|key| key.starts_with(prefix))
            .count()
    };
    assert_eq!(count("keys_generate_"), 12);
    assert_eq!(count("keys_import_"), 4);
    assert_eq!(count("keys_export_"), 4);
    assert_eq!(count("keys_deploy_"), 4);
}

/// Phase 15: every Private Keys flat field defaults on `{}`, the field census
/// matches the Host exactly (24 + 12 + 4 + 4 + 4 = 48 flat fields + 8 row
/// fields), minimal `{}` rows default field-by-field, unknown fields are
/// ignored on decode and stripped on re-serialization, and round-trip holds.
#[test]
fn phase_15_projection_groups_default_and_minimal_rows_decode() {
    let absent = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(absent, ShellProjection::default());

    // Private Keys manager defaults.
    assert!(!absent.private_keys_modal_visible);
    assert!(absent.private_keys_rows.is_empty());
    assert_eq!(absent.private_keys_selected_index, 0);
    assert_eq!(absent.private_keys_summary_text, "");
    assert_eq!(absent.private_keys_details_text, "");
    assert_eq!(absent.private_keys_public_key_text, "");
    assert_eq!(absent.private_keys_test_result_text, "");
    assert_eq!(absent.private_keys_status_text, "");
    assert_eq!(absent.private_keys_status_kind_text, "");
    assert_eq!(absent.private_keys_status_param_1_text, "");
    assert_eq!(absent.private_keys_status_param_2_text, "");
    assert!(!absent.private_keys_remove_confirm_visible);
    assert!(!absent.private_keys_deploy_confirm_visible);
    assert_eq!(absent.private_keys_deploy_command_text, "");
    assert_eq!(absent.private_keys_deploy_summary_text, "");
    assert_eq!(absent.private_keys_remove_warning_text, "");
    assert_eq!(absent.private_keys_import_label_text, "");
    assert_eq!(absent.private_keys_import_path_text, "");
    assert_eq!(absent.private_keys_import_passphrase_text, "");
    assert!(!absent.private_keys_remember_import_passphrase);
    assert!(!absent.private_keys_import_enabled);
    assert_eq!(absent.private_keys_passphrase_text, "");
    assert!(!absent.private_keys_passphrase_stored);
    assert!(!absent.private_keys_passphrase_manage_enabled);
    // Generate / Import / Export / Deploy defaults.
    assert!(!absent.keys_generate_visible);
    assert!(!absent.keys_generate_result_visible);
    assert_eq!(absent.keys_generate_algorithm_index, 0);
    assert!(absent.keys_generate_algorithm_options.is_empty());
    assert_eq!(absent.keys_generate_label_text, "");
    assert_eq!(absent.keys_generate_comment_text, "");
    assert_eq!(absent.keys_generate_passphrase_text, "");
    assert_eq!(absent.keys_generate_confirm_text, "");
    assert_eq!(absent.keys_generate_error_text, "");
    assert_eq!(absent.keys_generate_public_key_text, "");
    assert_eq!(absent.keys_generate_fingerprint_text, "");
    assert_eq!(absent.keys_generate_result_label_text, "");
    assert!(!absent.keys_import_visible);
    assert_eq!(absent.keys_import_tab, 0);
    assert_eq!(absent.keys_import_paste_text, "");
    assert_eq!(absent.keys_import_error_text, "");
    assert!(!absent.keys_export_visible);
    assert_eq!(absent.keys_export_path_text, "");
    assert_eq!(absent.keys_export_public_key_text, "");
    assert_eq!(absent.keys_export_error_text, "");
    assert!(absent.keys_deploy_target_options.is_empty());
    assert_eq!(absent.keys_deploy_target_index, 0);
    assert_eq!(absent.keys_deploy_key_label_text, "");
    assert_eq!(absent.keys_deploy_error_text, "");

    // Exact field census: all 48 Host flat names exist on the wire type.
    let default_json = serde_json::to_value(&absent).expect("projection serializes");
    let object = default_json
        .as_object()
        .expect("projection serializes as an object");
    let expected_names = [
        "private_keys_modal_visible",
        "private_keys_rows",
        "private_keys_selected_index",
        "private_keys_summary_text",
        "private_keys_details_text",
        "private_keys_public_key_text",
        "private_keys_test_result_text",
        "private_keys_status_text",
        "private_keys_status_kind_text",
        "private_keys_status_param_1_text",
        "private_keys_status_param_2_text",
        "private_keys_remove_confirm_visible",
        "private_keys_deploy_confirm_visible",
        "private_keys_deploy_command_text",
        "private_keys_deploy_summary_text",
        "private_keys_remove_warning_text",
        "private_keys_import_label_text",
        "private_keys_import_path_text",
        "private_keys_import_passphrase_text",
        "private_keys_remember_import_passphrase",
        "private_keys_import_enabled",
        "private_keys_passphrase_text",
        "private_keys_passphrase_stored",
        "private_keys_passphrase_manage_enabled",
        "keys_generate_visible",
        "keys_generate_result_visible",
        "keys_generate_algorithm_index",
        "keys_generate_algorithm_options",
        "keys_generate_label_text",
        "keys_generate_comment_text",
        "keys_generate_passphrase_text",
        "keys_generate_confirm_text",
        "keys_generate_error_text",
        "keys_generate_public_key_text",
        "keys_generate_fingerprint_text",
        "keys_generate_result_label_text",
        "keys_import_visible",
        "keys_import_tab",
        "keys_import_paste_text",
        "keys_import_error_text",
        "keys_export_visible",
        "keys_export_path_text",
        "keys_export_public_key_text",
        "keys_export_error_text",
        "keys_deploy_target_options",
        "keys_deploy_target_index",
        "keys_deploy_key_label_text",
        "keys_deploy_error_text",
    ];
    assert_eq!(expected_names.len(), 48);
    for name in expected_names {
        assert!(
            object.contains_key(name),
            "missing phase-15 field on ShellProjection: {name}"
        );
    }
    let count = |prefix: &str| object.keys().filter(|key| key.starts_with(prefix)).count();
    assert_eq!(count("private_keys_"), 24);
    assert_eq!(count("keys_generate_"), 12);
    assert_eq!(count("keys_import_"), 4);
    assert_eq!(count("keys_export_"), 4);
    assert_eq!(count("keys_deploy_"), 4);

    // Minimal rows (`{}`) default every PrivateKeyRowData field; unknown
    // top-level and row fields are ignored; unrelated slices stay empty.
    let minimal = ShellProjection::from_value(json!({
        "private_keys_modal_visible": true,
        "private_keys_rows": [{}],
        "private_keys_future_field": {"nested": true},
        "keys_generate_visible": true,
        "keys_generate_future_field": "ignored",
        "keys_import_tab": 1,
        "keys_export_visible": true,
        "keys_deploy_target_options": []
    }))
    .expect("minimal phase-15 rows decode with unknown fields ignored");
    assert!(minimal.private_keys_modal_visible);
    assert_eq!(
        minimal.private_keys_rows,
        vec![PrivateKeyRowData::default()]
    );
    assert_eq!(minimal.private_keys_selected_index, 0);
    assert!(minimal.private_keys_summary_text.is_empty());
    assert!(minimal.keys_generate_visible);
    assert!(minimal.keys_generate_algorithm_options.is_empty());
    assert_eq!(minimal.keys_generate_algorithm_index, 0);
    assert_eq!(minimal.keys_import_tab, 1);
    assert!(minimal.keys_export_visible);
    assert!(minimal.keys_deploy_target_options.is_empty());
    assert_eq!(minimal.keys_deploy_target_index, 0);
    assert!(!minimal.private_keys_remove_confirm_visible);
    assert!(minimal.proxies_rows.is_empty());
    assert!(minimal.host_keys_groups.is_empty());

    let minimal_json = serde_json::to_value(&minimal).expect("minimal projection serializes");
    assert!(minimal_json.get("private_keys_future_field").is_none());
    assert!(minimal_json.get("keys_generate_future_field").is_none());
    let row = minimal_json["private_keys_rows"][0]
        .as_object()
        .expect("row serializes as an object");
    // serde_json::Value sorts object keys alphabetically; compare as sets and
    // assert the exact eight field names (no extras, none missing).
    let mut row_names: Vec<&str> = row.keys().map(String::as_str).collect();
    row_names.sort_unstable();
    let mut expected_row_names = vec![
        "id",
        "label",
        "algorithm",
        "fingerprint",
        "passphrase_stored",
        "material_present",
        "used_by",
        "selected",
    ];
    expected_row_names.sort_unstable();
    assert_eq!(row_names, expected_row_names);
    assert_eq!(minimal_json["private_keys_rows"][0]["id"], json!(""));
    assert_eq!(minimal_json["private_keys_rows"][0]["label"], json!(""));
    assert_eq!(minimal_json["private_keys_rows"][0]["algorithm"], json!(""));
    assert_eq!(
        minimal_json["private_keys_rows"][0]["fingerprint"],
        json!("")
    );
    assert_eq!(
        minimal_json["private_keys_rows"][0]["passphrase_stored"],
        json!(false)
    );
    assert_eq!(
        minimal_json["private_keys_rows"][0]["material_present"],
        json!(false)
    );
    assert_eq!(minimal_json["private_keys_rows"][0]["used_by"], json!(""));
    assert_eq!(
        minimal_json["private_keys_rows"][0]["selected"],
        json!(false)
    );
    assert_eq!(
        ShellProjection::from_value(minimal_json).expect("minimal projection round-trips"),
        minimal
    );

    // Partial rows / partial groups keep every non-mentioned field at its
    // default; a minimal row carrying one field decodes field-by-field.
    let partial = ShellProjection::from_value(json!({
        "private_keys_rows": [
            {"id": "key-12345678", "label": "deploy-ed25519", "selected": true, "future_row_field": [1, 2]},
            {"label": "empty-material", "material_present": true}
        ],
        "keys_generate_algorithm_options": ["ED25519", "RSA"],
        "keys_import_visible": true,
        "keys_deploy_target_options": ["web-01"]
    }))
    .expect("partial phase-15 rows decode");
    assert_eq!(
        partial.private_keys_rows,
        vec![
            PrivateKeyRowData {
                id: "key-12345678".to_owned(),
                label: "deploy-ed25519".to_owned(),
                selected: true,
                ..PrivateKeyRowData::default()
            },
            PrivateKeyRowData {
                label: "empty-material".to_owned(),
                material_present: true,
                ..PrivateKeyRowData::default()
            },
        ]
    );
    assert_eq!(
        partial.keys_generate_algorithm_options,
        vec!["ED25519".to_owned(), "RSA".to_owned()]
    );
    assert_eq!(partial.keys_generate_algorithm_index, 0);
    assert!(partial.keys_import_visible);
    assert_eq!(partial.keys_import_tab, 0);
    assert_eq!(
        partial.keys_deploy_target_options,
        vec!["web-01".to_owned()]
    );
    assert_eq!(partial.keys_deploy_target_index, 0);
    assert_eq!(partial.keys_deploy_key_label_text, "");
    assert!(!partial.private_keys_modal_visible);
    assert_eq!(partial.private_keys_selected_index, 0);
    let partial_json = serde_json::to_value(&partial).expect("partial projection serializes");
    assert!(partial_json["private_keys_rows"][0]
        .get("future_row_field")
        .is_none());
    assert_eq!(
        ShellProjection::from_value(partial_json).expect("partial projection round-trips"),
        partial
    );
}
#[test]
fn proxies_manager_fields_decode_real_shapes() {
    // --- Absent from an empty / minimal projection: false / 0 / "" / none. --
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(idle, ShellProjection::default());
    assert!(!idle.proxies_modal_visible);
    assert!(!idle.proxies_editor_visible);
    assert_eq!(idle.proxies_editor_error_text, "");
    assert_eq!(idle.proxies_editor_session_seq, 0);
    assert!(idle.proxies_rows.is_empty());
    // Wire default is `0`; the Host explicitly sends `-1` when no row is
    // selected, so UI code must treat "no selection" as `index < 0` and not
    // rely on the absent-field default.
    assert_eq!(idle.proxies_selected_index, 0);
    assert_eq!(idle.proxies_summary_text, "");
    assert_eq!(idle.proxies_status_text, "");
    assert_eq!(idle.proxies_status_kind_text, "");
    assert_eq!(idle.proxies_status_param_1_text, "");
    assert_eq!(idle.proxies_status_param_2_text, "");
    assert_eq!(idle.proxies_test_result_text, "");
    assert!(!idle.proxies_remove_confirm_visible);
    assert!(!idle.proxies_remove_blocked);
    assert_eq!(idle.proxies_referencing_text, "");
    assert!(!idle.proxies_editor_is_new);
    assert_eq!(idle.proxies_editor_id_text, "");
    assert_eq!(idle.proxies_editor_name_text, "");
    assert_eq!(idle.proxies_editor_protocol_index, 0);
    assert_eq!(idle.proxies_editor_host_text, "");
    assert_eq!(idle.proxies_editor_port_text, "");
    assert_eq!(idle.proxies_editor_username_text, "");
    assert_eq!(idle.proxies_editor_password_text, "");
    assert!(!idle.proxies_editor_dns_by_proxy);
    assert!(!idle.proxies_editor_password_stored);
    assert!(!idle.proxies_editor_save_enabled);
    assert!(!idle.proxies_test_in_flight);

    // A baseline Host fixture that does not carry the proxies keys keeps the
    // same defaults (they are absent from the Host's idle shape).
    let baseline = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!baseline.proxies_modal_visible);
    assert!(baseline.proxies_rows.is_empty());
    assert_eq!(baseline.proxies_selected_index, 0);
    assert_eq!(baseline.proxies_summary_text, "");
    assert!(!baseline.proxies_editor_visible);
    assert_eq!(baseline.proxies_editor_password_text, "");
    assert!(!baseline.proxies_test_in_flight);

    // --- Populated Proxy Manager: 3 rows (SOCKS5 / HTTP CONNECT / SOCKS4a),
    // remove blocked by 2 referencing saved sessions, edit dialog open on the
    // selected profile, and a background test in flight. --------------------
    let mut open = sample_projection();
    open["proxies_modal_visible"] = json!(true);
    open["proxies_editor_visible"] = json!(true);
    open["proxies_editor_error_text"] = json!("Port must be between 1 and 65535.");
    open["proxies_editor_session_seq"] = json!(7);
    open["proxies_rows"] = json!([
        {
            "id": "proxy-12345678",
            "name": "Corp SOCKS5",
            "protocol": "SOCKS5",
            "address": "proxy.corp.example.test:1080",
            "username": "alice",
            "password_stored": true,
            "dns_by_proxy": true,
            "used_by": "Prod Web, Staging",
            "selected": true
        },
        {
            "id": "proxy-87654321",
            "name": "Home HTTP",
            "protocol": "HTTP CONNECT",
            "address": "home.example.test:8080",
            "username": "",
            "password_stored": false,
            "dns_by_proxy": false,
            "used_by": "",
            "selected": false
        },
        {
            "id": "proxy-abcdef01",
            "name": "legacy SOCKS4a",
            "protocol": "SOCKS4a",
            "address": "10.0.0.2:1080",
            "username": "bob",
            "password_stored": true,
            "dns_by_proxy": false,
            "used_by": "",
            "selected": false
        }
    ]);
    open["proxies_selected_index"] = json!(0);
    open["proxies_summary_text"] = json!("3 profile(s) · 1 referenced by saved sessions");
    open["proxies_status_text"] = json!("Proxy test succeeded in 32 ms.");
    open["proxies_status_kind_text"] = json!("proxies-test-success");
    open["proxies_status_param_1_text"] = json!("Corp SOCKS5");
    open["proxies_status_param_2_text"] = json!("32");
    open["proxies_test_result_text"] = json!("Proxy test succeeded in 32 ms.");
    open["proxies_remove_confirm_visible"] = json!(true);
    open["proxies_remove_blocked"] = json!(true);
    open["proxies_referencing_text"] = json!("Prod Web, Staging");
    open["proxies_editor_is_new"] = json!(false);
    open["proxies_editor_id_text"] = json!("proxy-12345678");
    open["proxies_editor_name_text"] = json!("Corp SOCKS5");
    open["proxies_editor_protocol_index"] = json!(2);
    open["proxies_editor_host_text"] = json!("proxy.corp.example.test");
    open["proxies_editor_port_text"] = json!("1080");
    open["proxies_editor_username_text"] = json!("alice");
    // Secret inputs are projected as "" by the Host.
    open["proxies_editor_password_text"] = json!("");
    open["proxies_editor_dns_by_proxy"] = json!(true);
    open["proxies_editor_password_stored"] = json!(true);
    open["proxies_editor_save_enabled"] = json!(true);
    open["proxies_test_in_flight"] = json!(true);
    let state =
        ShellProjection::from_value(open.clone()).expect("populated proxies manager decodes");

    assert!(state.proxies_modal_visible);
    assert!(state.proxies_editor_visible);
    assert_eq!(
        state.proxies_editor_error_text,
        "Port must be between 1 and 65535."
    );
    assert_eq!(state.proxies_editor_session_seq, 7);
    assert_eq!(
        state.proxies_rows,
        vec![
            ProxyRowData {
                id: "proxy-12345678".to_owned(),
                name: "Corp SOCKS5".to_owned(),
                protocol: "SOCKS5".to_owned(),
                address: "proxy.corp.example.test:1080".to_owned(),
                username: "alice".to_owned(),
                password_stored: true,
                dns_by_proxy: true,
                used_by: "Prod Web, Staging".to_owned(),
                selected: true,
            },
            ProxyRowData {
                id: "proxy-87654321".to_owned(),
                name: "Home HTTP".to_owned(),
                protocol: "HTTP CONNECT".to_owned(),
                address: "home.example.test:8080".to_owned(),
                username: String::new(),
                password_stored: false,
                dns_by_proxy: false,
                used_by: String::new(),
                selected: false,
            },
            ProxyRowData {
                id: "proxy-abcdef01".to_owned(),
                name: "legacy SOCKS4a".to_owned(),
                protocol: "SOCKS4a".to_owned(),
                address: "10.0.0.2:1080".to_owned(),
                username: "bob".to_owned(),
                password_stored: true,
                dns_by_proxy: false,
                used_by: String::new(),
                selected: false,
            },
        ]
    );
    assert_eq!(state.proxies_selected_index, 0);
    assert_eq!(
        state.proxies_summary_text,
        "3 profile(s) · 1 referenced by saved sessions"
    );
    assert_eq!(state.proxies_status_text, "Proxy test succeeded in 32 ms.");
    assert_eq!(state.proxies_status_kind_text, "proxies-test-success");
    assert_eq!(state.proxies_status_param_1_text, "Corp SOCKS5");
    assert_eq!(state.proxies_status_param_2_text, "32");
    assert_eq!(
        state.proxies_test_result_text,
        "Proxy test succeeded in 32 ms."
    );
    assert!(state.proxies_remove_confirm_visible);
    assert!(state.proxies_remove_blocked);
    assert_eq!(state.proxies_referencing_text, "Prod Web, Staging");
    assert!(!state.proxies_editor_is_new);
    assert_eq!(state.proxies_editor_id_text, "proxy-12345678");
    assert_eq!(state.proxies_editor_name_text, "Corp SOCKS5");
    assert_eq!(state.proxies_editor_protocol_index, 2);
    assert_eq!(state.proxies_editor_host_text, "proxy.corp.example.test");
    assert_eq!(state.proxies_editor_port_text, "1080");
    assert_eq!(state.proxies_editor_username_text, "alice");
    assert_eq!(state.proxies_editor_password_text, "");
    assert!(state.proxies_editor_dns_by_proxy);
    assert!(state.proxies_editor_password_stored);
    assert!(state.proxies_editor_save_enabled);
    assert!(state.proxies_test_in_flight);

    // Round-trip: every new key serializes under its exact Host name and
    // decodes back to the identical projection.
    let round_trip = serde_json::to_value(&state).expect("proxies projection serializes");
    for key in [
        "proxies_modal_visible",
        "proxies_editor_visible",
        "proxies_editor_error_text",
        "proxies_editor_session_seq",
        "proxies_rows",
        "proxies_selected_index",
        "proxies_summary_text",
        "proxies_status_text",
        "proxies_status_kind_text",
        "proxies_status_param_1_text",
        "proxies_status_param_2_text",
        "proxies_test_result_text",
        "proxies_remove_confirm_visible",
        "proxies_remove_blocked",
        "proxies_referencing_text",
        "proxies_editor_is_new",
        "proxies_editor_id_text",
        "proxies_editor_name_text",
        "proxies_editor_protocol_index",
        "proxies_editor_host_text",
        "proxies_editor_port_text",
        "proxies_editor_username_text",
        "proxies_editor_password_text",
        "proxies_editor_dns_by_proxy",
        "proxies_editor_password_stored",
        "proxies_editor_save_enabled",
        "proxies_test_in_flight",
    ] {
        assert!(
            round_trip.get(key).is_some(),
            "proxies field missing from wire JSON: {key}"
        );
    }
    assert_eq!(round_trip["proxies_modal_visible"], json!(true));
    assert_eq!(
        round_trip["proxies_editor_error_text"],
        json!("Port must be between 1 and 65535.")
    );
    assert_eq!(round_trip["proxies_editor_session_seq"], json!(7));
    assert_eq!(round_trip["proxies_rows"][0]["id"], json!("proxy-12345678"));
    assert_eq!(round_trip["proxies_rows"][0]["name"], json!("Corp SOCKS5"));
    assert_eq!(round_trip["proxies_rows"][0]["protocol"], json!("SOCKS5"));
    assert_eq!(
        round_trip["proxies_rows"][0]["address"],
        json!("proxy.corp.example.test:1080")
    );
    assert_eq!(round_trip["proxies_rows"][0]["username"], json!("alice"));
    assert_eq!(
        round_trip["proxies_rows"][0]["password_stored"],
        json!(true)
    );
    assert_eq!(round_trip["proxies_rows"][0]["dns_by_proxy"], json!(true));
    assert_eq!(
        round_trip["proxies_rows"][0]["used_by"],
        json!("Prod Web, Staging")
    );
    assert_eq!(round_trip["proxies_rows"][0]["selected"], json!(true));
    assert_eq!(
        round_trip["proxies_rows"][1]["protocol"],
        json!("HTTP CONNECT")
    );
    assert_eq!(
        round_trip["proxies_rows"], open["proxies_rows"],
        "ProxyRowData serializes with the exact Host field names/types"
    );
    assert_eq!(round_trip["proxies_selected_index"], json!(0));
    assert_eq!(round_trip["proxies_remove_blocked"], json!(true));
    assert_eq!(round_trip["proxies_editor_password_text"], json!(""));
    assert_eq!(round_trip["proxies_editor_protocol_index"], json!(2));
    assert_eq!(round_trip["proxies_test_in_flight"], json!(true));
    assert_eq!(
        ShellProjection::from_value(round_trip).expect("proxies projection round-trips"),
        state
    );

    // --- New-profile editor + empty list: Host sends -1, no id, no stored
    // password, and save disabled while the host input is blank. ------------
    let mut creating = sample_projection();
    creating["proxies_modal_visible"] = json!(true);
    creating["proxies_editor_visible"] = json!(true);
    creating["proxies_editor_error_text"] = json!("");
    creating["proxies_editor_session_seq"] = json!(7);
    creating["proxies_rows"] = json!([]);
    creating["proxies_selected_index"] = json!(-1);
    creating["proxies_summary_text"] = json!("0 profile(s) · 0 referenced by saved sessions");
    creating["proxies_status_text"] = json!("");
    creating["proxies_status_kind_text"] = json!("");
    creating["proxies_status_param_1_text"] = json!("");
    creating["proxies_status_param_2_text"] = json!("");
    creating["proxies_test_result_text"] = json!("");
    creating["proxies_remove_confirm_visible"] = json!(false);
    creating["proxies_remove_blocked"] = json!(false);
    creating["proxies_referencing_text"] = json!("");
    creating["proxies_editor_is_new"] = json!(true);
    creating["proxies_editor_id_text"] = json!("");
    creating["proxies_editor_name_text"] = json!("Office");
    creating["proxies_editor_protocol_index"] = json!(0);
    creating["proxies_editor_host_text"] = json!("");
    creating["proxies_editor_port_text"] = json!("1080");
    creating["proxies_editor_username_text"] = json!("");
    creating["proxies_editor_password_text"] = json!("");
    creating["proxies_editor_dns_by_proxy"] = json!(false);
    creating["proxies_editor_password_stored"] = json!(false);
    creating["proxies_editor_save_enabled"] = json!(false);
    creating["proxies_test_in_flight"] = json!(false);
    let creating_state =
        ShellProjection::from_value(creating).expect("new-profile proxy editor decodes");

    assert!(creating_state.proxies_modal_visible);
    assert!(creating_state.proxies_editor_visible);
    assert!(creating_state.proxies_rows.is_empty());
    assert_eq!(creating_state.proxies_selected_index, -1);
    assert_eq!(
        creating_state.proxies_summary_text,
        "0 profile(s) · 0 referenced by saved sessions"
    );
    assert!(!creating_state.proxies_remove_confirm_visible);
    assert!(!creating_state.proxies_remove_blocked);
    assert_eq!(creating_state.proxies_referencing_text, "");
    assert!(creating_state.proxies_editor_is_new);
    assert_eq!(creating_state.proxies_editor_id_text, "");
    assert_eq!(creating_state.proxies_editor_name_text, "Office");
    // 0 = SOCKS4, 1 = SOCKS4a, 2 = SOCKS5, 3 = HTTP CONNECT.
    assert_eq!(creating_state.proxies_editor_protocol_index, 0);
    assert_eq!(creating_state.proxies_editor_host_text, "");
    assert_eq!(creating_state.proxies_editor_port_text, "1080");
    assert_eq!(creating_state.proxies_editor_username_text, "");
    assert_eq!(creating_state.proxies_editor_password_text, "");
    assert!(!creating_state.proxies_editor_dns_by_proxy);
    assert!(!creating_state.proxies_editor_password_stored);
    assert!(!creating_state.proxies_editor_save_enabled);
    assert!(!creating_state.proxies_test_in_flight);
}

#[test]
fn theme_manager_and_editor_fields_decode_real_shapes() {
    // --- Absent from an empty / minimal projection: false / 0 / "" / none. --
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(idle, ShellProjection::default());
    assert!(!idle.theme_manager_visible);
    assert!(idle.theme_manager_rows.is_empty());
    // Wire defaults are `0`; the Host sends `-1` when no row is selected.
    assert_eq!(idle.theme_manager_selected_index, 0);
    assert_eq!(idle.theme_manager_default_name_text, "");
    assert!(!idle.theme_manager_selected_is_default);
    assert_eq!(idle.theme_manager_builtin_count, 0);
    assert_eq!(idle.theme_manager_user_count, 0);
    assert_eq!(idle.theme_manager_preview, None);
    assert_eq!(idle.theme_manager_preview_background, [0, 0, 0]);
    assert!(!idle.theme_manager_remove_confirm_visible);
    assert_eq!(idle.theme_manager_remove_name_text, "");
    assert_eq!(idle.theme_manager_remove_reference_count, 0);
    assert!(!idle.theme_editor_open);
    assert!(!idle.theme_editor_builtin);
    assert_eq!(idle.theme_editor_id, "");
    assert_eq!(idle.theme_editor_name, "");
    assert_eq!(idle.theme_editor_foreground, "");
    assert_eq!(idle.theme_editor_background, "");
    assert_eq!(idle.theme_editor_cursor, "");
    assert_eq!(idle.theme_editor_selection, "");
    assert!(idle.theme_editor_ansi.is_empty());

    let baseline = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!baseline.theme_manager_visible);
    assert!(baseline.theme_manager_rows.is_empty());
    assert_eq!(baseline.theme_manager_preview, None);
    assert_eq!(baseline.theme_manager_preview_background, [0, 0, 0]);
    assert!(!baseline.theme_editor_open);
    assert!(baseline.theme_editor_ansi.is_empty());

    // --- Populated Theme Manager: built-ins sorted by id, then user themes
    // sorted by id; the user theme "Ocean" is selected for preview while the
    // global default stays "gTerm Default" (`yshell-default`). --------------
    let mut open = sample_projection();
    open["theme_manager_visible"] = json!(true);
    open["theme_manager_rows"] = json!([
        {
            "id": "afterglow",
            "name": "Afterglow",
            "swatches": [
                [208, 208, 208], [33, 33, 33], [208, 208, 208], [77, 77, 77],
                [172, 65, 66], [126, 142, 80], [108, 153, 187], [229, 181, 103]
            ],
            "builtin": true,
            "selected": false,
            "current": false
        },
        {
            "id": "dracula",
            "name": "Dracula",
            "swatches": [
                [248, 248, 242], [40, 42, 54], [248, 248, 242], [68, 71, 90],
                [255, 85, 85], [80, 250, 123], [189, 147, 249], [241, 250, 140]
            ],
            "builtin": true,
            "selected": false,
            "current": false
        },
        {
            "id": "yshell-default",
            "name": "gTerm Default",
            "swatches": [
                [216, 222, 233], [5, 7, 11], [216, 222, 233], [38, 79, 120],
                [205, 49, 49], [13, 188, 121], [36, 114, 200], [229, 229, 16]
            ],
            "builtin": true,
            "selected": false,
            "current": true
        },
        {
            "id": "theme-12345678",
            "name": "Ocean",
            "swatches": [
                [216, 222, 233], [30, 36, 48], [136, 192, 208], [59, 66, 82],
                [191, 97, 106], [163, 190, 140], [129, 161, 193], [235, 203, 139]
            ],
            "builtin": false,
            "selected": true,
            "current": false
        }
    ]);
    open["theme_manager_selected_index"] = json!(3);
    open["theme_manager_default_name_text"] = json!("gTerm Default");
    open["theme_manager_selected_is_default"] = json!(false);
    open["theme_manager_builtin_count"] = json!(3);
    open["theme_manager_user_count"] = json!(1);
    // The Host serializes `yshell_terminal::TerminalFrame` including a
    // `surface_background` TerminalColor object; the wire ignores that field.
    open["theme_manager_preview"] = json!({
        "width": 738,
        "height": 126,
        "cell_width": 8,
        "cell_height": 16,
        "rgba": [12, 14, 20, 255, 255, 255, 255, 255],
        "surface_background": {"red": 12, "green": 14, "blue": 20}
    });
    open["theme_manager_preview_background"] = json!([30, 36, 48]);
    open["theme_manager_remove_confirm_visible"] = json!(true);
    open["theme_manager_remove_name_text"] = json!("Ocean");
    open["theme_manager_remove_reference_count"] = json!(2);
    open["theme_editor_open"] = json!(true);
    open["theme_editor_builtin"] = json!(false);
    open["theme_editor_id"] = json!("theme-12345678");
    open["theme_editor_name"] = json!("Ocean");
    open["theme_editor_foreground"] = json!("#d8dee9");
    open["theme_editor_background"] = json!("#1e2430");
    open["theme_editor_cursor"] = json!("#88c0d0");
    open["theme_editor_selection"] = json!("#3b4252");
    open["theme_editor_ansi"] = json!([
        "#1e2430", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0", "#e5e9f0",
        "#4c566a", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#8fbcbb", "#eceff4"
    ]);
    let state = ShellProjection::from_value(open.clone()).expect("populated theme manager decodes");

    assert!(state.theme_manager_visible);
    assert_eq!(
        state.theme_manager_rows,
        vec![
            ThemeManagerRowData {
                id: "afterglow".to_owned(),
                name: "Afterglow".to_owned(),
                swatches: vec![
                    [208, 208, 208],
                    [33, 33, 33],
                    [208, 208, 208],
                    [77, 77, 77],
                    [172, 65, 66],
                    [126, 142, 80],
                    [108, 153, 187],
                    [229, 181, 103],
                ],
                builtin: true,
                selected: false,
                current: false,
            },
            ThemeManagerRowData {
                id: "dracula".to_owned(),
                name: "Dracula".to_owned(),
                swatches: vec![
                    [248, 248, 242],
                    [40, 42, 54],
                    [248, 248, 242],
                    [68, 71, 90],
                    [255, 85, 85],
                    [80, 250, 123],
                    [189, 147, 249],
                    [241, 250, 140],
                ],
                builtin: true,
                selected: false,
                current: false,
            },
            ThemeManagerRowData {
                id: "yshell-default".to_owned(),
                name: "gTerm Default".to_owned(),
                swatches: vec![
                    [216, 222, 233],
                    [5, 7, 11],
                    [216, 222, 233],
                    [38, 79, 120],
                    [205, 49, 49],
                    [13, 188, 121],
                    [36, 114, 200],
                    [229, 229, 16],
                ],
                builtin: true,
                selected: false,
                current: true,
            },
            ThemeManagerRowData {
                id: "theme-12345678".to_owned(),
                name: "Ocean".to_owned(),
                swatches: vec![
                    [216, 222, 233],
                    [30, 36, 48],
                    [136, 192, 208],
                    [59, 66, 82],
                    [191, 97, 106],
                    [163, 190, 140],
                    [129, 161, 193],
                    [235, 203, 139],
                ],
                builtin: false,
                selected: true,
                current: false,
            },
        ]
    );
    assert_eq!(state.theme_manager_selected_index, 3);
    assert_eq!(state.theme_manager_default_name_text, "gTerm Default");
    assert!(!state.theme_manager_selected_is_default);
    assert_eq!(state.theme_manager_builtin_count, 3);
    assert_eq!(state.theme_manager_user_count, 1);
    assert_eq!(
        state.theme_manager_preview,
        Some(ThemePreviewFrame {
            width: 738,
            height: 126,
            cell_width: 8,
            cell_height: 16,
            rgba: vec![12, 14, 20, 255, 255, 255, 255, 255],
        })
    );
    assert_eq!(state.theme_manager_preview_background, [30, 36, 48]);
    assert!(state.theme_manager_remove_confirm_visible);
    assert_eq!(state.theme_manager_remove_name_text, "Ocean");
    assert_eq!(state.theme_manager_remove_reference_count, 2);
    assert!(state.theme_editor_open);
    assert!(!state.theme_editor_builtin);
    assert_eq!(state.theme_editor_id, "theme-12345678");
    assert_eq!(state.theme_editor_name, "Ocean");
    assert_eq!(state.theme_editor_foreground, "#d8dee9");
    assert_eq!(state.theme_editor_background, "#1e2430");
    assert_eq!(state.theme_editor_cursor, "#88c0d0");
    assert_eq!(state.theme_editor_selection, "#3b4252");
    assert_eq!(state.theme_editor_ansi.len(), 16);
    assert_eq!(state.theme_editor_ansi[0], "#1e2430");
    assert_eq!(state.theme_editor_ansi[1], "#bf616a");
    assert_eq!(state.theme_editor_ansi[15], "#eceff4");

    // Round-trip: every new key serializes under its exact Host name and
    // decodes back to the identical projection. `surface_background` is the one
    // deliberate wire omission: it is ignored on decode and never emitted, so
    // even input that carried it round-trips to the same wire projection.
    let round_trip = serde_json::to_value(&state).expect("theme projection serializes");
    for key in [
        "theme_manager_visible",
        "theme_manager_rows",
        "theme_manager_selected_index",
        "theme_manager_default_name_text",
        "theme_manager_selected_is_default",
        "theme_manager_builtin_count",
        "theme_manager_user_count",
        "theme_manager_preview",
        "theme_manager_preview_background",
        "theme_manager_remove_confirm_visible",
        "theme_manager_remove_name_text",
        "theme_manager_remove_reference_count",
        "theme_editor_open",
        "theme_editor_builtin",
        "theme_editor_id",
        "theme_editor_name",
        "theme_editor_foreground",
        "theme_editor_background",
        "theme_editor_cursor",
        "theme_editor_selection",
        "theme_editor_ansi",
    ] {
        assert!(
            round_trip.get(key).is_some(),
            "theme field missing from wire JSON: {key}"
        );
    }
    assert_eq!(round_trip["theme_manager_visible"], json!(true));
    assert_eq!(
        round_trip["theme_manager_rows"], open["theme_manager_rows"],
        "ThemeManagerRowData serializes with the exact Host field names/types"
    );
    assert_eq!(round_trip["theme_manager_selected_index"], json!(3));
    assert_eq!(
        round_trip["theme_manager_default_name_text"],
        json!("gTerm Default")
    );
    assert_eq!(
        round_trip["theme_manager_selected_is_default"],
        json!(false)
    );
    assert_eq!(round_trip["theme_manager_builtin_count"], json!(3));
    assert_eq!(round_trip["theme_manager_user_count"], json!(1));
    assert_eq!(round_trip["theme_manager_preview"]["width"], json!(738));
    assert_eq!(round_trip["theme_manager_preview"]["height"], json!(126));
    assert_eq!(round_trip["theme_manager_preview"]["cell_width"], json!(8));
    assert_eq!(
        round_trip["theme_manager_preview"]["cell_height"],
        json!(16)
    );
    assert_eq!(
        round_trip["theme_manager_preview"]["rgba"],
        json!("DA4U//////8=")
    );
    assert!(
        round_trip["theme_manager_preview"]["rgba"].is_string(),
        "rgba must re-serialize as a compact base64 string"
    );
    assert!(
        round_trip["theme_manager_preview"]
            .get("surface_background")
            .is_none(),
        "surface_background is intentionally not part of the wire ThemePreviewFrame"
    );
    assert_eq!(
        round_trip["theme_manager_preview_background"],
        json!([30, 36, 48])
    );
    assert_eq!(round_trip["theme_manager_remove_name_text"], json!("Ocean"));
    assert_eq!(round_trip["theme_manager_remove_reference_count"], json!(2));
    assert_eq!(round_trip["theme_editor_open"], json!(true));
    assert_eq!(round_trip["theme_editor_builtin"], json!(false));
    assert_eq!(round_trip["theme_editor_id"], json!("theme-12345678"));
    assert_eq!(round_trip["theme_editor_name"], json!("Ocean"));
    assert_eq!(round_trip["theme_editor_foreground"], json!("#d8dee9"));
    assert_eq!(round_trip["theme_editor_background"], json!("#1e2430"));
    assert_eq!(round_trip["theme_editor_cursor"], json!("#88c0d0"));
    assert_eq!(round_trip["theme_editor_selection"], json!("#3b4252"));
    assert_eq!(round_trip["theme_editor_ansi"][0], json!("#1e2430"));
    assert_eq!(round_trip["theme_editor_ansi"][15], json!("#eceff4"));
    assert_eq!(
        ShellProjection::from_value(round_trip).expect("theme projection round-trips"),
        state
    );

    // --- Closed Theme Manager + closed editor: preview is null -> None and
    // every editor draft field falls back to "" / empty while preview
    // background is still projected. ----------------------------------------
    let mut closed = sample_projection();
    closed["theme_manager_visible"] = json!(false);
    closed["theme_manager_preview"] = Value::Null;
    closed["theme_manager_preview_background"] = json!([5, 7, 11]);
    closed["theme_editor_open"] = json!(false);
    closed["theme_editor_builtin"] = json!(false);
    closed["theme_editor_id"] = json!("");
    closed["theme_editor_name"] = json!("");
    closed["theme_editor_foreground"] = json!("");
    closed["theme_editor_background"] = json!("");
    closed["theme_editor_cursor"] = json!("");
    closed["theme_editor_selection"] = json!("");
    closed["theme_editor_ansi"] = json!([]);
    let closed_state = ShellProjection::from_value(closed).expect("closed theme manager decodes");
    assert!(!closed_state.theme_manager_visible);
    assert_eq!(closed_state.theme_manager_preview, None);
    assert_eq!(closed_state.theme_manager_preview_background, [5, 7, 11]);
    assert!(!closed_state.theme_editor_open);
    assert!(!closed_state.theme_editor_builtin);
    assert_eq!(closed_state.theme_editor_id, "");
    assert_eq!(closed_state.theme_editor_name, "");
    assert_eq!(closed_state.theme_editor_foreground, "");
    assert_eq!(closed_state.theme_editor_background, "");
    assert_eq!(closed_state.theme_editor_cursor, "");
    assert_eq!(closed_state.theme_editor_selection, "");
    assert!(closed_state.theme_editor_ansi.is_empty());

    // --- Editing a built-in (immutable until cloned): builtin = true with the
    // shipped Dracula values prefilled; remove confirmation defaults. ---------
    let mut builtin = sample_projection();
    builtin["theme_editor_open"] = json!(true);
    builtin["theme_editor_builtin"] = json!(true);
    builtin["theme_editor_id"] = json!("dracula");
    builtin["theme_editor_name"] = json!("Dracula");
    builtin["theme_editor_foreground"] = json!("#f8f8f2");
    builtin["theme_editor_background"] = json!("#282a36");
    builtin["theme_editor_cursor"] = json!("#f8f8f2");
    builtin["theme_editor_selection"] = json!("#44475a");
    builtin["theme_editor_ansi"] = json!([
        "#21222c", "#ff5555", "#50fa7b", "#f1fa8c", "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2",
        "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5", "#d6acff", "#ff92df", "#a4ffff", "#ffffff"
    ]);
    builtin["theme_manager_remove_confirm_visible"] = json!(false);
    builtin["theme_manager_remove_name_text"] = json!("");
    builtin["theme_manager_remove_reference_count"] = json!(0);
    let builtin_state =
        ShellProjection::from_value(builtin).expect("built-in theme editor decodes");
    assert!(builtin_state.theme_editor_open);
    assert!(builtin_state.theme_editor_builtin);
    assert_eq!(builtin_state.theme_editor_id, "dracula");
    assert_eq!(builtin_state.theme_editor_name, "Dracula");
    assert_eq!(builtin_state.theme_editor_foreground, "#f8f8f2");
    assert_eq!(builtin_state.theme_editor_background, "#282a36");
    assert_eq!(builtin_state.theme_editor_ansi.len(), 16);
    assert_eq!(builtin_state.theme_editor_ansi[1], "#ff5555");
    assert!(!builtin_state.theme_manager_remove_confirm_visible);
    assert_eq!(builtin_state.theme_manager_remove_name_text, "");
    assert_eq!(builtin_state.theme_manager_remove_reference_count, 0);

    // --- Full-size preview frame: the Theme Manager live preview area is
    // 746 x 118 logical px, so a real frame's RGBA buffer is ~352 KiB
    // (746 * 118 * 4 bytes). It decodes as a plain Vec<u8>, with the Host's
    // unknown surface_background object ignored and no size cap. ------------
    let full_len = 746usize * 118 * 4;
    let mut rgba = vec![0u8; full_len];
    rgba[0] = 0x12;
    rgba[full_len - 1] = 0xef;
    let mut full = sample_projection();
    full["theme_manager_visible"] = json!(true);
    full["theme_manager_preview"] = json!({
        "width": 746,
        "height": 118,
        "cell_width": 8,
        "cell_height": 16,
        "rgba": rgba,
        "surface_background": {"red": 30, "green": 36, "blue": 48}
    });
    let full_state = ShellProjection::from_value(full).expect("full-size preview frame decodes");
    let frame = full_state
        .theme_manager_preview
        .expect("preview frame is present");
    assert_eq!(frame.width, 746);
    assert_eq!(frame.height, 118);
    assert_eq!(frame.cell_width, 8);
    assert_eq!(frame.cell_height, 16);
    assert_eq!(frame.rgba.len(), full_len);
    assert_eq!(frame.rgba[0], 0x12);
    assert_eq!(frame.rgba[full_len - 1], 0xef);
}

#[test]
fn phase_14_projection_groups_default_and_minimal_rows_decode() {
    let absent = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(absent, ShellProjection::default());
    // Proxies group defaults.
    assert!(!absent.proxies_modal_visible);
    assert!(!absent.proxies_editor_visible);
    assert_eq!(absent.proxies_editor_error_text, "");
    assert_eq!(absent.proxies_editor_session_seq, 0);
    assert!(absent.proxies_rows.is_empty());
    assert_eq!(absent.proxies_selected_index, 0);
    assert_eq!(absent.proxies_summary_text, "");
    assert_eq!(absent.proxies_status_text, "");
    assert_eq!(absent.proxies_status_kind_text, "");
    assert_eq!(absent.proxies_status_param_1_text, "");
    assert_eq!(absent.proxies_status_param_2_text, "");
    assert_eq!(absent.proxies_test_result_text, "");
    assert!(!absent.proxies_remove_confirm_visible);
    assert!(!absent.proxies_remove_blocked);
    assert_eq!(absent.proxies_referencing_text, "");
    assert!(!absent.proxies_editor_is_new);
    assert_eq!(absent.proxies_editor_id_text, "");
    assert_eq!(absent.proxies_editor_name_text, "");
    assert_eq!(absent.proxies_editor_protocol_index, 0);
    assert_eq!(absent.proxies_editor_host_text, "");
    assert_eq!(absent.proxies_editor_port_text, "");
    assert_eq!(absent.proxies_editor_username_text, "");
    assert_eq!(absent.proxies_editor_password_text, "");
    assert!(!absent.proxies_editor_dns_by_proxy);
    assert!(!absent.proxies_editor_password_stored);
    assert!(!absent.proxies_editor_save_enabled);
    assert!(!absent.proxies_test_in_flight);
    // Terminal Styles group defaults.
    assert!(!absent.theme_manager_visible);
    assert!(absent.theme_manager_rows.is_empty());
    assert_eq!(absent.theme_manager_selected_index, 0);
    assert_eq!(absent.theme_manager_default_name_text, "");
    assert!(!absent.theme_manager_selected_is_default);
    assert_eq!(absent.theme_manager_builtin_count, 0);
    assert_eq!(absent.theme_manager_user_count, 0);
    assert_eq!(absent.theme_manager_preview, None);
    assert_eq!(absent.theme_manager_preview_background, [0, 0, 0]);
    assert!(!absent.theme_manager_remove_confirm_visible);
    assert_eq!(absent.theme_manager_remove_name_text, "");
    assert_eq!(absent.theme_manager_remove_reference_count, 0);
    assert!(!absent.theme_editor_open);
    assert!(!absent.theme_editor_builtin);
    assert_eq!(absent.theme_editor_id, "");
    assert_eq!(absent.theme_editor_name, "");
    assert_eq!(absent.theme_editor_foreground, "");
    assert_eq!(absent.theme_editor_background, "");
    assert_eq!(absent.theme_editor_cursor, "");
    assert_eq!(absent.theme_editor_selection, "");
    assert!(absent.theme_editor_ansi.is_empty());

    // Minimal rows (`{}`) default every ProxyRowData / ThemeManagerRowData
    // field; an empty preview object is Some(default frame); unknown top-level,
    // row and Host-only frame fields are ignored; unrelated slices stay empty.
    let minimal = ShellProjection::from_value(json!({
        "proxies_modal_visible": true,
        "proxies_rows": [{}],
        "proxies_future_field": {"nested": true},
        "theme_manager_rows": [{"swatches": [], "future_row_field": [1, 2]}],
        "theme_manager_preview": {"future_frame_field": "ignored"},
        "theme_editor_ansi": [],
        "theme_future_field": "ignored"
    }))
    .expect("minimal phase-14 rows decode with unknown fields ignored");
    assert!(minimal.proxies_modal_visible);
    assert_eq!(minimal.proxies_rows, vec![ProxyRowData::default()]);
    assert_eq!(
        minimal.theme_manager_rows,
        vec![ThemeManagerRowData::default()]
    );
    assert_eq!(
        minimal.theme_manager_preview,
        Some(ThemePreviewFrame::default())
    );
    assert!(minimal.theme_editor_ansi.is_empty());
    assert!(!minimal.theme_editor_open);
    assert!(!minimal.theme_manager_visible);
    assert!(minimal.host_keys_groups.is_empty());
    assert!(minimal.editor_proxy_options.is_empty());

    // A partial preview frame keeps missing metrics at 0 / rgba empty; a
    // partial row keeps every non-mentioned field at its default.
    let partial = ShellProjection::from_value(json!({
        "theme_manager_preview": {"width": 32, "rgba": [1, 2, 3, 4]},
        "theme_manager_preview_background": [12, 14, 20],
        "proxies_rows": [{"id": "proxy-12345678", "selected": true}],
        "theme_manager_rows": [{
            "id": "dracula",
            "name": "Dracula",
            "swatches": [[248, 248, 242]]
        }]
    }))
    .expect("partial phase-14 rows and preview decode");
    assert_eq!(
        partial.theme_manager_preview,
        Some(ThemePreviewFrame {
            width: 32,
            height: 0,
            cell_width: 0,
            cell_height: 0,
            rgba: vec![1, 2, 3, 4],
        })
    );
    assert_eq!(partial.theme_manager_preview_background, [12, 14, 20]);
    assert_eq!(
        partial.proxies_rows,
        vec![ProxyRowData {
            id: "proxy-12345678".to_owned(),
            selected: true,
            ..ProxyRowData::default()
        }]
    );
    assert_eq!(
        partial.theme_manager_rows,
        vec![ThemeManagerRowData {
            id: "dracula".to_owned(),
            name: "Dracula".to_owned(),
            swatches: vec![[248, 248, 242]],
            ..ThemeManagerRowData::default()
        }]
    );

    // Explicit `null` preview clears the Option; rows still default field by
    // field.
    let explicit_null = ShellProjection::from_value(json!({
        "theme_manager_preview": null,
        "theme_manager_rows": [{}],
        "proxies_rows": [{}]
    }))
    .expect("null preview with minimal rows decodes");
    assert_eq!(explicit_null.theme_manager_preview, None);
    assert_eq!(
        explicit_null.theme_manager_rows,
        vec![ThemeManagerRowData::default()]
    );
    assert_eq!(explicit_null.proxies_rows, vec![ProxyRowData::default()]);

    let minimal_json = serde_json::to_value(&minimal).expect("minimal projection serializes");
    assert!(minimal_json.get("proxies_future_field").is_none());
    assert!(minimal_json.get("theme_future_field").is_none());
    assert!(minimal_json["proxies_rows"][0]
        .get("future_row_field")
        .is_none());
    assert!(minimal_json["theme_manager_rows"][0]
        .get("future_row_field")
        .is_none());
    assert!(minimal_json["theme_manager_preview"]
        .get("future_frame_field")
        .is_none());
    assert_eq!(
        ShellProjection::from_value(minimal_json).expect("minimal projection round-trips"),
        minimal
    );
}

/// Phase 13: Known Hosts manager (`host_keys_*`, with `HostKeyGroupData` /
/// `HostKeyEntryData` rows) and Add / Edit / Import / Export sub-dialog fields
/// (`hosts_*`), copied 1:1 from Host `AppProjection`
/// (`crates/yshell-app/src/runtime/projection.rs`) and `runtime/auth.rs`.
///
/// Facts encoded here mirror the Host:
/// - `host_keys_groups` is grouped by `(host, port)` (a BTreeMap key), so the
///   same host can appear in several groups and a group may carry zero entries.
/// - `host_keys_selected_group` / `host_keys_selected_entry` are `-1` when
///   nothing is selected; an absent wire field defaults to `0` (same convention
///   as `terminal_find_across_selected_index`).
/// - `host_keys_key_count` counts saved *entries* (sum of all group entry
///   lengths), not groups.
/// - `key_line` in `HostKeyEntryData` is currently always empty on the Host.
/// - The Import dialog's visibility reuses `host_keys_import_visible`; there is
///   no `hosts_import_visible` field. `hosts_import_path_text` /
///   `hosts_import_error_text` are separate fields, and `host_keys_import_text`
///   is the paste-text input.
/// - `hosts_add_edit_mode` is Host-derived (`hosts_add_edit_target.is_some()`),
///   true when the Add dialog is prefilled from an existing entry.
#[test]
fn known_hosts_manager_fields_decode_real_shapes() {
    // --- Absent from a minimal projection: false / 0 / "" / no groups. -----
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(idle, ShellProjection::default());
    assert!(!idle.host_keys_modal_visible);
    assert!(idle.host_keys_groups.is_empty());
    assert_eq!(idle.host_keys_selected_group, 0);
    assert_eq!(idle.host_keys_selected_entry, 0);
    assert_eq!(idle.host_keys_key_count, 0);
    assert_eq!(idle.host_keys_details_text, "");
    assert_eq!(idle.host_keys_detail_host_text, "");
    assert_eq!(idle.host_keys_detail_port_text, "");
    assert_eq!(idle.host_keys_detail_algorithm_text, "");
    assert_eq!(idle.host_keys_detail_fingerprint_text, "");
    assert_eq!(idle.host_keys_detail_path_text, "");
    assert_eq!(idle.host_keys_path_text, "");
    assert_eq!(idle.host_keys_status_text, "");
    assert_eq!(idle.host_keys_status_kind_text, "");
    assert_eq!(idle.host_keys_status_param_1_text, "");
    assert_eq!(idle.host_keys_status_param_2_text, "");
    assert!(!idle.host_keys_import_visible);
    assert_eq!(idle.host_keys_import_text, "");
    assert!(!idle.hosts_add_visible);
    assert_eq!(idle.hosts_add_text, "");
    assert_eq!(idle.hosts_add_error_text, "");
    assert!(!idle.hosts_add_edit_mode);
    assert_eq!(idle.hosts_import_path_text, "");
    assert_eq!(idle.hosts_import_error_text, "");
    assert!(!idle.hosts_export_visible);
    assert_eq!(idle.hosts_export_path_text, "");
    assert_eq!(idle.hosts_export_error_text, "");

    // A realistic baseline fixture that does not carry the new keys keeps the
    // same defaults (they are simply absent from the Host Idle projection).
    let baseline = ShellProjection::from_value(sample_projection()).expect("sample decodes");
    assert!(!baseline.host_keys_modal_visible);
    assert!(baseline.host_keys_groups.is_empty());
    assert_eq!(baseline.host_keys_selected_group, 0);
    assert_eq!(baseline.host_keys_selected_entry, 0);
    assert_eq!(baseline.host_keys_key_count, 0);
    assert_eq!(baseline.host_keys_path_text, "");
    assert_eq!(baseline.host_keys_import_text, "");
    assert!(!baseline.host_keys_import_visible);
    assert!(!baseline.hosts_add_visible);
    assert!(!baseline.hosts_add_edit_mode);
    assert!(!baseline.hosts_export_visible);
    assert_eq!(baseline.hosts_import_path_text, "");
    assert_eq!(baseline.hosts_export_path_text, "");

    // --- Populated Known Hosts manager: 3 groups, 3 entries. --------------
    let mut open = sample_projection();
    open["host_keys_modal_visible"] = json!(true);
    open["host_keys_groups"] = json!([
        {
            "host": "web-01.example.test",
            "port": 22,
            "entries": [
                {
                    "algorithm": "ecdsa-sha2-nistp256",
                    "fingerprint": "SHA256:abc",
                    "key_line": ""
                },
                {
                    "algorithm": "ssh-ed25519",
                    "fingerprint": "SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA",
                    "key_line": ""
                }
            ]
        },
        {
            "host": "web-01.example.test",
            "port": 2222,
            "entries": [
                {
                    "algorithm": "ssh-rsa",
                    "fingerprint": "SHA256:def",
                    "key_line": ""
                }
            ]
        },
        {
            "host": "db.example.test",
            "port": 22,
            "entries": []
        }
    ]);
    open["host_keys_selected_group"] = json!(1);
    open["host_keys_selected_entry"] = json!(0);
    open["host_keys_key_count"] = json!(3);
    open["host_keys_details_text"] =
        json!("Host: web-01.example.test\nPort: 2222\nAlgorithm: ssh-rsa\nFingerprint: SHA256:def");
    open["host_keys_detail_host_text"] = json!("web-01.example.test");
    open["host_keys_detail_port_text"] = json!("2222");
    open["host_keys_detail_algorithm_text"] = json!("ssh-rsa");
    open["host_keys_detail_fingerprint_text"] = json!("SHA256:def");
    open["host_keys_detail_path_text"] = json!("C:\\Users\\me\\.yshell\\known_hosts.toml");
    open["host_keys_path_text"] = json!("C:\\Users\\me\\.yshell\\known_hosts.toml");
    open["host_keys_status_text"] = json!("Imported 3 host keys.");
    open["host_keys_status_kind_text"] = json!("host-keys-imported");
    open["host_keys_status_param_1_text"] = json!("3");
    open["host_keys_status_param_2_text"] = json!("");
    open["host_keys_import_visible"] = json!(false);
    open["host_keys_import_text"] = json!("");
    open["hosts_add_visible"] = json!(false);
    open["hosts_add_text"] = json!("");
    open["hosts_add_error_text"] = json!("");
    open["hosts_add_edit_mode"] = json!(false);
    open["hosts_import_path_text"] = json!("");
    open["hosts_import_error_text"] = json!("");
    open["hosts_export_visible"] = json!(false);
    open["hosts_export_path_text"] = json!("");
    open["hosts_export_error_text"] = json!("");
    let state = ShellProjection::from_value(open.clone()).expect("known hosts manager decodes");

    assert!(state.host_keys_modal_visible);
    assert_eq!(state.host_keys_key_count, 3);
    assert_eq!(state.host_keys_selected_group, 1);
    assert_eq!(state.host_keys_selected_entry, 0);
    assert_eq!(
        state.host_keys_groups,
        vec![
            HostKeyGroupData {
                host: "web-01.example.test".to_owned(),
                port: 22,
                entries: vec![
                    HostKeyEntryData {
                        algorithm: "ecdsa-sha2-nistp256".to_owned(),
                        fingerprint: "SHA256:abc".to_owned(),
                        key_line: String::new(),
                    },
                    HostKeyEntryData {
                        algorithm: "ssh-ed25519".to_owned(),
                        fingerprint: "SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA"
                            .to_owned(),
                        key_line: String::new(),
                    },
                ],
            },
            HostKeyGroupData {
                host: "web-01.example.test".to_owned(),
                port: 2222,
                entries: vec![HostKeyEntryData {
                    algorithm: "ssh-rsa".to_owned(),
                    fingerprint: "SHA256:def".to_owned(),
                    key_line: String::new(),
                }],
            },
            HostKeyGroupData {
                host: "db.example.test".to_owned(),
                port: 22,
                entries: Vec::new(),
            },
        ]
    );
    assert_eq!(
        state.host_keys_details_text,
        "Host: web-01.example.test\nPort: 2222\nAlgorithm: ssh-rsa\nFingerprint: SHA256:def"
    );
    assert_eq!(state.host_keys_detail_host_text, "web-01.example.test");
    assert_eq!(state.host_keys_detail_port_text, "2222");
    assert_eq!(state.host_keys_detail_algorithm_text, "ssh-rsa");
    assert_eq!(state.host_keys_detail_fingerprint_text, "SHA256:def");
    assert_eq!(
        state.host_keys_detail_path_text,
        "C:\\Users\\me\\.yshell\\known_hosts.toml"
    );
    assert_eq!(
        state.host_keys_path_text,
        "C:\\Users\\me\\.yshell\\known_hosts.toml"
    );
    assert_eq!(state.host_keys_status_text, "Imported 3 host keys.");
    assert_eq!(state.host_keys_status_kind_text, "host-keys-imported");
    assert_eq!(state.host_keys_status_param_1_text, "3");
    assert_eq!(state.host_keys_status_param_2_text, "");
    assert!(!state.host_keys_import_visible);
    assert_eq!(state.host_keys_import_text, "");
    assert!(!state.hosts_add_visible);
    assert_eq!(state.hosts_add_text, "");
    assert_eq!(state.hosts_add_error_text, "");
    assert!(!state.hosts_add_edit_mode);
    assert_eq!(state.hosts_import_path_text, "");
    assert_eq!(state.hosts_import_error_text, "");
    assert!(!state.hosts_export_visible);
    assert_eq!(state.hosts_export_path_text, "");
    assert_eq!(state.hosts_export_error_text, "");

    // Round-trip: every new key serializes under its exact Host name and
    // decodes back to the identical projection.
    let round_trip = serde_json::to_value(&state).expect("known hosts projection serializes");
    assert_eq!(round_trip["host_keys_modal_visible"], json!(true));
    assert_eq!(
        round_trip["host_keys_groups"][0]["host"],
        json!("web-01.example.test")
    );
    assert_eq!(round_trip["host_keys_groups"][0]["port"], json!(22));
    assert_eq!(
        round_trip["host_keys_groups"][0]["entries"][0]["algorithm"],
        json!("ecdsa-sha2-nistp256")
    );
    assert_eq!(
        round_trip["host_keys_groups"][0]["entries"][0]["fingerprint"],
        json!("SHA256:abc")
    );
    assert_eq!(
        round_trip["host_keys_groups"][0]["entries"][0]["key_line"],
        json!("")
    );
    assert_eq!(round_trip["host_keys_groups"][2]["entries"], json!([]));
    assert_eq!(round_trip["host_keys_selected_group"], json!(1));
    assert_eq!(round_trip["host_keys_selected_entry"], json!(0));
    assert_eq!(round_trip["host_keys_key_count"], json!(3));
    assert_eq!(round_trip["host_keys_detail_port_text"], json!("2222"));
    assert_eq!(
        round_trip["host_keys_status_kind_text"],
        json!("host-keys-imported")
    );
    assert_eq!(
        ShellProjection::from_value(round_trip).expect("known hosts projection round-trips"),
        state
    );

    // --- Empty manager: no saved keys, Host projects -1 selections + 0. ---
    let mut empty = sample_projection();
    empty["host_keys_modal_visible"] = json!(true);
    empty["host_keys_groups"] = json!([]);
    empty["host_keys_selected_group"] = json!(-1);
    empty["host_keys_selected_entry"] = json!(-1);
    empty["host_keys_key_count"] = json!(0);
    empty["host_keys_details_text"] = json!(
        "Host keys path: C:\\Users\\me\\.yshell\\known_hosts.toml\nTemporary trust entries are not persisted here."
    );
    empty["host_keys_detail_path_text"] = json!("C:\\Users\\me\\.yshell\\known_hosts.toml");
    empty["host_keys_path_text"] = json!("C:\\Users\\me\\.yshell\\known_hosts.toml");
    let empty_state =
        ShellProjection::from_value(empty).expect("empty known hosts manager decodes");
    assert!(empty_state.host_keys_modal_visible);
    assert!(empty_state.host_keys_groups.is_empty());
    assert_eq!(empty_state.host_keys_selected_group, -1);
    assert_eq!(empty_state.host_keys_selected_entry, -1);
    assert_eq!(empty_state.host_keys_key_count, 0);
    assert_eq!(empty_state.host_keys_detail_host_text, "");
    assert_eq!(empty_state.host_keys_detail_port_text, "");
    assert_eq!(empty_state.host_keys_detail_algorithm_text, "");
    assert_eq!(empty_state.host_keys_detail_fingerprint_text, "");
    assert_eq!(
        empty_state.host_keys_detail_path_text,
        "C:\\Users\\me\\.yshell\\known_hosts.toml"
    );

    // --- Add dialog (new entry): visible, empty text, no edit mode. -------
    let mut add = sample_projection();
    add["host_keys_modal_visible"] = json!(true);
    add["hosts_add_visible"] = json!(true);
    add["hosts_add_text"] = json!("");
    add["hosts_add_error_text"] = json!("");
    add["hosts_add_edit_mode"] = json!(false);
    add["host_keys_status_kind_text"] = json!("host-keys-add-opened");
    add["host_keys_status_text"] =
        json!("Paste a `host:port` entry with an OpenSSH public key or a SHA256 fingerprint.");
    let add_state = ShellProjection::from_value(add).expect("add dialog decodes");
    assert!(add_state.hosts_add_visible);
    assert_eq!(add_state.hosts_add_text, "");
    assert_eq!(add_state.hosts_add_error_text, "");
    assert!(!add_state.hosts_add_edit_mode);
    assert_eq!(add_state.host_keys_status_kind_text, "host-keys-add-opened");
    assert!(add_state.host_keys_modal_visible);

    // --- Add dialog (edit existing entry): prefilled text + edit_mode +
    // validation error shape. ----------------------------------------------
    let mut edit = sample_projection();
    edit["host_keys_modal_visible"] = json!(true);
    edit["hosts_add_visible"] = json!(true);
    edit["hosts_add_edit_mode"] = json!(true);
    edit["hosts_add_text"] = json!(
        "web-01.example.test:22 ssh-ed25519 SHA256:HwKtzq78MLi+9cFo8PGPuqlZlxIMOrUmIS+4GVzRqVA"
    );
    edit["hosts_add_error_text"] =
        json!("Enter `host:port` followed by an OpenSSH public key or a SHA256 fingerprint.");
    edit["host_keys_status_kind_text"] = json!("host-keys-edit-opened");
    edit["host_keys_status_text"] = json!("Editing the saved host key for web-01.example.test:22.");
    edit["host_keys_status_param_1_text"] = json!("web-01.example.test:22");
    let edit_state = ShellProjection::from_value(edit).expect("edit dialog decodes");
    assert!(edit_state.hosts_add_visible);
    assert!(edit_state.hosts_add_edit_mode);
    assert!(edit_state
        .hosts_add_text
        .starts_with("web-01.example.test:22 ssh-ed25519 "));
    assert!(edit_state
        .hosts_add_error_text
        .starts_with("Enter `host:port` followed by"));
    assert_eq!(
        edit_state.host_keys_status_kind_text,
        "host-keys-edit-opened"
    );
    assert_eq!(
        edit_state.host_keys_status_param_1_text,
        "web-01.example.test:22"
    );

    // --- Import dialog: visibility via host_keys_import_visible; path, error
    // and paste text. -------------------------------------------------------
    let mut import = sample_projection();
    import["host_keys_modal_visible"] = json!(true);
    import["host_keys_import_visible"] = json!(true);
    import["host_keys_import_text"] =
        json!("web-01.example.test:22 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample\n");
    import["hosts_import_path_text"] = json!("C:\\Users\\me\\Downloads\\known_hosts");
    import["hosts_import_error_text"] = json!("Import failed: permission denied");
    import["hosts_add_visible"] = json!(false);
    import["hosts_export_visible"] = json!(false);
    let import_state = ShellProjection::from_value(import).expect("import dialog decodes");
    assert!(import_state.host_keys_import_visible);
    assert_eq!(
        import_state.host_keys_import_text,
        "web-01.example.test:22 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample\n"
    );
    assert_eq!(
        import_state.hosts_import_path_text,
        "C:\\Users\\me\\Downloads\\known_hosts"
    );
    assert_eq!(
        import_state.hosts_import_error_text,
        "Import failed: permission denied"
    );
    assert!(!import_state.hosts_add_visible);
    assert!(!import_state.hosts_export_visible);
    // Closed import dialog clears path/error on the Host, and visibility
    // returns to false while the paste text is left untouched only if the
    // Host sent it; an absent paste text decodes as "".
    let mut import_closed = sample_projection();
    import_closed["hosts_import_path_text"] = json!("");
    import_closed["hosts_import_error_text"] = json!("");
    let import_closed_state =
        ShellProjection::from_value(import_closed).expect("closed import dialog decodes");
    assert!(!import_closed_state.host_keys_import_visible);
    assert_eq!(import_closed_state.hosts_import_path_text, "");
    assert_eq!(import_closed_state.hosts_import_error_text, "");

    // --- Export dialog: visible + path + error. -----------------------------
    let mut export = sample_projection();
    export["host_keys_modal_visible"] = json!(true);
    export["hosts_export_visible"] = json!(true);
    export["hosts_export_path_text"] = json!("C:\\Users\\me\\Documents\\known_hosts_export.txt");
    export["hosts_export_error_text"] = json!("Export failed: target directory does not exist");
    let export_state = ShellProjection::from_value(export).expect("export dialog decodes");
    assert!(export_state.hosts_export_visible);
    assert_eq!(
        export_state.hosts_export_path_text,
        "C:\\Users\\me\\Documents\\known_hosts_export.txt"
    );
    assert_eq!(
        export_state.hosts_export_error_text,
        "Export failed: target directory does not exist"
    );
    assert!(!export_state.hosts_add_visible);
    assert!(!export_state.host_keys_import_visible);

    // --- Minimal rows / unknown fields: `{}` group and entry default every
    // field; unknown top-level, group and entry fields are ignored; a group
    // missing `port` defaults to 0 / missing `entries` to []. ---------------
    let minimal = ShellProjection::from_value(json!({
        "host_keys_modal_visible": true,
        "host_keys_groups": [
            {},
            {
                "host": "web-01.example.test",
                "entries": [{}],
                "future_group_field": [1, 2, 3]
            }
        ],
        "host_keys_future_field": "ignored",
        "hosts_add_future_field": {"nested": true}
    }))
    .expect("minimal known hosts rows decode with unknown fields ignored");
    assert!(minimal.host_keys_modal_visible);
    assert_eq!(
        minimal.host_keys_groups,
        vec![
            HostKeyGroupData::default(),
            HostKeyGroupData {
                host: "web-01.example.test".to_owned(),
                port: 0,
                entries: vec![HostKeyEntryData::default()],
            },
        ]
    );
    assert_eq!(minimal.host_keys_selected_group, 0);
    assert_eq!(minimal.host_keys_selected_entry, 0);
    assert_eq!(minimal.host_keys_key_count, 0);
    assert!(!minimal.hosts_add_visible);
    assert_eq!(minimal.hosts_add_text, "");
    assert_eq!(minimal.hosts_export_error_text, "");

    let minimal_json = serde_json::to_value(&minimal).expect("minimal known hosts serializes");
    assert!(minimal_json.get("host_keys_future_field").is_none());
    assert!(minimal_json.get("hosts_add_future_field").is_none());
    assert!(minimal_json["host_keys_groups"][1]
        .get("future_group_field")
        .is_none());
    assert_eq!(
        ShellProjection::from_value(minimal_json).expect("minimal known hosts round-trips"),
        minimal
    );

    // --- u16 port domain: 0 and 65535 are valid wire values; the group keeps
    // the exact port (the Host uses u16 for KnownHostEntry.port). -----------
    let bounds = ShellProjection::from_value(json!({
        "host_keys_groups": [
            {"host": "a.test", "port": 0, "entries": []},
            {"host": "b.test", "port": 65535, "entries": []}
        ]
    }))
    .expect("u16 port bounds decode");
    assert_eq!(bounds.host_keys_groups[0].port, 0);
    assert_eq!(bounds.host_keys_groups[1].port, 65535);
}

/// Host Session Editor advanced wave-2-B fields
/// (`crates/yshell-app/src/runtime/projection.rs` L2063-2247; row structs in
/// `runtime/editor.rs`, `runtime/proxies.rs`, `runtime/theme.rs`): auth test,
/// managed/legacy proxy picker, Inherit sources + parent summaries, login
/// steps + step dialog, tunnel summary/list + tunnel dialog, tri-state
/// appearance/terminal rows, icon/notes and the scheme/proxy dropdown models.
#[test]
fn editor_advanced_fields_decode_real_shapes() {
    let round_trip = |state: &ShellProjection| {
        let json = serde_json::to_value(state).expect("advanced editor state serializes");
        assert_eq!(
            ShellProjection::from_value(json).expect("advanced editor state round-trips"),
            *state
        );
    };

    // ---- Closed/empty editor: the values the Host still projects. ----------
    let mut idle = sample_projection();
    idle["editor_auth_test_kind_text"] = json!("hint");
    idle["editor_auth_test_host_text"] = json!("");
    idle["editor_auth_test_backend_text"] = json!("");
    idle["editor_auth_test_startup_text"] = json!("");
    idle["editor_auth_test_error_text"] = json!("");
    idle["editor_proxy_mode_text"] = json!("none");
    idle["editor_proxy_options"] = json!([]);
    idle["editor_selected_proxy_index"] = json!(-1);
    idle["editor_proxy_selected_detail_text"] = json!("");
    idle["editor_proxy_legacy_text"] = json!("");
    idle["editor_proxy_selected_missing"] = json!(false);
    idle["editor_tunnel_summary_kind_text"] = json!("none");
    idle["editor_tunnel_summary_rows_text"] = json!("");
    idle["editor_tunnel_summary_count"] = json!(0);
    idle["editor_appearance_fields"] = json!([]);
    idle["editor_terminal_fields"] = json!([]);
    idle["editor_tunnel_kind_text"] = json!("local");
    idle["editor_tunnel_bind_host_text"] = json!("127.0.0.1");
    idle["editor_tunnel_bind_port_text"] = json!("");
    idle["editor_tunnel_target_host_text"] = json!("");
    idle["editor_tunnel_target_port_text"] = json!("");
    idle["editor_icon_index"] = json!(0);
    idle["editor_icon_custom_text"] = json!("");
    idle["editor_notes_text"] = json!("");
    idle["editor_inherit_auth"] = json!(false);
    idle["editor_inherit_login_script"] = json!(false);
    idle["editor_inherit_proxy"] = json!(false);
    idle["editor_inherit_tunnels"] = json!(false);
    idle["editor_inherit_terminal_style"] = json!(false);
    idle["editor_inherit_sources"] = json!([
        {"kind": "global", "param": ""},
        {"kind": "global", "param": ""},
        {"kind": "global", "param": ""},
        {"kind": "global", "param": ""},
        {"kind": "global", "param": ""}
    ]);
    idle["editor_parent_auth_summary_text"] = json!("");
    idle["editor_parent_proxy_summary_text"] = json!("");
    idle["editor_parent_terminal_style_text"] = json!("");
    idle["editor_parent_login_step_count"] = json!(0);
    idle["editor_parent_tunnel_count"] = json!(0);
    idle["editor_login_steps"] = json!([]);
    idle["editor_selected_login_step"] = json!(-1);
    idle["editor_login_step_dialog_visible"] = json!(false);
    idle["editor_login_step_is_edit"] = json!(false);
    idle["editor_login_step_kind_text"] = json!("keys");
    idle["editor_login_step_name_text"] = json!("");
    idle["editor_login_step_keys_text"] = json!("");
    idle["editor_login_step_tokens"] = json!(false);
    idle["editor_login_step_millis_text"] = json!("500");
    idle["editor_tunnels"] = json!([]);
    idle["editor_selected_tunnel"] = json!(-1);
    idle["editor_tunnel_dialog_visible"] = json!(false);
    idle["editor_tunnel_is_edit"] = json!(false);
    idle["editor_tunnel_name_text"] = json!("");
    idle["editor_tunnel_dialog_kind_text"] = json!("local");
    idle["editor_tunnel_dialog_bind_host_text"] = json!("127.0.0.1");
    idle["editor_tunnel_dialog_bind_port_text"] = json!("");
    idle["editor_tunnel_dialog_target_host_text"] = json!("");
    idle["editor_tunnel_dialog_target_port_text"] = json!("");
    idle["editor_tunnel_enabled"] = json!(true);
    idle["editor_scheme_options"] = json!(["gTerm Default", "Solarized Dark"]);
    idle["editor_scheme_index"] = json!(0);
    idle["editor_proxy_option_labels"] = json!(["no-proxy"]);
    idle["editor_proxy_option_index"] = json!(0);
    let idle_state = ShellProjection::from_value(idle).expect("closed editor decodes");
    assert_eq!(idle_state.editor_auth_test_kind_text, "hint");
    assert_eq!(idle_state.editor_auth_test_host_text, "");
    assert_eq!(idle_state.editor_auth_test_backend_text, "");
    assert_eq!(idle_state.editor_auth_test_startup_text, "");
    assert_eq!(idle_state.editor_auth_test_error_text, "");
    assert_eq!(idle_state.editor_proxy_mode_text, "none");
    assert!(idle_state.editor_proxy_options.is_empty());
    assert_eq!(idle_state.editor_selected_proxy_index, -1);
    assert_eq!(idle_state.editor_proxy_selected_detail_text, "");
    assert_eq!(idle_state.editor_proxy_legacy_text, "");
    assert!(!idle_state.editor_proxy_selected_missing);
    assert_eq!(idle_state.editor_tunnel_summary_kind_text, "none");
    assert_eq!(idle_state.editor_tunnel_summary_rows_text, "");
    assert_eq!(idle_state.editor_tunnel_summary_count, 0);
    assert!(idle_state.editor_appearance_fields.is_empty());
    assert!(idle_state.editor_terminal_fields.is_empty());
    assert_eq!(idle_state.editor_tunnel_kind_text, "local");
    assert_eq!(idle_state.editor_tunnel_bind_host_text, "127.0.0.1");
    assert_eq!(idle_state.editor_tunnel_bind_port_text, "");
    assert_eq!(idle_state.editor_tunnel_target_host_text, "");
    assert_eq!(idle_state.editor_tunnel_target_port_text, "");
    assert_eq!(idle_state.editor_icon_index, 0);
    assert_eq!(idle_state.editor_icon_custom_text, "");
    assert_eq!(idle_state.editor_notes_text, "");
    assert!(!idle_state.editor_inherit_auth);
    assert!(!idle_state.editor_inherit_login_script);
    assert!(!idle_state.editor_inherit_proxy);
    assert!(!idle_state.editor_inherit_tunnels);
    assert!(!idle_state.editor_inherit_terminal_style);
    assert_eq!(idle_state.editor_inherit_sources.len(), 5);
    assert!(idle_state
        .editor_inherit_sources
        .iter()
        .all(|source| source.kind == "global" && source.param.is_empty()));
    assert_eq!(idle_state.editor_parent_auth_summary_text, "");
    assert_eq!(idle_state.editor_parent_proxy_summary_text, "");
    assert_eq!(idle_state.editor_parent_terminal_style_text, "");
    assert_eq!(idle_state.editor_parent_login_step_count, 0);
    assert_eq!(idle_state.editor_parent_tunnel_count, 0);
    assert!(idle_state.editor_login_steps.is_empty());
    assert_eq!(idle_state.editor_selected_login_step, -1);
    assert!(!idle_state.editor_login_step_dialog_visible);
    assert!(!idle_state.editor_login_step_is_edit);
    assert_eq!(idle_state.editor_login_step_kind_text, "keys");
    assert_eq!(idle_state.editor_login_step_name_text, "");
    assert_eq!(idle_state.editor_login_step_keys_text, "");
    assert!(!idle_state.editor_login_step_tokens);
    assert_eq!(idle_state.editor_login_step_millis_text, "500");
    assert!(idle_state.editor_tunnels.is_empty());
    assert_eq!(idle_state.editor_selected_tunnel, -1);
    assert!(!idle_state.editor_tunnel_dialog_visible);
    assert!(!idle_state.editor_tunnel_is_edit);
    assert_eq!(idle_state.editor_tunnel_name_text, "");
    assert_eq!(idle_state.editor_tunnel_dialog_kind_text, "local");
    assert_eq!(idle_state.editor_tunnel_dialog_bind_host_text, "127.0.0.1");
    assert_eq!(idle_state.editor_tunnel_dialog_bind_port_text, "");
    assert_eq!(idle_state.editor_tunnel_dialog_target_host_text, "");
    assert_eq!(idle_state.editor_tunnel_dialog_target_port_text, "");
    assert!(idle_state.editor_tunnel_enabled);
    assert_eq!(
        idle_state.editor_scheme_options,
        vec!["gTerm Default", "Solarized Dark"]
    );
    assert_eq!(idle_state.editor_scheme_index, 0);
    assert_eq!(idle_state.editor_proxy_option_labels, vec!["no-proxy"]);
    assert_eq!(idle_state.editor_proxy_option_index, 0);
    round_trip(&idle_state);

    // ---- Editing "Prod Web": successful auth test, managed proxy, Inherit
    //      on, tri-state override rows, custom icon + notes, dropdown models. -
    let mut edited = sample_projection();
    edited["editor_modal_visible"] = json!(true);
    edited["editor_target_editing"] = json!(true);
    edited["editor_name_text"] = json!("Prod Web");
    edited["editor_section_text"] = json!("authentication");
    edited["editor_auth_test_kind_text"] = json!("success");
    edited["editor_auth_test_host_text"] = json!("deploy@prod.example.test:2222");
    edited["editor_auth_test_backend_text"] = json!("");
    edited["editor_auth_test_startup_text"] = json!("Linux 6.8 x86_64");
    edited["editor_auth_test_error_text"] = json!("");
    edited["editor_proxy_mode_text"] = json!("managed");
    edited["editor_proxy_options"] = json!([
        {
            "id": "proxy-12345678",
            "label": "Corp SOCKS",
            "detail": "SOCKS5 · 10.0.0.10:1080 · deploy · password saved"
        },
        {
            "id": "proxy-87654321",
            "label": "Lab HTTP",
            "detail": "HTTP · 127.0.0.1:8080 · no auth"
        }
    ]);
    edited["editor_selected_proxy_index"] = json!(0);
    edited["editor_proxy_selected_detail_text"] =
        json!("SOCKS5 · 10.0.0.10:1080 · deploy · password saved");
    edited["editor_proxy_legacy_text"] = json!("");
    edited["editor_proxy_selected_missing"] = json!(false);
    edited["editor_inherit_auth"] = json!(true);
    edited["editor_inherit_login_script"] = json!(false);
    edited["editor_inherit_proxy"] = json!(true);
    edited["editor_inherit_tunnels"] = json!(false);
    edited["editor_inherit_terminal_style"] = json!(true);
    edited["editor_inherit_sources"] = json!([
        {"kind": "folder", "param": "Ops"},
        {"kind": "global", "param": ""},
        {"kind": "folder", "param": "Prod"},
        {"kind": "global", "param": ""},
        {"kind": "folder", "param": "Prod"}
    ]);
    edited["editor_parent_auth_summary_text"] = json!("Private key · Work key");
    edited["editor_parent_proxy_summary_text"] =
        json!("SOCKS5 · 10.0.0.10:1080 · deploy · password saved");
    edited["editor_parent_terminal_style_text"] = json!("Solarized Dark");
    edited["editor_parent_login_step_count"] = json!(2);
    edited["editor_parent_tunnel_count"] = json!(1);
    edited["editor_icon_index"] = json!(3);
    edited["editor_icon_custom_text"] = json!("C:\\icons\\prod.png");
    edited["editor_notes_text"] = json!("Production web tier\nDeploy via jump host.");
    edited["editor_appearance_fields"] = json!([
        {
            "key": "appearance.color_scheme",
            "label": "Color scheme",
            "hint": "Named theme (built-in or user)",
            "kind": "choice",
            "state": "explicit",
            "value": "Solarized Dark",
            "source_kind": "local-session",
            "source_param": "",
            "options": ["gTerm Default", "Solarized Dark"],
            "selected": 1,
            "swatches": [[0, 43, 54], [253, 246, 227], [147, 161, 161], [7, 54, 66]]
        },
        {
            "key": "appearance.font_size",
            "label": "Font size",
            "hint": "Logical pixels",
            "kind": "number",
            "state": "inherit",
            "value": "13",
            "source_kind": "folder",
            "source_param": "Ops",
            "options": [],
            "selected": -1,
            "swatches": []
        }
    ]);
    edited["editor_terminal_fields"] = json!([
        {
            "key": "terminal.scrollback_lines",
            "label": "Scrollback lines",
            "hint": "Lines kept per terminal",
            "kind": "number",
            "state": "explicit",
            "value": "20000",
            "source_kind": "local-session",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        }
    ]);
    edited["editor_scheme_options"] = json!(["gTerm Default", "Solarized Dark", "Ops Dark"]);
    edited["editor_scheme_index"] = json!(2);
    edited["editor_proxy_option_labels"] = json!(["no-proxy", "Corp SOCKS", "Lab HTTP"]);
    edited["editor_proxy_option_index"] = json!(1);
    let edited_state = ShellProjection::from_value(edited).expect("edited advanced editor decodes");
    assert!(edited_state.editor_modal_visible);
    assert!(edited_state.editor_target_editing);
    assert_eq!(edited_state.editor_auth_test_kind_text, "success");
    assert_eq!(
        edited_state.editor_auth_test_host_text,
        "deploy@prod.example.test:2222"
    );
    assert_eq!(edited_state.editor_auth_test_backend_text, "");
    assert_eq!(
        edited_state.editor_auth_test_startup_text,
        "Linux 6.8 x86_64"
    );
    assert_eq!(edited_state.editor_auth_test_error_text, "");
    assert_eq!(edited_state.editor_proxy_mode_text, "managed");
    assert_eq!(
        edited_state.editor_proxy_options,
        vec![
            ProxyProfileOptionData {
                id: "proxy-12345678".to_owned(),
                label: "Corp SOCKS".to_owned(),
                detail: "SOCKS5 · 10.0.0.10:1080 · deploy · password saved".to_owned(),
            },
            ProxyProfileOptionData {
                id: "proxy-87654321".to_owned(),
                label: "Lab HTTP".to_owned(),
                detail: "HTTP · 127.0.0.1:8080 · no auth".to_owned(),
            },
        ]
    );
    assert_eq!(edited_state.editor_selected_proxy_index, 0);
    assert_eq!(
        edited_state.editor_proxy_selected_detail_text,
        "SOCKS5 · 10.0.0.10:1080 · deploy · password saved"
    );
    assert_eq!(edited_state.editor_proxy_legacy_text, "");
    assert!(!edited_state.editor_proxy_selected_missing);
    assert!(edited_state.editor_inherit_auth);
    assert!(!edited_state.editor_inherit_login_script);
    assert!(edited_state.editor_inherit_proxy);
    assert!(!edited_state.editor_inherit_tunnels);
    assert!(edited_state.editor_inherit_terminal_style);
    assert_eq!(
        edited_state.editor_inherit_sources,
        vec![
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Ops".to_owned(),
            },
            EditorInheritSourceData {
                kind: "global".to_owned(),
                param: String::new(),
            },
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Prod".to_owned(),
            },
            EditorInheritSourceData {
                kind: "global".to_owned(),
                param: String::new(),
            },
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Prod".to_owned(),
            },
        ]
    );
    assert_eq!(
        edited_state.editor_parent_auth_summary_text,
        "Private key · Work key"
    );
    assert_eq!(
        edited_state.editor_parent_proxy_summary_text,
        "SOCKS5 · 10.0.0.10:1080 · deploy · password saved"
    );
    assert_eq!(
        edited_state.editor_parent_terminal_style_text,
        "Solarized Dark"
    );
    assert_eq!(edited_state.editor_parent_login_step_count, 2);
    assert_eq!(edited_state.editor_parent_tunnel_count, 1);
    assert_eq!(edited_state.editor_icon_index, 3);
    assert_eq!(edited_state.editor_icon_custom_text, "C:\\icons\\prod.png");
    assert_eq!(
        edited_state.editor_notes_text,
        "Production web tier\nDeploy via jump host."
    );
    assert_eq!(edited_state.editor_appearance_fields.len(), 2);
    let scheme_row = &edited_state.editor_appearance_fields[0];
    assert_eq!(scheme_row.key, "appearance.color_scheme");
    assert_eq!(scheme_row.label, "Color scheme");
    assert_eq!(scheme_row.hint, "Named theme (built-in or user)");
    assert_eq!(scheme_row.kind, "choice");
    assert_eq!(scheme_row.state, "explicit");
    assert_eq!(scheme_row.value, "Solarized Dark");
    assert_eq!(scheme_row.source_kind, "local-session");
    assert_eq!(scheme_row.source_param, "");
    assert_eq!(scheme_row.options, vec!["gTerm Default", "Solarized Dark"]);
    assert_eq!(scheme_row.selected, 1);
    assert_eq!(
        scheme_row.swatches,
        vec![[0, 43, 54], [253, 246, 227], [147, 161, 161], [7, 54, 66]]
    );
    let font_row = &edited_state.editor_appearance_fields[1];
    assert_eq!(font_row.key, "appearance.font_size");
    assert_eq!(font_row.kind, "number");
    assert_eq!(font_row.state, "inherit");
    assert_eq!(font_row.value, "13");
    assert_eq!(font_row.source_kind, "folder");
    assert_eq!(font_row.source_param, "Ops");
    assert_eq!(font_row.selected, -1);
    assert!(font_row.swatches.is_empty());
    assert_eq!(edited_state.editor_terminal_fields.len(), 1);
    let terminal_row = &edited_state.editor_terminal_fields[0];
    assert_eq!(terminal_row.key, "terminal.scrollback_lines");
    assert_eq!(terminal_row.label, "Scrollback lines");
    assert_eq!(terminal_row.kind, "number");
    assert_eq!(terminal_row.state, "explicit");
    assert_eq!(terminal_row.value, "20000");
    assert_eq!(terminal_row.source_kind, "local-session");
    assert_eq!(terminal_row.selected, -1);
    assert!(
        edited_state.editor_modal_visible && edited_state.editor_section_text == "authentication"
    );
    assert_eq!(
        edited_state.editor_scheme_options,
        vec!["gTerm Default", "Solarized Dark", "Ops Dark"]
    );
    assert_eq!(edited_state.editor_scheme_index, 2);
    assert_eq!(
        edited_state.editor_proxy_option_labels,
        vec!["no-proxy", "Corp SOCKS", "Lab HTTP"]
    );
    assert_eq!(edited_state.editor_proxy_option_index, 1);
    round_trip(&edited_state);

    // ---- Login Script step dialog (editing a Wait step) + tunnel dialog
    //      (editing a Dynamic tunnel) + list rows + tunnel summary. ----------
    let mut dialogs = sample_projection();
    dialogs["editor_modal_visible"] = json!(true);
    dialogs["editor_section_text"] = json!("login-script");
    dialogs["editor_inherit_login_script"] = json!(false);
    dialogs["editor_inherit_tunnels"] = json!(false);
    dialogs["editor_login_steps"] = json!([
        {"kind": "keys", "name": "Send token", "detail": "ssh-ed25519 AAAA..."},
        {"kind": "wait", "name": "", "detail": "500 ms"}
    ]);
    dialogs["editor_selected_login_step"] = json!(1);
    dialogs["editor_login_step_dialog_visible"] = json!(true);
    dialogs["editor_login_step_is_edit"] = json!(true);
    dialogs["editor_login_step_kind_text"] = json!("wait");
    dialogs["editor_login_step_name_text"] = json!("Pause");
    dialogs["editor_login_step_keys_text"] = json!("");
    dialogs["editor_login_step_tokens"] = json!(false);
    dialogs["editor_login_step_millis_text"] = json!("1500");
    dialogs["editor_tunnels"] = json!([
        {"kind": "local", "name": "Web", "route": "127.0.0.1:8080 -> 10.0.0.5:80"},
        {"kind": "dynamic", "name": "", "route": "127.0.0.1:1080"}
    ]);
    dialogs["editor_selected_tunnel"] = json!(1);
    dialogs["editor_tunnel_dialog_visible"] = json!(true);
    dialogs["editor_tunnel_is_edit"] = json!(true);
    dialogs["editor_tunnel_name_text"] = json!("SOCKS");
    dialogs["editor_tunnel_dialog_kind_text"] = json!("dynamic");
    dialogs["editor_tunnel_dialog_bind_host_text"] = json!("127.0.0.1");
    dialogs["editor_tunnel_dialog_bind_port_text"] = json!("1080");
    dialogs["editor_tunnel_dialog_target_host_text"] = json!("");
    dialogs["editor_tunnel_dialog_target_port_text"] = json!("");
    dialogs["editor_tunnel_enabled"] = json!(true);
    dialogs["editor_tunnel_summary_kind_text"] = json!("rows");
    dialogs["editor_tunnel_summary_rows_text"] =
        json!("local 127.0.0.1:8080 -> 10.0.0.5:80\ndynamic 127.0.0.1:1080");
    dialogs["editor_tunnel_summary_count"] = json!(2);
    let dialog_state = ShellProjection::from_value(dialogs).expect("step/tunnel dialogs decode");
    assert_eq!(
        dialog_state.editor_login_steps,
        vec![
            EditorLoginStepRowData {
                kind: "keys".to_owned(),
                name: "Send token".to_owned(),
                detail: "ssh-ed25519 AAAA...".to_owned(),
            },
            EditorLoginStepRowData {
                kind: "wait".to_owned(),
                name: String::new(),
                detail: "500 ms".to_owned(),
            },
        ]
    );
    assert_eq!(dialog_state.editor_selected_login_step, 1);
    assert!(dialog_state.editor_login_step_dialog_visible);
    assert!(dialog_state.editor_login_step_is_edit);
    assert_eq!(dialog_state.editor_login_step_kind_text, "wait");
    assert_eq!(dialog_state.editor_login_step_name_text, "Pause");
    assert_eq!(dialog_state.editor_login_step_keys_text, "");
    assert!(!dialog_state.editor_login_step_tokens);
    assert_eq!(dialog_state.editor_login_step_millis_text, "1500");
    assert_eq!(
        dialog_state.editor_tunnels,
        vec![
            EditorTunnelRowData {
                kind: "local".to_owned(),
                name: "Web".to_owned(),
                route: "127.0.0.1:8080 -> 10.0.0.5:80".to_owned(),
            },
            EditorTunnelRowData {
                kind: "dynamic".to_owned(),
                name: String::new(),
                route: "127.0.0.1:1080".to_owned(),
            },
        ]
    );
    assert_eq!(dialog_state.editor_selected_tunnel, 1);
    assert!(dialog_state.editor_tunnel_dialog_visible);
    assert!(dialog_state.editor_tunnel_is_edit);
    assert_eq!(dialog_state.editor_tunnel_name_text, "SOCKS");
    assert_eq!(dialog_state.editor_tunnel_dialog_kind_text, "dynamic");
    assert_eq!(
        dialog_state.editor_tunnel_dialog_bind_host_text,
        "127.0.0.1"
    );
    assert_eq!(dialog_state.editor_tunnel_dialog_bind_port_text, "1080");
    assert_eq!(dialog_state.editor_tunnel_dialog_target_host_text, "");
    assert_eq!(dialog_state.editor_tunnel_dialog_target_port_text, "");
    assert!(dialog_state.editor_tunnel_enabled);
    assert_eq!(dialog_state.editor_tunnel_summary_kind_text, "rows");
    assert_eq!(
        dialog_state.editor_tunnel_summary_rows_text,
        "local 127.0.0.1:8080 -> 10.0.0.5:80\ndynamic 127.0.0.1:1080"
    );
    assert_eq!(dialog_state.editor_tunnel_summary_count, 2);
    assert_eq!(dialog_state.editor_inherit_sources, vec![]);
    round_trip(&dialog_state);

    // ---- Failed auth test, legacy proxy, deleted managed proxy, disabled
    //      tunnel draft row. -------------------------------------------------
    let mut legacy = sample_projection();
    legacy["editor_modal_visible"] = json!(true);
    legacy["editor_auth_test_kind_text"] = json!("failed");
    legacy["editor_auth_test_error_text"] =
        json!("Authentication failed: permission denied (publickey).");
    legacy["editor_proxy_mode_text"] = json!("legacy");
    legacy["editor_proxy_selected_missing"] = json!(true);
    legacy["editor_proxy_legacy_text"] =
        json!("SOCKS5 · 10.0.0.10:1080 · legacy per-session proxy");
    legacy["editor_proxy_option_labels"] = json!(["no-proxy"]);
    legacy["editor_proxy_option_index"] = json!(0);
    legacy["editor_tunnel_dialog_visible"] = json!(true);
    legacy["editor_tunnel_enabled"] = json!(false);
    let legacy_state = ShellProjection::from_value(legacy).expect("legacy editor decodes");
    assert_eq!(legacy_state.editor_auth_test_kind_text, "failed");
    assert_eq!(
        legacy_state.editor_auth_test_error_text,
        "Authentication failed: permission denied (publickey)."
    );
    assert_eq!(legacy_state.editor_auth_test_host_text, "");
    assert_eq!(legacy_state.editor_proxy_mode_text, "legacy");
    assert!(legacy_state.editor_proxy_selected_missing);
    assert_eq!(
        legacy_state.editor_proxy_legacy_text,
        "SOCKS5 · 10.0.0.10:1080 · legacy per-session proxy"
    );
    assert!(legacy_state.editor_proxy_options.is_empty());
    assert_eq!(legacy_state.editor_selected_proxy_index, 0);
    assert_eq!(legacy_state.editor_proxy_option_labels, vec!["no-proxy"]);
    assert_eq!(legacy_state.editor_proxy_option_index, 0);
    assert!(legacy_state.editor_tunnel_dialog_visible);
    assert!(!legacy_state.editor_tunnel_enabled);
    round_trip(&legacy_state);
}

/// Host SFTP workspace, Local pane, Transfers drawer and the conflict /
/// properties / chmod / clipboard field groups
/// (`crates/yshell-app/src/runtime/projection.rs` L2406-2507 and L2772-2775;
/// row structs `sftp_view::FileRowData`, `runtime::FileCrumbData`,
/// `runtime::TransferRowData`, `local_fs::LocalRowData`).
#[test]
fn sftp_local_transfer_and_dialog_fields_decode_real_shapes() {
    let round_trip = |state: &ShellProjection| {
        let json = serde_json::to_value(state).expect("SFTP workspace state serializes");
        assert_eq!(
            ShellProjection::from_value(json).expect("SFTP workspace state round-trips"),
            *state
        );
    };

    // ---- Ready SFTP workspace: remote rows/crumbs/selection, local pane,
    //      expanded transfer drawer with a running and a failed transfer. -----
    let mut ready = sample_projection();
    ready["sftp_available"] = json!(true);
    ready["sftp_path_text"] = json!("/srv/app");
    ready["sftp_column_ratio"] = json!(0.42);
    ready["sftp_listing_kind_text"] = json!("rows");
    ready["sftp_listing_rows_text"] = json!("");
    ready["sftp_listing_session_key_text"] = json!("");
    ready["sftp_listing_path_text"] = json!("");
    ready["sftp_listing_error_text"] = json!("");
    ready["sftp_local_path_text"] = json!("C:\\Users\\me\\project");
    ready["sftp_remote_target_text"] = json!("deploy@prod.example.test:22");
    ready["sftp_secondary_target_text"] = json!("");
    ready["sftp_permissions_text"] = json!("-rwxr-xr-x");
    ready["sftp_session_status_kind_text"] = json!("ready");
    ready["sftp_session_status_reason_text"] = json!("");
    ready["sftp_session_status_detail_text"] = json!("");
    ready["sftp_session_status_session_key_text"] = json!("ssh-1");
    ready["sftp_remote_edit_remote_path_text"] = json!("");
    ready["sftp_remote_edit_local_path_text"] = json!("");
    ready["sftp_rows"] = json!([
        {
            "name": "..",
            "path_text": "/srv",
            "kind_text": "Directory",
            "size_text": "",
            "modified_text": "",
            "permissions_text": "",
            "is_dir": true,
            "is_symlink": false,
            "is_parent": true,
            "selected": false,
            "name_head": "",
            "name_tail": ".."
        },
        {
            "name": "logs",
            "path_text": "/srv/app/logs",
            "kind_text": "Directory",
            "size_text": "",
            "modified_text": "2026-12-18 09:30",
            "permissions_text": "drwxr-xr-x",
            "is_dir": true,
            "is_symlink": false,
            "is_parent": false,
            "selected": false,
            "name_head": "l",
            "name_tail": "ogs"
        },
        {
            "name": "deploy.sh",
            "path_text": "/srv/app/deploy.sh",
            "kind_text": "File",
            "size_text": "1.2 KB",
            "modified_text": "2026-12-19 21:05",
            "permissions_text": "-rwxr-xr-x",
            "is_dir": false,
            "is_symlink": false,
            "is_parent": false,
            "selected": true,
            "name_head": "dep",
            "name_tail": "loy.sh"
        },
        {
            "name": "current",
            "path_text": "/srv/app/current",
            "kind_text": "Symlink",
            "size_text": "",
            "modified_text": "2026-12-17 08:00",
            "permissions_text": "lrwxrwxrwx",
            "is_dir": false,
            "is_symlink": true,
            "is_parent": false,
            "selected": false,
            "name_head": "curr",
            "name_tail": "ent"
        }
    ]);
    ready["sftp_crumbs"] = json!([
        {"label": "/", "path": "/"},
        {"label": "srv", "path": "/srv"},
        {"label": "app", "path": "/srv/app"}
    ]);
    ready["sftp_selected_index"] = json!(2);
    ready["sftp_sort_column_text"] = json!("name");
    ready["sftp_sort_ascending"] = json!(true);
    ready["sftp_show_hidden"] = json!(false);
    ready["sftp_item_summary_text"] = json!("2 items · 1 dir");
    ready["sftp_item_count"] = json!(2);
    ready["sftp_dir_count"] = json!(1);
    ready["sftp_empty_text"] = json!("");
    ready["sftp_selected_name_text"] = json!("deploy.sh");
    ready["sftp_selected_path_text"] = json!("/srv/app/deploy.sh");
    ready["sftp_selected_permissions_text"] = json!("-rwxr-xr-x");
    ready["sftp_remote_edit_active"] = json!(false);
    ready["sftp_remote_edit_loading"] = json!(false);
    ready["sftp_remote_edit_loading_text"] = json!("");
    ready["sftp_spinner_phase"] = json!(3);
    ready["sftp_selection_key_text"] = json!("/srv/app/deploy.sh");
    ready["sftp_selected_count"] = json!(1);
    ready["sftp_menu_target_kind_text"] = json!("file");
    ready["sftp_selection_single_file"] = json!(true);
    ready["local_path_text"] = json!("C:\\Users\\me\\project");
    ready["local_rows"] = json!([
        {
            "name": "..",
            "path_text": "C:\\Users\\me",
            "kind_text": "Directory",
            "size_text": "",
            "modified_text": "",
            "permissions_text": "",
            "is_dir": true,
            "is_symlink": false,
            "is_parent": true,
            "selected": false,
            "name_head": "",
            "name_tail": ".."
        },
        {
            "name": "main.rs",
            "path_text": "C:\\Users\\me\\project\\main.rs",
            "kind_text": "File",
            "size_text": "4.2 KB",
            "modified_text": "2026-12-19 20:00",
            "permissions_text": "-rw-r--r--",
            "is_dir": false,
            "is_symlink": false,
            "is_parent": false,
            "selected": false,
            "name_head": "m",
            "name_tail": "ain.rs"
        }
    ]);
    ready["local_crumbs"] = json!([
        {"label": "C:", "path": "C:\\"},
        {"label": "Users", "path": "C:\\Users"},
        {"label": "me", "path": "C:\\Users\\me"},
        {"label": "project", "path": "C:\\Users\\me\\project"}
    ]);
    ready["local_path_separator"] = json!("\\");
    ready["local_sort_column_text"] = json!("modified");
    ready["local_sort_ascending"] = json!(false);
    ready["local_show_hidden"] = json!(true);
    ready["local_item_count"] = json!(1);
    ready["local_dir_count"] = json!(0);
    ready["local_empty_text"] = json!("");
    ready["local_error_text"] = json!("");
    ready["local_error_kind_text"] = json!("");
    ready["local_error_retryable"] = json!(false);
    ready["local_selected_count"] = json!(0);
    ready["local_collapsed"] = json!(false);
    ready["local_selected_name_text"] = json!("");
    ready["local_selection_key_text"] = json!("");
    ready["transfer_rows"] = json!([
        {
            "id": "transfer-12345678",
            "direction_id": "upload",
            "direction_text": "Upload",
            "file_name_text": "deploy.sh",
            "source_text": "C:\\Users\\me\\project\\deploy.sh",
            "destination_text": "/srv/app/deploy.sh",
            "status_id": "running",
            "status_text": "Running",
            "progress_text": "45%",
            "progress_percent": 45,
            "error_text": "",
            "retry_count": 0,
            "max_retries": 3,
            "can_pause": true,
            "can_resume": false,
            "can_retry": false,
            "can_cancel": true,
            "can_remove": false,
            "is_active": true,
            "is_failed": false,
            "is_completed": false
        },
        {
            "id": "transfer-87654321",
            "direction_id": "download",
            "direction_text": "Download",
            "file_name_text": "report.pdf",
            "source_text": "/srv/reports/report.pdf",
            "destination_text": "C:\\Users\\me\\project\\report.pdf",
            "status_id": "failed",
            "status_text": "Failed",
            "progress_text": "128 KB",
            "progress_percent": -1,
            "error_text": "connection reset",
            "retry_count": 1,
            "max_retries": 3,
            "can_pause": false,
            "can_resume": false,
            "can_retry": true,
            "can_cancel": true,
            "can_remove": true,
            "is_active": false,
            "is_failed": true,
            "is_completed": false
        }
    ]);
    ready["transfer_drawer_expanded"] = json!(true);
    ready["transfer_total_count"] = json!(2);
    ready["transfer_active_count"] = json!(1);
    ready["transfer_paused_count"] = json!(0);
    ready["transfer_failed_count"] = json!(1);
    ready["transfer_completed_count"] = json!(0);
    ready["transfer_retryable_count"] = json!(1);
    ready["transfer_queue_empty"] = json!(false);
    ready["transfer_queue_rows_text"] = json!(
        "transfer-87654321 download failed 128 B /srv/reports/report.pdf -> C:\\Users\\me\\project\\report.pdf error=connection reset\ntransfer-12345678 upload running 45% C:\\Users\\me\\project\\deploy.sh -> /srv/app/deploy.sh"
    );
    ready["sftp_conflict_visible"] = json!(false);
    ready["sftp_conflict_source_text"] = json!("");
    ready["sftp_conflict_destination_text"] = json!("");
    ready["sftp_conflict_count"] = json!(0);
    ready["sftp_conflict_paths_text"] = json!("");
    ready["sftp_properties_visible"] = json!(false);
    ready["sftp_properties_name_text"] = json!("");
    ready["sftp_properties_path_text"] = json!("");
    ready["sftp_properties_kind_text"] = json!("");
    ready["sftp_properties_size_text"] = json!("");
    ready["sftp_properties_modified_text"] = json!("");
    ready["sftp_properties_permissions_text"] = json!("");
    ready["sftp_chmod_visible"] = json!(false);
    ready["sftp_chmod_path_text"] = json!("");
    ready["sftp_chmod_mode_text"] = json!("");
    ready["sftp_chmod_error_text"] = json!("");
    ready["clipboard_side_text"] = json!("remote");
    ready["clipboard_count"] = json!(1);
    ready["clipboard_cut"] = json!(false);

    let state = ShellProjection::from_value(ready).expect("ready SFTP workspace decodes");
    assert!(state.sftp_available);
    assert_eq!(state.sftp_path_text, "/srv/app");
    assert!((state.sftp_column_ratio - 0.42).abs() < 0.001);
    assert_eq!(state.sftp_listing_kind_text, "rows");
    assert_eq!(state.sftp_listing_rows_text, "");
    assert_eq!(state.sftp_listing_session_key_text, "");
    assert_eq!(state.sftp_listing_path_text, "");
    assert_eq!(state.sftp_listing_error_text, "");
    assert_eq!(state.sftp_local_path_text, "C:\\Users\\me\\project");
    assert_eq!(state.sftp_remote_target_text, "deploy@prod.example.test:22");
    assert_eq!(state.sftp_secondary_target_text, "");
    assert_eq!(state.sftp_permissions_text, "-rwxr-xr-x");
    assert_eq!(state.sftp_session_status_kind_text, "ready");
    assert_eq!(state.sftp_session_status_reason_text, "");
    assert_eq!(state.sftp_session_status_detail_text, "");
    assert_eq!(state.sftp_session_status_session_key_text, "ssh-1");
    assert_eq!(state.sftp_remote_edit_remote_path_text, "");
    assert_eq!(state.sftp_remote_edit_local_path_text, "");
    assert_eq!(state.sftp_rows.len(), 4);
    assert_eq!(
        state.sftp_rows[0],
        FileRowData {
            name: "..".to_owned(),
            path_text: "/srv".to_owned(),
            kind_text: "Directory".to_owned(),
            size_text: String::new(),
            modified_text: String::new(),
            permissions_text: String::new(),
            is_dir: true,
            is_symlink: false,
            is_parent: true,
            selected: false,
            name_head: String::new(),
            name_tail: "..".to_owned(),
        }
    );
    assert!(state.sftp_rows[1].is_dir);
    assert!(!state.sftp_rows[1].is_symlink);
    assert!(!state.sftp_rows[1].is_parent);
    assert!(!state.sftp_rows[1].selected);
    assert_eq!(state.sftp_rows[1].name, "logs");
    assert_eq!(state.sftp_rows[1].path_text, "/srv/app/logs");
    assert_eq!(state.sftp_rows[1].kind_text, "Directory");
    assert_eq!(state.sftp_rows[1].size_text, "");
    assert_eq!(state.sftp_rows[1].modified_text, "2026-12-18 09:30");
    assert_eq!(state.sftp_rows[1].permissions_text, "drwxr-xr-x");
    assert_eq!(state.sftp_rows[1].name_head, "l");
    assert_eq!(state.sftp_rows[1].name_tail, "ogs");
    assert_eq!(
        state.sftp_rows[2],
        FileRowData {
            name: "deploy.sh".to_owned(),
            path_text: "/srv/app/deploy.sh".to_owned(),
            kind_text: "File".to_owned(),
            size_text: "1.2 KB".to_owned(),
            modified_text: "2026-12-19 21:05".to_owned(),
            permissions_text: "-rwxr-xr-x".to_owned(),
            is_dir: false,
            is_symlink: false,
            is_parent: false,
            selected: true,
            name_head: "dep".to_owned(),
            name_tail: "loy.sh".to_owned(),
        }
    );
    assert!(!state.sftp_rows[3].is_dir);
    assert!(state.sftp_rows[3].is_symlink);
    assert!(!state.sftp_rows[3].is_parent);
    assert!(!state.sftp_rows[3].selected);
    assert_eq!(state.sftp_rows[3].kind_text, "Symlink");
    assert_eq!(state.sftp_rows[3].permissions_text, "lrwxrwxrwx");
    assert_eq!(
        state.sftp_crumbs,
        vec![
            FileCrumbData {
                label: "/".to_owned(),
                path: "/".to_owned(),
            },
            FileCrumbData {
                label: "srv".to_owned(),
                path: "/srv".to_owned(),
            },
            FileCrumbData {
                label: "app".to_owned(),
                path: "/srv/app".to_owned(),
            },
        ]
    );
    assert_eq!(state.sftp_selected_index, 2);
    assert_eq!(state.sftp_sort_column_text, "name");
    assert!(state.sftp_sort_ascending);
    assert!(!state.sftp_show_hidden);
    assert_eq!(state.sftp_item_summary_text, "2 items · 1 dir");
    assert_eq!(state.sftp_item_count, 2);
    assert_eq!(state.sftp_dir_count, 1);
    assert_eq!(state.sftp_empty_text, "");
    assert_eq!(state.sftp_selected_name_text, "deploy.sh");
    assert_eq!(state.sftp_selected_path_text, "/srv/app/deploy.sh");
    assert_eq!(state.sftp_selected_permissions_text, "-rwxr-xr-x");
    assert!(!state.sftp_remote_edit_active);
    assert!(!state.sftp_remote_edit_loading);
    assert_eq!(state.sftp_remote_edit_loading_text, "");
    assert_eq!(state.sftp_spinner_phase, 3);
    assert_eq!(state.sftp_selection_key_text, "/srv/app/deploy.sh");
    assert_eq!(state.sftp_selected_count, 1);
    assert_eq!(state.sftp_menu_target_kind_text, "file");
    assert!(state.sftp_selection_single_file);

    assert_eq!(state.local_path_text, "C:\\Users\\me\\project");
    assert_eq!(state.local_rows.len(), 2);
    assert_eq!(
        state.local_rows[0],
        FileRowData {
            name: "..".to_owned(),
            path_text: "C:\\Users\\me".to_owned(),
            kind_text: "Directory".to_owned(),
            size_text: String::new(),
            modified_text: String::new(),
            permissions_text: String::new(),
            is_dir: true,
            is_symlink: false,
            is_parent: true,
            selected: false,
            name_head: String::new(),
            name_tail: "..".to_owned(),
        }
    );
    assert_eq!(
        state.local_rows[1],
        FileRowData {
            name: "main.rs".to_owned(),
            path_text: "C:\\Users\\me\\project\\main.rs".to_owned(),
            kind_text: "File".to_owned(),
            size_text: "4.2 KB".to_owned(),
            modified_text: "2026-12-19 20:00".to_owned(),
            permissions_text: "-rw-r--r--".to_owned(),
            is_dir: false,
            is_symlink: false,
            is_parent: false,
            selected: false,
            name_head: "m".to_owned(),
            name_tail: "ain.rs".to_owned(),
        }
    );
    assert_eq!(
        state.local_crumbs,
        vec![
            FileCrumbData {
                label: "C:".to_owned(),
                path: "C:\\".to_owned(),
            },
            FileCrumbData {
                label: "Users".to_owned(),
                path: "C:\\Users".to_owned(),
            },
            FileCrumbData {
                label: "me".to_owned(),
                path: "C:\\Users\\me".to_owned(),
            },
            FileCrumbData {
                label: "project".to_owned(),
                path: "C:\\Users\\me\\project".to_owned(),
            },
        ]
    );
    assert_eq!(state.local_path_separator, "\\");
    assert_eq!(state.local_sort_column_text, "modified");
    assert!(!state.local_sort_ascending);
    assert!(state.local_show_hidden);
    assert_eq!(state.local_item_count, 1);
    assert_eq!(state.local_dir_count, 0);
    assert_eq!(state.local_empty_text, "");
    assert_eq!(state.local_error_text, "");
    assert_eq!(state.local_error_kind_text, "");
    assert!(!state.local_error_retryable);
    assert_eq!(state.local_selected_count, 0);
    assert!(!state.local_collapsed);
    assert_eq!(state.local_selected_name_text, "");
    assert_eq!(state.local_selection_key_text, "");

    assert_eq!(state.transfer_rows.len(), 2);
    assert_eq!(
        state.transfer_rows[0],
        TransferRowData {
            id: "transfer-12345678".to_owned(),
            direction_id: "upload".to_owned(),
            direction_text: "Upload".to_owned(),
            file_name_text: "deploy.sh".to_owned(),
            source_text: "C:\\Users\\me\\project\\deploy.sh".to_owned(),
            destination_text: "/srv/app/deploy.sh".to_owned(),
            status_id: "running".to_owned(),
            status_text: "Running".to_owned(),
            progress_text: "45%".to_owned(),
            progress_percent: 45,
            error_text: String::new(),
            retry_count: 0,
            max_retries: 3,
            can_pause: true,
            can_resume: false,
            can_retry: false,
            can_cancel: true,
            can_remove: false,
            is_active: true,
            is_failed: false,
            is_completed: false,
        }
    );
    let failed = &state.transfer_rows[1];
    assert_eq!(failed.id, "transfer-87654321");
    assert_eq!(failed.direction_id, "download");
    assert_eq!(failed.direction_text, "Download");
    assert_eq!(failed.file_name_text, "report.pdf");
    assert_eq!(failed.source_text, "/srv/reports/report.pdf");
    assert_eq!(
        failed.destination_text,
        "C:\\Users\\me\\project\\report.pdf"
    );
    assert_eq!(failed.status_id, "failed");
    assert_eq!(failed.status_text, "Failed");
    assert_eq!(failed.progress_text, "128 KB");
    // Unknown total -> the Host projects `-1`.
    assert_eq!(failed.progress_percent, -1);
    assert_eq!(failed.error_text, "connection reset");
    assert_eq!(failed.retry_count, 1);
    assert_eq!(failed.max_retries, 3);
    assert!(!failed.can_pause);
    assert!(!failed.can_resume);
    assert!(failed.can_retry);
    assert!(failed.can_cancel);
    assert!(failed.can_remove);
    assert!(!failed.is_active);
    assert!(failed.is_failed);
    assert!(!failed.is_completed);
    assert!(state.transfer_drawer_expanded);
    assert_eq!(state.transfer_total_count, 2);
    assert_eq!(state.transfer_active_count, 1);
    assert_eq!(state.transfer_paused_count, 0);
    assert_eq!(state.transfer_failed_count, 1);
    assert_eq!(state.transfer_completed_count, 0);
    assert_eq!(state.transfer_retryable_count, 1);
    assert!(!state.transfer_queue_empty);
    assert_eq!(
        state.transfer_queue_rows_text,
        "transfer-87654321 download failed 128 B /srv/reports/report.pdf -> C:\\Users\\me\\project\\report.pdf error=connection reset\ntransfer-12345678 upload running 45% C:\\Users\\me\\project\\deploy.sh -> /srv/app/deploy.sh"
    );
    assert!(!state.sftp_conflict_visible);
    assert_eq!(state.sftp_conflict_count, 0);
    assert_eq!(state.sftp_conflict_paths_text, "");
    assert!(!state.sftp_properties_visible);
    assert!(!state.sftp_chmod_visible);
    assert_eq!(state.clipboard_side_text, "remote");
    assert_eq!(state.clipboard_count, 1);
    assert!(!state.clipboard_cut);
    round_trip(&state);

    // ---- Disconnected / loading / empty shape: sync-failed listing with
    //      session key + path + error, failed SFTP session status, remote-edit
    //      download in progress, empty local dir with retryable error, empty
    //      transfer queue and empty clipboard. ------------------------------
    let mut degraded = sample_projection();
    degraded["sftp_available"] = json!(false);
    degraded["sftp_path_text"] = json!("");
    degraded["sftp_column_ratio"] = json!(0.5);
    degraded["sftp_listing_kind_text"] = json!("sync-failed");
    degraded["sftp_listing_rows_text"] = json!("");
    degraded["sftp_listing_session_key_text"] = json!("ssh-2");
    degraded["sftp_listing_path_text"] = json!("/srv/app");
    degraded["sftp_listing_error_text"] = json!("Permission denied");
    degraded["sftp_local_path_text"] = json!("D:\\missing");
    degraded["sftp_remote_target_text"] = json!("deploy@prod.example.test:22");
    degraded["sftp_secondary_target_text"] = json!("deploy@lab.example.test:22");
    degraded["sftp_permissions_text"] = json!("");
    degraded["sftp_session_status_kind_text"] = json!("failed");
    degraded["sftp_session_status_reason_text"] = json!("");
    degraded["sftp_session_status_detail_text"] = json!("Connection closed by remote host");
    degraded["sftp_session_status_session_key_text"] = json!("ssh-2");
    degraded["sftp_remote_edit_remote_path_text"] = json!("/srv/reports/report.pdf");
    degraded["sftp_remote_edit_local_path_text"] =
        json!("C:\\Users\\me\\AppData\\Local\\Temp\\report.pdf");
    degraded["sftp_rows"] = json!([]);
    degraded["sftp_crumbs"] = json!([]);
    degraded["sftp_selected_index"] = json!(-1);
    degraded["sftp_sort_column_text"] = json!("modified");
    degraded["sftp_sort_ascending"] = json!(false);
    degraded["sftp_show_hidden"] = json!(true);
    degraded["sftp_item_summary_text"] = json!("0 items · 0 dirs");
    degraded["sftp_item_count"] = json!(0);
    degraded["sftp_dir_count"] = json!(0);
    degraded["sftp_empty_text"] = json!("This directory is empty.");
    degraded["sftp_selected_name_text"] = json!("");
    degraded["sftp_selected_path_text"] = json!("");
    degraded["sftp_selected_permissions_text"] = json!("");
    degraded["sftp_remote_edit_active"] = json!(true);
    degraded["sftp_remote_edit_loading"] = json!(true);
    degraded["sftp_remote_edit_loading_text"] = json!("report.pdf");
    degraded["sftp_spinner_phase"] = json!(7);
    degraded["sftp_selection_key_text"] = json!("");
    degraded["sftp_selected_count"] = json!(0);
    degraded["sftp_menu_target_kind_text"] = json!("blank");
    degraded["sftp_selection_single_file"] = json!(false);
    degraded["local_path_text"] = json!("D:\\missing");
    degraded["local_rows"] = json!([]);
    degraded["local_crumbs"] = json!([{"label": "D:", "path": "D:\\"}]);
    degraded["local_path_separator"] = json!("\\");
    degraded["local_sort_column_text"] = json!("name");
    degraded["local_sort_ascending"] = json!(true);
    degraded["local_show_hidden"] = json!(false);
    degraded["local_item_count"] = json!(0);
    degraded["local_dir_count"] = json!(0);
    degraded["local_empty_text"] = json!("");
    degraded["local_error_text"] = json!(
        "failed to read `D:\\missing`: The system cannot find the file specified. (os error 2)"
    );
    degraded["local_error_kind_text"] = json!("not-found");
    degraded["local_error_retryable"] = json!(true);
    degraded["local_selected_count"] = json!(0);
    degraded["local_collapsed"] = json!(true);
    degraded["local_selected_name_text"] = json!("");
    degraded["local_selection_key_text"] = json!("");
    degraded["transfer_rows"] = json!([]);
    degraded["transfer_drawer_expanded"] = json!(false);
    degraded["transfer_total_count"] = json!(0);
    degraded["transfer_active_count"] = json!(0);
    degraded["transfer_paused_count"] = json!(0);
    degraded["transfer_failed_count"] = json!(0);
    degraded["transfer_completed_count"] = json!(0);
    degraded["transfer_retryable_count"] = json!(0);
    degraded["transfer_queue_empty"] = json!(true);
    degraded["transfer_queue_rows_text"] = json!("");
    degraded["clipboard_side_text"] = json!("");
    degraded["clipboard_count"] = json!(0);
    degraded["clipboard_cut"] = json!(false);
    let degraded_state =
        ShellProjection::from_value(degraded).expect("degraded SFTP state decodes");
    assert!(!degraded_state.sftp_available);
    assert_eq!(degraded_state.sftp_listing_kind_text, "sync-failed");
    assert_eq!(degraded_state.sftp_listing_session_key_text, "ssh-2");
    assert_eq!(degraded_state.sftp_listing_path_text, "/srv/app");
    assert_eq!(degraded_state.sftp_listing_error_text, "Permission denied");
    assert_eq!(degraded_state.sftp_session_status_kind_text, "failed");
    assert_eq!(
        degraded_state.sftp_session_status_detail_text,
        "Connection closed by remote host"
    );
    assert_eq!(degraded_state.sftp_session_status_session_key_text, "ssh-2");
    assert_eq!(
        degraded_state.sftp_remote_edit_remote_path_text,
        "/srv/reports/report.pdf"
    );
    assert_eq!(
        degraded_state.sftp_remote_edit_local_path_text,
        "C:\\Users\\me\\AppData\\Local\\Temp\\report.pdf"
    );
    assert!(degraded_state.sftp_remote_edit_active);
    assert!(degraded_state.sftp_remote_edit_loading);
    assert_eq!(degraded_state.sftp_remote_edit_loading_text, "report.pdf");
    assert_eq!(degraded_state.sftp_spinner_phase, 7);
    assert_eq!(degraded_state.sftp_selected_index, -1);
    assert_eq!(degraded_state.sftp_menu_target_kind_text, "blank");
    assert_eq!(degraded_state.sftp_empty_text, "This directory is empty.");
    assert_eq!(
        degraded_state.sftp_secondary_target_text,
        "deploy@lab.example.test:22"
    );
    assert_eq!(degraded_state.local_error_kind_text, "not-found");
    assert!(degraded_state.local_error_retryable);
    assert!(degraded_state.local_collapsed);
    assert_eq!(
        degraded_state.local_crumbs,
        vec![FileCrumbData {
            label: "D:".to_owned(),
            path: "D:\\".to_owned(),
        }]
    );
    assert!(degraded_state.transfer_queue_empty);
    assert!(degraded_state.transfer_rows.is_empty());
    assert_eq!(degraded_state.transfer_queue_rows_text, "");
    assert_eq!(degraded_state.clipboard_side_text, "");
    assert_eq!(degraded_state.clipboard_count, 0);
    round_trip(&degraded_state);

    // ---- Dialogs: conflict prompt, remote properties, chmod (valid then
    //      inline error on a multi-selection), local clipboard cut and a
    //      non-retryable invalid local path. --------------------------------
    let mut dialogs = sample_projection();
    dialogs["sftp_conflict_visible"] = json!(true);
    dialogs["sftp_conflict_source_text"] = json!("C:\\Users\\me\\project");
    dialogs["sftp_conflict_destination_text"] = json!("/srv/app");
    dialogs["sftp_conflict_count"] = json!(2);
    dialogs["sftp_conflict_paths_text"] = json!("/srv/app/deploy.sh\n/srv/app/report.pdf");
    dialogs["sftp_properties_visible"] = json!(true);
    dialogs["sftp_properties_name_text"] = json!("deploy.sh");
    dialogs["sftp_properties_path_text"] = json!("/srv/app/deploy.sh");
    dialogs["sftp_properties_kind_text"] = json!("File");
    dialogs["sftp_properties_size_text"] = json!("1.2 KB");
    dialogs["sftp_properties_modified_text"] = json!("2026-12-19 21:05");
    dialogs["sftp_properties_permissions_text"] = json!("-rwxr-xr-x");
    dialogs["sftp_chmod_visible"] = json!(true);
    dialogs["sftp_chmod_path_text"] = json!("/srv/app/deploy.sh");
    dialogs["sftp_chmod_mode_text"] = json!("755");
    dialogs["sftp_chmod_error_text"] = json!("");
    dialogs["clipboard_side_text"] = json!("local");
    dialogs["clipboard_count"] = json!(2);
    dialogs["clipboard_cut"] = json!(true);
    dialogs["local_error_text"] = json!("Invalid local path: `C:\\bad`");
    dialogs["local_error_kind_text"] = json!("invalid-path");
    dialogs["local_error_retryable"] = json!(false);
    let dialog_state = ShellProjection::from_value(dialogs).expect("SFTP dialogs decode");
    assert!(dialog_state.sftp_conflict_visible);
    assert_eq!(
        dialog_state.sftp_conflict_source_text,
        "C:\\Users\\me\\project"
    );
    assert_eq!(dialog_state.sftp_conflict_destination_text, "/srv/app");
    assert_eq!(dialog_state.sftp_conflict_count, 2);
    assert_eq!(
        dialog_state.sftp_conflict_paths_text,
        "/srv/app/deploy.sh\n/srv/app/report.pdf"
    );
    assert!(dialog_state.sftp_properties_visible);
    assert_eq!(dialog_state.sftp_properties_name_text, "deploy.sh");
    assert_eq!(dialog_state.sftp_properties_path_text, "/srv/app/deploy.sh");
    assert_eq!(dialog_state.sftp_properties_kind_text, "File");
    assert_eq!(dialog_state.sftp_properties_size_text, "1.2 KB");
    assert_eq!(
        dialog_state.sftp_properties_modified_text,
        "2026-12-19 21:05"
    );
    assert_eq!(dialog_state.sftp_properties_permissions_text, "-rwxr-xr-x");
    assert!(dialog_state.sftp_chmod_visible);
    assert_eq!(dialog_state.sftp_chmod_path_text, "/srv/app/deploy.sh");
    assert_eq!(dialog_state.sftp_chmod_mode_text, "755");
    assert_eq!(dialog_state.sftp_chmod_error_text, "");
    assert_eq!(dialog_state.clipboard_side_text, "local");
    assert_eq!(dialog_state.clipboard_count, 2);
    assert!(dialog_state.clipboard_cut);
    assert_eq!(dialog_state.local_error_kind_text, "invalid-path");
    assert!(!dialog_state.local_error_retryable);
    round_trip(&dialog_state);

    // Inline chmod validation error on a multi-selection target.
    let mut invalid_mode = sample_projection();
    invalid_mode["sftp_chmod_visible"] = json!(true);
    invalid_mode["sftp_chmod_path_text"] = json!("2 selected item(s)");
    invalid_mode["sftp_chmod_mode_text"] = json!("9999");
    invalid_mode["sftp_chmod_error_text"] = json!("Mode must be 3 or 4 octal digits.");
    let invalid_state = ShellProjection::from_value(invalid_mode).expect("invalid chmod decodes");
    assert!(invalid_state.sftp_chmod_visible);
    assert_eq!(invalid_state.sftp_chmod_path_text, "2 selected item(s)");
    assert_eq!(invalid_state.sftp_chmod_mode_text, "9999");
    assert_eq!(
        invalid_state.sftp_chmod_error_text,
        "Mode must be 3 or 4 octal digits."
    );
    round_trip(&invalid_state);
}

/// Host `settings_debug_log_dir_text`
/// (`crates/yshell-app/src/runtime/projection.rs` L2128): absolute path of the
/// debug log directory. Present -> verbatim; absent -> `""`.
#[test]
fn settings_debug_log_dir_text_decodes_real_shape() {
    let state = ShellProjection::from_value(json!({
        "settings_debug_logging_enabled": true,
        "settings_debug_log_dir_text": "C:\\Users\\me\\.yshell\\logs"
    }))
    .expect("debug log dir decodes");
    assert!(state.settings_debug_logging_enabled);
    assert_eq!(
        state.settings_debug_log_dir_text,
        "C:\\Users\\me\\.yshell\\logs"
    );
    let json = serde_json::to_value(&state).expect("debug log dir serializes");
    assert_eq!(
        json["settings_debug_log_dir_text"],
        json!("C:\\Users\\me\\.yshell\\logs")
    );
    assert_eq!(
        ShellProjection::from_value(json).expect("debug log dir round-trips"),
        state
    );

    let absent = ShellProjection::from_json("{}").expect("absent debug log dir decodes");
    assert!(!absent.settings_debug_logging_enabled);
    assert_eq!(absent.settings_debug_log_dir_text, "");
}

/// Phase 12: master-password sub-dialog fields (Host
/// `runtime/projection.rs` L2709-2713, populated from
/// `runtime/security.rs::MasterPasswordDraft`). `kind_text` is the open
/// dialog's kind id (`set` / `change` / `remove` / `reset`); `error_text` is
/// the validation error id; `current_visible` / `new_visible` say which input
/// fields the Host renders. No password text is projected; the existing
/// `settings_master_password_set/locked/status/unlock_*` fields stay as-is.
#[test]
fn master_password_dialog_fields_decode_real_shapes() {
    // Absent: every new field defaults to false / empty.
    let absent = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(!absent.settings_master_password_dialog_visible);
    assert_eq!(absent.settings_master_password_dialog_kind_text, "");
    assert_eq!(absent.settings_master_password_dialog_error_text, "");
    assert!(!absent.settings_master_password_dialog_current_visible);
    assert!(!absent.settings_master_password_dialog_new_visible);
    assert!(!absent.settings_master_password_set);
    assert!(!absent.settings_master_password_locked);
    assert!(!absent.settings_master_password_unlock_visible);
    assert_eq!(absent.settings_master_password_unlock_error_text, "");

    // `reset` (Auth unlock's "Forgot password?"): no current / new fields, no
    // validation error; the unlock modal stays open underneath.
    let mut reset = sample_projection();
    reset["settings_master_password_set"] = json!(true);
    reset["settings_master_password_locked"] = json!(true);
    reset["settings_master_password_unlock_visible"] = json!(true);
    reset["settings_master_password_dialog_visible"] = json!(true);
    reset["settings_master_password_dialog_kind_text"] = json!("reset");
    reset["settings_master_password_dialog_error_text"] = json!("");
    reset["settings_master_password_dialog_current_visible"] = json!(false);
    reset["settings_master_password_dialog_new_visible"] = json!(false);
    let reset_state = ShellProjection::from_value(reset.clone()).expect("reset dialog decodes");
    assert!(reset_state.settings_master_password_set);
    assert!(reset_state.settings_master_password_locked);
    assert!(reset_state.settings_master_password_unlock_visible);
    assert_eq!(reset_state.settings_master_password_unlock_error_text, "");
    assert!(reset_state.settings_master_password_dialog_visible);
    assert_eq!(
        reset_state.settings_master_password_dialog_kind_text,
        "reset"
    );
    assert_eq!(reset_state.settings_master_password_dialog_error_text, "");
    assert!(!reset_state.settings_master_password_dialog_current_visible);
    assert!(!reset_state.settings_master_password_dialog_new_visible);
    let reset_json = serde_json::to_value(&reset_state).expect("reset projection serializes");
    assert_eq!(
        reset_json["settings_master_password_dialog_visible"],
        json!(true)
    );
    assert_eq!(
        reset_json["settings_master_password_dialog_kind_text"],
        json!("reset")
    );
    assert_eq!(
        reset_json["settings_master_password_dialog_error_text"],
        json!("")
    );
    assert_eq!(
        reset_json["settings_master_password_dialog_current_visible"],
        json!(false)
    );
    assert_eq!(
        reset_json["settings_master_password_dialog_new_visible"],
        json!(false)
    );
    assert_eq!(
        ShellProjection::from_value(reset_json).expect("reset dialog round-trips"),
        reset_state
    );

    // `change`: Current + New/Confirm visible; `wrong-current` error id keeps
    // the dialog open. Same kind from the Settings card.
    let mut change = sample_projection();
    change["settings_master_password_set"] = json!(true);
    change["settings_master_password_locked"] = json!(false);
    change["settings_master_password_dialog_visible"] = json!(true);
    change["settings_master_password_dialog_kind_text"] = json!("change");
    change["settings_master_password_dialog_error_text"] = json!("wrong-current");
    change["settings_master_password_dialog_current_visible"] = json!(true);
    change["settings_master_password_dialog_new_visible"] = json!(true);
    let change_state = ShellProjection::from_value(change).expect("change dialog decodes");
    assert!(change_state.settings_master_password_dialog_visible);
    assert_eq!(
        change_state.settings_master_password_dialog_kind_text,
        "change"
    );
    assert_eq!(
        change_state.settings_master_password_dialog_error_text,
        "wrong-current"
    );
    assert!(change_state.settings_master_password_dialog_current_visible);
    assert!(change_state.settings_master_password_dialog_new_visible);
    let change_json = serde_json::to_value(&change_state).expect("change projection serializes");
    assert_eq!(
        ShellProjection::from_value(change_json).expect("change dialog round-trips"),
        change_state
    );

    // `set`: New/Confirm visible, Current hidden; `too-short` error id.
    let set_state = ShellProjection::from_value(json!({
        "settings_master_password_dialog_visible": true,
        "settings_master_password_dialog_kind_text": "set",
        "settings_master_password_dialog_error_text": "too-short",
        "settings_master_password_dialog_current_visible": false,
        "settings_master_password_dialog_new_visible": true
    }))
    .expect("set dialog decodes");
    assert!(set_state.settings_master_password_dialog_visible);
    assert_eq!(set_state.settings_master_password_dialog_kind_text, "set");
    assert_eq!(
        set_state.settings_master_password_dialog_error_text,
        "too-short"
    );
    assert!(!set_state.settings_master_password_dialog_current_visible);
    assert!(set_state.settings_master_password_dialog_new_visible);

    // `remove`: Current visible, New hidden; `mismatch` / `current-required`
    // style validation ids are opaque strings carried verbatim.
    let remove_state = ShellProjection::from_value(json!({
        "settings_master_password_dialog_visible": true,
        "settings_master_password_dialog_kind_text": "remove",
        "settings_master_password_dialog_error_text": "current-required",
        "settings_master_password_dialog_current_visible": true,
        "settings_master_password_dialog_new_visible": false
    }))
    .expect("remove dialog decodes");
    assert!(remove_state.settings_master_password_dialog_visible);
    assert_eq!(
        remove_state.settings_master_password_dialog_kind_text,
        "remove"
    );
    assert_eq!(
        remove_state.settings_master_password_dialog_error_text,
        "current-required"
    );
    assert!(remove_state.settings_master_password_dialog_current_visible);
    assert!(!remove_state.settings_master_password_dialog_new_visible);

    // Closed after submit/cancel: visible=false, kind/error cleared.
    let mut closed = sample_projection();
    closed["settings_master_password_set"] = json!(true);
    closed["settings_master_password_dialog_visible"] = json!(false);
    closed["settings_master_password_dialog_kind_text"] = json!("");
    closed["settings_master_password_dialog_error_text"] = json!("");
    closed["settings_master_password_dialog_current_visible"] = json!(false);
    closed["settings_master_password_dialog_new_visible"] = json!(false);
    let closed_state = ShellProjection::from_value(closed).expect("closed dialog decodes");
    assert!(!closed_state.settings_master_password_dialog_visible);
    assert_eq!(closed_state.settings_master_password_dialog_kind_text, "");
    assert_eq!(closed_state.settings_master_password_dialog_error_text, "");
    assert!(!closed_state.settings_master_password_dialog_current_visible);
    assert!(!closed_state.settings_master_password_dialog_new_visible);

    // Unknown future kinds/ids stay strings (the wire never enum-restricts
    // them), so a newer Host still decodes.
    let future = ShellProjection::from_value(json!({
        "settings_master_password_dialog_visible": true,
        "settings_master_password_dialog_kind_text": "rotate",
        "settings_master_password_dialog_error_text": "future-error-id"
    }))
    .expect("unknown dialog kind/id decodes verbatim");
    assert_eq!(future.settings_master_password_dialog_kind_text, "rotate");
    assert_eq!(
        future.settings_master_password_dialog_error_text,
        "future-error-id"
    );
}

/// Phase 12: Folder Editor fields (Host `runtime/projection.rs` L2172-2183,
/// populated from `runtime/folder_editor.rs`). The three `*_fields` slices are
/// `Vec<TriStateFieldData>` with the exact Host `runtime/theme.rs` row shape
/// (11 fields, including `options`, `selected` with `-1` = unused and
/// `swatches` as `[r, g, b]` triples). `folder_editor_*` rows carry
/// `source_kind: "local-folder"` when explicit; inherited rows carry the
/// source that resolved the value (`folder` / `global` / ...).
#[test]
fn folder_editor_fields_decode_real_shapes() {
    // Idle Host projection: closed, empty rows, no status.
    let idle = ShellProjection::from_value(sample_projection()).expect("idle projection decodes");
    assert!(!idle.folder_editor_visible);
    assert!(!idle.folder_editor_is_new);
    assert_eq!(idle.folder_editor_name_text, "");
    assert_eq!(idle.folder_editor_path_text, "");
    assert_eq!(idle.folder_editor_status_text, "");
    assert_eq!(idle.folder_editor_status_kind_text, "");
    assert_eq!(idle.folder_editor_status_param_1_text, "");
    assert_eq!(idle.folder_editor_status_param_2_text, "");
    assert!(idle.folder_editor_appearance_fields.is_empty());
    assert!(idle.folder_editor_terminal_fields.is_empty());
    assert!(idle.folder_editor_logging_fields.is_empty());

    // Open Folder Editor on `Ops` after Save (status kind `folder-defaults-saved`).
    let mut open = sample_projection();
    open["folder_editor_visible"] = json!(true);
    open["folder_editor_name_text"] = json!("Ops");
    open["folder_editor_path_text"] = json!("Prod / Ops");
    open["folder_editor_status_kind_text"] = json!("folder-defaults-saved");
    open["folder_editor_status_text"] = json!("Saved folder defaults for `Ops`.");
    open["folder_editor_status_param_1_text"] = json!("Ops");
    open["folder_editor_status_param_2_text"] = json!("");
    open["folder_editor_appearance_fields"] = json!([
        {
            "key": "appearance.color_scheme",
            "label": "Color scheme",
            "hint": "Named theme (built-in or user)",
            "kind": "choice",
            "state": "explicit",
            "value": "Solarized Dark",
            "source_kind": "local-folder",
            "source_param": "",
            "options": ["gTerm Default", "Solarized Dark", "Ops Dark"],
            "selected": 1,
            "swatches": [[0, 43, 54], [253, 246, 227], [147, 161, 161], [7, 54, 66]]
        },
        {
            "key": "appearance.font_family",
            "label": "Font family",
            "hint": "System mono preset, bundled DejaVu, or an imported file",
            "kind": "choice",
            "state": "inherit",
            "value": "DejaVu Sans Mono",
            "source_kind": "folder",
            "source_param": "Prod",
            "options": ["Cascadia Mono", "DejaVu Sans Mono"],
            "selected": 1,
            "swatches": []
        },
        {
            "key": "appearance.font_size",
            "label": "Font size",
            "hint": "Logical pixels",
            "kind": "number",
            "state": "explicit",
            "value": "14",
            "source_kind": "local-folder",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        },
        {
            "key": "appearance.backup_font",
            "label": "Fallback font",
            "hint": "One optional font file tried before the bundled CJK face",
            "kind": "text",
            "state": "inherit",
            "value": "",
            "source_kind": "global",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        }
    ]);
    open["folder_editor_terminal_fields"] = json!([
        {
            "key": "terminal.scrollback_lines",
            "label": "Scrollback lines",
            "hint": "Per session",
            "kind": "number",
            "state": "explicit",
            "value": "20000",
            "source_kind": "local-folder",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        },
        {
            "key": "terminal.scrollback_max_cells",
            "label": "Scrollback memory cap",
            "hint": "Cells kept per session",
            "kind": "number",
            "state": "inherit",
            "value": "2000000",
            "source_kind": "global",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        }
    ]);
    open["folder_editor_logging_fields"] = json!([
        {
            "key": "logging.enabled",
            "label": "Session logging",
            "hint": "Write sessions to disk",
            "kind": "toggle",
            "state": "explicit",
            "value": "on",
            "source_kind": "local-folder",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        },
        {
            "key": "logging.format",
            "label": "Format",
            "hint": "Raw keeps escape sequences",
            "kind": "choice",
            "state": "inherit",
            "value": "raw",
            "source_kind": "folder",
            "source_param": "Prod",
            "options": ["raw", "sanitized"],
            "selected": 0,
            "swatches": []
        },
        {
            "key": "logging.directory",
            "label": "Directory",
            "hint": "Log output directory",
            "kind": "text",
            "state": "inherit",
            "value": "C:\\logs\\yshell",
            "source_kind": "global",
            "source_param": "",
            "options": [],
            "selected": -1,
            "swatches": []
        }
    ]);
    let state = ShellProjection::from_value(open).expect("open folder editor decodes");
    assert!(state.folder_editor_visible);
    assert_eq!(state.folder_editor_name_text, "Ops");
    assert_eq!(state.folder_editor_path_text, "Prod / Ops");
    assert_eq!(
        state.folder_editor_status_kind_text,
        "folder-defaults-saved"
    );
    assert_eq!(
        state.folder_editor_status_text,
        "Saved folder defaults for `Ops`."
    );
    assert_eq!(state.folder_editor_status_param_1_text, "Ops");
    assert_eq!(state.folder_editor_status_param_2_text, "");

    // Appearance: four tri-state rows; exact full-row shape on the explicit
    // color-scheme row (choice + swatches + selected).
    assert_eq!(state.folder_editor_appearance_fields.len(), 4);
    assert_eq!(
        state.folder_editor_appearance_fields[0],
        TriStateFieldData {
            key: "appearance.color_scheme".to_owned(),
            label: "Color scheme".to_owned(),
            hint: "Named theme (built-in or user)".to_owned(),
            kind: "choice".to_owned(),
            state: "explicit".to_owned(),
            value: "Solarized Dark".to_owned(),
            source_kind: "local-folder".to_owned(),
            source_param: String::new(),
            options: vec![
                "gTerm Default".to_owned(),
                "Solarized Dark".to_owned(),
                "Ops Dark".to_owned(),
            ],
            selected: 1,
            swatches: vec![[0, 43, 54], [253, 246, 227], [147, 161, 161], [7, 54, 66],],
        }
    );
    let font_family = &state.folder_editor_appearance_fields[1];
    assert_eq!(font_family.key, "appearance.font_family");
    assert_eq!(
        font_family.hint,
        "System mono preset, bundled DejaVu, or an imported file"
    );
    assert_eq!(font_family.kind, "choice");
    assert_eq!(font_family.state, "inherit");
    assert_eq!(font_family.value, "DejaVu Sans Mono");
    assert_eq!(font_family.source_kind, "folder");
    assert_eq!(font_family.source_param, "Prod");
    assert_eq!(
        font_family.options,
        vec!["Cascadia Mono", "DejaVu Sans Mono"]
    );
    assert_eq!(font_family.selected, 1);
    assert!(font_family.swatches.is_empty());
    let font_size = &state.folder_editor_appearance_fields[2];
    assert_eq!(font_size.key, "appearance.font_size");
    assert_eq!(font_size.kind, "number");
    assert_eq!(font_size.state, "explicit");
    assert_eq!(font_size.value, "14");
    assert_eq!(font_size.source_kind, "local-folder");
    assert_eq!(font_size.source_param, "");
    let backup_font = &state.folder_editor_appearance_fields[3];
    assert_eq!(backup_font.key, "appearance.backup_font");
    assert_eq!(backup_font.label, "Fallback font");
    assert_eq!(
        backup_font.hint,
        "One optional font file tried before the bundled CJK face"
    );
    assert_eq!(backup_font.kind, "text");
    assert_eq!(backup_font.state, "inherit");
    assert_eq!(backup_font.source_kind, "global");
    assert_eq!(backup_font.value, "");

    // Terminal: two tri-state rows (scrollback lines / memory cap).
    assert_eq!(state.folder_editor_terminal_fields.len(), 2);
    assert_eq!(
        state.folder_editor_terminal_fields[0],
        TriStateFieldData {
            key: "terminal.scrollback_lines".to_owned(),
            label: "Scrollback lines".to_owned(),
            hint: "Per session".to_owned(),
            kind: "number".to_owned(),
            state: "explicit".to_owned(),
            value: "20000".to_owned(),
            source_kind: "local-folder".to_owned(),
            source_param: String::new(),
            options: Vec::new(),
            selected: -1,
            swatches: Vec::new(),
        }
    );
    let max_cells = &state.folder_editor_terminal_fields[1];
    assert_eq!(max_cells.key, "terminal.scrollback_max_cells");
    assert_eq!(max_cells.label, "Scrollback memory cap");
    assert_eq!(max_cells.hint, "Cells kept per session");
    assert_eq!(max_cells.kind, "number");
    assert_eq!(max_cells.state, "inherit");
    assert_eq!(max_cells.value, "2000000");
    assert_eq!(max_cells.source_kind, "global");
    assert_eq!(max_cells.source_param, "");
    assert_eq!(max_cells.selected, -1);

    // Logging: enabled toggle + format choice + directory text.
    assert_eq!(state.folder_editor_logging_fields.len(), 3);
    let logging_enabled = &state.folder_editor_logging_fields[0];
    assert_eq!(logging_enabled.key, "logging.enabled");
    assert_eq!(logging_enabled.label, "Session logging");
    assert_eq!(logging_enabled.hint, "Write sessions to disk");
    assert_eq!(logging_enabled.kind, "toggle");
    assert_eq!(logging_enabled.state, "explicit");
    assert_eq!(logging_enabled.value, "on");
    assert_eq!(logging_enabled.source_kind, "local-folder");
    assert_eq!(logging_enabled.selected, -1);
    assert_eq!(
        state.folder_editor_logging_fields[1],
        TriStateFieldData {
            key: "logging.format".to_owned(),
            label: "Format".to_owned(),
            hint: "Raw keeps escape sequences".to_owned(),
            kind: "choice".to_owned(),
            state: "inherit".to_owned(),
            value: "raw".to_owned(),
            source_kind: "folder".to_owned(),
            source_param: "Prod".to_owned(),
            options: vec!["raw".to_owned(), "sanitized".to_owned()],
            selected: 0,
            swatches: Vec::new(),
        }
    );
    let logging_directory = &state.folder_editor_logging_fields[2];
    assert_eq!(logging_directory.key, "logging.directory");
    assert_eq!(logging_directory.kind, "text");
    assert_eq!(logging_directory.state, "inherit");
    assert_eq!(logging_directory.value, "C:\\logs\\yshell");
    assert_eq!(logging_directory.source_kind, "global");
    assert_eq!(logging_directory.selected, -1);

    // Round-trip: every folder_editor_* key serializes and decodes back to
    // the identical projection (no rename, no dropped row field).
    let json = serde_json::to_value(&state).expect("folder editor projection serializes");
    assert_eq!(json["folder_editor_visible"], json!(true));
    assert_eq!(json["folder_editor_name_text"], json!("Ops"));
    assert_eq!(json["folder_editor_path_text"], json!("Prod / Ops"));
    assert_eq!(
        json["folder_editor_status_kind_text"],
        json!("folder-defaults-saved")
    );
    assert_eq!(json["folder_editor_status_param_1_text"], json!("Ops"));
    assert_eq!(json["folder_editor_status_param_2_text"], json!(""));
    assert_eq!(
        json["folder_editor_appearance_fields"]
            .as_array()
            .map(Vec::len),
        Some(4)
    );
    assert_eq!(
        json["folder_editor_appearance_fields"][0]["selected"],
        json!(1)
    );
    assert_eq!(
        json["folder_editor_appearance_fields"][0]["swatches"],
        json!([[0, 43, 54], [253, 246, 227], [147, 161, 161], [7, 54, 66]])
    );
    assert_eq!(
        json["folder_editor_terminal_fields"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        json["folder_editor_logging_fields"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
    assert_eq!(
        json["folder_editor_logging_fields"][1]["options"],
        json!(["raw", "sanitized"])
    );
    assert_eq!(
        ShellProjection::from_value(json).expect("folder editor projection round-trips"),
        state
    );

    // Open on `opened` status (just opened, nothing edited yet): status kind
    // + English fallback + param_1 stay verbatim, and empty row lists decode.
    let mut opened = sample_projection();
    opened["folder_editor_visible"] = json!(true);
    opened["folder_editor_name_text"] = json!("Ops");
    opened["folder_editor_path_text"] = json!("Prod / Ops");
    opened["folder_editor_status_kind_text"] = json!("folder-defaults-opened");
    opened["folder_editor_status_text"] = json!("Opened folder defaults for `Ops`.");
    opened["folder_editor_status_param_1_text"] = json!("Ops");
    opened["folder_editor_status_param_2_text"] = json!("");
    opened["folder_editor_appearance_fields"] = json!([]);
    opened["folder_editor_terminal_fields"] = json!([]);
    opened["folder_editor_logging_fields"] = json!([]);
    let opened_state = ShellProjection::from_value(opened).expect("opened folder editor decodes");
    assert!(opened_state.folder_editor_visible);
    assert_eq!(
        opened_state.folder_editor_status_kind_text,
        "folder-defaults-opened"
    );
    assert_eq!(
        opened_state.folder_editor_status_text,
        "Opened folder defaults for `Ops`."
    );
    assert_eq!(opened_state.folder_editor_status_param_1_text, "Ops");
    assert_eq!(opened_state.folder_editor_status_param_2_text, "");
    assert!(opened_state.folder_editor_appearance_fields.is_empty());
    assert!(opened_state.folder_editor_terminal_fields.is_empty());
    assert!(opened_state.folder_editor_logging_fields.is_empty());
}

/// Phase 12 defaults: absent fields are false / empty / empty lists; unknown
/// fields (top-level and inside rows) are ignored; minimal `{}` rows decode to
/// `TriStateFieldData::default()`; the Session Editor tri-state slices are not
/// aliased by the new Folder Editor fields.
#[test]
fn phase_12_projection_groups_default_and_minimal_rows_decode() {
    let absent = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(absent, ShellProjection::default());
    // Master-password sub-dialog defaults.
    assert!(!absent.settings_master_password_dialog_visible);
    assert_eq!(absent.settings_master_password_dialog_kind_text, "");
    assert_eq!(absent.settings_master_password_dialog_error_text, "");
    assert!(!absent.settings_master_password_dialog_current_visible);
    assert!(!absent.settings_master_password_dialog_new_visible);
    // Folder Editor defaults.
    assert!(!absent.folder_editor_visible);
    assert!(!absent.folder_editor_is_new);
    assert_eq!(absent.folder_editor_name_text, "");
    assert_eq!(absent.folder_editor_path_text, "");
    assert_eq!(absent.folder_editor_status_text, "");
    assert_eq!(absent.folder_editor_status_kind_text, "");
    assert_eq!(absent.folder_editor_status_param_1_text, "");
    assert_eq!(absent.folder_editor_status_param_2_text, "");
    assert!(absent.folder_editor_appearance_fields.is_empty());
    assert!(absent.folder_editor_terminal_fields.is_empty());
    assert!(absent.folder_editor_logging_fields.is_empty());

    // Minimal rows (`{}`) default every TriStateFieldData field; unknown
    // top-level / row fields are ignored; unrelated slices stay empty.
    let minimal = ShellProjection::from_value(json!({
        "folder_editor_visible": true,
        "folder_editor_is_new": true,
        "folder_editor_name_text": "Ops",
        "folder_editor_appearance_fields": [{}],
        "folder_editor_terminal_fields": [{"key": "terminal.scrollback_lines"}],
        "folder_editor_logging_fields": [{"future_row_field": {"nested": [1, 2, 3]}}],
        "folder_editor_future_field": "ignored",
        "settings_master_password_dialog_future_field": {"nested": true}
    }))
    .expect("minimal phase-12 rows decode with unknown fields ignored");
    assert!(minimal.folder_editor_visible);
    assert!(minimal.folder_editor_is_new);
    assert_eq!(minimal.folder_editor_name_text, "Ops");
    assert_eq!(
        minimal.folder_editor_appearance_fields,
        vec![TriStateFieldData::default()]
    );
    assert_eq!(
        minimal.folder_editor_terminal_fields,
        vec![TriStateFieldData {
            key: "terminal.scrollback_lines".to_owned(),
            ..TriStateFieldData::default()
        }]
    );
    assert_eq!(
        minimal.folder_editor_logging_fields,
        vec![TriStateFieldData::default()]
    );
    assert!(minimal.editor_appearance_fields.is_empty());
    assert!(minimal.editor_terminal_fields.is_empty());
    assert_eq!(minimal.folder_editor_status_text, "");
    assert_eq!(minimal.folder_editor_status_kind_text, "");
    assert_eq!(minimal.folder_editor_status_param_1_text, "");
    assert_eq!(minimal.folder_editor_status_param_2_text, "");
    assert!(!minimal.settings_master_password_dialog_visible);
    assert_eq!(minimal.settings_master_password_dialog_kind_text, "");
    assert_eq!(minimal.settings_master_password_dialog_error_text, "");
    assert!(!minimal.settings_master_password_dialog_current_visible);
    assert!(!minimal.settings_master_password_dialog_new_visible);

    let minimal_json = serde_json::to_value(&minimal).expect("minimal projection serializes");
    assert!(minimal_json.get("folder_editor_future_field").is_none());
    assert!(minimal_json
        .get("settings_master_password_dialog_future_field")
        .is_none());
    assert!(minimal_json["folder_editor_logging_fields"][0]
        .get("future_row_field")
        .is_none());
    assert_eq!(
        ShellProjection::from_value(minimal_json).expect("minimal projection round-trips"),
        minimal
    );
}

/// Phase 16 wire: Sync Input projection fields — the nine Host
/// `terminal_sync_*` / `input_sync_*` flat fields copied 1:1 by name and type
/// from `AppProjection` (`crates/yshell-app/src/runtime/projection.rs`
/// L2350-L2369). The wire previously carried only `input_sync_active` /
/// `input_sync_mode_text` / `input_sync_target_count`; it now also carries the
/// three terminal right-click menu flags and the source-name + one-shot notice
/// kind/param fields.
///
/// Shapes mirror `crates/yshell-app/src/runtime/tests/input_sync.rs` and
/// `runtime/menus.rs::input_sync_menu_flags`: `terminal_sync_all_enabled` =
/// focused terminal is a connected SSH terminal; `terminal_sync_visible_enabled`
/// = focused terminal is already in the group (Enable/Disable copy);
/// `terminal_sync_stop_enabled` = group non-empty (same condition as
/// `input_sync_active`). `input_sync_mode_text` is `""` (no group) / `group` /
/// `paused`; `input_sync_target_count` counts the *other* members relative to
/// the focused session; `input_sync_source_name_text` is always `""` (the
/// group model has no source session); `input_sync_notice_kind_text` is `""`
/// or one of `control-broadcast` / `member-removed` / `ai-input-opt-out` with
/// its parameter in `input_sync_notice_param_text`.
#[test]
fn phase_16_input_sync_projection_fields_decode_real_shapes() {
    // ---- Absent from an empty projection: false / 0 / "" -------------------
    let absent = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert_eq!(absent, ShellProjection::default());
    assert!(!absent.terminal_sync_all_enabled);
    assert!(!absent.terminal_sync_visible_enabled);
    assert!(!absent.terminal_sync_stop_enabled);
    assert!(!absent.input_sync_active);
    assert_eq!(absent.input_sync_mode_text, "");
    assert_eq!(absent.input_sync_target_count, 0);
    assert_eq!(absent.input_sync_source_name_text, "");
    assert_eq!(absent.input_sync_notice_kind_text, "");
    assert_eq!(absent.input_sync_notice_param_text, "");

    // ---- Exact field census: 9 Host sync names exist on the wire type ------
    let default_json = serde_json::to_value(&absent).expect("projection serializes");
    let object = default_json
        .as_object()
        .expect("projection serializes as an object");
    let expected_names = [
        "terminal_sync_all_enabled",
        "terminal_sync_visible_enabled",
        "terminal_sync_stop_enabled",
        "input_sync_active",
        "input_sync_mode_text",
        "input_sync_target_count",
        "input_sync_source_name_text",
        "input_sync_notice_kind_text",
        "input_sync_notice_param_text",
    ];
    assert_eq!(expected_names.len(), 9);
    for name in expected_names {
        assert!(
            object.contains_key(name),
            "missing Sync Input field on ShellProjection: {name}"
        );
        let default_value = &default_json[name];
        assert!(
            default_value == &json!(false)
                || default_value == &json!(0)
                || default_value == &json!(""),
            "unexpected default for {name}: {default_value}"
        );
    }
    let count = |prefix: &str| object.keys().filter(|key| key.starts_with(prefix)).count();
    assert_eq!(count("terminal_sync_"), 3);
    assert_eq!(count("input_sync_"), 6);

    // ---- Running group: focused member connected, 2 other targets, notice --
    // Mirrors `group_members_broadcast_bidirectionally_in_member_order` plus a
    // control-key broadcast notice (`control-broadcast` / `Ctrl+C`).
    let running_payload = json!({
        "terminal_sync_all_enabled": true,
        "terminal_sync_visible_enabled": true,
        "terminal_sync_stop_enabled": true,
        "input_sync_active": true,
        "input_sync_mode_text": "group",
        "input_sync_target_count": 2,
        "input_sync_source_name_text": "",
        "input_sync_notice_kind_text": "control-broadcast",
        "input_sync_notice_param_text": "Ctrl+C"
    });
    let running =
        ShellProjection::from_value(running_payload.clone()).expect("running sync group decodes");
    assert!(running.terminal_sync_all_enabled);
    assert!(running.terminal_sync_visible_enabled);
    assert!(running.terminal_sync_stop_enabled);
    assert!(running.input_sync_active);
    assert_eq!(running.input_sync_mode_text, "group");
    assert_eq!(running.input_sync_target_count, 2);
    assert_eq!(running.input_sync_source_name_text, "");
    assert_eq!(running.input_sync_notice_kind_text, "control-broadcast");
    assert_eq!(running.input_sync_notice_param_text, "Ctrl+C");

    let running_json = serde_json::to_value(&running).expect("running group serializes");
    for (name, value) in running_payload
        .as_object()
        .expect("running payload is an object")
    {
        assert_eq!(&running_json[name], value, "round-trip value for {name}");
    }
    assert_eq!(
        ShellProjection::from_value(running_json).expect("running group round-trips"),
        running
    );

    // ---- Paused group: still active, flags stay on, mode reads `paused` ----
    // Mirrors `pause_keeps_the_group_but_stops_broadcast_until_resume`: the
    // group keeps its 3 members, so `input_sync_active` is true and
    // `terminal_sync_stop_enabled` stays true; the status chip mode is the only
    // projection difference. Pausing carries no one-shot notice.
    let paused = ShellProjection::from_value(json!({
        "terminal_sync_all_enabled": true,
        "terminal_sync_visible_enabled": true,
        "terminal_sync_stop_enabled": true,
        "input_sync_active": true,
        "input_sync_mode_text": "paused",
        "input_sync_target_count": 2,
        "input_sync_source_name_text": "",
        "input_sync_notice_kind_text": "",
        "input_sync_notice_param_text": ""
    }))
    .expect("paused sync group decodes");
    assert!(paused.terminal_sync_all_enabled);
    assert!(paused.terminal_sync_visible_enabled);
    assert!(paused.terminal_sync_stop_enabled);
    assert!(paused.input_sync_active, "paused group keeps its members");
    assert_eq!(paused.input_sync_mode_text, "paused");
    assert_eq!(paused.input_sync_target_count, 2);
    assert_eq!(paused.input_sync_source_name_text, "");
    assert!(paused.input_sync_notice_kind_text.is_empty());
    assert!(paused.input_sync_notice_param_text.is_empty());
    let paused_json = serde_json::to_value(&paused).expect("paused group serializes");
    assert_eq!(paused_json["input_sync_mode_text"], json!("paused"));
    assert_eq!(paused_json["terminal_sync_visible_enabled"], json!(true));
    assert_eq!(
        ShellProjection::from_value(paused_json).expect("paused group round-trips"),
        paused
    );

    // ---- Focused terminal connected but not a member (toggle only) ---------
    // `terminal_sync_all_enabled` is true (focused SSH terminal is connected),
    // while membership and the group are both empty so the other flags are
    // false and the chip fields return to their defaults.
    let idle = ShellProjection::from_value(json!({
        "terminal_sync_all_enabled": true,
        "terminal_sync_visible_enabled": false,
        "terminal_sync_stop_enabled": false,
        "input_sync_active": false,
        "input_sync_mode_text": "",
        "input_sync_target_count": 0,
        "input_sync_source_name_text": "",
        "input_sync_notice_kind_text": "",
        "input_sync_notice_param_text": ""
    }))
    .expect("connected non-member terminal decodes");
    assert!(idle.terminal_sync_all_enabled);
    assert!(!idle.terminal_sync_visible_enabled);
    assert!(!idle.terminal_sync_stop_enabled);
    assert!(!idle.input_sync_active);
    assert_eq!(idle.input_sync_mode_text, "");
    assert_eq!(idle.input_sync_target_count, 0);

    // ---- Member-removed notice + partial payload + unknown fields ignored --
    // Only the fields the Host supplied are set; every other sync field falls
    // back to its default. Unknown sync-namespaced keys are stripped.
    let partial = ShellProjection::from_value(json!({
        "input_sync_active": true,
        "input_sync_notice_kind_text": "member-removed",
        "input_sync_notice_param_text": "Session 2",
        "terminal_sync_stop_enabled": true,
        "input_sync_future_field": {"nested": true},
        "terminal_sync_future_field": ["ignored"]
    }))
    .expect("partial Sync Input payload decodes with unknown fields ignored");
    assert!(partial.input_sync_active);
    assert!(partial.terminal_sync_stop_enabled);
    assert!(!partial.terminal_sync_all_enabled);
    assert!(!partial.terminal_sync_visible_enabled);
    assert_eq!(partial.input_sync_mode_text, "");
    assert_eq!(partial.input_sync_target_count, 0);
    assert_eq!(partial.input_sync_source_name_text, "");
    assert_eq!(partial.input_sync_notice_kind_text, "member-removed");
    assert_eq!(partial.input_sync_notice_param_text, "Session 2");
    assert!(!partial.logging_active);
    let partial_json = serde_json::to_value(&partial).expect("partial projection serializes");
    assert!(partial_json.get("input_sync_future_field").is_none());
    assert!(partial_json.get("terminal_sync_future_field").is_none());
    assert!(partial_json.get("input_sync_legacy_source").is_none());
    assert_eq!(
        ShellProjection::from_value(partial_json).expect("partial projection round-trips"),
        partial
    );

    // ---- Existing sync row fields stay untouched ---------------------------
    // `sync_role_text` (tab badge) and `sync_member` / `sync_eligible` (split
    // leaf) keep their names and round-trip alongside the flat Sync Input
    // fields; this change adds fields only and does not rename or drop them.
    let rows = ShellProjection::from_value(json!({
        "tabs": [{
            "id": "tab-12345678",
            "title": "ops-1",
            "state_text": "connected",
            "connection_badge": "connected",
            "mode_text": "terminal",
            "connected": true,
            "active": true,
            "sync_role_text": "sync"
        }],
        "workspace_split": {
            "active": true,
            "leaves": [{
                "pane_id": 0,
                "tab_id": "tab-12345678",
                "mode_text": "terminal",
                "sync_member": true,
                "sync_eligible": true
            }]
        },
        "terminal_sync_all_enabled": true,
        "terminal_sync_visible_enabled": true,
        "terminal_sync_stop_enabled": true,
        "input_sync_active": true,
        "input_sync_mode_text": "group",
        "input_sync_target_count": 1
    }))
    .expect("sync rows alongside flat Sync Input fields decode");
    assert_eq!(rows.tabs[0].sync_role_text, "sync");
    assert!(rows.workspace_split.leaves[0].sync_member);
    assert!(rows.workspace_split.leaves[0].sync_eligible);
    assert!(rows.input_sync_active);
    let rows_json = serde_json::to_value(&rows).expect("rows projection serializes");
    assert_eq!(rows_json["tabs"][0]["sync_role_text"], json!("sync"));
    assert_eq!(
        rows_json["workspace_split"]["leaves"][0]["sync_member"],
        json!(true)
    );
    assert_eq!(
        rows_json["workspace_split"]["leaves"][0]["sync_eligible"],
        json!(true)
    );
    assert_eq!(
        ShellProjection::from_value(rows_json).expect("rows projection round-trips"),
        rows
    );
}

// ---- Sessions Manager (Stage A) ---------------------------------------------

#[test]
fn sessions_manager_status_fields_decode_real_shapes() {
    use yshell_gpui_wire::projection::SavedSessionStatusRow;

    // Absent fields fall back to serde defaults (old Host payloads stay
    // decodable: no count, no status rows).
    let empty = ShellProjection::from_value(json!({"session_search_text": "prod"}))
        .expect("defaults decode");
    assert_eq!(empty.saved_session_count, 0);
    assert!(empty.saved_session_status_rows.is_empty());

    // Real Host shape: `saved_session_count`, `saved_session_status_rows[]`
    // (one per saved profile, in saved-profile order).
    let rows = json!({
        "saved_session_count": 3,
        "saved_session_status_rows": [
            {"session_id": "saved-one", "state_text": "idle", "error_text": ""},
            {"session_id": "saved-prod-db", "state_text": "connected", "error_text": ""},
            {"session_id": "saved-prod-cache", "state_text": "failed", "error_text": "requires interactive authentication"}
        ]
    });
    let projection = ShellProjection::from_value(rows).expect("sessions manager fields decode");
    assert_eq!(projection.saved_session_count, 3);
    assert_eq!(
        projection.saved_session_status_rows,
        vec![
            SavedSessionStatusRow {
                session_id: "saved-one".to_owned(),
                state_text: "idle".to_owned(),
                error_text: String::new(),
            },
            SavedSessionStatusRow {
                session_id: "saved-prod-db".to_owned(),
                state_text: "connected".to_owned(),
                error_text: String::new(),
            },
            SavedSessionStatusRow {
                session_id: "saved-prod-cache".to_owned(),
                state_text: "failed".to_owned(),
                error_text: "requires interactive authentication".to_owned(),
            },
        ]
    );

    // Missing fields inside a status row default tolerantly (serde default),
    // while wrong types are rejected rather than silently coerced.
    let partial = ShellProjection::from_value(json!({
        "saved_session_status_rows": [{"session_id": "saved-one"}]
    }))
    .expect("partial status rows decode");
    assert_eq!(partial.saved_session_status_rows.len(), 1);
    assert_eq!(partial.saved_session_status_rows[0].state_text, "");
    assert_eq!(partial.saved_session_status_rows[0].error_text, "");

    for wrong in [
        json!({"saved_session_count": "3"}),
        json!({"saved_session_count": 3.5}),
        json!({"saved_session_status_rows": "3 rows"}),
        json!({"saved_session_status_rows": {"session_id": "saved-one"}}),
        json!({"saved_session_status_rows": [{"session_id": 1}]}),
        json!({"saved_session_status_rows": [{"session_id": "saved-one", "state_text": 1}]}),
        json!({"saved_session_status_rows": [{"session_id": "saved-one", "error_text": false}]}),
    ] {
        assert!(
            ShellProjection::from_value(wrong.clone()).is_err(),
            "wrong type must not be coerced: {wrong}"
        );
    }

    // Round-trip: the status fields survive serialize -> decode unchanged and
    // never interfere with the existing tree fields.
    let mut full = projection.clone();
    full.session_tree_rows = vec![SessionTreeRow {
        kind: "session".to_owned(),
        depth: 1,
        label: "One".to_owned(),
        detail: "one.example.test".to_owned(),
        id: "saved-one".to_owned(),
        expanded: false,
        selected: false,
        icon_name: "terminal".to_owned(),
        session_type: "ssh".to_owned(),
    }];
    full.session_search_text = "prod".to_owned();
    let encoded = serde_json::to_value(&full).expect("projection serializes");
    assert_eq!(encoded["saved_session_count"], json!(3));
    assert_eq!(
        encoded["saved_session_status_rows"][0]["session_id"],
        json!("saved-one")
    );
    assert_eq!(
        ShellProjection::from_value(encoded).expect("round-trips"),
        full
    );
}

#[test]
fn quick_commands_projection_fields_decode_real_shapes() {
    // Defaults: every Quick Commands field is absent-tolerant and defaults to
    // "no rows / no dialog / run disabled".
    let empty = ShellProjection::from_value(json!({})).expect("empty projection");
    assert!(empty.quick_command_rows.is_empty());
    assert_eq!(empty.quick_command_count, 0);
    assert!(!empty.quick_command_run_enabled);
    assert!(!empty.quick_command_editor_visible);
    assert!(empty.quick_command_editor_id_text.is_empty());
    assert!(empty.quick_command_editor_label_text.is_empty());
    assert!(empty.quick_command_editor_command_text.is_empty());
    assert!(empty.quick_command_editor_error_text.is_empty());
    assert!(!empty.quick_command_delete_visible);
    assert!(empty.quick_command_delete_id_text.is_empty());
    assert!(empty.quick_command_delete_label_text.is_empty());

    // Real Host `AppProjection` shape: persisted rows in display order, run
    // enablement, add/edit editor fields and delete-confirm fields.
    let raw = json!({
        "commands_visible": true,
        "quick_command_rows": [
            {"id": "quick-command-10000001", "label": "List files", "command": "ls -la"},
            {"id": "quick-command-10000002", "label": "Disk usage", "command": "df -h"}
        ],
        "quick_command_count": 2,
        "quick_command_run_enabled": true,
        "quick_command_editor_visible": true,
        "quick_command_editor_id_text": "quick-command-10000001",
        "quick_command_editor_label_text": "List all",
        "quick_command_editor_command_text": "ls -al",
        "quick_command_editor_error_text": "",
        "quick_command_delete_visible": true,
        "quick_command_delete_id_text": "quick-command-10000002",
        "quick_command_delete_label_text": "Disk usage"
    });
    let model = ShellProjection::from_value(raw).expect("quick command projection");
    assert!(model.commands_visible);
    assert_eq!(model.quick_command_rows.len(), 2);
    assert_eq!(
        model.quick_command_rows[0],
        yshell_gpui_wire::projection::QuickCommandRow {
            id: "quick-command-10000001".to_owned(),
            label: "List files".to_owned(),
            command: "ls -la".to_owned(),
            group_id: String::new(),
        }
    );
    assert_eq!(model.quick_command_rows[1].label, "Disk usage");
    assert_eq!(model.quick_command_rows[1].command, "df -h");
    assert_eq!(model.quick_command_count, 2);
    assert!(model.quick_command_run_enabled);
    assert!(model.quick_command_editor_visible);
    assert_eq!(model.quick_command_editor_id_text, "quick-command-10000001");
    assert_eq!(model.quick_command_editor_label_text, "List all");
    assert_eq!(model.quick_command_editor_command_text, "ls -al");
    assert!(model.quick_command_editor_error_text.is_empty());
    assert!(model.quick_command_delete_visible);
    assert_eq!(model.quick_command_delete_id_text, "quick-command-10000002");
    assert_eq!(model.quick_command_delete_label_text, "Disk usage");
    let encoded = serde_json::to_value(&model).expect("projection serializes");
    assert_eq!(
        ShellProjection::from_value(encoded).expect("round-trips"),
        model
    );

    // Minimal add-dialog projection: only the editor fields are present.
    let add_dialog = ShellProjection::from_value(json!({
        "quick_command_rows": [],
        "quick_command_count": 0,
        "quick_command_editor_visible": true,
        "quick_command_editor_label_text": "",
        "quick_command_editor_error_text": "A quick command name is required."
    }))
    .expect("add dialog projection");
    assert!(add_dialog.quick_command_rows.is_empty());
    assert!(add_dialog.quick_command_editor_visible);
    assert!(add_dialog.quick_command_editor_id_text.is_empty());
    assert_eq!(
        add_dialog.quick_command_editor_error_text,
        "A quick command name is required."
    );
    assert!(!add_dialog.quick_command_delete_visible);
    assert!(!add_dialog.quick_command_run_enabled);

    // Present fields with the wrong JSON type must fail, not silently default.
    let bad_payloads = [
        json!({"quick_command_rows": {"id": "quick-command-1"}}),
        json!({"quick_command_rows": [{"label": 1}]}),
        json!({"quick_command_rows": [{"command": ["ls"]}]}),
        json!({"quick_command_count": "2"}),
        json!({"quick_command_run_enabled": "true"}),
        json!({"quick_command_editor_visible": 1}),
        json!({"quick_command_editor_id_text": 7}),
        json!({"quick_command_editor_label_text": 5}),
        json!({"quick_command_editor_command_text": false}),
        json!({"quick_command_editor_error_text": []}),
        json!({"quick_command_delete_visible": "false"}),
        json!({"quick_command_delete_id_text": 7}),
        json!({"quick_command_delete_label_text": null}),
    ];
    for payload in bad_payloads {
        assert!(
            ShellProjection::from_value(payload.clone()).is_err(),
            "wrong-typed quick command payload must fail: {payload}"
        );
    }
}

#[test]
fn quick_command_groups_projection_fields_decode_real_shapes() {
    // Defaults: grouping fields are absent-tolerant, so legacy flat Host
    // projections (and old fixtures) decode with no groups and ungrouped rows.
    let empty = ShellProjection::from_value(json!({})).expect("empty projection");
    assert!(empty.quick_command_groups.is_empty());
    assert_eq!(empty.quick_command_group_count, 0);
    assert!(!empty.quick_command_group_editor_visible);
    assert!(empty.quick_command_group_editor_id_text.is_empty());
    assert!(empty.quick_command_group_editor_name_text.is_empty());
    assert!(empty.quick_command_group_editor_error_text.is_empty());
    assert!(!empty.quick_command_group_delete_visible);
    assert!(empty.quick_command_group_delete_id_text.is_empty());
    assert!(empty.quick_command_group_delete_name_text.is_empty());
    assert_eq!(empty.quick_command_group_delete_command_count, 0);
    assert!(!empty.quick_command_move_visible);
    assert!(empty.quick_command_move_id_text.is_empty());
    assert!(empty.quick_command_move_label_text.is_empty());

    // Real Host `AppProjection` shape with groups: persisted group order,
    // per-row `group_id`, group editor/delete fields and move picker fields.
    let raw = json!({
        "commands_visible": true,
        "quick_command_groups": [
            {"id": "quick-command-group-10000001", "name": "Docker"},
            {"id": "quick-command-group-10000002", "name": "Logs"}
        ],
        "quick_command_group_count": 2,
        "quick_command_rows": [
            {"id": "quick-command-10000001", "label": "List containers", "command": "docker ps -a", "group_id": "quick-command-group-10000001"},
            {"id": "quick-command-10000002", "label": "Tail syslog", "command": "tail -f /var/log/syslog", "group_id": "quick-command-group-10000002"},
            {"id": "quick-command-10000003", "label": "Uptime", "command": "uptime"}
        ],
        "quick_command_count": 3,
        "quick_command_group_editor_visible": true,
        "quick_command_group_editor_id_text": "quick-command-group-10000001",
        "quick_command_group_editor_name_text": "Containers",
        "quick_command_group_editor_error_text": "",
        "quick_command_group_delete_visible": true,
        "quick_command_group_delete_id_text": "quick-command-group-10000001",
        "quick_command_group_delete_name_text": "Containers",
        "quick_command_group_delete_command_count": 1,
        "quick_command_move_visible": true,
        "quick_command_move_id_text": "quick-command-10000003",
        "quick_command_move_label_text": "Uptime"
    });
    let model = ShellProjection::from_value(raw).expect("quick command group projection");
    assert_eq!(model.quick_command_groups.len(), 2);
    assert_eq!(
        model.quick_command_groups[0],
        yshell_gpui_wire::projection::QuickCommandGroup {
            id: "quick-command-group-10000001".to_owned(),
            name: "Docker".to_owned(),
        }
    );
    assert_eq!(model.quick_command_groups[1].name, "Logs");
    assert_eq!(model.quick_command_group_count, 2);
    assert_eq!(
        model.quick_command_rows[0].group_id,
        "quick-command-group-10000001"
    );
    assert_eq!(
        model.quick_command_rows[1].group_id,
        "quick-command-group-10000002"
    );
    assert_eq!(
        model.quick_command_rows[2].group_id, "",
        "a legacy row without `group_id` decodes as ungrouped"
    );
    assert!(model.quick_command_group_editor_visible);
    assert_eq!(
        model.quick_command_group_editor_id_text,
        "quick-command-group-10000001"
    );
    assert_eq!(model.quick_command_group_editor_name_text, "Containers");
    assert!(model.quick_command_group_editor_error_text.is_empty());
    assert!(model.quick_command_group_delete_visible);
    assert_eq!(
        model.quick_command_group_delete_id_text,
        "quick-command-group-10000001"
    );
    assert_eq!(model.quick_command_group_delete_name_text, "Containers");
    assert_eq!(model.quick_command_group_delete_command_count, 1);
    assert!(model.quick_command_move_visible);
    assert_eq!(model.quick_command_move_id_text, "quick-command-10000003");
    assert_eq!(model.quick_command_move_label_text, "Uptime");
    let encoded = serde_json::to_value(&model).expect("projection serializes");
    assert_eq!(
        ShellProjection::from_value(encoded).expect("round-trips"),
        model
    );

    // Present fields with the wrong JSON type must fail, not silently default.
    let bad_payloads = [
        json!({"quick_command_groups": {"id": "g"}}),
        json!({"quick_command_groups": [{"id": 1}]}),
        json!({"quick_command_groups": [{"name": ["Docker"]}]}),
        json!({"quick_command_group_count": "2"}),
        json!({"quick_command_rows": [{"group_id": 5}]}),
        json!({"quick_command_group_editor_visible": 1}),
        json!({"quick_command_group_editor_id_text": 7}),
        json!({"quick_command_group_editor_name_text": false}),
        json!({"quick_command_group_editor_error_text": []}),
        json!({"quick_command_group_delete_visible": "false"}),
        json!({"quick_command_group_delete_id_text": 7}),
        json!({"quick_command_group_delete_name_text": null}),
        json!({"quick_command_group_delete_command_count": "1"}),
        json!({"quick_command_move_visible": "true"}),
        json!({"quick_command_move_id_text": 7}),
        json!({"quick_command_move_label_text": []}),
    ];
    for payload in bad_payloads {
        assert!(
            ShellProjection::from_value(payload.clone()).is_err(),
            "wrong-typed quick command group payload must fail: {payload}"
        );
    }
}

#[test]
fn reduce_motion_projects_true_false_and_rejects_wrong_types() {
    // Stage B / B4: Host `settings_reduce_motion` mirrors `[ui] reduce_motion`.
    // Absent/`{}` defaults to false (motion allowed); a real `true` projection
    // and the round-trip keep the boolean; strings/ints/null are not coerced.
    let missing = ShellProjection::from_json("{}").expect("empty decodes");
    assert!(!missing.settings_reduce_motion);

    let on = ShellProjection::from_json(r#"{"settings_reduce_motion": true}"#)
        .expect("reduce motion true decodes");
    assert!(on.settings_reduce_motion);
    let encoded = serde_json::to_value(&on).expect("encode");
    assert_eq!(encoded["settings_reduce_motion"], json!(true));
    assert_eq!(
        ShellProjection::from_value(encoded).expect("round-trip"),
        on
    );

    let off = ShellProjection::from_json(r#"{"settings_reduce_motion": false}"#)
        .expect("reduce motion false decodes");
    assert!(!off.settings_reduce_motion);

    for payload in [
        json!({"settings_reduce_motion": "true"}),
        json!({"settings_reduce_motion": 1}),
        json!({"settings_reduce_motion": null}),
        json!({"settings_reduce_motion": ["true"]}),
    ] {
        assert!(
            ShellProjection::from_value(payload.clone()).is_err(),
            "wrong-typed reduce motion payload must fail: {payload}"
        );
    }
}

#[test]
fn layout_maps_drag_indicator_scale_and_split_handles() {
    // Stage B / B3: the render-relevant layout fields the Host computes for
    // D40 panel drags and paired split handles are no longer dropped by the
    // wire. Absent layout keeps defaults (`drag_indicator: None`, scale 0,
    // no handles); a populated Host-shaped layout round-trips verbatim.
    let empty = ShellProjection::from_json("{}").expect("empty decodes");
    assert!(empty.layout.drag_indicator.is_none());
    assert_eq!(empty.layout.layout_drag_scale_permille, 0);
    assert!(empty.layout.split_handles.is_empty());

    let raw = json!({
        "layout": {
            "left_width_px": 260,
            "right_width_px": 300,
            "layout_drag_scale_permille": 437,
            "split_handles": [
                {"side": "left", "boundary": 0, "x": 36, "y": 240, "width": 260, "height": 4},
                {"side": "bottom", "boundary": 0, "x": 528, "y": 560, "width": 4, "height": 180}
            ],
            "drag_indicator": {"x": 2, "y": 4, "width": 32, "height": 204}
        }
    });
    let projection = ShellProjection::from_value(raw).expect("drag layout decodes");
    let layout = &projection.layout;
    assert_eq!(layout.layout_drag_scale_permille, 437);
    assert_eq!(layout.split_handles.len(), 2);
    assert_eq!(layout.split_handles[0].side, "left");
    assert_eq!(layout.split_handles[0].boundary, 0);
    assert_eq!(layout.split_handles[0].x, 36);
    assert_eq!(layout.split_handles[0].y, 240);
    assert_eq!(layout.split_handles[0].width, 260);
    assert_eq!(layout.split_handles[0].height, 4);
    assert_eq!(layout.split_handles[1].side, "bottom");
    assert_eq!(layout.split_handles[1].width, 4);
    let indicator = layout.drag_indicator.expect("indicator mapped");
    assert_eq!((indicator.x, indicator.y), (2, 4));
    assert_eq!((indicator.width, indicator.height), (32, 204));
    let model = projection.read_model();
    assert_eq!(model.layout, projection.layout);
    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["layout"]["layout_drag_scale_permille"], json!(437));
    assert_eq!(encoded["layout"]["drag_indicator"]["height"], json!(204));
    assert_eq!(
        ShellProjection::from_value(encoded).expect("round-trip"),
        projection
    );

    // Null indicator (Host serializes `None` as `null`) decodes to `None`.
    let cleared = ShellProjection::from_value(json!({
        "layout": {"layout_drag_scale_permille": 1000, "drag_indicator": null}
    }))
    .expect("null indicator decodes");
    assert!(cleared.layout.drag_indicator.is_none());
    assert_eq!(cleared.layout.layout_drag_scale_permille, 1000);

    // Wrong-typed drag fields are rejected like the other typed wire fields.
    for payload in [
        json!({"layout": {"drag_indicator": 1}}),
        json!({"layout": {"layout_drag_scale_permille": "1000"}}),
        json!({"layout": {"split_handles": "left"}}),
    ] {
        assert!(
            ShellProjection::from_value(payload.clone()).is_err(),
            "wrong-typed drag layout payload must fail: {payload}"
        );
    }
}

/// B5: the Host-projected language preference and the primary status kind +
/// parameters are typed wire fields. The Shell never invents them: it reads
/// `settings_language_text` (`system` / `zh-CN` / `en-US`) and `status_kind` /
/// `status_param_1` / `status_param_2` from these values, then renders the
/// active catalog.
#[test]
fn language_and_primary_status_fields_round_trip_on_the_wire() {
    for language in ["system", "zh-CN", "en-US"] {
        let mut projection = ShellProjection::from_value(json!({
            "settings_language_text": language,
            "status_text": "Connected to alice@edge-01.",
            "status_kind": "session-connected",
            "status_param_1": "alice@edge-01",
            "status_param_2": ""
        }))
        .expect("language projection decodes");
        assert_eq!(projection.settings_language_text, language);
        assert_eq!(projection.status_kind, "session-connected");
        assert_eq!(projection.status_param_1, "alice@edge-01");
        assert_eq!(projection.status_param_2, "");
        // The raw Host sentence stays available as the English fallback.
        assert_eq!(projection.status_text, "Connected to alice@edge-01.");
        let encoded = serde_json::to_value(&projection).expect("encode");
        assert_eq!(encoded["settings_language_text"], json!(language));
        assert_eq!(encoded["status_kind"], json!("session-connected"));
        assert_eq!(encoded["status_param_1"], json!("alice@edge-01"));
        assert_eq!(encoded["status_param_2"], json!(""));
        let decoded = ShellProjection::from_value(encoded).expect("round-trip");
        assert_eq!(decoded, projection);
        // Reassigning only the language preference leaves the status untouched.
        projection.settings_language_text = "en-US".to_owned();
        assert_eq!(projection.status_kind, "session-connected");
    }

    // Legacy/minimal projections omit the fields: defaults are empty, and the
    // GPUI view resolves an empty preference/kind through its documented
    // fallbacks (system locale, raw status_text) instead of inventing values.
    let minimal = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert_eq!(minimal.settings_language_text, "");
    assert_eq!(minimal.status_kind, "");
    assert_eq!(minimal.status_param_1, "");
    assert_eq!(minimal.status_param_2, "");
}

/// Stage E / E11: scrollbar geometry + terminal click policy fields.
///
/// The Host `AppProjection` already emits `terminal_scroll_offset: u64`,
/// `terminal_scrollback_lines: i32` and the `settings_terminal_*_click_index`
/// fields; the read-only wire slice now carries them so the GPUI overlay
/// scrollbar and middle/right-click policies can follow the Host instead of
/// guessing. Missing values default to 0 (live view / no scrollback / paste
/// middle click / context-menu right click), never to a fabricated scrollback.
#[test]
fn terminal_scroll_geometry_and_click_policy_fields_decode_and_roundtrip() {
    let projection = ShellProjection::from_value(json!({
        "terminal_scroll_offset": 37,
        "terminal_scrollback_lines": 412,
        "terminal_viewport_columns": 66,
        "terminal_viewport_rows": 37,
        "terminal_selection_characters": 1234,
        "terminal_selection_lines": 17,
        "settings_terminal_middle_click_index": 1,
        "settings_terminal_right_click_index": 2,
        "settings_terminal_default_click_index": 0
    }))
    .expect("terminal interaction projection decodes");
    assert_eq!(projection.terminal_scroll_offset, 37);
    assert_eq!(projection.terminal_scrollback_lines, 412);
    assert_eq!(projection.terminal_viewport_columns, 66);
    assert_eq!(projection.terminal_viewport_rows, 37);
    assert_eq!(projection.terminal_selection_characters, 1234);
    assert_eq!(projection.terminal_selection_lines, 17);
    assert_eq!(projection.settings_terminal_middle_click_index, 1);
    assert_eq!(projection.settings_terminal_right_click_index, 2);

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["terminal_scroll_offset"], json!(37));
    assert_eq!(encoded["terminal_scrollback_lines"], json!(412));
    assert_eq!(encoded["terminal_selection_characters"], json!(1234));
    assert_eq!(encoded["terminal_selection_lines"], json!(17));
    let decoded = ShellProjection::from_value(encoded).expect("round-trip");
    assert_eq!(decoded, projection);

    // Older/partial Host payloads: every new field defaults to 0 (no
    // scrollback => no scrollbar; the historical click behaviours).
    let minimal = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert_eq!(minimal.terminal_scroll_offset, 0);
    assert_eq!(minimal.terminal_scrollback_lines, 0);
    assert_eq!(minimal.terminal_selection_characters, 0);
    assert_eq!(minimal.terminal_selection_lines, 0);
    assert_eq!(minimal.settings_terminal_middle_click_index, 0);
    assert_eq!(minimal.settings_terminal_right_click_index, 0);
    // An offset without scrollback still decodes; the view hides the scrollbar
    // because total_lines <= viewport rows, and never underflows.
    let stale = ShellProjection::from_value(json!({
        "terminal_scroll_offset": 9,
        "terminal_viewport_rows": 24
    }))
    .expect("stale offset decodes");
    assert_eq!(stale.terminal_scroll_offset, 9);
    assert_eq!(stale.terminal_scrollback_lines, 0);
}

#[test]
fn sftp_local_directory_visibility_and_download_settings_decode_with_safe_defaults() {
    // Older Host payloads do not carry the field: the local pane stays visible.
    let minimal = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert!(minimal.sftp_show_local_directory);
    assert!(!minimal.settings_sftp_show_local_directory);
    assert_eq!(minimal.settings_sftp_download_directory_text, "");

    let projection = ShellProjection::from_value(json!({
        "sftp_show_local_directory": false,
        "settings_sftp_show_local_directory": false,
        "settings_sftp_download_directory_text": "D:\\Downloads\\yshell"
    }))
    .expect("SFTP directory settings decode");
    assert!(!projection.sftp_show_local_directory);
    assert!(!projection.settings_sftp_show_local_directory);
    assert_eq!(
        projection.settings_sftp_download_directory_text,
        "D:\\Downloads\\yshell"
    );

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["sftp_show_local_directory"], json!(false));
    assert_eq!(encoded["settings_sftp_show_local_directory"], json!(false));
    assert_eq!(
        encoded["settings_sftp_download_directory_text"],
        json!("D:\\Downloads\\yshell")
    );
    let decoded = ShellProjection::from_value(encoded).expect("round-trip");
    assert_eq!(decoded, projection);
}

#[test]
fn keymap_overrides_decode_map_roundtrip_and_reject_wrong_types() {
    use std::collections::BTreeMap;

    let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(empty.keymap_overrides.is_empty());

    let projection = ShellProjection::from_value(json!({
        "keymap_overrides": {
            "find.open@app": "ctrl-alt-f",
            "find.open@window": "",
            "session.save@app": ""
        }
    }))
    .expect("keymap overrides decode");
    let mut expected = BTreeMap::new();
    expected.insert("find.open@app".to_owned(), "ctrl-alt-f".to_owned());
    expected.insert("find.open@window".to_owned(), String::new());
    expected.insert("session.save@app".to_owned(), String::new());
    assert_eq!(projection.keymap_overrides, expected);
    // Explicit clears stay present as empty strings; missing ids stay absent.
    assert_eq!(
        projection.keymap_overrides.get("find.open@window"),
        Some(&String::new())
    );
    assert!(!projection.keymap_overrides.contains_key("tab.close@app"));

    let encoded = serde_json::to_value(&projection).expect("encode keymap overrides");
    assert_eq!(
        encoded["keymap_overrides"]["find.open@app"],
        json!("ctrl-alt-f")
    );
    assert_eq!(encoded["keymap_overrides"]["find.open@window"], json!(""));
    let decoded = ShellProjection::from_value(encoded).expect("keymap overrides round-trip");
    assert_eq!(decoded.keymap_overrides, expected);

    for bad in [
        json!({"keymap_overrides": "ctrl-alt-f"}),
        json!({"keymap_overrides": ["ctrl-alt-f"]}),
        json!({"keymap_overrides": {"find.open@app": 7}}),
        json!({"keymap_overrides": {"find.open@app": null}}),
    ] {
        assert!(
            ShellProjection::from_value(bad.clone()).is_err(),
            "wrong shape must error: {bad}"
        );
    }
}

/// Status-bar terminal data-flow indicator (uplink input / downlink output).
///
/// The Host `AppProjection` computes both booleans for the projected window's
/// active terminal; the read-only wire slice carries them 1:1. Missing fields
/// on older Host payloads default to idle (`false`), and wrong JSON types must
/// fail instead of silently decoding as idle.
#[test]
fn terminal_dataflow_activity_fields_decode_and_roundtrip() {
    // Idle by default: empty / legacy payloads never fabricate flowing data.
    let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(!idle.terminal_input_activity);
    assert!(!idle.terminal_output_activity);
    assert_eq!(idle, ShellProjection::default());

    // One direction at a time, then both together.
    let input_only = ShellProjection::from_value(json!({
        "terminal_input_activity": true,
        "terminal_output_activity": false
    }))
    .expect("input-only activity decodes");
    assert!(input_only.terminal_input_activity);
    assert!(!input_only.terminal_output_activity);

    let output_only = ShellProjection::from_value(json!({
        "terminal_input_activity": false,
        "terminal_output_activity": true
    }))
    .expect("output-only activity decodes");
    assert!(!output_only.terminal_input_activity);
    assert!(output_only.terminal_output_activity);

    let both = ShellProjection::from_value(json!({
        "terminal_input_activity": true,
        "terminal_output_activity": true
    }))
    .expect("bidirectional activity decodes");
    assert!(both.terminal_input_activity);
    assert!(both.terminal_output_activity);

    // Encoded field names are the Host's flat field names, and the shape
    // round-trips unchanged.
    let encoded = serde_json::to_value(&both).expect("encode");
    assert_eq!(encoded["terminal_input_activity"], json!(true));
    assert_eq!(encoded["terminal_output_activity"], json!(true));
    let decoded = ShellProjection::from_value(encoded).expect("round-trip");
    assert_eq!(decoded, both);

    let encoded = serde_json::to_value(&input_only).expect("encode input-only");
    assert_eq!(encoded["terminal_input_activity"], json!(true));
    assert_eq!(encoded["terminal_output_activity"], json!(false));
    let decoded = ShellProjection::from_value(encoded).expect("round-trip input-only");
    assert_eq!(decoded, input_only);

    // Present fields with the wrong JSON type must fail, not silently default.
    for bad in [
        json!({"terminal_input_activity": "true"}),
        json!({"terminal_input_activity": 1}),
        json!({"terminal_input_activity": null}),
        json!({"terminal_output_activity": "false"}),
        json!({"terminal_output_activity": 0}),
        json!({"terminal_output_activity": []}),
    ] {
        assert!(
            ShellProjection::from_value(bad.clone()).is_err(),
            "wrong-typed data-flow payload must fail: {bad}"
        );
    }
}

#[test]
fn stage_f_default_projection_matches_empty_json_with_legacy_true_flags() {
    let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
    let default = ShellProjection::default();
    assert_eq!(empty, default);
    assert!(empty.new_page_quick_connect);
    assert!(empty.sftp_show_local_directory);
    assert!(default.new_page_quick_connect);
    assert!(default.sftp_show_local_directory);

    let encoded = serde_json::to_value(&default).expect("default encodes");
    assert_eq!(encoded["new_page_quick_connect"], json!(true));
    assert_eq!(encoded["sftp_show_local_directory"], json!(true));

    let off = ShellProjection::from_json(r#"{"new_page_quick_connect": false}"#)
        .expect("explicit false decodes");
    assert!(!off.new_page_quick_connect);
    assert!(off.sftp_show_local_directory);
    assert_ne!(off, default);
    let off_encoded = serde_json::to_value(&off).expect("encode");
    assert_eq!(off_encoded["new_page_quick_connect"], json!(false));
}

#[test]
fn stage_f_tab_local_shell_fallback_and_session_type_contract() {
    let projection = ShellProjection::from_value(json!({
        "tabs": [{
            "id": "tab-12345678",
            "title": "web-01 (local)",
            "state_text": "idle",
            "connection_badge": "disconnected",
            "mode_text": "terminal",
            "connected": false,
            "active": true,
            "logging": false,
            "sync_role_text": "",
            "unread": 0,
            "icon_name": "terminal",
            "ai_origin": false,
            "local_shell_fallback": true
        }],
        "session_tree_rows": [
            {
                "kind": "folder",
                "depth": 0,
                "label": "Saved Sessions",
                "detail": "1",
                "id": "saved-sessions",
                "expanded": true,
                "selected": false,
                "icon_name": "",
                "session_type": ""
            },
            {
                "kind": "session",
                "depth": 1,
                "label": "Serial console",
                "detail": "COM7",
                "id": "saved-session-12345678",
                "expanded": false,
                "selected": true,
                "icon_name": "terminal",
                "session_type": "serial"
            }
        ]
    }))
    .expect("fallback tab and tree rows decode");
    assert!(projection.tabs[0].local_shell_fallback);
    assert!(!projection.tabs[0].connected);
    assert_eq!(projection.tabs[0].connection_badge, "disconnected");
    assert!(projection.session_tree_rows[0].session_type.is_empty());
    assert_eq!(projection.session_tree_rows[1].session_type, "serial");
    assert_eq!(projection.session_tree_rows[1].label, "Serial console");

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["tabs"][0]["local_shell_fallback"], json!(true));
    assert_eq!(
        encoded["session_tree_rows"][1]["session_type"],
        json!("serial")
    );
    let decoded = ShellProjection::from_value(encoded).expect("round-trips");
    assert_eq!(decoded, projection);

    let minimal = ShellProjection::from_value(json!({
        "tabs": [{"id": "tab-87654321"}],
        "session_tree_rows": [{"kind": "folder"}]
    }))
    .expect("minimal rows decode");
    assert!(!minimal.tabs[0].local_shell_fallback);
    assert!(minimal.session_tree_rows[0].session_type.is_empty());

    for wrong in [
        json!({"tabs": [{"id": "x", "local_shell_fallback": "true"}]}),
        json!({"session_tree_rows": [{"kind": "session", "session_type": 1}]}),
    ] {
        assert!(
            ShellProjection::from_value(wrong.clone()).is_err(),
            "wrong type must not be coerced: {wrong}"
        );
    }
}

#[test]
fn stage_f_quick_connect_protocol_fields_and_view_contract() {
    let projection = ShellProjection::from_value(json!({
        "quick_connect_visible": true,
        "quick_connect_input_text": "serial",
        "quick_connect_history_enabled": true,
        "quick_connect_protocol": "serial",
        "quick_connect_fields": [
            {
                "id": "host",
                "label": "Host",
                "value": "serial.example",
                "kind": "text",
                "placeholder": "host or IP",
                "options": []
            },
            {
                "id": "baud",
                "label": "Baud rate",
                "value": "115200",
                "kind": "choice",
                "placeholder": "",
                "options": [
                    {"id": "9600", "label": "9600"},
                    {"id": "115200", "label": "115200"}
                ]
            }
        ]
    }))
    .expect("quick connect form fields decode");
    assert_eq!(projection.quick_connect_protocol, "serial");
    assert_eq!(
        projection.quick_connect_fields,
        vec![
            QuickConnectFieldData {
                id: "host".to_owned(),
                label: "Host".to_owned(),
                value: "serial.example".to_owned(),
                kind: "text".to_owned(),
                placeholder: "host or IP".to_owned(),
                options: Vec::new(),
            },
            QuickConnectFieldData {
                id: "baud".to_owned(),
                label: "Baud rate".to_owned(),
                value: "115200".to_owned(),
                kind: "choice".to_owned(),
                placeholder: String::new(),
                options: vec![
                    QuickConnectOptionData {
                        id: "9600".to_owned(),
                        label: "9600".to_owned(),
                    },
                    QuickConnectOptionData {
                        id: "115200".to_owned(),
                        label: "115200".to_owned(),
                    },
                ],
            },
        ]
    );

    let view = projection.quick_connect();
    assert!(view.visible);
    assert_eq!(view.input_text, "serial");
    assert_eq!(view.protocol, "serial");
    assert_eq!(view.fields, projection.quick_connect_fields);
    assert_eq!(view.fields.len(), 2);
    assert_eq!(view.fields[1].options[1].id, "115200");

    let view_encoded = serde_json::to_value(&view).expect("view encodes");
    assert_eq!(view_encoded["protocol"], json!("serial"));
    assert_eq!(view_encoded["fields"][0]["id"], json!("host"));
    assert_eq!(view_encoded["fields"][1]["options"][0]["id"], json!("9600"));
    let decoded_view = serde_json::from_value::<QuickConnectView>(view_encoded)
        .expect("quick connect view decodes");
    assert_eq!(decoded_view, view);

    let minimal = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert!(minimal.quick_connect_protocol.is_empty());
    assert!(minimal.quick_connect_fields.is_empty());
    let minimal_view = minimal.quick_connect();
    assert!(minimal_view.protocol.is_empty());
    assert!(minimal_view.fields.is_empty());
    assert_eq!(minimal_view, QuickConnectView::default());
}

#[test]
fn stage_f_connection_toolbar_and_new_page_flag_contract() {
    let projection = ShellProjection::from_value(json!({
        "connection_toolbar_disconnect_enabled": true,
        "connection_toolbar_reconnect_enabled": true,
        "connection_toolbar_save_session_enabled": true,
        "connection_toolbar_encoding_enabled": true,
        "connection_toolbar_encoding_id": "gbk",
        "new_page_quick_connect": false
    }))
    .expect("connection toolbar fields decode");
    assert!(projection.connection_toolbar_disconnect_enabled);
    assert!(projection.connection_toolbar_reconnect_enabled);
    assert!(projection.connection_toolbar_save_session_enabled);
    assert!(projection.connection_toolbar_encoding_enabled);
    assert_eq!(projection.connection_toolbar_encoding_id, "gbk");
    assert!(!projection.new_page_quick_connect);

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(
        encoded["connection_toolbar_disconnect_enabled"],
        json!(true)
    );
    assert_eq!(encoded["connection_toolbar_reconnect_enabled"], json!(true));
    assert_eq!(
        encoded["connection_toolbar_save_session_enabled"],
        json!(true)
    );
    assert_eq!(encoded["connection_toolbar_encoding_enabled"], json!(true));
    assert_eq!(encoded["connection_toolbar_encoding_id"], json!("gbk"));
    assert_eq!(encoded["new_page_quick_connect"], json!(false));
    let decoded = ShellProjection::from_value(encoded).expect("round-trips");
    assert_eq!(decoded, projection);

    let defaults = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert!(!defaults.connection_toolbar_disconnect_enabled);
    assert!(!defaults.connection_toolbar_reconnect_enabled);
    assert!(!defaults.connection_toolbar_save_session_enabled);
    assert!(!defaults.connection_toolbar_encoding_enabled);
    assert!(defaults.connection_toolbar_encoding_id.is_empty());
    assert!(defaults.new_page_quick_connect);
}

#[test]
fn stage_f_editor_protocol_fields_serialize_and_roundtrip() {
    let projection = ShellProjection::from_value(json!({
        "editor_session_type_text": "serial",
        "editor_session_type_index": 2,
        "editor_session_type_locked": true,
        "editor_session_type_options": [
            {"id": "ssh", "label": "SSH"},
            {"id": "telnet", "label": "Telnet"},
            {"id": "serial", "label": "Serial"}
        ],
        "editor_encoding_text": "gbk",
        "editor_encoding_index": 3,
        "editor_encoding_options": [
            {"id": "utf-8", "label": "UTF-8", "group": "Unicode"},
            {"id": "gbk", "label": "GBK", "group": "Chinese"}
        ],
        "editor_telnet_local_echo_index": 1,
        "editor_telnet_local_echo_text": "force_local",
        "editor_serial_port_text": "COM7",
        "editor_serial_baud_rate_text": "115200",
        "editor_serial_data_bits_text": "8",
        "editor_serial_parity_index": 2,
        "editor_serial_stop_bits_index": 1,
        "editor_serial_flow_control_index": 2,
        "editor_serial_newline_index": 1,
        "editor_serial_hex_send_newline_index": 2,
        "editor_serial_local_echo": true,
        "editor_serial_dtr": true,
        "editor_serial_rts": false,
        "editor_serial_hex_display": true,
        "editor_ssh_algorithm_rows": [
            {
                "category": "kex",
                "category_label": "Key exchange",
                "name": "curve25519-sha256",
                "supported": true,
                "legacy": false,
                "can_move_up": false,
                "can_move_down": true
            },
            {
                "category": "cipher",
                "category_label": "Cipher",
                "name": "aes128-cbc",
                "supported": true,
                "legacy": true,
                "can_move_up": true,
                "can_move_down": false
            }
        ],
        "editor_ssh_algorithm_options": [
            {
                "category": "kex",
                "category_label": "Key exchange",
                "name": "curve25519-sha256",
                "legacy": false,
                "enabled": true
            },
            {
                "category": "cipher",
                "category_label": "Cipher",
                "name": "aes128-cbc",
                "legacy": true,
                "enabled": false
            }
        ]
    }))
    .expect("editor protocol fields decode");
    assert_eq!(projection.editor_session_type_text, "serial");
    assert_eq!(projection.editor_session_type_index, 2);
    assert!(projection.editor_session_type_locked);
    assert_eq!(
        projection.editor_session_type_options,
        vec![
            EditorSessionTypeOptionData {
                id: "ssh".to_owned(),
                label: "SSH".to_owned(),
            },
            EditorSessionTypeOptionData {
                id: "telnet".to_owned(),
                label: "Telnet".to_owned(),
            },
            EditorSessionTypeOptionData {
                id: "serial".to_owned(),
                label: "Serial".to_owned(),
            },
        ]
    );
    assert_eq!(projection.editor_encoding_text, "gbk");
    assert_eq!(projection.editor_encoding_index, 3);
    assert_eq!(
        projection.editor_encoding_options,
        vec![
            EditorEncodingOptionData {
                id: "utf-8".to_owned(),
                label: "UTF-8".to_owned(),
                group: "Unicode".to_owned(),
            },
            EditorEncodingOptionData {
                id: "gbk".to_owned(),
                label: "GBK".to_owned(),
                group: "Chinese".to_owned(),
            },
        ]
    );
    assert_eq!(projection.editor_telnet_local_echo_index, 1);
    assert_eq!(projection.editor_telnet_local_echo_text, "force_local");
    assert_eq!(projection.editor_serial_port_text, "COM7");
    assert_eq!(projection.editor_serial_baud_rate_text, "115200");
    assert_eq!(projection.editor_serial_data_bits_text, "8");
    assert_eq!(projection.editor_serial_parity_index, 2);
    assert_eq!(projection.editor_serial_stop_bits_index, 1);
    assert_eq!(projection.editor_serial_flow_control_index, 2);
    assert_eq!(projection.editor_serial_newline_index, 1);
    assert_eq!(projection.editor_serial_hex_send_newline_index, 2);
    assert!(projection.editor_serial_local_echo);
    assert!(projection.editor_serial_dtr);
    assert!(!projection.editor_serial_rts);
    assert!(projection.editor_serial_hex_display);
    assert_eq!(
        projection.editor_ssh_algorithm_rows,
        vec![
            EditorSshAlgorithmRowData {
                category: "kex".to_owned(),
                category_label: "Key exchange".to_owned(),
                name: "curve25519-sha256".to_owned(),
                supported: true,
                legacy: false,
                can_move_up: false,
                can_move_down: true,
            },
            EditorSshAlgorithmRowData {
                category: "cipher".to_owned(),
                category_label: "Cipher".to_owned(),
                name: "aes128-cbc".to_owned(),
                supported: true,
                legacy: true,
                can_move_up: true,
                can_move_down: false,
            },
        ]
    );
    assert_eq!(
        projection.editor_ssh_algorithm_options,
        vec![
            EditorSshAlgorithmOptionData {
                category: "kex".to_owned(),
                category_label: "Key exchange".to_owned(),
                name: "curve25519-sha256".to_owned(),
                legacy: false,
                enabled: true,
            },
            EditorSshAlgorithmOptionData {
                category: "cipher".to_owned(),
                category_label: "Cipher".to_owned(),
                name: "aes128-cbc".to_owned(),
                legacy: true,
                enabled: false,
            },
        ]
    );

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["editor_session_type_text"], json!("serial"));
    assert_eq!(encoded["editor_session_type_index"], json!(2));
    assert_eq!(encoded["editor_session_type_locked"], json!(true));
    assert_eq!(encoded["editor_encoding_text"], json!("gbk"));
    assert_eq!(encoded["editor_encoding_index"], json!(3));
    assert_eq!(
        encoded["editor_telnet_local_echo_text"],
        json!("force_local")
    );
    assert_eq!(encoded["editor_serial_port_text"], json!("COM7"));
    assert_eq!(encoded["editor_serial_hex_send_newline_index"], json!(2));
    assert_eq!(encoded["editor_serial_dtr"], json!(true));
    assert_eq!(encoded["editor_serial_hex_display"], json!(true));
    assert_eq!(
        encoded["editor_ssh_algorithm_rows"][1]["legacy"],
        json!(true)
    );
    assert_eq!(
        encoded["editor_ssh_algorithm_options"][1]["enabled"],
        json!(false)
    );
    let decoded = ShellProjection::from_value(encoded).expect("round-trips");
    assert_eq!(decoded, projection);

    let minimal = ShellProjection::from_value(json!({})).expect("minimal projection decodes");
    assert!(minimal.editor_session_type_text.is_empty());
    assert_eq!(minimal.editor_session_type_index, 0);
    assert!(!minimal.editor_session_type_locked);
    assert!(minimal.editor_session_type_options.is_empty());
    assert!(minimal.editor_encoding_text.is_empty());
    assert_eq!(minimal.editor_encoding_index, 0);
    assert!(minimal.editor_encoding_options.is_empty());
    assert_eq!(minimal.editor_telnet_local_echo_index, 0);
    assert!(minimal.editor_telnet_local_echo_text.is_empty());
    assert!(minimal.editor_serial_port_text.is_empty());
    assert!(minimal.editor_serial_baud_rate_text.is_empty());
    assert!(minimal.editor_serial_data_bits_text.is_empty());
    assert_eq!(minimal.editor_serial_parity_index, 0);
    assert_eq!(minimal.editor_serial_stop_bits_index, 0);
    assert_eq!(minimal.editor_serial_flow_control_index, 0);
    assert_eq!(minimal.editor_serial_newline_index, 0);
    assert_eq!(minimal.editor_serial_hex_send_newline_index, 0);
    assert!(!minimal.editor_serial_local_echo);
    assert!(!minimal.editor_serial_dtr);
    assert!(!minimal.editor_serial_rts);
    assert!(!minimal.editor_serial_hex_display);
    assert!(minimal.editor_ssh_algorithm_rows.is_empty());
    assert!(minimal.editor_ssh_algorithm_options.is_empty());
}

#[test]
fn stage_f_serial_advanced_fields_decode_and_roundtrip() {
    let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
    assert!(!empty.serial_advanced_visible);
    assert!(!empty.serial_dtr);
    assert!(!empty.serial_rts);
    assert!(!empty.serial_hex_display);
    assert!(empty.serial_hex_text.is_empty());
    assert!(empty.serial_hex_send_newline_id.is_empty());
    assert!(empty.serial_advanced_error_text.is_empty());

    let projection = ShellProjection::from_value(json!({
        "serial_advanced_visible": true,
        "serial_dtr": true,
        "serial_rts": false,
        "serial_hex_display": true,
        "serial_hex_text": "TX 00 FF 0D\nRX 48 69",
        "serial_hex_send_newline_id": "crlf",
        "serial_advanced_error_text": "bad hex"
    }))
    .expect("serial advanced projection decodes");
    assert!(projection.serial_advanced_visible);
    assert!(projection.serial_dtr);
    assert!(!projection.serial_rts);
    assert!(projection.serial_hex_display);
    assert_eq!(projection.serial_hex_text, "TX 00 FF 0D\nRX 48 69");
    assert_eq!(projection.serial_hex_send_newline_id, "crlf");
    assert_eq!(projection.serial_advanced_error_text, "bad hex");

    let encoded = serde_json::to_value(&projection).expect("encode");
    assert_eq!(encoded["serial_advanced_visible"], json!(true));
    assert_eq!(encoded["serial_dtr"], json!(true));
    assert_eq!(encoded["serial_rts"], json!(false));
    assert_eq!(encoded["serial_hex_display"], json!(true));
    assert_eq!(encoded["serial_hex_text"], json!("TX 00 FF 0D\nRX 48 69"));
    assert_eq!(encoded["serial_hex_send_newline_id"], json!("crlf"));
    assert_eq!(encoded["serial_advanced_error_text"], json!("bad hex"));
    let decoded = ShellProjection::from_value(encoded).expect("round-trips");
    assert_eq!(decoded, projection);
}

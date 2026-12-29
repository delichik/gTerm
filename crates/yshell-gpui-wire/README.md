# yshell-gpui-wire

Minimal serde wire models for the GPUI Shell spike. Scope is deliberately small:
a typed mirror of the Host Shell IPC terminal snapshot and a read-only slice of
`AppProjection` for the first GPUI main shell. No `yshell-app`, `yshell-terminal`,
Slint, GPUI or async dependency; `serde` + `serde_json` only.

## Modules

- `terminal`: `TerminalSnapshot`, `TerminalCell`, `TerminalColor`,
  `SemanticColor`, `SelectionRange`, `TerminalPalette`, `TerminalAppearance`,
  `FontSelection`, `PrimaryFont`. Shape matches
  `crates/yshell-app/src/host/shell_ipc.rs` (`WireTerminalSnapshot` and
  friends); optional newer fields (`selection`, `appearance`,
  `default_background`, cell style flags) are `#[serde(default)]`, and cell
  colors accept both the semantic tagged objects and legacy `[r,g,b]`.
- `projection`: `ShellProjection` plus nested `TabProjection`,
  `QuickConnectView`/`QuickConnectRow`, `WorkspaceSplitProjection`/
  `WorkspacePaneLeaf`, `LayoutProjection`/`PanelFrame`/`StripeButton`,
  `DockVisibility`, `SessionTreeRow`, `TunnelRow`/`TunnelsView`,
  `AppThemeView`, `StatusView`, and the flat close-tabs confirmation fields.
  Phase 4 adds the flat auth-prompt fields (password / host key / master
  password unlock) and the Settings v1 form fields. Phase 6 adds the 24 flat
  Auth multi-method prompt fields (`auth_prompt_*`), the `AuthKeyOption` /
  `AuthPromptQuestion` rows, and the Session Editor v1 fields (`editor_*`).
  Phase 7 adds the Find dialog fields (`terminal_search_*` /
  `terminal_find_across_*` + `TerminalFindAcrossRow`) and the N6 terminal
  logging fields (`logging_*` / `logging_dialog_*` / `terminal_logging_*`).
  The advanced Session Editor slices (auth test, proxy picker, Inherit,
  login-script steps, tunnel list/dialogs, tri-state override rows,
  icon/notes, scheme/proxy dropdowns), the SFTP workspace, Local pane,
  Transfers drawer, SFTP conflict / properties / chmod fields and the
  clipboard fields are modelled flat on `ShellProjection`, with
  `FileRowData` (`SftpRowData` / `LocalRowData` aliases), `FileCrumbData`
  (`SftpCrumbData` alias), `TransferRowData`, `ProxyProfileOptionData`,
  `TriStateFieldData`, `EditorInheritSourceData`, `EditorLoginStepRowData`
  and `EditorTunnelRowData` rows (all exported from
  `yshell_gpui_wire::projection`). Phase 12 adds the master-password
  sub-dialog fields (`settings_master_password_dialog_*`) and the Folder
  Editor fields (`folder_editor_*`, whose appearance / terminal / logging
  slices reuse `TriStateFieldData`). Phase 13 adds the Known Hosts manager
  fields (`host_keys_*`, with `HostKeyGroupData` / `HostKeyEntryData` rows) and
  the Known Hosts Add / Edit / Import / Export dialog fields (`hosts_add_*`,
  `hosts_import_*`, `hosts_export_*`). Phase 14 adds the Proxies manager fields
  (`proxies_*`, with `ProxyRowData` rows) and the Terminal Styles / theme
  manager + editor fields (`theme_manager_*` / `theme_editor_*`, with
  `ThemeManagerRowData` rows and the wire `ThemePreviewFrame` preview mirror;
  Host `surface_background` is ignored). Phase 15 adds the Private Keys
  manager fields (`private_keys_*`, with `PrivateKeyRowData` rows) and the
  Generate / Import / Export / Deploy dialog fields (`keys_generate_*` /
  `keys_import_*` / `keys_export_*` / `keys_deploy_*`). Phase 16 adds the
  missing Sync Input / terminal-sync menu fields (`terminal_sync_all_enabled` /
  `terminal_sync_visible_enabled` / `terminal_sync_stop_enabled` and
  `input_sync_source_name_text` / `input_sync_notice_kind_text` /
  `input_sync_notice_param_text`) alongside the existing `input_sync_active` /
  `input_sync_mode_text` / `input_sync_target_count`.
  Every field defaults, unknown JSON fields are ignored, and
  `ShellProjection::read_model()` derives `ShellReadModel`
  with resolved active tab, quick-connect view, split focus, dock visibility,
  saved-session tree rows, tunnels view, app theme, status and titles.

## Usage

```rust
use yshell_gpui_wire::{projection::ShellProjection, terminal::TerminalSnapshot};

let snapshot = TerminalSnapshot::from_json(&terminal_ipc_json)?;
let projection = ShellProjection::from_json(&app_projection_json)?;
let model = projection.read_model();
println!("{} {} tabs", model.window_title, model.tabs.len());
for tunnel in &model.tunnels.rows {
    println!("{} {} [{}]", tunnel.name_text, tunnel.summary_text, tunnel.status_id);
}
let dark = model.app_theme.is_dark(/* system_dark */ false);
let accent = model.app_theme.accent_rgb(false);
```

## Product notes

- `model.window_title` is the constant `gTerm`, matching the current
  `ui/main_window.slint` value. The projection has no window-title field and
  the prototype's dynamic `gTerm — <tab>` title is an unresolved product
  decision, so this crate does not invent one.
- `model.terminal_title` mirrors `TextFormats.terminal-title-display`:
  `Terminal: {name}` when `terminal_title_has_session`, else `gTerm terminal`.
- `model.split.focused_leaf` is only present when the projection's
  `workspace_split.leaves` carries a leaf flagged `focused`; `pane0_*`/`pane1_*`
  summary fields are not synthesized into leaves.

### Tunnels dock

`ShellProjection` mirrors the flat Tunnels fields: `tunnel_rows:
Vec<TunnelRow>` (`TunnelRowData`: `id`, `name_text`, `kind_id`, `kind_text`,
`summary_text`, `status_id`, `status_text`, `can_start`, `can_stop`) plus
`tunnels_summary_kind_text`, `tunnels_summary_rows_text` and `tunnels_visible`.
Use `projection.tunnels()` / `model.tunnels` (`TunnelsView`):

- `rows` lists every **configured** forward of the active session, in config
  order. The current Host runtime does not provision SSH port forwarding yet,
  so every row the Host emits is `status_id: "idle"`, `status_text: "Idle"`,
  `can_start: false`, `can_stop: false`. The wire models the future
  `active` / `error` status ids and enabled flags from the Slint `TunnelRow`
  contract without fabricating them.
- Empty states are distinguished only by `summary_kind_text`: `"no-active"`
  (no active session), `"none"` (active session, no configured tunnels),
  `"rows"` (configured tunnels exist; `tunnel_rows` is non-empty and
  `summary_rows_text` carries up to the first four Host summary lines joined
  with `\n`). Both empty cases have `rows: []`. `TunnelsView` helpers mirror
  `ui/components/tunnel_panel.slint`: with zero rows only `"none"` means "no
  configured tunnels"; anything else (including absent/unknown) shows the
  no-active-session copy.
- The row `id` is the string key for the Host's `start_tunnel(id)` /
  `stop_tunnel(id)` calls. Both currently only set status text (not
  provisioned); the wire does not invent a running/forwarding state.

### Close-tabs confirmation

The flat `close_tabs_confirm_*` Host fields are mirrored verbatim on
`ShellProjection`: `close_tabs_confirm_visible`, `close_tabs_confirm_single`,
`close_tabs_confirm_name_text`, `close_tabs_confirm_count`,
`close_tabs_confirm_active_count`, `close_tabs_confirm_details: Vec<String>`
(the Host's consequence bullets, already product copy) and
`close_tabs_confirm_note_text` (optional note, empty = hidden). The Host owns
the dialog state: `close_tabs_confirm_visible` turns on after
`request_close_tab`/`request_close_tabs` when an active connection needs
confirmation and clears after `confirm_close_tabs_with([dont_ask: bool])` or
`cancel_close_tabs`. The title/message/labels are composed by the Shell from
these fields (Slint `TextFormats` copy); the wire does not carry them and does
not invent a title. `dont_ask_again` is a view-local checkbox, not a wire
field. `tests/projection_contract.rs::close_tabs_confirm_fields_decode_single_batch_and_idle_shapes`
covers the idle, single, batch, details/note and legacy-omitted shapes.

### Quick Commands

The real Host projection carries **no Quick Commands row data and no Host-side
empty-state text**: only `commands_visible`, `layout.quick_commands_frame` and
the `quick_commands` stripe button (`DockVisibility::get("quick_commands")`).
The Slint panel renders its own hardcoded copy ("Command presets are not
available in this build yet."). This crate therefore models no command rows.

### Sessions

`session_tree_rows` is complete as the Host's 8 fields (`kind`, `depth`,
`label`, `detail`, `id`, `expanded`, `selected`, `icon_name`). It is a flat
list in display order; there is no parent field. The string `id` is the only
click key the Host needs: folder rows pass it to `toggle_saved_folder`, session
rows to `select_saved_session_by_id` / `activate_saved_session_tree_node`
(Host resolves folders before sessions).

### App theme / accent

The projection does carry app theme and accent, via flat `settings_appearance_*`
fields that `AppThemeView` (`projection.app_theme()` / `model.app_theme`)
assembles:

- `mode_index`: `0` follow system, `1` light, `2` dark;
- `accent_index`: `0` follow system (resolves to blue), `1` blue, `2` teal,
  `3` purple, `4` green, `5` orange, `6` magenta;
- `active_accent_light` / `active_accent_dark`: resolved accent RGB triples;
- `accent_light_swatches` / `accent_dark_swatches`: seven swatches in the
  `APP_ACCENT_IDS` order (index 0 is a placeholder for the follow-system split
  swatch the Slint UI paints itself).

These are the effective values of the current projection (while Settings →
Appearance is open the Host projects the live draft for instant preview;
cancelling reverts to the persisted baseline) and match what the Slint Shell
applies through `apply_app_theme_preview`. The projection has **no OS dark
flag**, so `AppThemeView::is_dark(system_dark)` mirrors Slint
`Theme.dark = mode == 2 || (mode == 0 && system_dark)`, and
`accent_rgb(system_dark)` picks the matching accent. Terminal palette / style
fields (`settings_appearance_palette_swatches`,
`settings_appearance_color_scheme_name_text`, `theme_manager_*`) are a
Settings/terminal concern and are not part of this app-chrome slice; terminal
colors still come from `TerminalSnapshot`.

### Auth prompts and Settings v1 (Phase 4)

Phase 4 adds the flat Host fields the GPUI auth dialogs and Settings v1 consume
(1:1 names/types from `crates/yshell-app/src/runtime/projection.rs`; no secret
text is ever carried):

- Password prompt: `password_prompt_visible`, `password_prompt_host_text`
  (`user@host:port`).
- Host-key confirmation: `host_key_prompt_visible`, `host_key_prompt_text`
  (full multi-line body) plus the D36 split fields
  `host_key_prompt_target_text`, `host_key_prompt_known_hosts_path_text`,
  `host_key_prompt_algorithm_text`, `host_key_prompt_fingerprint_text`,
  `host_key_prompt_expected_algorithm_text`,
  `host_key_prompt_expected_fingerprint_text`, `host_key_prompt_mode_text`
  (`""` idle / `first-trust` / `changed`). In `changed` mode the expected side
  is non-empty; in `first-trust` it is `""`.
- Master-password unlock: `settings_master_password_unlock_visible`,
  `settings_master_password_unlock_error_text` (stable error id: `too-short` /
  `mismatch` / `current-required` / `wrong-current` / `not-set`; empty = clean).
- Settings general: `settings_confirm_close_session`,
  `settings_confirm_quit_app`, `settings_debug_logging_enabled`,
  `settings_language_text` (`system` / `zh-CN` / `en-US`).
- Appearance font row: `settings_appearance_visible`,
  `settings_appearance_font_family_text`,
  `settings_appearance_font_options: Vec<String>`,
  `settings_appearance_font_index`, `settings_appearance_font_size_text`,
  `settings_appearance_backup_font_text`, `settings_appearance_status_text`
  (the mode/accent fields above are shared).
- Terminal: `settings_terminal_middle_click_index` (0/1),
  `settings_terminal_right_click_index` (0/1/2),
  `settings_terminal_multi_line_paste_index` (0/1/2),
  `settings_terminal_auto_copy`, `settings_terminal_wide_line_mode_index`
  (0/1), `settings_scrollback_lines_text`,
  `settings_scrollback_max_cells_text`.
- SFTP defaults: `settings_sftp_show_hidden`,
  `settings_sftp_conflict_index` (0..3), `settings_sftp_editor_options:
  Vec<String>`, `settings_sftp_editor_index`,
  `settings_sftp_editor_custom_visible`, `settings_sftp_editor_path_text`,
  `settings_sftp_status_kind_text` (`hint` / `custom-editor-path-required` /
  `saved`), `settings_sftp_status_text`.
- Security: `settings_master_password_set`,
  `settings_master_password_locked`, `settings_master_password_status_text`,
  `settings_security_known_hosts_count`,
  `settings_security_private_keys_count`, `settings_security_proxies_count`.
- Debug logging: besides `settings_debug_logging_enabled`, the wire carries
  `settings_debug_log_dir_text` (absolute path of the `{config_dir}/logs`
  directory; `""` when the Host has none).
- Windows tray residency: `settings_resident_in_tray` (`bool`, default false,
  `#[serde(default)]`): GUI Host keeps running in the tray after the last window
  closes; independent of `settings_mcp_enabled` (Windows-only product behavior).
- MCP: `settings_mcp_enabled`, `settings_mcp_port_text`,
  `settings_mcp_listen_lan`, `settings_mcp_api_key_text`,
  `settings_mcp_view_user_connections`,
  `settings_mcp_control_user_connections`,
  `settings_mcp_auto_approve_control`,
  `settings_mcp_control_grant_minutes_text` (decimal minutes; default 60),
  `settings_mcp_consent_timeout_secs_text` (decimal seconds; default 60),
  `settings_mcp_consent_timeout_allow` (`true` = a timeout allows the pending
  request), `settings_mcp_status_text` (kind id),
  `settings_mcp_boundaries_text` (status detail; historical name),
  `settings_mcp_host_config_text` (JSON-in-a-string MCP client config snippet
  generated from the configured listen host + port, `/mcp`); plus the control
  state `mcp_controlling` (AI holds the control lock for the projected window's
  active tab), `mcp_consent_visible` (the Host waits for the user to answer a
  `request_control`), `mcp_controlling_agent_name` /
  `mcp_controlling_agent_icon`, `mcp_consent_agent_name` /
  `mcp_consent_agent_icon`, `mcp_consent_target_title` /
  `mcp_consent_target_detail`, `mcp_consent_kind` (`control` / `create` /
  `duplicate`, empty when none), and the active settings mirrors
  `mcp_control_grant_minutes`, `mcp_consent_timeout_secs`,
  `mcp_consent_timeout_allow`.

All are `#[serde(default)]`; unknown fields are ignored.
`tests/projection_contract.rs::auth_prompts_and_settings_v1_fields_decode_real_shapes`
covers idle / changed / first-trust / locked / unlocked / MCP shapes, defaults,
partial payloads and round-trips;
`present_fields_with_wrong_json_types_error_instead_of_defaulting` covers wrong
JSON types for every new group.

### Auth multi-method prompt and Session Editor v1 (Phase 6)

Phase 6 adds two more flat Host field groups, 1:1 names/types from
`crates/yshell-app/src/runtime/projection.rs`:

- Auth multi-method prompt (24 `auth_prompt_*` fields, source L2625-2648):
  `auth_prompt_visible`, `auth_prompt_host_text`, `auth_prompt_problem_text`,
  `auth_prompt_has_usable_method`, `auth_prompt_selected_method` (`0` password /
  `1` public key / `2` keyboard-interactive), `auth_prompt_password_visible`,
  `auth_prompt_publickey_visible`, `auth_prompt_keyboard_visible`,
  `auth_prompt_submit_enabled`, `auth_prompt_password_text` (Host always `""`),
  `auth_prompt_remember_password`, `auth_prompt_key_options:
  Vec<AuthKeyOption>`, `auth_prompt_selected_key_index` (`-1` = none),
  `auth_prompt_selected_key_label`, `auth_prompt_passphrase_text` (Host always
  `""`), `auth_prompt_use_agent`,
  `auth_prompt_publickey_submit_enabled`, `auth_prompt_challenge_name`,
  `auth_prompt_challenge_instruction`, `auth_prompt_challenge_prompts:
  Vec<AuthPromptQuestion>`, `auth_prompt_challenge_round` (1-based; `0` = no
  active round), `auth_prompt_challenge_round_total`,
  `auth_prompt_keyboard_final_round`, `auth_prompt_keyboard_submit_enabled`.
- `AuthKeyOption { id, label, detail }` mirrors Host `AuthKeyOptionData`
  (`runtime/connection.rs` L2183); `AuthPromptQuestion { text, echo, answer }`
  mirrors Host `AuthPromptQuestionData` (L2191). Both are exported from the
  crate root and default field-by-field.
- Session Editor v1 (`editor_*`): `editor_modal_visible`,
  `editor_discard_dialog_visible`, `editor_is_dirty`, `editor_target_editing`,
  `editor_target_session_id_text`, `editor_name_text`, `editor_host_text`,
  `editor_port_text`, `editor_username_text`, `editor_auth_method_text`,
  `editor_password_text` (Host always `""`), `editor_passphrase_text` (Host
  always `""`), `editor_has_stored_password`, `editor_selected_key_index`,
  `editor_key_options: Vec<AuthKeyOption>`, `editor_section_text`,
  `editor_selected_key_missing`, `editor_legacy_key_path_text`,
  `editor_legacy_key_has_passphrase`, `editor_folder_label_text`,
  `editor_folder_id_text`, `editor_folder_known`.
  The Host `AppProjection` has **no** `editor_status_text` field, so the wire
  deliberately does not model one.

`tests/projection_contract.rs::auth_prompt_multimethod_fields_decode_real_shapes`
and `session_editor_v1_fields_decode_real_shapes` cover idle / password /
public-key / keyboard-interactive (first + final round) / no-usable-method
shapes, clean / dirty-discard / legacy-key editor shapes, defaults and
round-trips; the wrong-type test covers every new field and nested row.

### Find dialog and N6 terminal logging (Phase 7)

Phase 7 adds the Find dialog and N6 terminal logging groups, 1:1 names/types
from `crates/yshell-app/src/runtime/projection.rs`:

- Find (`terminal_search_*` / `terminal_find_across_*`, source L2393-2405):
  `terminal_search_query_text`, `terminal_search_case_sensitive`,
  `terminal_search_whole_word`, `terminal_search_regex`,
  `terminal_search_error_text`, `terminal_search_kind_text` (`prompt` empty
  query / `invalid` error / `empty` no match / `found`),
  `terminal_search_match_count` (visible-terminal matches; in Find Across mode
  the number of across rows), `terminal_search_current_index` (1-based current
  match or selected row; `0` = none), `terminal_search_across`,
  `terminal_find_across_rows: Vec<TerminalFindAcrossRow>`,
  `terminal_find_across_selected_index` (0-based; `-1` = no row selected).
  `TerminalFindAcrossRow { tab_id, title, snippet, match_count }` mirrors Host
  L2026 (one row per matching terminal tab, in tab order; `snippet` is the
  first matching line with up to 24 characters of context and `…` ellipses).
  Both are exported from the crate root.
  The Host `AppProjection` has **no** `terminal_find_visible` field: Find
  dialog visibility is Shell-local, so the wire deliberately models none.
- N6 terminal logging (`logging_*` / `logging_dialog_*` /
  `terminal_logging_*`, source L2651-2675): `logging_active`,
  `logging_mode_text` (`off` / `auto` / `manual`), `logging_path_text`,
  `logging_file_name_text`, `terminal_logging_start_enabled` (an active
  session exists), `terminal_logging_stop_enabled` (the active session is
  logging), `terminal_logging_open_file_enabled` (the projected file exists),
  `terminal_logging_open_folder_enabled` (its directory exists),
  `logging_dialog_visible`, `logging_dialog_session_text`,
  `logging_dialog_directory_text`, `logging_dialog_file_name_text`,
  `logging_dialog_file_name_error_text`, `logging_dialog_path_error_text`,
  `logging_dialog_file_exists`, `logging_dialog_raw_format` (`true` = raw /
  ANSI preserved, `false` = sanitized), `logging_dialog_timestamps`,
  `logging_dialog_include_input`, `logging_dialog_input_confirmed` (Host
  projects `include_input && input_confirmed`), and
  `logging_dialog_overwrite_confirmed`.
  `logging_active` / `logging_file_name_text` already existed in the status-bar
  slice and stay where they were. The Host's closed-dialog projection still
  sends `logging_dialog_timestamps: true` (`LoggingDialogState::default`), while
  an absent wire field defaults to `false`; it is the only non-false default the
  Host sends in the idle state.

`tests/projection_contract.rs::terminal_find_fields_decode_real_shapes` and
`logging_fields_decode_real_shapes` cover prompt / found / empty / invalid
regex / Find Across rows + selected row / across-empty, and idle / open start
form / file-name errors / path errors / existing file + overwrite + input
confirmation / manual + auto active / stop prompt / recent inactive path,
defaults and round-trips; the wrong-type test covers every new field and row
field, and `real_host_projection_sample_decodes_when_available` checks the
value-domain invariants on the real Host sample when it is present.

### Session Editor advanced fields, SFTP / Local / Transfers (wire-9)

The wire slice covers every Host `AppProjection` field with an `editor_*`,
`sftp_*`, `local_*`, `transfer_*`, `clipboard_*` or `settings_debug_log*`
prefix, 1:1 by name and type (`crates/yshell-app/src/runtime/projection.rs`).
All are `#[serde(default)]` flat fields on `ShellProjection`; the nested row
structs live in `yshell_gpui_wire::projection`:

- **Session Editor advanced (`editor_*`)** — in addition to the Phase 6 v1
  fields:
  - Auth test: `editor_auth_test_kind_text` (`hint` / `loaded` / `success` /
    `failed`), `editor_auth_test_host_text`, `editor_auth_test_backend_text`
    (Host always projects `""`), `editor_auth_test_startup_text`,
    `editor_auth_test_error_text`.
  - Proxy picker: `editor_proxy_mode_text` (`none` / `managed` / `legacy`),
    `editor_proxy_options: Vec<ProxyProfileOptionData>`,
    `editor_selected_proxy_index` (`-1` = none),
    `editor_proxy_selected_detail_text`, `editor_proxy_legacy_text`,
    `editor_proxy_selected_missing`, `editor_proxy_option_labels` (`no-proxy`
    + managed profile labels), `editor_proxy_option_index` (`0` = `no-proxy`).
  - Tunnel summary: `editor_tunnel_summary_kind_text` (`none` / `rows`),
    `editor_tunnel_summary_rows_text`, `editor_tunnel_summary_count`.
  - Legacy inline tunnel form (Host still projects; not the tunnel-list
    source): `editor_tunnel_kind_text`, `editor_tunnel_bind_host_text`,
    `editor_tunnel_bind_port_text`, `editor_tunnel_target_host_text`,
    `editor_tunnel_target_port_text`.
  - General: `editor_icon_index` (`0` Default terminal; `3` custom image; `1`
    Server, `2` Database, and `4..=16` built-in session icons), and
    `editor_icon_custom_text`, `editor_notes_text`.
  - Inherit: `editor_inherit_auth`, `editor_inherit_login_script`,
    `editor_inherit_proxy`, `editor_inherit_tunnels`,
    `editor_inherit_terminal_style`, `editor_inherit_sources:
    Vec<EditorInheritSourceData>` (ordered auth / login / proxy / tunnels /
    style), `editor_parent_auth_summary_text`,
    `editor_parent_proxy_summary_text`,
    `editor_parent_terminal_style_text`, `editor_parent_login_step_count`,
    `editor_parent_tunnel_count`.
  - Login Script: `editor_login_steps: Vec<EditorLoginStepRowData>`,
    `editor_selected_login_step` (`-1` = none),
    `editor_login_step_dialog_visible`, `editor_login_step_is_edit`,
    `editor_login_step_kind_text` (`keys` / `wait`; Host closed-dialog default
    `"keys"`), `editor_login_step_name_text`, `editor_login_step_keys_text`,
    `editor_login_step_tokens`, `editor_login_step_millis_text` (Host
    closed-dialog default `"500"`).
  - Tunnel list + dialog: `editor_tunnels: Vec<EditorTunnelRowData>`,
    `editor_selected_tunnel` (`-1` = none), `editor_tunnel_dialog_visible`,
    `editor_tunnel_is_edit`, `editor_tunnel_name_text`,
    `editor_tunnel_dialog_kind_text` (`local` / `remote` / `dynamic`; Host
    closed-dialog default `"local"`), `editor_tunnel_dialog_bind_host_text`
    (Host closed-dialog default `"127.0.0.1"`),
    `editor_tunnel_dialog_bind_port_text`,
    `editor_tunnel_dialog_target_host_text`,
    `editor_tunnel_dialog_target_port_text`, `editor_tunnel_enabled` (Host
    projects `true` when the dialog is closed).
  - Terminal Style dropdown: `editor_scheme_options: Vec<String>`,
    `editor_scheme_index`.
  - Tri-state override rows: `editor_appearance_fields: Vec<TriStateFieldData>`
    and `editor_terminal_fields: Vec<TriStateFieldData>`.
- **SFTP workspace (`sftp_*`)** — `sftp_available`, `sftp_path_text`,
  `sftp_column_ratio` (`f32`, `0..1`), `sftp_listing_kind_text` (`rows` /
  `empty-directory` / `connect-real` / `sync-failed` / ...),
  `sftp_listing_rows_text`, `sftp_listing_session_key_text`,
  `sftp_listing_path_text`, `sftp_listing_error_text`,
  `sftp_local_path_text`, `sftp_remote_target_text`,
  `sftp_secondary_target_text`, `sftp_permissions_text`,
  `sftp_session_status_kind_text` (`disconnected` / `ready` / `failed`),
  `sftp_session_status_reason_text`, `sftp_session_status_detail_text`,
  `sftp_session_status_session_key_text`, `sftp_remote_edit_remote_path_text`,
  `sftp_remote_edit_local_path_text`, `sftp_rows: Vec<FileRowData>`,
  `sftp_crumbs: Vec<FileCrumbData>`, `sftp_selected_index` (`-1` = none),
  `sftp_sort_column_text` (`name` / `size` / `modified` / `permissions`),
  `sftp_sort_ascending`, `sftp_show_hidden`, `sftp_item_summary_text`,
  `sftp_item_count`, `sftp_dir_count`, `sftp_empty_text`,
  `sftp_selected_name_text`, `sftp_selected_path_text`,
  `sftp_selected_permissions_text`, `sftp_remote_edit_active`,
  `sftp_remote_edit_loading`, `sftp_remote_edit_loading_text`,
  `sftp_spinner_phase`, `sftp_selection_key_text` (`\n`-joined selected
  paths), `sftp_selected_count`, `sftp_menu_target_kind_text` (`file` / `dir`
  / `blank` / `multi`), `sftp_selection_single_file`.
- **Local pane (`local_*`)** — `local_path_text`,
  `local_rows: Vec<FileRowData>`, `local_crumbs: Vec<FileCrumbData>`,
  `local_path_separator`, `local_sort_column_text`, `local_sort_ascending`,
  `local_show_hidden`, `local_item_count`, `local_dir_count`,
  `local_empty_text`, `local_error_text`, `local_error_kind_text`
  (`not-found` / `permission-denied` / `not-a-directory` / `invalid-path` /
  `other`), `local_error_retryable`, `local_selected_count`,
  `local_collapsed`, `local_selected_name_text`, `local_selection_key_text`.
- **Transfers drawer (`transfer_*`)** — `transfer_rows:
  Vec<TransferRowData>`, `transfer_drawer_expanded`, `transfer_total_count`,
  `transfer_active_count`, `transfer_paused_count`, `transfer_failed_count`,
  `transfer_completed_count`, `transfer_retryable_count`,
  `transfer_queue_empty`, `transfer_queue_rows_text`.
- **Conflict / properties / chmod / clipboard** — `sftp_conflict_visible`,
  `sftp_conflict_source_text`, `sftp_conflict_destination_text`,
  `sftp_conflict_count`, `sftp_conflict_paths_text`;
  `sftp_properties_visible`, `sftp_properties_name_text`,
  `sftp_properties_path_text`, `sftp_properties_kind_text`,
  `sftp_properties_size_text`, `sftp_properties_modified_text`,
  `sftp_properties_permissions_text`; `sftp_chmod_visible`,
  `sftp_chmod_path_text`, `sftp_chmod_mode_text`, `sftp_chmod_error_text`;
  `clipboard_side_text` (`local` / `remote` / empty), `clipboard_count`,
  `clipboard_cut`.
- **Row structs** (field names/types identical to the Host serialized
  structs; every field defaults and unknown fields are ignored):
  - `FileRowData { name, path_text, kind_text, size_text, modified_text,
    permissions_text, is_dir, is_symlink, is_parent, selected, name_head,
    name_tail }` — mirrors `sftp_view::FileRowData`; shared by `sftp_rows` and
    `local_rows` (Host `SftpRowData` / `LocalRowData` are aliases, re-exported
    here as `SftpRowData` / `LocalRowData`). The leading `..` parent row
    (`is_parent: true`) is included in the row lists and excluded from
    `*_item_count` / `*_dir_count`.
  - `FileCrumbData { label, path }` — mirrors `runtime::FileCrumbData`
    (`SftpCrumbData` alias).
  - `TransferRowData { id, direction_id, direction_text, file_name_text,
    source_text, destination_text, status_id, status_text, progress_text,
    progress_percent, error_text, retry_count, max_retries, can_pause,
    can_resume, can_retry, can_cancel, can_remove, is_active, is_failed,
    is_completed }` — mirrors `runtime::TransferRowData`; rows are newest
    first and `progress_percent` is `-1` when the total size is unknown.
  - `ProxyProfileOptionData { id, label, detail }`, `TriStateFieldData { key,
    label, hint, kind, state, value, source_kind, source_param, options,
    selected, swatches }`, `EditorInheritSourceData { kind, param }`,
    `EditorLoginStepRowData { kind, name, detail }`,
  `EditorTunnelRowData { kind, name, route }`.

`tests/projection_contract.rs::editor_advanced_fields_decode_real_shapes`,
`sftp_local_transfer_and_dialog_fields_decode_real_shapes` and
`advanced_projection_groups_default_when_absent` cover the Host idle,
managed/legacy/failed editor shapes, step/tunnel dialogs, ready and degraded
SFTP/Local/Transfers shapes, conflict/properties/chmod/clipboard dialogs,
defaults, minimal rows and round-trips; the wrong-type test covers every new
field and nested row field.

### Master-password sub-dialog + Folder Editor (Phase 12, wire-10)

Phase 12 adds the two remaining Host dialog slices consumed by the GPUI Auth
and Folder Editor work, 1:1 by name and type from
`crates/yshell-app/src/runtime/projection.rs`:

- **Master-password sub-dialog** (L2709-2713, populated from
  `runtime/security.rs::MasterPasswordDraft`; the earlier `set` / `locked` /
  `status` / `unlock_visible` / `unlock_error` fields are unchanged):
  - `settings_master_password_dialog_visible`: a sub-dialog (set / change /
    remove / reset) is open — from the Settings card or the startup unlock's
    "Forgot password?" reset flow.
  - `settings_master_password_dialog_kind_text`: the open dialog's kind id —
    `set` / `change` / `remove` / `reset` (`MasterPasswordDialogKind::id`);
    `""` when closed. Auth's "Forgot password?" opens `reset`.
  - `settings_master_password_dialog_error_text`: stable validation error id —
    `too-short` / `mismatch` / `current-required` / `wrong-current` /
    `not-set` (`MasterPasswordError::id`); `""` when clean.
  - `settings_master_password_dialog_current_visible`: the Current-password
    input is shown (`change` / `remove`).
  - `settings_master_password_dialog_new_visible`: the New / Confirm inputs
    are shown (`set` / `change`). `reset` shows neither field.
  - The kinds / error ids are ordinary strings on the wire (not enums), so
    unknown future values decode verbatim. No password text field is
    projected; the wire models none.
- **Folder Editor** (L2172-2183, populated from `runtime/folder_editor.rs`;
  N5 folder-level defaults):
  - `folder_editor_visible`: the modal is open.
  - `folder_editor_is_new`: true when the modal is creating a new folder
    (`folder_editor_name_text` is then the editable name draft and
    `folder_editor_path_text` the parent folder path; Save creates the folder).
  - `folder_editor_name_text` / `folder_editor_path_text`: target folder name
    and path/breadcrumb.
  - `folder_editor_status_text`: inline status English fallback; `""` when
    there is nothing to report.
  - `folder_editor_status_kind_text`: i18n template kind of the inline status
    — `folder-defaults-opened` / `folder-defaults-saved` on the current Host;
    `""` when clean.
  - `folder_editor_status_param_1_text` (currently the folder name) /
    `folder_editor_status_param_2_text` (currently always `""`).
  - `folder_editor_appearance_fields: Vec<TriStateFieldData>` — Appearance
    rows (current Host: `appearance.color_scheme` choice with palette
    swatches, `appearance.font_family` choice with font options,
    `appearance.font_size` number, `appearance.backup_font` text).
  - `folder_editor_terminal_fields: Vec<TriStateFieldData>` — Terminal rows
    (`terminal.scrollback_lines`, `terminal.scrollback_max_cells`, kind
    `number`).
  - `folder_editor_logging_fields: Vec<TriStateFieldData>` — Logging rows
    (`logging.enabled` toggle with value `on` / `off`, `logging.format`
    choice with options `raw` / `sanitized`, `logging.directory` text).
  - The three lists reuse the existing `TriStateFieldData`
    (`runtime/theme.rs`, 11 fields: `key`, `label`, `hint`, `kind`, `state`,
    `value`, `source_kind`, `source_param`, `options`, `selected`, `swatches`);
    no new row struct was introduced. Explicit rows carry
    `state: "explicit"` and `source_kind: "local-folder"`; inherited rows
    carry `state: "inherit"` and the resolving source
    (`builtin` / `global` / `folder` / `scheme` / ...) plus `source_param`.
    `selected` is `-1` when unused; `options` / `swatches` are empty unless
    the row kind uses them.
  - Note for renderers: the real Host builds these rows from its draft state
    even while `folder_editor_visible` is `false`, so gate rendering on
    `folder_editor_visible` rather than on list emptiness. Absent fields in a
    hand-built subset still decode to `false` / `""` / empty lists, and
    unknown fields are ignored.

`tests/projection_contract.rs::master_password_dialog_fields_decode_real_shapes`,
`folder_editor_fields_decode_real_shapes` and
`phase_12_projection_groups_default_and_minimal_rows_decode` cover idle,
reset / change / set / remove / closed and future-string dialog shapes, the
open / saved / opened Folder Editor shapes with full `TriStateFieldData` rows
for all three groups, absent defaults, minimal `{}` rows, unknown-field
ignoring and round-trips; the existing wrong-type test gained every new flat
field and tri-state row type. As before, `#[serde(default)]` fills only
*missing* fields: a present field with the wrong JSON type is rejected, not
silently defaulted.

### Known Hosts manager + Add / Import / Export dialogs (Phase 13, wire-11)

Phase 13 adds the Host Known Hosts manager slice (27 flat fields, 1:1 names and
types from `crates/yshell-app/src/runtime/projection.rs` L2603-2623 and
L2721-2732; the row structs are copied from `runtime/auth.rs`) plus the
Add / Edit, Import and Export sub-dialog fields. All are `#[serde(default)]`
flat fields on `ShellProjection`; the row structs live in
`yshell_gpui_wire::projection`:

- **Known Hosts manager (`host_keys_*`)**:
  - `host_keys_modal_visible`: the manager modal is open.
  - `host_keys_groups: Vec<HostKeyGroupData>`: saved known-host entries grouped
    by `(host, port)` (Host builds them from a `BTreeMap<(String, u16), _>`, so
    groups are sorted by host then port and the same host may appear in several
    groups; a group can have zero entries). Absent -> empty list.
  - `host_keys_selected_group` / `host_keys_selected_entry`: selected group and
    entry indices; the Host sends `-1` when nothing is selected, and an absent
    wire field defaults to `0` (same convention as
    `terminal_find_across_selected_index`). Only meaningful when
    `host_keys_groups` is non-empty.
  - `host_keys_key_count`: number of saved known-host **entries** (sum over all
    groups' `entries.len()`), not groups.
  - Detail block: `host_keys_details_text` (multi-line Host English fallback,
    or the "Host keys path: ...\nTemporary trust entries are not persisted
    here." copy when nothing is selected) plus the D20 split fields
    `host_keys_detail_host_text`, `host_keys_detail_port_text` (decimal
    text), `host_keys_detail_algorithm_text`,
    `host_keys_detail_fingerprint_text` (grouped fingerprint format) and
    `host_keys_detail_path_text` (empty selection -> `""` for the first five
    per-entry fields; the path fields stay populated). `host_keys_path_text` is
    the known-hosts store path shown by the manager.
  - Inline status: `host_keys_status_text` (English fallback),
    `host_keys_status_kind_text` (i18n template kind, e.g.
    `host-keys-imported` / `host-keys-add-opened` / `host-keys-edit-opened`;
    `""` when clean), `host_keys_status_param_1_text`,
    `host_keys_status_param_2_text`.
  - Import visibility + paste text: `host_keys_import_visible` (the Import
    dialog's visibility — there is **no** `hosts_import_visible` field) and
    `host_keys_import_text` (pasted known-hosts text).
- **Add / Edit dialog (`hosts_add_*`)**: `hosts_add_visible` (the single-field
  Add/Edit dialog is open), `hosts_add_text` (pasted `host:port` + public key /
  fingerprint, prefilled when editing), `hosts_add_error_text` (validation
  error, `""` when clean) and `hosts_add_edit_mode` (Host-derived: `true` when
  the dialog is prefilled from an existing entry, `false` for a new one).
- **Import / Export paths (`hosts_import_*` / `hosts_export_*`)**:
  `hosts_import_path_text` / `hosts_import_error_text` (Import file path +
  error; visibility is `host_keys_import_visible`), `hosts_export_visible`
  (Export dialog open), `hosts_export_path_text`, `hosts_export_error_text`.
  The Host mirrors export/import error text into `host_keys_status_text` with
  its kind id; render either the dedicated `*_error_text` or the status.
- **Row structs** (field names/types identical to the Host serialized structs;
  every field defaults, unknown fields are ignored, present wrong-typed fields
  are rejected):
  - `HostKeyGroupData { host: String, port: u16, entries: Vec<HostKeyEntryData> }`
    — mirrors `runtime::auth::HostKeyGroupData`; `port` is a `u16` (JSON number
    `0..=65535`; string/out-of-range values are rejected).
  - `HostKeyEntryData { algorithm: String, fingerprint: String, key_line: String }`
    — mirrors `runtime::auth::HostKeyEntryData`; `key_line` is currently always
    `""` on the Host (the known-hosts data model has no key line).

`tests/projection_contract.rs::known_hosts_manager_fields_decode_real_shapes`
covers absent defaults, the populated 3-group / 3-entry manager with `-1`
empty selection and selection at `(1, 0)`, Add-new / Edit-prefilled / Import /
Export dialog shapes, minimal `{}` groups and entries, unknown-field ignoring,
`u16` port bounds (`0` and `65535`), and a serialization round-trip; the
existing wrong-type test gained every new flat field plus group / entry rows
(including `port` string / negative / out-of-range). As before,
`#[serde(default)]` fills only *missing* fields: a present field with the wrong
JSON type is rejected, not silently defaulted. Consumers import the row structs
from `yshell_gpui_wire::projection` (no crate-root re-export was added).

### Proxies manager + Terminal Styles / theme manager + editor (Phase 14, wire-12)

Phase 14 adds the two remaining Host manager slices consumed by the GPUI
Proxies manager and Terminal Styles (theme manager / theme editor) work. All 48
flat fields are copied 1:1 by name and type from the Host `AppProjection`
(`crates/yshell-app/src/runtime/projection.rs` L2149-2171 for the 12
`theme_manager_*` + 9 `theme_editor_*` fields, and L2572-2602 for the 27
`proxies_*` fields). The row structs mirror `runtime/proxies.rs` and
`runtime/theme.rs`. They are `#[serde(default)]` flat fields on
`ShellProjection` and are exported from `yshell_gpui_wire::projection` (no
crate-root re-export was added; `src/lib.rs` is outside this task's write
scope).

- **Proxies manager (27 flat fields, `proxies_*`)**:
  - Visibility / dialog: `proxies_modal_visible` (manager open),
    `proxies_editor_visible` (Add/Edit sub-dialog open),
    `proxies_editor_error_text` (validation error, `""` when clean),
    `proxies_editor_session_seq` (Host `i32` draft-instance counter, incremented
    with wrapping arithmetic whenever a new/edit proxy draft is opened; a
    changed value means UI editors must reset their local draft fields,
    including password text) and `proxies_remove_confirm_visible` (remove
    confirmation open).
  - List: `proxies_rows: Vec<ProxyRowData>` (empty when no profile exists),
    `proxies_selected_index` (index of the row flagged `selected`; the Host
    sends `-1` when none, while an absent wire field defaults to `0`, so test
    `index < 0` for "no selection") and `proxies_summary_text` (Host English
    summary, e.g. `"3 profile(s) · 1 referenced by saved sessions"`).
  - Inline status / test: `proxies_status_text` (English fallback),
    `proxies_status_kind_text` (i18n template kind; `""` when clean),
    `proxies_status_param_1_text`, `proxies_status_param_2_text`,
    `proxies_test_result_text` (last connection-test result; `""` when none)
    and `proxies_test_in_flight` (a background proxy test is running).
  - Remove blocked (D8): `proxies_remove_blocked` (saved sessions still
    reference the profile, so removal is blocked) and
    `proxies_referencing_text` (comma-separated referencing saved-session
    names; `""` when unused).
  - Editor: `proxies_editor_is_new` (creating a new profile; no id),
    `proxies_editor_id_text` (`""` for a new profile),
    `proxies_editor_name_text`, `proxies_editor_protocol_index` (`i32` combo
    index: `0` SOCKS4 / `1` SOCKS4a / `2` SOCKS5 / `3` HTTP CONNECT),
    `proxies_editor_host_text`, `proxies_editor_port_text` (decimal text),
    `proxies_editor_username_text`, `proxies_editor_password_text` (the Host
    **always** projects `""`; secrets never cross the wire),
    `proxies_editor_dns_by_proxy`, `proxies_editor_password_stored` (a stored
    password already exists for the profile being edited) and
    `proxies_editor_save_enabled` (name, host and port are all non-blank).
- **Terminal Styles / theme manager (12 flat `theme_manager_*` fields)**:
  - `theme_manager_visible`: the independent Theme Manager window is open.
  - `theme_manager_rows: Vec<ThemeManagerRowData>`: built-in themes sorted by
    id first, then user themes sorted by id. The Host injects the
    `yshell-default` fallback, so a real projection normally has at least one
    row even while the manager is closed; only absent/empty wire input yields
    an empty list.
  - `theme_manager_selected_index`: index of the `selected` row (live preview
    target); the Host sends `-1` when none, while an absent wire field defaults
    to `0`.
  - `theme_manager_default_name_text`: display name of the resolved global
    default theme (`terminal.color_scheme`), e.g. `"gTerm Default"`.
  - `theme_manager_selected_is_default`: the selected theme is the current
    global default.
  - `theme_manager_builtin_count` / `theme_manager_user_count`: number of
    built-in / user-theme rows (`i32`).
  - `theme_manager_preview: Option<ThemePreviewFrame>`: live preview frame. The
    Host sends `null` while the manager is closed, so absent or `null` wire
    input decodes to `None`; see the wire preview note below.
  - `theme_manager_preview_background: [u8; 3]`: surface RGB behind the preview
    following the preview palette. The Host still projects it while the
    manager is hidden; absent wire input defaults to `[0, 0, 0]`.
  - `theme_manager_remove_confirm_visible`: the theme remove-confirmation
    dialog is open.
  - `theme_manager_remove_name_text`: display name of the theme pending
    removal; `""` when none.
  - `theme_manager_remove_reference_count`: number of references to the theme
    pending removal; `0` when none.
- **Theme editor (9 flat `theme_editor_*` fields)**:
  `theme_editor_open`, `theme_editor_builtin` (`true` while editing/previewing
  a built-in, which is immutable until cloned), `theme_editor_id`,
  `theme_editor_name`, `theme_editor_foreground`, `theme_editor_background`,
  `theme_editor_cursor`, `theme_editor_selection` (role-color drafts, hex
  strings) and `theme_editor_ansi: Vec<String>` (the 16 ANSI color drafts in
  index order `0..=15`). While the editor is closed the Host projects
  `theme_editor_open: false`, `theme_editor_builtin: false`, every string `""`
  and `theme_editor_ansi: []`.
- **Wire `ThemePreviewFrame` (the one intentional wire deviation)**:
  Host `theme_manager_preview` serializes `yshell_terminal::TerminalFrame`
  (`crates/yshell-terminal/src/render.rs` L56-66) as `{ width: u32, height:
  u32, cell_width: u32, cell_height: u32, rgba: Vec<u8>, surface_background:
  TerminalColor }`, where `TerminalColor` is `{ red: u8, green: u8, blue: u8
  }`. This crate intentionally has no `yshell-terminal` dependency, so the
  wire defines `ThemePreviewFrame { width: u32, height: u32, cell_width: u32,
  cell_height: u32, rgba: Vec<u8> }` — the five exact Host field names/types,
  all `#[serde(default)]`: the four metrics are `u32` physical pixels and
  `rgba` is the RGBA byte buffer serialized as a standard base64 string (no
  line breaks; Host and wire use the same encoding). Decoding still accepts
  the legacy JSON array of `0..=255` integers so old payloads keep working.
  `surface_background` is deliberately **not** modelled: serde ignores the
  unknown Host object on decode (it is not an error), and wire re-serialization
  does not emit it. The preview surface color already travels separately as
  `theme_manager_preview_background: [u8; 3]`. A partial frame keeps missing
  metrics at `0` and missing `rgba` as `[]`; `null`/absent `Option` is `None`.
  A full-size preview frame (Theme Manager render area 746 x 118 logical px,
  so the Host RGBA buffer is `746 * 118 * 4 = 352,112` bytes) decodes without
  any size cap or error.
- **Row structs** (field names/types identical to the Host serialized structs;
  every field defaults, unknown fields are ignored, present wrong-typed fields
  are rejected; consumers import from `yshell_gpui_wire::projection`):
  - `ProxyRowData { id: String, name: String, protocol: String, address:
    String, username: String, password_stored: bool, dns_by_proxy: bool,
    used_by: String, selected: bool }` — mirrors Host `ProxyRowData`
    (`runtime/proxies.rs` L80-93). Host rows are sorted by lower-cased name
    then opaque id; `protocol` is the display string (`SOCKS4` / `SOCKS4a` /
    `SOCKS5` / `HTTP CONNECT`), `address` is preformatted `host:port` (rows
    never parse numbers), `username` is `""` when unset, `password_stored` /
    `dns_by_proxy` are the profile flags, `used_by` is the `", "`-joined
    referencing saved-session names (`""` when unused) and `selected` marks the
    selected row.
  - `ThemeManagerRowData { id: String, name: String, swatches: Vec<[u8; 3]>,
    builtin: bool, selected: bool, current: bool }` — mirrors Host
    `ThemeManagerRowData` (`runtime/theme.rs` L577-590). `swatches` holds 8
    `[r, g, b]` triples from `palette_swatches`: foreground, background,
    cursor, selection, then the ANSI accents 1, 2, 4, 3 (never truncated in
    the list). `builtin` rows are immutable (Edit/Delete disabled, Clone
    enabled), `selected` marks the live-preview row and `current` marks the
    global default (`terminal.color_scheme`).

`tests/projection_contract.rs::proxies_manager_fields_decode_real_shapes`
covers absent defaults (empty projection + baseline sample), the populated
3-row Proxy Manager (SOCKS5 / HTTP CONNECT / SOCKS4a rows with all 27 fields,
blocked remove with referencing sessions, validation error text, test in
flight) and the new-profile / empty-list shape (`-1` selection, no id, save
disabled). `theme_manager_and_editor_fields_decode_real_shapes` covers absent
defaults, the populated 4-row Theme Manager (3 built-ins + 1 user, 8-swatch
rows, selected user theme vs default built-in), a preview frame including the
Host `surface_background` object, all 9 editor fields, the closed manager /
`null` preview shape, a built-in editor and a full 746 x 118 RGBA preview
frame; both assert every exact JSON key name and a serialization round-trip.
`phase_14_projection_groups_default_and_minimal_rows_decode` covers all `{}`
defaults, minimal `{}` rows, partial rows/frame, explicit `null` preview,
unknown-field stripping and round-trip. The existing wrong-type test gained 82
payloads covering every new flat field, every row field, preview field/option
shapes and `[u8; 3]` / `u8` / `u32` bounds (the array keeps growing with each
phase; see Phase 16 below for the current total).
`#[serde(default)]` fills only *missing* fields: present fields with the wrong
JSON type are rejected, not silently defaulted. (One inherited serde-derive
caveat applies to every struct in this crate: a JSON array can be read
positionally as a struct, so an empty array for an `Option<Struct>` field can
decode as `Some(default)`; consumers should send/expect objects.)

### Private Keys manager + Generate / Import / Export / Deploy dialogs (Phase 15, wire-13)

Phase 15 adds the Private Keys manager slice and its four sub-dialogs
(Generate / Import / Export / Deploy) consumed by the GPUI Private Keys work.
All **48 flat fields** are copied 1:1 by name and type from the Host
`AppProjection` (`crates/yshell-app/src/runtime/projection.rs`): the 24
`private_keys_*` fields (L2547-L2571), the 12 `keys_generate_*` fields
(L2734-L2746), and the `keys_import_*` (L2748-L2751), `keys_export_*`
(L2753-L2756) and `keys_deploy_*` (L2758-L2761) fields. A regex extraction of
Host `pub` fields vs. the wire `ShellProjection` fields yields an exact
name+type match (48 vs. 48, zero differences). `PrivateKeyRowData` mirrors the
Host struct of the same name (`crates/yshell-app/src/runtime/auth.rs`
L1089-L1099, 8 fields). They are `#[serde(default)]` flat fields on
`ShellProjection` and exported from `yshell_gpui_wire::projection` (no
crate-root re-export was added; `src/lib.rs` is outside this task's write
scope). **There are no wire deviations in this slice**: no Host field is
renamed, retyped, omitted or truncated, and no wire-only field/struct was
added. The only Host constructs not mirrored are the usual ignored extra
`AppProjection` fields outside this slice.

- **Private Keys manager (24 flat fields, `private_keys_*`)**:
  - Visibility / list: `private_keys_modal_visible` (manager modal open),
    `private_keys_rows: Vec<PrivateKeyRowData>` (managed keys in Host
    `private_key_entries()` order; empty when none exist),
    `private_keys_selected_index` (index of the row flagged `selected`; the
    Host sends `-1` when none, while an absent wire field defaults to `0`, so
    test `index < 0` for "no selection") and `private_keys_summary_text`
    (Host English summary, e.g.
    `"3 key(s) · 2 passphrase saved · 1 referenced by saved sessions"`).
  - Selected key: `private_keys_details_text` (Host details block: label,
    algorithm, fingerprint, secret ref, material/passphrase state, used-by;
    `""` when none is selected), `private_keys_public_key_text` (OpenSSH
    public key; `""` when none) and `private_keys_test_result_text` (last
    key-test result; `""` when none).
  - Inline status: `private_keys_status_text` (English fallback; `""` when
    clean), `private_keys_status_kind_text` (i18n template kind, e.g.
    `"private-key-imported"`; `""` when clean),
    `private_keys_status_param_1_text` and
    `private_keys_status_param_2_text` (template parameters).
  - Remove / deploy confirm: `private_keys_remove_confirm_visible` (remove
    confirmation open), `private_keys_deploy_confirm_visible` (deploy
    confirmation open), `private_keys_remove_warning_text` (Host warning
    naming what removing the selected key deletes and which sessions use it;
    `"Select a managed key to remove."` when none is selected),
    `private_keys_deploy_summary_text` (deploy explanation for the active
    deploy target, or a hint to open a session when none is active) and
    `private_keys_deploy_command_text` (Host-composed remote deploy command
    for the selected key and active target; `""` when none).
  - Import drafts on the manager: `private_keys_import_label_text` (label
    draft; `""` when unset), `private_keys_import_path_text` (private-key
    file path draft; `""` when unset),
    `private_keys_import_passphrase_text` (the Host **always** projects `""`;
    secret input), `private_keys_remember_import_passphrase` (remember the
    passphrase on import) and `private_keys_import_enabled` (true iff the
    import path is non-blank: `!path.trim().is_empty()`).
  - Passphrase management: `private_keys_passphrase_text` (the Host
    **always** projects `""`; secret input),
    `private_keys_passphrase_stored` (the selected key has a stored
    passphrase; `false` when none is selected) and
    `private_keys_passphrase_manage_enabled` (a managed key is selected).
- **Generate sub-dialog (12 flat fields, `keys_generate_*`)**:
  `keys_generate_visible` (Generate form open),
  `keys_generate_result_visible` (result page showing public key +
  fingerprint instead of the form), `keys_generate_algorithm_index` (`i32`
  dropdown index — `0` ED25519 / `1` RSA for the current Host; out-of-range
  updates are ignored by the Host),
  `keys_generate_algorithm_options: Vec<String>` (dropdown labels; the Host
  projects `["ED25519", "RSA"]` from `PRIVATE_KEY_GENERATE_ALGORITHMS` even
  while the dialog is closed), `keys_generate_label_text`,
  `keys_generate_comment_text`, `keys_generate_passphrase_text` and
  `keys_generate_confirm_text` (both **always** `""` on the Host; secret
  inputs), `keys_generate_error_text` (form error; `""` when clean),
  `keys_generate_public_key_text` / `keys_generate_fingerprint_text` /
  `keys_generate_result_label_text` (result page public key, fingerprint and
  generated key label; `""` when nothing was generated).
- **Import sub-dialog (4 flat fields, `keys_import_*`)**:
  `keys_import_visible` (Import sub-dialog open), `keys_import_tab` (`i32`:
  `0` file / `1` paste; the Host normalizes any other requested value to
  `0`), `keys_import_paste_text` (the Host **always** projects `""`; pasted
  private-key text is a secret input and never crosses the wire) and
  `keys_import_error_text` (Import error; `""` when clean). The Import
  dialog's label/path/passphrase/remember/enable fields stay on the
  `private_keys_import_*` manager slice above.
- **Export public-key sub-dialog (4 flat fields, `keys_export_*`)**:
  `keys_export_visible` (Export sub-dialog open),
  `keys_export_path_text` (destination path draft),
  `keys_export_public_key_text` (public key of the selected managed key;
  `""` when none) and `keys_export_error_text` (Export error; `""` when
  clean).
- **Deploy sub-dialog (4 flat fields, `keys_deploy_*`)**:
  `keys_deploy_target_options: Vec<String>` (labels of active connected
  session deploy targets; empty when none), `keys_deploy_target_index`
  (`i32` index into `keys_deploy_target_options`),
  `keys_deploy_key_label_text` (label of the selected managed key; `""` when
  none) and `keys_deploy_error_text` (Deploy error; `""` when clean).
- **Row struct** (names/types identical to the Host serialized struct; every
  field defaults, unknown fields are ignored, present wrong-typed fields are
  rejected; consumers import from `yshell_gpui_wire::projection`):
  - `PrivateKeyRowData { id: String, label: String, algorithm: String,
    fingerprint: String, passphrase_stored: bool, material_present: bool,
    used_by: String, selected: bool }` — mirrors Host `PrivateKeyRowData`
    (`runtime/auth.rs` L1089-L1099). `id` is the opaque managed-key id,
    `algorithm` is the public-key algorithm name (e.g. `ssh-ed25519` /
    `ssh-rsa`), `used_by` is the Host display label
    (`PrivateKeyEntryInfo::used_by_label`): `"no saved session"` when no saved
    session references the key, otherwise the referencing session names
    joined with `", "`. `passphrase_stored` / `material_present` are flags;
    key material and passphrase never cross the wire. `selected` marks the
    row selected in the manager list.
- **Tests**: `private_keys_manager_fields_decode_real_shapes` covers absent
  defaults (minimal `{}` + baseline sample), the populated 3-row manager
  (selection, stored passphrase, summary/details/public key, test result,
  status kind + params, remove warning, deploy summary + command, import
  enabled, `PrivateKeyRowData` equality) and the empty-manager shape
  (`-1` selection, no rows, remove warning, deploy hint, disabled passphrase
  management/import). `private_keys_dialogs_fields_decode_real_shapes` covers
  absent defaults, the Generate form (RSA selected), validation error, result
  page (public key + fingerprint + result label), Import file tab (path +
  passphrase + remember + enabled) and paste tab (paste text `""`, error),
  Export (path + public key + error) and Deploy (two targets, selected index,
  key label, error, confirm flag). `phase_15_projection_groups_default_and_minimal_rows_decode`
  covers all 48 `{}` defaults, the exact 48-name field census
  (`private_keys_*` 24 / `keys_generate_*` 12 / `keys_import_*` 4 /
  `keys_export_*` 4 / `keys_deploy_*` 4), minimal `{}` rows with the exact 8
  `PrivateKeyRowData` JSON keys, partial rows/groups, unknown-field stripping
  and round-trip. All three assert serialization round-trips; the
  wrong-type test gained **62 payloads** covering every new flat field and
  every `PrivateKeyRowData` field (603 payloads in the array now).
  `#[serde(default)]` fills only *missing* fields: present wrong-typed fields
  are rejected, not silently defaulted. `cargo test --offline --manifest-path
  crates/yshell-gpui-wire/Cargo.toml --target-dir target` passes: 33
  projection tests (30 before + 3 new) and 5 terminal tests.

### Sync Input / terminal sync menu fields (Phase 16, wire-14)

Phase 16 closes the gap between the GPUI Sync Input UI and the Host
`AppProjection` by adding the six missing `terminal_sync_*` / `input_sync_*`
flat fields; the three chip fields the wire already mirrored are unchanged.
All **9 fields** (3 `terminal_sync_*` + 6 `input_sync_*`) are copied 1:1 by
name and type from `crates/yshell-app/src/runtime/projection.rs`
L2350-L2369; a regex extraction of Host `pub` fields vs. the wire
`ShellProjection` fields yields an exact name+type match (9 vs. 9, zero
differences, zero missing). Every field is a `#[serde(default)]` flat field on
`ShellProjection`; no struct, row type or crate-root re-export was added
(`src/lib.rs` is outside this task's write scope) and the existing
`TabProjection.sync_role_text` and `WorkspacePaneLeaf.sync_member` /
`sync_eligible` fields are untouched. **There are no wire deviations in this
slice**: no Host field is renamed, retyped, omitted or truncated, and no
wire-only field was added.

- **Field slice (9 flat fields; 6 new, 3 pre-existing)**:
  - `terminal_sync_all_enabled: bool` — terminal context menu `Sync Input for
    This Session` enablement: the focused terminal is a connected SSH terminal
    (Host `input_sync_menu_flags().0`). True even when no sync group exists.
  - `terminal_sync_visible_enabled: bool` — the focused terminal is already in
    the sync group; selects the Enable/Disable menu copy (Host
    `input_sync_menu_flags().1`).
  - `terminal_sync_stop_enabled: bool` — terminal context menu `Pause` /
    `Stop Sync Input` enablement: the group is non-empty, the same condition
    as `input_sync_active` (Host `input_sync_menu_flags().2`).
  - `input_sync_active: bool` (pre-existing) — the sync group is non-empty
    (status-bar chip / tab badges); stays `true` while the group is paused.
  - `input_sync_mode_text: String` (pre-existing) — `""` (no group) / `group`
    / `paused` (Host `input_sync_mode_text()`).
  - `input_sync_target_count: i32` (pre-existing) — number of *other* members
    relative to the focused session (`SYNC -> n targets`), `0` when no group;
    saturated to `i32::MAX` by the Host.
  - `input_sync_source_name_text: String` — compatibility field; the group
    model has no "source session", so the Host always emits `""`.
  - `input_sync_notice_kind_text: String` — one-shot status-bar chip notice
    kind; `""` = no notice. Host kinds: `control-broadcast`,
    `member-removed`, `ai-input-opt-out`.
  - `input_sync_notice_param_text: String` — parameter for the notice (e.g.
    `"Ctrl+C"` for `control-broadcast`, the removed session's display title
    for `member-removed`); `""` when there is no notice.
- **Defaults**: absent / `{}` projection decodes with every flag `false`, the
  target count `0`, every text field `""`, equal to
  `ShellProjection::default()`.
- **Test**: `phase_16_input_sync_projection_fields_decode_real_shapes` covers
  the absent defaults, the exact 9-name field census and prefix counts
  (`terminal_sync_` 3 / `input_sync_` 6), a running group (all three flags
  true, `active`, mode `group`, 2 other targets, empty source name,
  `control-broadcast` / `Ctrl+C` notice), a paused group (`active` stays true,
  mode `paused`, flags stay on, no notice), a connected non-member terminal
  (`terminal_sync_all_enabled` only), a partial payload with a `member-removed`
  / `Session 2` notice and unknown `input_sync_future_field` /
  `terminal_sync_future_field` keys stripped, and round-trips for every shape;
  it also asserts the existing `TabProjection.sync_role_text` (`"sync"`) and
  `WorkspacePaneLeaf.sync_member` / `sync_eligible` still decode and
  round-trip. The wrong-type test gained **9 payloads** covering all six new
  fields (612 payloads in the array now). `#[serde(default)]` fills only
  *missing* fields: present wrong-typed fields are rejected, not silently
  defaulted. `cargo test --offline --manifest-path crates/yshell-gpui-wire/Cargo.toml --target-dir target`
  passes: 34 projection tests (33 before + 1 new) and 5 terminal tests;
  `cargo fmt --manifest-path crates/yshell-gpui-wire/Cargo.toml -- --check`
  is clean.

### 2026-12-26 projection additions (dock split ratios, editor preview/inherit, MCP control/tray)

The following flat fields were added to mirror the Host `AppProjection`; all
carry `#[serde(default)]` semantics (older payloads without them still decode):

- `LayoutProjection`: `left_split_ratio: f32` / `right_split_ratio: f32`
  (Top-pane share of the paired left/right dock columns, default `0.5`) and
  `bottom_split_ratio: f32` (BottomLeft share of the bottom row, default
  `0.62`), each with a named `#[serde(default = ...)]`; the Host clamps the
  usable range to `0.20..0.80`.
- `ShellProjection`: `session_editor_preview: Option<ThemePreviewFrame>` and
  `session_editor_preview_background: [u8; 3]` (Session Editor Appearance
  preview frame; absent → `None` / zero background);
  `settings_appearance_preview: Option<ThemePreviewFrame>` and
  `settings_appearance_preview_background: [u8; 3]` (Settings → Appearance
  inline 126 px preview frame; same defaults; added 2026-12-27);
  `folder_editor_inherit_appearance` / `folder_editor_inherit_terminal` /
  `folder_editor_inherit_logging: bool` (whole-page Inherit switches);
  `settings_resident_in_tray: bool`; `mcp_controlling: bool` (AI holds the MCP
  control lock) and `mcp_consent_visible: bool` (Host is waiting for the user
  to answer a `request_control`); `terminal_input_activity: bool` and
  `terminal_output_activity: bool` (status-bar terminal data-flow indicator
  for the projected window's active terminal: true while non-empty input /
  received output bytes flowed in the Host's 500 ms hold window; missing,
  idle or non-terminal active tab → `false`; added 2026-12-27).
- `settings_mcp_host_config_text` is generated from the configured listen host
  + `mcp_port` (`/mcp` Streamable HTTP endpoint; `127.0.0.1` Local /
  `0.0.0.0` LAN), not a fixed 18765/stdio snippet.
- Contract tests
  `crates/yshell-gpui-wire/tests/projection_contract.rs` include the new shapes,
  their all-false/zero defaults for an empty projection, and wrong-type
  rejection for `settings_resident_in_tray`, `mcp_controlling`,
  `mcp_consent_visible`, `settings_appearance_preview`,
  `settings_appearance_preview_background`,
  `terminal_input_activity`, `terminal_output_activity` (including
  `terminal_dataflow_activity_fields_decode_and_roundtrip`). These tests were
  extended in the same working tree (2026-12-26 and 2026-12-27) but **were not
  run** by the docs update; compilation only.

### 2026-12-29 MCP session grant and consent timeout

New flat `ShellProjection` fields, all `#[serde(default)]`; older payloads and
`{}` decode to empty string / `false` / `0`:

- Settings mirrors: `settings_mcp_control_grant_minutes_text`,
  `settings_mcp_consent_timeout_secs_text`, `settings_mcp_consent_timeout_allow`.
- Active state: `mcp_control_grant_minutes: u32`,
  `mcp_consent_timeout_secs: u32`, `mcp_consent_timeout_allow: bool`.
- Display state: `mcp_controlling_agent_name`, `mcp_controlling_agent_icon`,
  `mcp_consent_agent_name`, `mcp_consent_agent_icon`,
  `mcp_consent_target_title`, `mcp_consent_target_detail`,
  `mcp_consent_kind` (all `String`; empty when none). `mcp_controlling` is now
  per projected window's active tab.

The Host `[ui]` defaults are 60 minutes (`1..=1440`), 60 seconds (`1..=3600`)
and `false` (timeout rejects); sanitize maps `0` back to the default and
clamps out-of-range values. Projection contract tests cover the sample shapes,
empty/partial defaults, wrong-type rejection and round-trips; they were updated
with the code but **not run** in this change.

## Real Host sample decode

`tests/projection_contract.rs` includes
`real_host_projection_sample_decodes_when_available`, which decodes the real
Host sample from `%TEMP%\yshell-gpui-e2e\out\projection-after-activate.json`
(run with `--nocapture` to print the decoded summary). It is a no-op when the
file is absent (clean machines / CI); set
`YSHELL_GPUI_WIRE_PROJECTION_SAMPLE` to point at another real sample.

## Standalone build

The crate carries its own `[workspace]` table so it builds before root
`Cargo.toml` lists it. Remove that table and the crate's `Cargo.lock` when
adding `crates/yshell-gpui-wire` to the root workspace members.

```powershell
cargo test --manifest-path crates/yshell-gpui-wire/Cargo.toml
```

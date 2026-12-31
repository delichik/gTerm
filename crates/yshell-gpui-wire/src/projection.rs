//! Minimal read-only slice of `AppProjection` for the first GPUI main shell.
//!
//! Source of truth (read, not modified):
//! - `crates/yshell-app/src/runtime/projection.rs` (`AppProjection`,
//!   `LayoutProjection`, `PanelFrameData`, `QuickConnectRowData`,
//!   `settings_appearance_*` app-theme fields).
//! - `crates/yshell-app/src/runtime/tabs.rs` (`TabData`,
//!   `WorkspaceSplitProjection`, `WorkspacePaneLeafProjection`).
//! - `crates/yshell-app/src/runtime/panels.rs` (dock slot / visibility rules,
//!   `TunnelRowData`, `tunnels_summary_parts`, `tunnel_rows`).
//! - `crates/yshell-app/src/runtime/sessions.rs` (`SessionTreeRow`).
//! - `crates/yshell-app/src/runtime/settings.rs` + `bootstrap.rs`
//!   (`AppThemeDraft`, `apply_app_theme_preview`: app theme mode/accent).
//! - `crates/yshell-app/src/runtime/proxies.rs` (`ProxyRowData`) and
//!   `crates/yshell-app/src/runtime/theme.rs` (`ThemeManagerRowData`, preview
//!   background; Host `yshell_terminal::TerminalFrame` shape for
//!   [`ThemePreviewFrame`]).
//! - `ui/text_formats.slint` (`terminal-title-display`) and
//!   `ui/main_window.slint` (`title: "gTerm"`).
//!
//! Decoding is tolerant on purpose: unknown JSON fields are ignored by serde,
//! every field on [`ShellProjection`] and its nested structs has a default, and
//! the input is allowed to be either the whole `AppProjection` JSON or a
//! hand-built subset. The struct never claims to be the full projection.
//!
//! Deliberately absent: Quick Commands rows / empty-state text (the Host
//! projects none; only `commands_visible` + `layout.quick_commands_frame`),
//! and any Host manager/dialog fields not consumed by the GPUI slices (extra
//! Host JSON fields are ignored on decode).
//!
//! Included slices, all copied 1:1 from the Host `AppProjection` names/types:
//! Phase 4's legacy flat prompts (`password_prompt_*` / `host_key_prompt_*`)
//! and Settings v1 form fields (plus `settings_debug_log_dir_text`); Phase 6's
//! Auth multi-method prompt fields (`auth_prompt_*`, 24 flat fields +
//! [`AuthKeyOption`] / [`AuthPromptQuestion`]) and Session Editor fields
//! (`editor_*`, including the advanced wave-2-B slices: auth test, proxy
//! picker, Inherit, login-script steps, tunnel list/dialogs, tri-state
//! override rows, icon/notes); Phase 7's Find dialog fields
//! (`terminal_search_*` / `terminal_find_across_*` +
//! [`TerminalFindAcrossRow`]) and N6 terminal logging fields (`logging_*` /
//! `logging_dialog_*` / `terminal_logging_*`); the SFTP workspace / Local pane
//! / Transfers drawer fields plus conflict, properties, chmod and clipboard
//! dialog fields (with [`FileRowData`], [`FileCrumbData`], [`TransferRowData`],
//! [`ProxyProfileOptionData`], [`TriStateFieldData`],
//! [`EditorInheritSourceData`], [`EditorLoginStepRowData`] and
//! [`EditorTunnelRowData`] mirroring the Host row structs). Phase 12 adds the
//! master-password sub-dialog fields (`settings_master_password_dialog_*`:
//! kind `set` / `change` / `remove` / `reset`) and the Folder Editor fields
//! (`folder_editor_*`, whose appearance / terminal / logging slices reuse
//! [`TriStateFieldData`]). Phase 13 adds the Known Hosts manager fields
//! (`host_keys_*`, with [`HostKeyGroupData`] / [`HostKeyEntryData`] rows) and
//! the Known Hosts Add / Import / Export dialog fields (`hosts_add_*`,
//! `hosts_import_*`, `hosts_export_*`). Phase 14 adds the Proxies manager fields
//! (`proxies_*`, with [`ProxyRowData`] rows) and the Terminal Styles /
//! theme manager + theme editor fields (`theme_manager_*` / `theme_editor_*`,
//! with [`ThemeManagerRowData`] rows and the wire-only [`ThemePreviewFrame`]
//! preview mirror; the Host's `surface_background` frame field is ignored).
//! Phase 15 adds the Private Keys manager fields (`private_keys_*`, with
//! [`PrivateKeyRowData`] rows) and the Generate / Import / Export / Deploy
//! dialog fields (`keys_generate_*`, `keys_import_*`, `keys_export_*`,
//! `keys_deploy_*`).
//!
//! Secret *inputs* are projected by the Host as empty strings
//! (`auth_prompt_password_text`, `auth_prompt_passphrase_text`,
//! `editor_password_text`, `editor_passphrase_text`, keyboard prompt
//! `answer`, private-key `private_keys_import_passphrase_text` /
//! `private_keys_passphrase_text`, `keys_generate_passphrase_text` /
//! `keys_generate_confirm_text`, `keys_import_paste_text`). The wire mirrors
//! those fields as-is and never expects the Host to send real secrets.

use serde::{Deserialize, Serialize};

/// Text currently hardcoded for the main window title in `ui/main_window.slint`.
///
/// Product decision on a dynamic title (prototype shows `gTerm — web-01`) is
/// unresolved; the wire projection has no window-title field. Keep this simple
/// constant until the lead/product decides, instead of inventing a dynamic
/// title here.
pub const APP_WINDOW_TITLE: &str = "gTerm";

/// Fallback terminal area title, mirroring `TextFormats.terminal-title-display`.
pub const TERMINAL_TITLE_FALLBACK: &str = "gTerm terminal";

/// One tab row, mirrored from `TabData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TabProjection {
    /// Tab id. Host `TabData.id` is a `String` (crates/yshell-app/src/runtime/tabs.rs),
    /// so JSON carries a string, never a number. Since c3cc6a8 ordinary tabs use
    /// opaque ids such as `tab-12345678` (`yshell_config::generate_opaque_id`);
    /// legacy ids such as `tab-new-1` can still exist in persisted state.
    pub id: String,
    pub title: String,
    /// Session state id (`idle` / `connecting` / ...).
    pub state_text: String,
    /// `connected` / `disconnected` / `failed` / empty (no badge).
    pub connection_badge: String,
    /// `new` / `terminal` / `sftp`.
    pub mode_text: String,
    pub connected: bool,
    pub active: bool,
    pub logging: bool,
    /// N9 input-sync membership badge: `"sync"` when the tab is in the sync
    /// group, else `""` (current Host `tab_sync_role_text`). Older builds used
    /// `source` / `target`, which the current Host never emits.
    pub sync_role_text: String,
    pub unread: u32,
    pub icon_name: String,
    pub ai_origin: bool,
    /// Host `TabData.local_shell_fallback`: the tab shows a local shell that
    /// replaced a remote terminal after disconnect/failure. `connected` is
    /// false and `connection_badge` is `"disconnected"` in that state.
    pub local_shell_fallback: bool,
}

impl TabProjection {
    /// Tab that opens the Quick Connect overlay (a `new` mode tab).
    pub fn is_quick_connect(&self) -> bool {
        self.mode_text == "new"
    }
}

/// One quick-connect recent/saved row, mirrored from `QuickConnectRowData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickConnectRow {
    /// `recent` (QC history) or `saved` (recently used saved sessions).
    pub kind: String,
    pub title: String,
    pub target: String,
    pub last_used_text: String,
}

/// One selectable option in the Host Quick Connect protocol form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickConnectOptionData {
    /// Stable option id (encoding id, local-echo id, numeric value, port name).
    pub id: String,
    /// Plain fallback label; the Shell localizes by `id`.
    pub label: String,
}

/// One field of the Host Quick Connect protocol form (`quick_connect_fields`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickConnectFieldData {
    /// Stable field id (`host`, `port`, `username`, `encoding`, `local_echo`,
    /// `baud`, `data_bits`, `parity`, `stop_bits`, `flow_control`, `newline`).
    pub id: String,
    pub label: String,
    pub value: String,
    /// `text` or `choice`.
    pub kind: String,
    pub placeholder: String,
    pub options: Vec<QuickConnectOptionData>,
}

/// One persisted Quick Command row, mirrored from Host
/// `QuickCommandRowData` / `[[quick_commands]]` (`id`, `label`, `command`,
/// optional `group_id`; empty = ungrouped / legacy flat row).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickCommandRow {
    pub id: String,
    pub label: String,
    pub command: String,
    /// Owning group id; empty = ungrouped (the default for legacy payloads).
    pub group_id: String,
}

/// One persisted Quick Command group, mirrored from Host
/// `QuickCommandGroupData` / `[[quick_command_groups]]` (`id`, `name`), in
/// display order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickCommandGroup {
    pub id: String,
    pub name: String,
}

/// Quick Connect overlay state, derived from the flat `quick_connect_*`
/// projection fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct QuickConnectView {
    pub visible: bool,
    pub input_text: String,
    pub error_text: String,
    pub history_enabled: bool,
    pub summary_text: String,
    pub summary_kind_text: String,
    pub summary_param_1_text: String,
    pub summary_param_2_text: String,
    pub rows: Vec<QuickConnectRow>,
    /// Host `quick_connect_protocol` (`ssh` | `telnet` | `serial`).
    pub protocol: String,
    /// Host `quick_connect_fields` for the current protocol.
    pub fields: Vec<QuickConnectFieldData>,
}

/// `tunnels_summary_kind_text` value when there is no active session.
///
/// `tunnel_rows` is empty and `tunnels_summary_rows_text` is `""`; the Slint
/// `TunnelPanel` shows its "No active session..." copy.
pub const TUNNELS_SUMMARY_KIND_NO_ACTIVE: &str = "no-active";

/// `tunnels_summary_kind_text` value when the active session has no configured
/// tunnel forwards. `tunnel_rows` is empty and the Slint panel shows
/// "No configured tunnels for the active session.".
pub const TUNNELS_SUMMARY_KIND_NONE: &str = "none";

/// `tunnels_summary_kind_text` value when the active session has configured
/// tunnels. `tunnel_rows` is non-empty and `tunnels_summary_rows_text` holds
/// up to the first four summary lines (Host `tunnels_summary_parts`).
pub const TUNNELS_SUMMARY_KIND_ROWS: &str = "rows";

/// One configured tunnel of the active session, mirrored from Host
/// `TunnelRowData` (crates/yshell-app/src/runtime/tunnels.rs).
///
/// Since Stage E the Host provisions real SSH port forwarding through the
/// SessionWorker: `status_id` is `idle` / `starting` / `active` / `error`,
/// `can_start` / `can_stop` come from the real lifecycle, and `detail_text`
/// carries the real bound `host:port` or the failure reason. Renderers localize
/// the status word by `status_id` and fall back to `status_text` for unknown ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TunnelRow {
    /// `TunnelConfig.id`; always a JSON string and never numeric. The Host
    /// generates ids shaped like `local-127-0-0-1-8080`
    /// (`tunnel_forward_to_config` replaces `:` in the bind host with `-`), but
    /// persisted configs may carry any string, so treat it as opaque.
    pub id: String,
    /// Host display name: `"{Kind} :{listen_port}"` (e.g. `Local :8080`,
    /// `Dynamic :1080`). Note the space before `:`.
    pub name_text: String,
    /// `local` / `remote` / `dynamic` (`ForwardingKind` id).
    pub kind_id: String,
    /// `Local` / `Remote` / `Dynamic` display label.
    pub kind_text: String,
    /// Endpoint summary from Host `tunnel_endpoint_summary`:
    /// `listen_host:listen_port → target_host:target_port` for local/remote,
    /// `listen_host:listen_port` for dynamic. It has no kind prefix and uses a
    /// Unicode arrow, unlike `tunnels_summary_rows_text`.
    pub summary_text: String,
    /// `idle` / `starting` / `active` / `error`.
    pub status_id: String,
    /// English status word fallback (`Idle` / `Starting` / `Active` / `Failed`).
    pub status_text: String,
    /// Raw technical detail from Host `detail_text`: real bound `host:port`
    /// while listening/active, real error text for `error`, empty when idle.
    pub detail_text: String,
    /// Whether the start action is enabled (`start_tunnel`).
    pub can_start: bool,
    /// Whether the stop action is enabled (`stop_tunnel`).
    pub can_stop: bool,
}

impl TunnelRow {
    pub fn is_idle(&self) -> bool {
        self.status_id == "idle"
    }

    /// The forward reports itself as running (`status_id == "active"`): the
    /// listener is bound and a real forwarded connection is up.
    pub fn is_active(&self) -> bool {
        self.status_id == "active"
    }

    pub fn is_error(&self) -> bool {
        self.status_id == "error"
    }
}

/// Tunnels dock view assembled from the flat `tunnel_rows` and
/// `tunnels_summary_*` projection fields.
///
/// Empty-state selection mirrors `ui/components/tunnel_panel.slint`: the Slint
/// panel only checks `empty-kind == "none"` when `rows` is empty; everything
/// else (including the `no-active` value and an absent/default kind) falls back
/// to the no-active-session copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TunnelsView {
    /// `tunnels_visible`: the Tunnels dock panel is active in its right-top slot.
    pub visible: bool,
    /// `tunnels_summary_kind_text`: `no-active` / `none` / `rows` (see the
    /// `TUNNELS_SUMMARY_KIND_*` constants).
    pub summary_kind_text: String,
    /// `tunnels_summary_rows_text`: Host summary lines for the active session,
    /// up to the first four configured tunnels formatted
    /// `"{kind} {listen_host}:{listen_port} -> {target_host}:{target_port}"`
    /// (dynamic: `"dynamic {listen_host}:{listen_port}"`), joined with `\n`.
    /// Empty unless `summary_kind_text == "rows"`.
    pub summary_rows_text: String,
    /// `tunnel_rows`: every configured tunnel of the active session, in config
    /// order. Empty when there is no active session or no configured tunnels.
    pub rows: Vec<TunnelRow>,
}

impl TunnelsView {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// With zero rows and kind `"none"`, the Slint panel says "No configured
    /// tunnels for the active session.".
    pub fn shows_no_configured_tunnels(&self) -> bool {
        self.rows.is_empty() && self.summary_kind_text == TUNNELS_SUMMARY_KIND_NONE
    }

    /// With zero rows and any kind other than `"none"` (`no-active`, absent,
    /// or unknown), the Slint panel says "No active session...".
    pub fn shows_no_active_session(&self) -> bool {
        self.rows.is_empty() && !self.shows_no_configured_tunnels()
    }
}

/// One driven dock frame, mirrored from `PanelFrameData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelFrame {
    /// `left` / `right` / `bottom` / `hidden`.
    pub placement: String,
    pub collapsed: bool,
    pub visible: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Default for PanelFrame {
    fn default() -> Self {
        Self {
            placement: "hidden".to_owned(),
            collapsed: false,
            visible: false,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }
    }
}

/// One dock-rail stripe button, mirrored from `StripeButtonData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StripeButton {
    pub panel_id: String,
    pub slot: String,
    pub icon: String,
    pub label: String,
    pub active: bool,
}

/// One paired-split boundary handle, mirrored from `SplitHandleData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SplitHandle {
    /// `left` / `right` / `bottom`.
    pub side: String,
    pub boundary: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Host-computed drop target highlight rectangle, mirrored from
/// `PanelDragIndicator`. Coordinates are relative to the panel area top-left
/// (the same origin `panel_drag_start/move/drop` report).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PanelDragIndicator {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Render-relevant layout subset of `LayoutProjection`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LayoutProjection {
    pub stripe_width_px: i32,
    pub left_width_px: i32,
    pub right_width_px: i32,
    pub bottom_height_px: i32,
    pub left_effective_width_px: i32,
    pub right_effective_width_px: i32,
    pub bottom_effective_height_px: i32,
    /// Mirrors `LayoutProjection.left_split_ratio` / `right_split_ratio`: the
    /// LeftTop / RightTop share (0.20..0.80) when both panes of that side are
    /// open. Older payloads without the field default to 0.5.
    #[serde(default = "default_side_split_ratio")]
    pub left_split_ratio: f32,
    #[serde(default = "default_side_split_ratio")]
    pub right_split_ratio: f32,
    /// Mirrors `LayoutProjection.bottom_split_ratio`: the BottomLeft share
    /// (0.20..0.80) when both bottom panes are open. Default 0.62.
    #[serde(default = "default_bottom_split_ratio")]
    pub bottom_split_ratio: f32,
    pub sftp_docked_bottom: bool,
    /// Mirrors `LayoutProjection.nav_rail_active`. The current Host
    /// `compute_panel_layout` hardcodes `rail_active: false`
    /// (`crates/yshell-app/src/runtime/panels.rs`), so this is always `false`;
    /// `nav_rail_available` is the breakpoint flag the Host actually computes.
    pub nav_rail_active: bool,
    pub nav_rail_available: bool,
    pub dock_toggle_visible: bool,
    pub dock_auto_collapsed: bool,
    pub sessions_frame: PanelFrame,
    /// Always `hidden` in the current Host: `PanelId::Local` is fused into the
    /// SFTP panel and removed from the dockable panel set, so
    /// `layout_projection` never finds a frame for it.
    pub local_frame: PanelFrame,
    pub sftp_frame: PanelFrame,
    pub tunnels_frame: PanelFrame,
    pub quick_commands_frame: PanelFrame,
    pub transfers_frame: PanelFrame,
    pub stripe_buttons: Vec<StripeButton>,
    /// Mirrors `LayoutProjection.layout_drag_scale_permille` (Host
    /// `layout_drag_scale(area_width) * 1000`): the narrow-window squeeze
    /// factor that side-width drags divide their pointer delta by.
    pub layout_drag_scale_permille: i32,
    /// Mirrors `LayoutProjection.split_handles` (pair boundaries from
    /// `compute_panel_layout`; empty when no side/bottom slot holds two
    /// active panels).
    pub split_handles: Vec<SplitHandle>,
    /// Mirrors `LayoutProjection.drag_indicator`: `Some(rect)` while a Host
    /// panel drag has a valid drop target (`panel_drag_start` /
    /// `panel_drag_move`), `None` after drop/cancel or over the workspace.
    pub drag_indicator: Option<PanelDragIndicator>,
}

fn default_side_split_ratio() -> f32 {
    0.5
}

fn default_bottom_split_ratio() -> f32 {
    0.62
}

impl LayoutProjection {
    /// A left dock actually occupies horizontal space.
    pub const fn left_open(&self) -> bool {
        self.left_effective_width_px > 0
    }

    /// A right dock actually occupies horizontal space.
    pub const fn right_open(&self) -> bool {
        self.right_effective_width_px > 0
    }

    /// A bottom dock actually occupies vertical space.
    pub const fn bottom_open(&self) -> bool {
        self.bottom_effective_height_px > 0
    }
}

/// One split leaf, mirrored from `WorkspacePaneLeafProjection` (render-relevant
/// fields only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WorkspacePaneLeaf {
    pub pane_id: i32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub empty: bool,
    pub focused: bool,
    /// Mirrors `WorkspacePaneLeafProjection.quick_connect`.
    ///
    /// The current Host `workspace_split_projection` hardcodes this to `false`
    /// (`crates/yshell-app/src/runtime/tabs.rs`, `quick_connect: false`), so it
    /// is NOT a usable "this leaf shows Quick Connect" signal. Use
    /// [`Self::is_new_tab`] (`mode_text == "new"`) instead, and keep this field
    /// only because the Host wire carries it.
    pub quick_connect: bool,
    pub tab_id: String,
    pub title_text: String,
    /// `new` / `terminal` / `sftp` (per-leaf terminal mode).
    pub mode_text: String,
    pub quick_connect_input_text: String,
    pub quick_connect_error_text: String,
    /// Per-leaf tab strip rows (`tabs` in Host `WorkspacePaneLeafProjection`).
    /// Each row is a `TabData` whose `active` flag is relative to this leaf;
    /// empty when the Host sends none (older payloads / non-split default).
    pub tabs: Vec<TabProjection>,
    pub sync_member: bool,
    pub sync_eligible: bool,
    /// Stage F per-leaf scrollbar geometry: current scroll offset from the
    /// live bottom (`0` = live view).
    pub scroll_offset: u64,
    /// Total addressable lines of this leaf's terminal (scrollback + viewport).
    pub scrollback_lines: i32,
    /// Viewport rows of this leaf's terminal. `scrollback_lines <= viewport_rows`
    /// means there is nothing to scroll and no scrollbar is drawn.
    pub viewport_rows: i32,
    /// Stage F (Q7): `frame_id` of this leaf's active terminal session (0 for
    /// non-terminal / empty leaves; older payloads default to 0). The Host
    /// worker uses it, together with the leaf's tab id / mode, to fetch this
    /// leaf's own `get_pane_terminal_snapshot` only when its frame changed.
    pub terminal_frame_id: u64,
    /// Per-leaf SFTP tool state (default for terminal / New Tab / empty
    /// leaves; absent in older payloads defaults to the empty projection).
    pub sftp: SftpPaneProjection,
}

impl WorkspacePaneLeaf {
    pub fn is_terminal(&self) -> bool {
        self.mode_text == "terminal"
    }

    pub fn is_sftp(&self) -> bool {
        self.mode_text == "sftp"
    }

    pub fn is_new_tab(&self) -> bool {
        self.mode_text == "new"
    }

    /// Whether this leaf has a terminal frame that can be rendered from its
    /// own per-pane snapshot.
    ///
    /// Real `terminal` leaves always qualify. A `new` (New Tab) leaf qualifies
    /// when the Host reports a live terminal session for it (`terminal_frame_id
    /// > 0`): the default New Tab page keeps a local shell running behind Quick
    /// Connect, and the UI renders that shell whenever the layer is not covering
    /// the leaf (in particular, non-focused leaves never show the layer).
    /// Empty and `sftp` leaves never request a terminal frame.
    pub fn has_terminal_frame(&self) -> bool {
        !self.empty
            && !self.is_sftp()
            && (self.is_terminal() || (self.is_new_tab() && self.terminal_frame_id > 0))
    }
}

/// One draggable split handle, mirrored from Host `WorkspaceSplitterProjection`.
///
/// `x`/`y`/`w`/`h` and `parent_x`/`parent_y`/`parent_w`/`parent_h` are
/// normalized (0..=1) rectangles inside the split workspace, the same unit as
/// [`WorkspacePaneLeaf`] geometry. `vertical == true` is a column-resize
/// handle between left/right leaves; `vertical == false` is a row-resize
/// handle between top/bottom leaves. `split_id` is the opaque id passed to
/// Host `set_split_ratio([split_id, ratio])`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WorkspaceSplitter {
    pub split_id: i32,
    /// `true` = vertical bar (left/right split); `false` = horizontal bar
    /// (up/down split). Matches Host `WorkspaceSplitterProjection.vertical`.
    pub vertical: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub parent_x: f32,
    pub parent_y: f32,
    pub parent_w: f32,
    pub parent_h: f32,
    pub ratio: f32,
}

/// Split-workspace state, mirrored from `WorkspaceSplitProjection`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WorkspaceSplitProjection {
    pub active: bool,
    pub orientation_text: String,
    pub ratio: f32,
    pub focused_pane: i32,
    pub pane_count: i32,
    pub can_split: bool,
    pub can_close_pane: bool,
    pub pane0_tab_id: String,
    pub pane0_title_text: String,
    pub pane0_empty: bool,
    /// Mirrors `pane0_quick_connect`. The Host derives it from
    /// `leaves[0].quick_connect`, which is currently hardcoded to `false`; use
    /// the leaf's `mode_text == "new"` (`WorkspacePaneLeaf::is_new_tab`) to
    /// detect a New Tab / Quick Connect leaf.
    pub pane0_quick_connect: bool,
    pub pane1_tab_id: String,
    pub pane1_title_text: String,
    pub pane1_empty: bool,
    /// Mirrors `pane1_quick_connect`; see [`Self::pane0_quick_connect`] (also
    /// currently always `false` from the Host).
    pub pane1_quick_connect: bool,
    pub leaves: Vec<WorkspacePaneLeaf>,
    /// Draggable split handles flattened from the Host split tree
    /// (`WorkspaceSplitProjection.splitters`). Normalized geometry; each
    /// `split_id` can be committed through `set_split_ratio`.
    pub splitters: Vec<WorkspaceSplitter>,
}

/// Dock/panel visibility booleans copied from the projection (`*_visible`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DockVisibility {
    pub sessions: bool,
    pub sftp: bool,
    pub tunnels: bool,
    pub commands: bool,
    pub local: bool,
    pub transfers: bool,
    /// `plugins_visible`: the Host-rendered plugin-panes dock is active.
    pub plugins: bool,
}

impl DockVisibility {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            sessions: projection.sessions_visible,
            sftp: projection.sftp_visible,
            tunnels: projection.tunnels_visible,
            commands: projection.commands_visible,
            local: projection.local_visible,
            transfers: projection.transfers_visible,
            plugins: projection.plugins_visible,
        }
    }

    /// Any dock panel active in its slot.
    pub const fn any_visible(&self) -> bool {
        self.sessions
            || self.sftp
            || self.tunnels
            || self.commands
            || self.local
            || self.transfers
            || self.plugins
    }

    /// Lookup by projection panel id (`sessions` / `sftp` / `tunnels` /
    /// `quick_commands` / `local` / `transfers`), the same ids as
    /// `stripe_buttons[].panel_id` (Host `PanelId::as_str()`).
    ///
    /// The Quick Commands panel is `quick_commands` on the Host; `commands` is
    /// accepted as a legacy alias because the matching `AppProjection` flag is
    /// named `commands_visible`.
    pub const fn get(&self, panel_id: &str) -> Option<bool> {
        match panel_id.as_bytes() {
            b"sessions" => Some(self.sessions),
            b"sftp" => Some(self.sftp),
            b"tunnels" => Some(self.tunnels),
            b"quick_commands" | b"commands" => Some(self.commands),
            b"local" => Some(self.local),
            b"transfers" => Some(self.transfers),
            b"plugins" => Some(self.plugins),
            _ => None,
        }
    }
}

/// Status-bar connection and generic status text copied from the projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StatusView {
    pub text: String,
    /// i18n template kind (empty = use `text` verbatim as English fallback).
    pub kind: String,
    pub param_1: String,
    pub param_2: String,
    pub connection_state_text: String,
    pub connection_target_text: String,
    pub connection_busy: bool,
}

/// App theme and accent as carried by the flat `settings_appearance_*`
/// projection fields.
///
/// Source of truth: Host `AppProjection::settings_appearance_mode_index`,
/// `settings_appearance_accent_index`, `settings_appearance_active_accent_*`
/// and `settings_appearance_accent_*_swatches`
/// (crates/yshell-app/src/runtime/projection.rs), populated from
/// `AppThemeDraft` (runtime/settings.rs). The Slint main window applies these
/// through `bootstrap::apply_app_theme_preview` on every projection tick.
///
/// These are the **effective app-theme values of the current projection**:
/// while Settings → Appearance is open the Host projects the live draft
/// (instant preview), and cancelling reverts the projection to the persisted
/// baseline. They are **not** OS state: the projection never says whether the
/// operating system is currently dark, so a Shell rendering `mode_index == 0`
/// must combine this with its own system-dark signal (Slint:
/// `Theme.mode == 0 && Theme.system-scheme == dark`).
///
/// Terminal palette colors (`settings_appearance_palette_swatches`,
/// `settings_appearance_color_scheme_name_text`, `settings_appearance_style_*`,
/// `theme_manager_*`) are a Settings / terminal-style concern and are not part
/// of this app-chrome slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppThemeView {
    /// `settings_appearance_mode_index`: `0` follow system, `1` light, `2` dark
    /// (`AppThemeDraft::mode_index` / `slint_mode_index`).
    pub mode_index: i32,
    /// `settings_appearance_accent_index`: index into the Host
    /// `APP_ACCENT_IDS` order — `0` follow system (resolves to the blue
    /// preset), `1` blue, `2` teal, `3` purple, `4` green, `5` orange,
    /// `6` magenta.
    pub accent_index: i32,
    /// `settings_appearance_active_accent_light`: resolved accent RGB for the
    /// light palette (index 0 "follow system" resolves to blue here too).
    pub active_accent_light: [u8; 3],
    /// `settings_appearance_active_accent_dark`: resolved accent RGB for the
    /// dark palette.
    pub active_accent_dark: [u8; 3],
    /// `settings_appearance_accent_light_swatches`: seven light-palette accent
    /// swatches in `APP_ACCENT_IDS` order. Index 0 is the white placeholder
    /// for the follow-system split swatch that the Slint UI paints itself.
    pub accent_light_swatches: Vec<[u8; 3]>,
    /// `settings_appearance_accent_dark_swatches`: seven dark-palette swatches;
    /// index 0 is the dark placeholder for the follow-system split swatch.
    pub accent_dark_swatches: Vec<[u8; 3]>,
}

impl AppThemeView {
    /// Mode `0`: the app follows the OS light/dark appearance.
    pub fn follows_system(&self) -> bool {
        self.mode_index == 0
    }

    /// Resolved dark flag, mirroring Slint `Theme.dark`
    /// (`mode == 2 || (mode == 0 && system-scheme == dark)`): explicit dark
    /// (2), or follow-system (0) when the caller's OS appearance is dark. Any
    /// other value (light 1, absent/unknown) renders light, exactly like Slint.
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.mode_index == 2 || (self.mode_index == 0 && system_dark)
    }

    /// Accent RGB for the resolved palette: `active_accent_dark` when dark,
    /// `active_accent_light` when light.
    pub fn accent_rgb(&self, system_dark: bool) -> [u8; 3] {
        if self.is_dark(system_dark) {
            self.active_accent_dark
        } else {
            self.active_accent_light
        }
    }
}

/// One visible row of the sidebar saved-session tree, mirrored from Host
/// `SessionTreeRow` (crates/yshell-app/src/runtime/sessions.rs).
///
/// The Host flattens the tree in display order (a folder row followed by its
/// visible children); collapsed folders emit no child rows. There is no parent
/// field: renderers use `depth` (0 = top-level folder) and the row order.
///
/// `id` is the only key a click needs, and the Host resolves it against
/// folders before sessions (`sessions.rs::select_saved_session_by_id`,
/// `activate_saved_session_tree_node`): folder rows pass it to
/// `toggle_saved_folder`, session rows pass it to
/// `select_saved_session_by_id` / `activate_saved_session_tree_node`. There is
/// no separate folder-vs-session id field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionTreeRow {
    /// `"folder"` or `"session"`.
    pub kind: String,
    /// Nesting level; `0` is a top-level folder.
    pub depth: i32,
    /// Folder name or session name.
    pub label: String,
    /// Sessions: `user@host` (host only without a username); folders: decimal
    /// count of visible sessions below the folder.
    pub detail: String,
    /// Folder id or saved-session profile id.
    ///
    /// Always a JSON string. It can be a legacy/persisted id (`saved-sessions`,
    /// `folder-prod`, `saved-one`) or, since c3cc6a8, an opaque generated id
    /// (`folder-12345678`, `saved-session-12345678`). Never treat it as numeric.
    pub id: String,
    /// Whether a folder row is expanded (always `false` for sessions).
    pub expanded: bool,
    /// Whether this row is the current tree selection.
    pub selected: bool,
    /// Slint `Icon` name for session rows; empty for folders.
    pub icon_name: String,
    /// Session transport type: `ssh` / `telnet` / `serial`; empty for folders
    /// (and for legacy payloads without the field).
    pub session_type: String,
}

/// One saved session's live connection status row for the Sessions Manager.
///
/// Mirrors Host `SavedSessionStatusRow` (`runtime/sessions_manager.rs`),
/// projected 1:1 from the real runtime state of tabs that are currently open
/// for that saved profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedSessionStatusRow {
    /// Saved-session profile id (matches `SessionTreeRow.id` for session rows).
    pub session_id: String,
    /// `connected` / `connecting` / `failed` / `needs-auth` / `disconnected` /
    /// `idle` (stable ids; the Shell localizes them).
    pub state_text: String,
    /// Failure detail for `failed` / `needs-auth` rows; empty otherwise.
    pub error_text: String,
}

/// One managed private key offered by the Auth prompt or the Session Editor.
///
/// Mirrors Host `AuthKeyOptionData` (`crates/yshell-app/src/runtime/connection.rs`
/// L2183) and the Slint `AuthKeyOption` struct. `detail` is a Host-composed
/// human-readable summary (algorithm / fingerprint); render it verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AuthKeyOption {
    /// Managed key id (`KeyProfile.id`), opaque string.
    pub id: String,
    /// Key label (e.g. `"Work key"`).
    pub label: String,
    /// Host-composed detail text (algorithm / fingerprint).
    pub detail: String,
}

/// One keyboard-interactive prompt of the active Auth challenge round.
///
/// Mirrors Host `AuthPromptQuestionData` (`crates/yshell-app/src/runtime/connection.rs`
/// L2191) and the Slint `AuthKeyboardPrompt` struct. `echo == false` means the
/// answer is a secret (masked input); `answer` is the draft the Host projects
/// (empty for a fresh round; the wire carries whatever the Host sends).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AuthPromptQuestion {
    /// Server-provided prompt text.
    pub text: String,
    /// Whether the answer is echoed (plain input) vs masked.
    pub echo: bool,
    /// Draft answer for this prompt.
    pub answer: String,
}

/// One SSH tab hit in Find Across SSH, mirrored from Host
/// `TerminalFindAcrossRow` (`crates/yshell-app/src/runtime/projection.rs`
/// L2026).
///
/// Host `refresh_terminal_search_across_sessions` emits one row per terminal
/// tab that has at least one match on its visible screen, in tab order.
/// `tab_id` is the opaque string `TabData.id`; `title` is the tab display
/// title; `snippet` is the matched line with up to 24 characters of context on
/// each side (prefixed/suffixed with `…` when truncated); `match_count` is the
/// number of matches in that tab's visible screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TerminalFindAcrossRow {
    pub tab_id: String,
    pub title: String,
    pub snippet: String,
    pub match_count: i32,
}

// ---------------------------------------------------------------------------
// Session Editor advanced row structs (wave 2-B) + SFTP / Local / Transfers
// row structs, all copied 1:1 from the Host serialized structs named below.
// ---------------------------------------------------------------------------

/// One managed proxy selectable in the Session Editor, mirrored from Host
/// `ProxyProfileOptionData` (`crates/yshell-app/src/runtime/proxies.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProxyProfileOptionData {
    /// Managed proxy id (`ProxyProfile.id`), opaque string.
    pub id: String,
    /// Proxy label shown in the picker.
    pub label: String,
    /// Host-composed detail text (protocol / address / username / password
    /// state); render it verbatim.
    pub detail: String,
}

/// One tri-state override row of the Session Editor Appearance / Terminal
/// sections or the Folder Editor Appearance / Terminal / Logging sections,
/// mirrored from Host `TriStateFieldData`
/// (`crates/yshell-app/src/runtime/theme.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TriStateFieldData {
    /// Stable field key (e.g. `appearance.color_scheme`,
    /// `appearance.font_family`, `terminal.scrollback_lines`).
    pub key: String,
    pub label: String,
    pub hint: String,
    /// `text` | `number` | `hex` | `toggle` | `choice`.
    pub kind: String,
    /// `inherit` | `explicit`.
    pub state: String,
    /// Draft value as input text (always a string, even for numbers / hex /
    /// colors).
    pub value: String,
    /// Where the inherited value comes from: `builtin` | `global` | `folder` |
    /// `scheme` | `local-folder` | `local-session`.
    pub source_kind: String,
    /// Source parameter (folder name / scheme name); empty when the source
    /// has no parameter (`builtin`, `global`).
    pub source_param: String,
    /// Choice labels (`kind == "choice"`); empty otherwise.
    pub options: Vec<String>,
    /// Selected choice index; `-1` when unused (`kind != "choice"`).
    pub selected: i32,
    /// Color swatches (`[r, g, b]` triples) for palette rows; empty otherwise.
    pub swatches: Vec<[u8; 3]>,
}

/// Page-level Inherit source of the Session Editor, mirrored from Host
/// `EditorInheritSourceData` (`crates/yshell-app/src/runtime/editor.rs`).
/// Rows are ordered like `EditorInheritScope::ALL`: auth / login / proxy /
/// tunnels / style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorInheritSourceData {
    /// `folder` | `global`.
    pub kind: String,
    /// Name of the nearest parent folder defining the scope; empty when
    /// `kind == "global"`.
    pub param: String,
}

/// One Login Script step row of the Session Editor, mirrored from Host
/// `EditorLoginStepRowData` (`crates/yshell-app/src/runtime/editor.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorLoginStepRowData {
    /// `keys` | `wait`.
    pub kind: String,
    /// User-supplied step name; may be empty.
    pub name: String,
    /// Host-composed fallback detail when unnamed: the first line of `Keys`,
    /// or `N ms`.
    pub detail: String,
}

/// One tunnel row of the Session Editor list, mirrored from Host
/// `EditorTunnelRowData` (`crates/yshell-app/src/runtime/editor.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorTunnelRowData {
    /// `local` | `remote` | `dynamic`.
    pub kind: String,
    /// User-supplied tunnel name; empty = fall back to the kind label.
    pub name: String,
    /// `bind -> target` summary (dynamic rows carry `bind` only).
    pub route: String,
}

/// One session type choice of the Session Editor (`ssh` / `telnet` / `serial`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorSessionTypeOptionData {
    pub id: String,
    pub label: String,
}

/// One character-encoding choice of the Session Editor (`Encoding::ALL` order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorEncodingOptionData {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// One enabled SSH algorithm of the Session Editor allowlist (user order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorSshAlgorithmRowData {
    /// `kex` | `host_key` | `cipher` | `mac` | `compression`.
    pub category: String,
    pub category_label: String,
    pub name: String,
    /// Present in this build's catalog; `false` = old config name preserved
    /// verbatim (saving fails until removed).
    pub supported: bool,
    /// Compatibility-only algorithm in this build's catalog.
    pub legacy: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
}

/// One SSH algorithm catalog entry with its current enabled flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EditorSshAlgorithmOptionData {
    pub category: String,
    pub category_label: String,
    pub name: String,
    pub legacy: bool,
    pub enabled: bool,
}

/// One SFTP / local file-list row, mirrored from Host `FileRowData`
/// (`crates/yshell-app/src/sftp_view.rs`). Both panes share the same row
/// shape on the Host (`SftpRowData` and `LocalRowData` are type aliases of
/// `FileRowData`), so the wire models a single struct for both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FileRowData {
    /// Full entry name (`..` for the synthetic parent row).
    pub name: String,
    /// Absolute path (drag payloads / path actions).
    pub path_text: String,
    pub kind_text: String,
    pub size_text: String,
    pub modified_text: String,
    pub permissions_text: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    /// Synthetic `..` row: navigation to the parent directory, never a
    /// selection or operation target.
    pub is_parent: bool,
    /// Multi-select highlight (the Host runtime owns the selection set).
    pub selected: bool,
    /// Name part that may be shortened when the column is narrow.
    pub name_head: String,
    /// Name part that always stays visible: the extension plus the three
    /// characters before it (last three characters when there is no
    /// extension).
    pub name_tail: String,
}

/// One SFTP / local pane breadcrumb, mirrored from Host `FileCrumbData`
/// (`crates/yshell-app/src/runtime/sftp.rs`). `SftpCrumbData` is a Host type
/// alias of the same struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FileCrumbData {
    pub label: String,
    pub path: String,
}

/// Host `SftpRowData` alias (`= FileRowData`), for callers that name the
/// remote row type directly.
pub type SftpRowData = FileRowData;

/// Host `LocalRowData` alias (`= FileRowData`), for callers that name the
/// local row type directly.
pub type LocalRowData = FileRowData;

/// Host `SftpCrumbData` alias (`= FileCrumbData`).
pub type SftpCrumbData = FileCrumbData;

/// One split leaf's SFTP tool state, mirrored from the Host's
/// `SftpPaneProjection` (`crates/yshell-app/src/runtime/sftp.rs`).
///
/// The Host already parks per-tab SFTP state and projects it for every
/// `WorkspacePaneLeafProjection.sftp`; this mirror lets the GPUI split leaf
/// render that leaf's own real listing/path/local pane without borrowing the
/// focused-tab `sftp_*` flat fields. `Default` means "no parked state" (empty
/// listing, not connected) and matches the Host default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SftpPaneProjection {
    pub path_text: String,
    pub rows: Vec<FileRowData>,
    pub crumbs: Vec<FileCrumbData>,
    pub selected_index: i32,
    pub connected: bool,
    pub sort_column_text: String,
    pub sort_ascending: bool,
    pub sort_text: String,
    pub show_hidden: bool,
    pub item_count: i32,
    pub dir_count: i32,
    pub selected_count: i32,
    pub empty_text: String,
    pub error_text: String,
    pub remote_edit_active: bool,
    pub remote_edit_text: String,
    pub remote_edit_loading: bool,
    pub remote_edit_loading_text: String,
    pub spinner_phase: i32,
    pub local_rows: Vec<FileRowData>,
    pub local_crumbs: Vec<FileCrumbData>,
    pub local_path_separator: String,
    pub local_permissions_visible: bool,
    pub local_path_text: String,
    pub local_sort_column_text: String,
    pub local_sort_ascending: bool,
    pub local_sort_text: String,
    pub local_show_hidden: bool,
    pub local_item_count: i32,
    pub local_dir_count: i32,
    pub local_selected_count: i32,
    pub local_empty_text: String,
    pub local_error_text: String,
    pub local_retry_visible: bool,
    pub local_selected_name_text: String,
    pub local_selection_key: String,
    pub sftp_selection_key: String,
    pub column_ratio: f32,
    /// Local pane collapsed flag (Host `local_pane.collapsed`); the per-leaf
    /// dock layout uses it to render the collapsed strip.
    pub local_collapsed: bool,
}

impl Default for SftpPaneProjection {
    fn default() -> Self {
        Self {
            path_text: "/".to_owned(),
            rows: Vec::new(),
            crumbs: Vec::new(),
            selected_index: -1,
            connected: false,
            sort_column_text: "name".to_owned(),
            sort_ascending: true,
            sort_text: "Name ↑".to_owned(),
            show_hidden: false,
            item_count: 0,
            dir_count: 0,
            selected_count: 0,
            empty_text: String::new(),
            error_text: String::new(),
            remote_edit_active: false,
            remote_edit_text: String::new(),
            remote_edit_loading: false,
            remote_edit_loading_text: String::new(),
            spinner_phase: 0,
            local_rows: Vec::new(),
            local_crumbs: Vec::new(),
            local_path_separator: "\\".to_owned(),
            local_permissions_visible: !cfg!(windows),
            local_path_text: "/".to_owned(),
            local_sort_column_text: "name".to_owned(),
            local_sort_ascending: true,
            local_sort_text: "Name ↑".to_owned(),
            local_show_hidden: false,
            local_item_count: 0,
            local_dir_count: 0,
            local_selected_count: 0,
            local_empty_text: String::new(),
            local_error_text: String::new(),
            local_retry_visible: true,
            local_selected_name_text: String::new(),
            local_selection_key: String::new(),
            sftp_selection_key: String::new(),
            column_ratio: 0.5,
            local_collapsed: false,
        }
    }
}

/// One transfer-drawer row, mirrored from Host `TransferRowData`
/// (`crates/yshell-app/src/runtime/transfer.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TransferRowData {
    pub id: String,
    /// `upload` | `download`.
    pub direction_id: String,
    pub direction_text: String,
    /// File name shown as the row title (source side of the transfer).
    pub file_name_text: String,
    pub source_text: String,
    pub destination_text: String,
    /// Transfer status id (e.g. `queued` / `running` / `paused` /
    /// `completed` / `failed` / `cancelled`).
    pub status_id: String,
    pub status_text: String,
    pub progress_text: String,
    /// `-1` when the total size is unknown.
    pub progress_percent: i32,
    pub error_text: String,
    pub retry_count: i32,
    pub max_retries: i32,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_retry: bool,
    pub can_cancel: bool,
    pub can_remove: bool,
    pub is_active: bool,
    pub is_failed: bool,
    pub is_completed: bool,
}

/// One saved known-host entry, mirrored from Host `HostKeyEntryData`
/// (`crates/yshell-app/src/runtime/auth.rs`). `key_line` is currently always
/// empty on the Host (the known-hosts data model has no key line).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HostKeyEntryData {
    pub algorithm: String,
    pub fingerprint: String,
    pub key_line: String,
}

/// One `host:port` group of saved known-host entries, mirrored from Host
/// `HostKeyGroupData` (`crates/yshell-app/src/runtime/auth.rs`). Groups are
/// sorted by `(host, port)` and entries within a group by algorithm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HostKeyGroupData {
    pub host: String,
    pub port: u16,
    pub entries: Vec<HostKeyEntryData>,
}

/// One row of the Private Keys manager list, mirrored from Host
/// `PrivateKeyRowData` (`crates/yshell-app/src/runtime/auth.rs`).
///
/// Rows follow the Host managed-key order (`private_key_entries()`). `used_by`
/// is the Host display label (`PrivateKeyEntryInfo::used_by_label`): `"no
/// saved session"` when no saved session references the key, otherwise the
/// referencing session names joined with `", "`. The secret key material and
/// passphrase never cross the wire; `passphrase_stored` and
/// `material_present` are flags only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PrivateKeyRowData {
    /// Managed private key id, opaque string.
    pub id: String,
    /// Display label of the key.
    pub label: String,
    /// Key algorithm name as reported by the public key, e.g. `ssh-ed25519` /
    /// `ssh-rsa` / `ecdsa-sha2-nistp256`.
    pub algorithm: String,
    /// Public-key fingerprint.
    pub fingerprint: String,
    /// A passphrase is stored for this key (the secret itself is never
    /// projected).
    pub passphrase_stored: bool,
    /// Private key material is present in the secret store.
    pub material_present: bool,
    /// Saved sessions referencing this key joined with `", "`; the Host
    /// projects `"no saved session"` when unused.
    pub used_by: String,
    /// Row is selected in the manager list.
    pub selected: bool,
}

/// One row of the Proxy Manager list, mirrored from Host `ProxyRowData`
/// (`crates/yshell-app/src/runtime/proxies.rs`).
///
/// Rows are sorted by lower-cased name, then opaque id. `protocol` is the Host
/// display string (`SOCKS4` / `SOCKS4a` / `SOCKS5` / `HTTP CONNECT`),
/// `address` is the preformatted `host:port` (UI rows never parse numbers),
/// and `used_by` is the comma-separated list of saved sessions referencing the
/// profile (empty when unused).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProxyRowData {
    /// Managed proxy id (`ProxyProfile.id`), opaque string.
    pub id: String,
    pub name: String,
    /// Display protocol: `SOCKS4` / `SOCKS4a` / `SOCKS5` / `HTTP CONNECT`.
    pub protocol: String,
    /// Preformatted `host:port`.
    pub address: String,
    /// Username; empty when the profile has none.
    pub username: String,
    /// A password is stored for this profile (the secret itself is never
    /// projected).
    pub password_stored: bool,
    /// Resolve DNS through the proxy.
    pub dns_by_proxy: bool,
    /// Saved sessions referencing this profile, joined with `", "`; empty when
    /// unused.
    pub used_by: String,
    /// Row is selected in the manager list.
    pub selected: bool,
}

/// One row of the independent Theme Manager list, mirrored from Host
/// `ThemeManagerRowData` (`crates/yshell-app/src/runtime/theme.rs`).
///
/// `swatches` carries `[r, g, b]` palette chips: the four role colors
/// (foreground, background, cursor, selection) followed by the ANSI accents
/// 1, 2, 4, 3 — eight triples for the current Host, never truncated by the
/// list. Built-ins are immutable (`builtin == true`); `selected` marks the row
/// shown by the live preview and `current` marks the global default
/// (`terminal.color_scheme`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ThemeManagerRowData {
    pub id: String,
    pub name: String,
    /// Role colors + ANSI accents (`[r, g, b]` triples).
    pub swatches: Vec<[u8; 3]>,
    /// Built-in themes are immutable (Edit/Delete disabled, Clone enabled).
    pub builtin: bool,
    /// Row is selected for the live preview.
    pub selected: bool,
    /// Row is the current global default theme.
    pub current: bool,
}

/// Wire mirror of the Host `yshell_terminal::TerminalFrame` behind
/// `theme_manager_preview`.
///
/// The Host serializes `TerminalFrame` as `{ width, height, cell_width,
/// cell_height, rgba, surface_background }`. This crate intentionally has no
/// `yshell-terminal` dependency and the preview surface color already travels
/// separately as `theme_manager_preview_background: [u8; 3]`, so
/// `surface_background` (a Host `TerminalColor` `{red, green, blue}` object) is
/// **not** modelled here: serde ignores it on decode and it is not emitted on
/// wire re-serialization. The other Host fields keep their exact names/types:
/// the four metrics are `u32` physical pixels and `rgba` is the RGBA byte
/// buffer serialized as a compact standard base64 string (no line breaks).
/// Legacy payloads that carry `rgba` as a JSON array of `0..=255` integers
/// still decode. Every field defaults to `0` / empty so an absent, partial or
/// very large frame still decodes; the Host sends `null` for the whole
/// `Option` while the manager is closed.
mod base64_bytes {
    use std::fmt;

    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    use serde::de::{self, SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(BytesVisitor)
    }

    struct BytesVisitor;

    impl<'de> Visitor<'de> for BytesVisitor {
        type Value = Vec<u8>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a base64 string or an array of bytes")
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            STANDARD
                .decode(value)
                .map_err(|error| E::custom(format!("invalid base64 byte buffer: {error}")))
        }

        fn visit_bytes<E>(self, value: &[u8]) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(value.to_vec())
        }

        fn visit_byte_buf<E>(self, value: Vec<u8>) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(value)
        }

        fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let mut bytes = Vec::with_capacity(sequence.size_hint().unwrap_or(0).min(1 << 20));
            while let Some(byte) = sequence.next_element::<u8>()? {
                bytes.push(byte);
            }
            Ok(bytes)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ThemePreviewFrame {
    pub width: u32,
    pub height: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    /// RGBA bytes exactly as serialized by Host `TerminalFrame.rgba`.
    #[serde(with = "base64_bytes")]
    pub rgba: Vec<u8>,
}

/// Default for fields whose historical behaviour was "shown" (missing in old
/// Host payloads must keep the local directory pane visible).
fn default_true() -> bool {
    true
}

/// Read-only slice of `AppProjection` decoded from Shell IPC JSON.
///
/// This is intentionally not the entire `AppProjection`: it only carries what
/// the first GPUI main shell renders. Extra JSON fields are ignored on decode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellProjection {
    // Tabs (TabData).
    pub tabs: Vec<TabProjection>,
    pub active_tab_id: String,
    pub active_tab_mode_text: String,
    pub tab_name_text: String,
    pub tab_state_text: String,
    pub tab_has_session: bool,
    pub tab_count: i32,

    // Session / menu enablement (flat Host fields).
    /// `has_active_session`: a focused runtime terminal session exists.
    pub has_active_session: bool,
    /// `active_session_connected`: the focused runtime session is `connected`.
    pub active_session_connected: bool,
    /// `has_saved_selection`: a saved session (profile) is selected in the
    /// Sessions tree (Host Edit/Update/Delete menu enablement). False when a
    /// folder or nothing is selected (`selected_saved_session_id.is_some()`).
    pub has_saved_selection: bool,

    // Close-tabs confirmation (flat `close_tabs_confirm_*` Host fields).
    /// A tab/window close is waiting for the user's confirm/cancel decision.
    pub close_tabs_confirm_visible: bool,
    /// The pending close is for one tab (vs. a batch).
    pub close_tabs_confirm_single: bool,
    /// Display title of the single pending tab; empty for a batch.
    pub close_tabs_confirm_name_text: String,
    /// Number of tabs in the pending close (0 when nothing is pending).
    pub close_tabs_confirm_count: i32,
    /// How many of those tabs have an active connection (0 when none).
    pub close_tabs_confirm_active_count: i32,
    /// Host-composed consequence lines shown as bullets (verbatim, already
    /// localized/English product copy; empty when there is nothing to list).
    pub close_tabs_confirm_details: Vec<String>,
    /// Host-composed note under the consequences (empty = hidden).
    pub close_tabs_confirm_note_text: String,

    // Tab context menu (computed by the Host for the right-clicked tab; see
    // `runtime/menus.rs::tab_menu_*` and `runtime/projection.rs`).
    pub tab_menu_close_others_enabled: bool,
    pub tab_menu_close_left_enabled: bool,
    pub tab_menu_close_right_enabled: bool,
    pub tab_menu_close_all_enabled: bool,
    pub tab_menu_close_disconnected_enabled: bool,
    /// Reconnect/Disconnect are enabled for the right-clicked tab.
    pub tab_menu_reconnect_enabled: bool,
    pub tab_menu_disconnect_enabled: bool,
    /// "Move to new window" / "Move to main window" are enabled for the
    /// right-clicked tab. Both are `false` when no window is registered.
    pub tab_menu_move_to_new_window_enabled: bool,
    pub tab_menu_move_to_main_window_enabled: bool,
    /// Mode of the right-clicked tab: `new` / `terminal` / `sftp`; empty when
    /// no tab context menu is prepared.
    pub tab_menu_mode_text: String,
    /// Right-clicked tab can switch between Terminal and SFTP.
    pub tab_menu_switch_mode_enabled: bool,
    /// Split Right / Split Down enabled (active tab exists and the current
    /// split can take another pane).
    pub tab_menu_split_enabled: bool,
    /// Close Current Pane enabled (`workspace_split.can_close_pane`).
    pub tab_menu_close_pane_enabled: bool,
    /// "Sync Input for This Tab": enabled / checked / disabled-reason id.
    /// `tab_menu_receive_key_input_reason_text` is `""` when enabled, else
    /// `no-session` / `not-connected` / `local-terminal`.
    pub tab_menu_receive_key_input_enabled: bool,
    pub tab_menu_receives_key_input_checked: bool,
    pub tab_menu_receive_key_input_reason_text: String,
    /// Active tab can switch Terminal -> SFTP (content context menu).
    pub active_tab_can_switch_to_sftp: bool,

    // Window-close confirmation (N7): a window with active connections is
    // waiting for its "Close and disconnect" confirmation.
    pub close_window_confirm_visible: bool,
    /// Number of connected/connecting tabs in that window.
    pub close_window_confirm_active_count: i32,
    /// The projected window's last tab was closed: the Shell must take the
    /// normal window-close path (`request_close_window`). Cleared for Close All
    /// Tabs (which reopens a fresh page) and when the close prompt is cancelled.
    pub window_close_requested: bool,

    // Quit confirmation consequences (application-level). The Host projects
    // only the bullets + note, never a `quit_confirm_visible` flag (Slint's
    // `quit_dialog_visible` is Shell-local state), so the wire models none.
    /// Host-composed consequence bullets; empty when there is nothing to list.
    pub quit_confirm_details: Vec<String>,
    /// Host-composed note under the consequences; empty = hidden.
    pub quit_confirm_note_text: String,

    // Terminal header + body kind.
    pub terminal_title_name_text: String,
    pub terminal_title_has_session: bool,
    pub terminal_body_text: String,
    pub terminal_body_kind_text: String,
    pub terminal_frame_id: u64,
    /// Focused terminal viewport columns (`terminal_viewport_columns: i32` in
    /// Host `AppProjection`); `0` when there is no focused terminal.
    pub terminal_viewport_columns: i32,
    /// Focused terminal viewport rows (`terminal_viewport_rows: i32` in Host
    /// `AppProjection`); `0` when there is no focused terminal.
    pub terminal_viewport_rows: i32,
    /// Focused terminal viewport offset (`terminal_scroll_offset: u64` in Host
    /// `AppProjection`): number of lines scrolled back from the live bottom,
    /// `0` = live view. Drives the GPUI scrollbar thumb position.
    pub terminal_scroll_offset: u64,
    /// Focused terminal total addressable line count
    /// (`terminal_scrollback_lines: i32` in Host `AppProjection`): scrollback
    /// lines plus the visible viewport rows. `0` when there is no focused
    /// terminal. The scrollbar is shown only when this exceeds
    /// `terminal_viewport_rows`; the maximum scroll offset is
    /// `terminal_scrollback_lines - terminal_viewport_rows`.
    pub terminal_scrollback_lines: i32,
    /// Focused terminal currently has a selection (`terminal_selection_active:
    /// bool` in Host); `false` when there is no focused terminal.
    pub terminal_selection_active: bool,
    /// Focused terminal has a copyable selection (`terminal_has_selection:
    /// bool` in Host; same source as `terminal_selection_active`).
    pub terminal_has_selection: bool,
    /// Focused terminal selection: number of Unicode characters in the
    /// selected text (`terminal_selection_characters: i32` in Host; the same
    /// count as `terminal_selection_text().chars().count()`). `0` when there
    /// is no selection, the focused tab is not a terminal, or the session is
    /// disconnected. Drives the status-bar selection chip.
    pub terminal_selection_characters: i32,
    /// Focused terminal selection: display/grid rows covered by the normalized
    /// selection range, inclusive (`terminal_selection_lines: i32` in Host;
    /// blank rows and each soft-wrapped row count as one row). `0` when there
    /// is no selection. The chip is hidden while this is not positive.
    pub terminal_selection_lines: i32,
    /// `terminal_input_activity`: the projected window's active tab is a
    /// terminal and its shell successfully accepted non-empty input bytes
    /// within the Host's short activity-hold window (uplink / ↑ "sending
    /// input"). `false` for a new tab / Quick Connect / SFTP tab or an idle
    /// session; absent in older Host payloads defaults to `false`.
    pub terminal_input_activity: bool,
    /// `terminal_output_activity`: the projected window's active tab is a
    /// terminal and its shell delivered non-empty output bytes into the
    /// terminal parser within the Host's short activity-hold window
    /// (downlink / ↓ "receiving output"). `false` for a non-terminal active
    /// tab or an idle session; absent in older Host payloads defaults to
    /// `false`.
    pub terminal_output_activity: bool,
    /// Focused terminal has scrollback content (`terminal_has_scrollback:
    /// bool` in Host; Clear Scrollback enablement); `false` without a focused
    /// terminal.
    pub terminal_has_scrollback: bool,
    /// Focused terminal's current screen has visible content
    /// (`terminal_has_screen_content: bool` in Host; Select/Copy Screen
    /// enablement); `false` without a focused terminal.
    pub terminal_has_screen_content: bool,

    // --- Phase 7: Find dialog (`terminal_search_*` / `terminal_find_across_*`) -
    // Flat Host fields copied 1:1 from `AppProjection`. The Find dialog's
    // visibility is Shell-local (Slint `terminal-find-visible`): the Host
    // projection has no `terminal_find_visible` field, so the wire models none.
    /// `terminal_search_query_text`: Find query verbatim (untrimmed).
    pub terminal_search_query_text: String,
    /// `terminal_search_case_sensitive`: "Match case" toggle.
    pub terminal_search_case_sensitive: bool,
    /// `terminal_search_whole_word`: "Whole word" toggle.
    pub terminal_search_whole_word: bool,
    /// `terminal_search_regex`: "Use regex" toggle.
    pub terminal_search_regex: bool,
    /// `terminal_search_error_text`: Host search error (e.g.
    /// `Invalid regex: ...`); empty when clean.
    pub terminal_search_error_text: String,
    /// `terminal_search_kind_text`: `prompt` (empty query) / `invalid` (error)
    /// / `empty` (no match) / `found`.
    pub terminal_search_kind_text: String,
    /// `terminal_search_match_count`: number of matches; in Find Across mode
    /// the number of [`TerminalFindAcrossRow`] rows.
    pub terminal_search_match_count: i32,
    /// `terminal_search_current_index`: 1-based current match; `0` when there
    /// is none. In Find Across mode the 1-based position of the selected row.
    pub terminal_search_current_index: i32,
    /// `terminal_search_across`: "Find across SSH tabs" toggle.
    pub terminal_search_across: bool,
    /// `terminal_find_across_rows`: per-tab hits for Find Across SSH, in tab
    /// order; empty when not searching across or nothing matched.
    pub terminal_find_across_rows: Vec<TerminalFindAcrossRow>,
    /// `terminal_find_across_selected_index`: 0-based selected row in
    /// `terminal_find_across_rows`; `-1` when no row is selected. A missing
    /// field defaults to `0` on the wire (the Host always sends `-1` when
    /// nothing is selected).
    pub terminal_find_across_selected_index: i32,

    // Saved-session tree (Sessions dock data source).
    pub session_tree_rows: Vec<SessionTreeRow>,
    /// `session_search_text`: the Sessions search query verbatim (untrimmed;
    /// Host `session_search_query`).
    pub session_search_text: String,
    /// `saved_session_selection_id_text`: from Host
    /// `saved_session_selection_parts()` — the selected folder's id when the
    /// selection kind is `folder`, the stale profile id when a selected saved
    /// session no longer exists (`missing`), and `""` for a resolved `profile`
    /// or `none` selection. The selection kind lives in
    /// `saved_session_selection_kind_text` (`profile` / `folder` / `missing`
    /// / `none`), which this slice does not model.
    pub saved_session_selection_id_text: String,
    /// `saved_session_count`: total saved sessions in the Host config tree
    /// (independent of the current search filter and collapsed folders).
    pub saved_session_count: i32,
    /// `saved_session_status_rows`: live per-saved-session connection status
    /// (Sessions Manager row status); one entry per saved profile, in saved
    /// profile order. Never fabricated.
    pub saved_session_status_rows: Vec<SavedSessionStatusRow>,
    // Auth prompts: pending password / host-key confirmation dialogs (flat
    // Host fields; see `crates/yshell-app/src/runtime/projection.rs`).
    /// `password_prompt_visible`: a connection is waiting for a password /
    /// keyboard-interactive secret (the secret itself is never projected).
    pub password_prompt_visible: bool,
    /// `password_prompt_host_text`: `user@host:port` shown in the prompt.
    pub password_prompt_host_text: String,
    /// `host_key_prompt_visible`: a first-time or changed host key is waiting
    /// for Trust Once / Trust and Save / Replace and Trust.
    pub host_key_prompt_visible: bool,
    /// `host_key_prompt_text`: full Host-composed body (multi-line English
    /// fallback; renderers may use the split fields below instead).
    pub host_key_prompt_text: String,
    /// `host_key_prompt_target_text`: `user@host:port` (empty when idle).
    pub host_key_prompt_target_text: String,
    /// `host_key_prompt_known_hosts_path_text`: path of `known_hosts.toml`.
    pub host_key_prompt_known_hosts_path_text: String,
    /// `host_key_prompt_algorithm_text`: presented key algorithm, e.g.
    /// `ssh-ed25519` / `ecdsa-sha2-nistp256`.
    pub host_key_prompt_algorithm_text: String,
    /// `host_key_prompt_fingerprint_text`: presented fingerprint; bare hex is
    /// grouped in 4-character chunks by the Host (`aabb ccdd ...`).
    pub host_key_prompt_fingerprint_text: String,
    /// `host_key_prompt_expected_algorithm_text`: previously saved algorithm
    /// (`changed` mode only; empty for `first-trust`).
    pub host_key_prompt_expected_algorithm_text: String,
    /// `host_key_prompt_expected_fingerprint_text`: previously saved
    /// fingerprint (`changed` mode only; empty for `first-trust`).
    pub host_key_prompt_expected_fingerprint_text: String,
    /// `host_key_prompt_mode_text`: `""` (idle) / `first-trust` / `changed`
    /// (`HostKeyPromptMode`).
    pub host_key_prompt_mode_text: String,

    // --- Phase 6: Auth multi-method prompt (`auth_prompt_*`) ---------------
    // 24 flat Host fields, copied 1:1 from
    // `crates/yshell-app/src/runtime/projection.rs` L2625-2648
    // (`AppRuntime::auth_prompt_projection_parts`). The Host owns every value;
    // this slice never derives or fills them. The legacy `password_prompt_*` /
    // `host_key_prompt_*` fields above are a separate prompt family.
    /// `auth_prompt_visible`: an auth prompt (password / public key /
    /// keyboard-interactive) is waiting for the user.
    pub auth_prompt_visible: bool,
    /// `auth_prompt_host_text`: `user@host:port` target (port included once).
    pub auth_prompt_host_text: String,
    /// `auth_prompt_problem_text`: Host-composed reason for the last failed
    /// attempt; empty when there is no problem to report.
    pub auth_prompt_problem_text: String,
    /// `auth_prompt_has_usable_method`: at least one method can be attempted
    /// (Host reports `true` while idle).
    pub auth_prompt_has_usable_method: bool,
    /// `auth_prompt_selected_method`: selected method index — `0` password /
    /// `1` public key / `2` keyboard-interactive (`AuthPromptMethod::index`).
    pub auth_prompt_selected_method: i32,
    /// `auth_prompt_password_visible`: password method is offered.
    pub auth_prompt_password_visible: bool,
    /// `auth_prompt_publickey_visible`: public-key method is offered.
    pub auth_prompt_publickey_visible: bool,
    /// `auth_prompt_keyboard_visible`: keyboard-interactive method is offered.
    pub auth_prompt_keyboard_visible: bool,
    /// `auth_prompt_submit_enabled`: password submit is enabled (selected
    /// method is password and the Host-side password draft is non-empty).
    pub auth_prompt_submit_enabled: bool,
    /// `auth_prompt_password_text`: Host always projects `""` (the password
    /// secret is never sent over the wire); kept for shape parity.
    pub auth_prompt_password_text: String,
    /// `auth_prompt_remember_password`: "remember password" toggle.
    pub auth_prompt_remember_password: bool,
    /// `auth_prompt_key_options`: managed private keys selectable for public
    /// key auth (Host `AuthKeyOptionData` rows).
    pub auth_prompt_key_options: Vec<AuthKeyOption>,
    /// `auth_prompt_selected_key_index`: index into `auth_prompt_key_options`;
    /// `-1` when no managed key is selected.
    pub auth_prompt_selected_key_index: i32,
    /// `auth_prompt_selected_key_label`: `"{label} {algorithm}"` of the
    /// selected key, or the browsed legacy key path; empty when none.
    pub auth_prompt_selected_key_label: String,
    /// `auth_prompt_passphrase_text`: Host always projects `""` (the key
    /// passphrase is never sent over the wire); kept for shape parity.
    pub auth_prompt_passphrase_text: String,
    /// `auth_prompt_use_agent`: "use ssh-agent" toggle for public-key auth.
    pub auth_prompt_use_agent: bool,
    /// `auth_prompt_publickey_submit_enabled`: public-key submit is enabled.
    pub auth_prompt_publickey_submit_enabled: bool,
    /// `auth_prompt_challenge_name`: name of the active keyboard-interactive
    /// round; empty when no round is active.
    pub auth_prompt_challenge_name: String,
    /// `auth_prompt_challenge_instruction`: instruction of the active round;
    /// empty when no round is active.
    pub auth_prompt_challenge_instruction: String,
    /// `auth_prompt_challenge_prompts`: prompts of the active round; empty
    /// when no round is active.
    pub auth_prompt_challenge_prompts: Vec<AuthPromptQuestion>,
    /// `auth_prompt_challenge_round`: 1-based index of the active round;
    /// `0` when no keyboard-interactive round is active.
    pub auth_prompt_challenge_round: i32,
    /// `auth_prompt_challenge_round_total`: number of rounds seen so far
    /// (`0` when no round is active).
    pub auth_prompt_challenge_round_total: i32,
    /// `auth_prompt_keyboard_final_round`: the active round is the last one.
    pub auth_prompt_keyboard_final_round: bool,
    /// `auth_prompt_keyboard_submit_enabled`: keyboard-interactive submit is
    /// enabled for the active round.
    pub auth_prompt_keyboard_submit_enabled: bool,

    // --- Phase 6: Session Editor v1 (`editor_*`) ----------------------------
    // Flat Host fields copied 1:1 from `AppProjection`
    // (`crates/yshell-app/src/runtime/projection.rs`). There is no
    // `editor_status_text` in the Host projection; it is deliberately not
    // modelled here.
    /// `editor_modal_visible`: the Session Editor modal is open.
    pub editor_modal_visible: bool,
    /// `editor_discard_dialog_visible`: closing a dirty editor is waiting for
    /// the Discard Changes / Keep Editing decision.
    pub editor_discard_dialog_visible: bool,
    /// `editor_is_dirty`: the editor draft differs from the saved session.
    pub editor_is_dirty: bool,
    /// `editor_target_editing`: the editor is editing an existing session (vs
    /// creating a new one).
    pub editor_target_editing: bool,
    /// `editor_target_session_id_text`: saved-session profile id being edited;
    /// empty for a new session.
    pub editor_target_session_id_text: String,
    /// `editor_name_text`: session name input.
    pub editor_name_text: String,
    /// `editor_host_text`: host input.
    pub editor_host_text: String,
    /// `editor_port_text`: port input (decimal text, not a number).
    pub editor_port_text: String,
    /// `editor_username_text`: username input.
    pub editor_username_text: String,
    /// `editor_auth_method_text`: auth method id — `password` / `private_key`
    /// / `agent` / `keyboard_interactive` (`EditorAuthMethod::label`).
    pub editor_auth_method_text: String,
    /// `editor_password_text`: Host always projects `""` (secret never on the
    /// wire); kept for shape parity.
    pub editor_password_text: String,
    /// `editor_passphrase_text`: Host always projects `""` (secret never on
    /// the wire); kept for shape parity.
    pub editor_passphrase_text: String,
    /// `editor_has_stored_password`: a password is already stored for this
    /// session.
    pub editor_has_stored_password: bool,
    /// `editor_selected_key_index`: index into `editor_key_options`; `-1`
    /// when no managed key is selected.
    pub editor_selected_key_index: i32,
    /// `editor_key_options`: managed private keys selectable in the editor.
    pub editor_key_options: Vec<AuthKeyOption>,
    /// `editor_section_text`: active editor section id (`general` /
    /// `authentication` / `proxy` / ...; `EditorSection::label`).
    pub editor_section_text: String,
    /// `editor_selected_key_missing`: the selected `key_id` no longer exists
    /// in the key manager.
    pub editor_selected_key_missing: bool,
    /// `editor_legacy_key_path_text`: legacy path-only private-key path
    /// (read-only hint; empty when not legacy).
    pub editor_legacy_key_path_text: String,
    /// `editor_legacy_key_has_passphrase`: the legacy key has a stored
    /// passphrase.
    pub editor_legacy_key_has_passphrase: bool,
    /// `editor_folder_label_text`: breadcrumb label of the target folder
    /// (e.g. `"Ops / Prod"`).
    pub editor_folder_label_text: String,
    /// `editor_folder_id_text`: target folder id; empty when none/unknown.
    pub editor_folder_id_text: String,
    /// `editor_folder_known`: the target folder id resolves to a live folder.
    pub editor_folder_known: bool,

    // --- Session Editor advanced slices (wave 2-B: auth test / proxy / ------
    // --- Inherit / login script / tunnels / overrides / icon / notes) --------
    // Flat Host fields copied 1:1 from `AppProjection`
    // (`crates/yshell-app/src/runtime/projection.rs`), with nested rows
    // matching `runtime/{editor,proxies,theme}.rs`.
    /// `editor_auth_test_kind_text`: Editor Auth Test status kind — `hint` /
    /// `loaded` / `success` / `failed` (`EditorAuthTestStatus::kind_id`).
    pub editor_auth_test_kind_text: String,
    /// `editor_auth_test_host_text`: host label reported by a successful auth
    /// test; empty otherwise.
    pub editor_auth_test_host_text: String,
    /// `editor_auth_test_backend_text`: reserved; the current Host always
    /// projects `""`.
    pub editor_auth_test_backend_text: String,
    /// `editor_auth_test_startup_text`: startup snippet reported by a
    /// successful auth test; empty otherwise.
    pub editor_auth_test_startup_text: String,
    /// `editor_auth_test_error_text`: failure message; empty unless
    /// `editor_auth_test_kind_text == "failed"`.
    pub editor_auth_test_error_text: String,
    /// `editor_proxy_mode_text`: proxy mode id — `none` / `managed` / `legacy`
    /// (`EditorProxyMode::label`).
    pub editor_proxy_mode_text: String,
    /// `editor_proxy_options`: managed proxy profiles selectable for the
    /// session (Host `ProxyProfileOptionData` rows).
    pub editor_proxy_options: Vec<ProxyProfileOptionData>,
    /// `editor_selected_proxy_index`: index into `editor_proxy_options`;
    /// `-1` when no managed proxy is selected.
    pub editor_selected_proxy_index: i32,
    /// `editor_proxy_selected_detail_text`: read-only summary of the selected
    /// managed proxy (protocol / address / username / password state); empty
    /// when none.
    pub editor_proxy_selected_detail_text: String,
    /// `editor_proxy_legacy_text`: read-only summary of a legacy per-session
    /// proxy or dangling proxy reference; empty when not legacy.
    pub editor_proxy_legacy_text: String,
    /// `editor_proxy_selected_missing`: the selected managed proxy no longer
    /// exists in the proxy manager (saving is rejected).
    pub editor_proxy_selected_missing: bool,
    /// `editor_tunnel_summary_kind_text`: `none` (editor draft has no tunnels)
    /// / `rows` (`editor_tunnel_summary_rows_text` carries summary lines).
    pub editor_tunnel_summary_kind_text: String,
    /// `editor_tunnel_summary_rows_text`: Host-composed summary lines for the
    /// editor draft's tunnels, joined with `\n`; empty when `kind == "none"`.
    pub editor_tunnel_summary_rows_text: String,
    /// `editor_tunnel_summary_count`: number of tunnels in the editor draft.
    pub editor_tunnel_summary_count: i32,
    /// `editor_session_type_text`: selected session type id (`ssh` / `telnet` /
    /// `serial` / `local`).
    pub editor_session_type_text: String,
    /// `editor_session_type_index`: 0 SSH / 1 Telnet / 2 Serial / 3 Local.
    pub editor_session_type_index: i32,
    /// `editor_session_type_locked`: type is fixed once the session exists.
    pub editor_session_type_locked: bool,
    /// `editor_session_type_options`: session type picker choices.
    pub editor_session_type_options: Vec<EditorSessionTypeOptionData>,
    /// `editor_encoding_text`: selected encoding id.
    pub editor_encoding_text: String,
    /// `editor_encoding_index`: index in `Encoding::ALL`.
    pub editor_encoding_index: i32,
    /// `editor_encoding_options`: full encoding catalog.
    pub editor_encoding_options: Vec<EditorEncodingOptionData>,
    /// `editor_telnet_local_echo_index`: Telnet local echo choice index.
    pub editor_telnet_local_echo_index: i32,
    /// `editor_telnet_local_echo_text`: `auto` / `force_local` / `disabled`.
    pub editor_telnet_local_echo_text: String,
    /// `editor_serial_port_text`: serial port name.
    pub editor_serial_port_text: String,
    /// `editor_serial_baud_rate_text`: serial baud rate text.
    pub editor_serial_baud_rate_text: String,
    /// `editor_serial_data_bits_text`: serial data bits text.
    pub editor_serial_data_bits_text: String,
    /// `editor_serial_parity_index`: parity choice index.
    pub editor_serial_parity_index: i32,
    /// `editor_serial_stop_bits_index`: stop bits choice index.
    pub editor_serial_stop_bits_index: i32,
    /// `editor_serial_flow_control_index`: flow control choice index.
    pub editor_serial_flow_control_index: i32,
    /// `editor_serial_newline_index`: newline choice index.
    pub editor_serial_newline_index: i32,
    /// `editor_serial_hex_send_newline_index`: hex send newline choice index.
    pub editor_serial_hex_send_newline_index: i32,
    /// `editor_serial_local_echo`: serial local echo toggle.
    pub editor_serial_local_echo: bool,
    /// `editor_serial_dtr`: serial DTR toggle.
    pub editor_serial_dtr: bool,
    /// `editor_serial_rts`: serial RTS toggle.
    pub editor_serial_rts: bool,
    /// `editor_serial_hex_display`: serial HEX display toggle.
    pub editor_serial_hex_display: bool,
    /// `editor_ssh_algorithm_rows`: enabled SSH algorithms in user order.
    pub editor_ssh_algorithm_rows: Vec<EditorSshAlgorithmRowData>,
    /// `editor_ssh_algorithm_options`: full catalog with enabled flags.
    pub editor_ssh_algorithm_options: Vec<EditorSshAlgorithmOptionData>,
    /// `editor_appearance_fields`: tri-state Appearance override rows
    /// (`TriStateFieldData`; color scheme / font / font size / backup font).
    pub editor_appearance_fields: Vec<TriStateFieldData>,
    /// `editor_terminal_fields`: tri-state Terminal override rows
    /// (`TriStateFieldData`; scrollback limits).
    pub editor_terminal_fields: Vec<TriStateFieldData>,
    /// `session_editor_preview`: Session Editor Appearance live preview
    /// frame; `None` unless the editor is open on Appearance and the Host
    /// produced a frame. Mirrors Host
    /// `Option<yshell_terminal::TerminalFrame>` with the wire
    /// [`ThemePreviewFrame`] (Host `surface_background` ignored).
    pub session_editor_preview: Option<ThemePreviewFrame>,
    /// `session_editor_preview_background`: surface background RGB behind the
    /// Session Editor preview, following the preview palette.
    pub session_editor_preview_background: [u8; 3],
    // Legacy inline Tunnels form fields: the Host still projects them, but
    // the Tunnels section is a list + dialog (`editor_tunnels` /
    // `editor_tunnel_dialog_*`); these are not the tunnel-list source.
    /// `editor_tunnel_kind_text`: legacy inline form kind (`local` / `remote`
    /// / `dynamic`).
    pub editor_tunnel_kind_text: String,
    /// `editor_tunnel_bind_host_text`: legacy inline form bind host.
    pub editor_tunnel_bind_host_text: String,
    /// `editor_tunnel_bind_port_text`: legacy inline form bind port (text).
    pub editor_tunnel_bind_port_text: String,
    /// `editor_tunnel_target_host_text`: legacy inline form target host.
    pub editor_tunnel_target_host_text: String,
    /// `editor_tunnel_target_port_text`: legacy inline form target port
    /// (text).
    pub editor_tunnel_target_port_text: String,
    /// `editor_icon_index`: icon picker index — `0` Default (terminal), `3`
    /// custom image, and built-in presets use `1`, `2` and `4..=16`.
    pub editor_icon_index: i32,
    /// `editor_icon_custom_text`: custom icon path; non-empty only when
    /// `editor_icon_index == 3`.
    pub editor_icon_custom_text: String,
    /// `editor_notes_text`: session notes draft.
    pub editor_notes_text: String,
    /// `editor_inherit_auth`: Authentication section inherits from the parent
    /// folder/global.
    pub editor_inherit_auth: bool,
    /// `editor_inherit_connection`: Connection section (host/port/serial/
    /// telnet/encoding, per session type) inherits from the parent folder.
    pub editor_inherit_connection: bool,
    /// `editor_folder_defaults_active`: the Session Editor is editing a
    /// folder's per-type default pages instead of a saved session. General and
    /// Appearance are hidden in this mode.
    pub editor_folder_defaults_active: bool,
    /// `editor_inherit_login_script`: Login Script section inherits.
    pub editor_inherit_login_script: bool,
    /// `editor_inherit_proxy`: Proxy section inherits.
    pub editor_inherit_proxy: bool,
    /// `editor_inherit_tunnels`: Tunnels section inherits.
    pub editor_inherit_tunnels: bool,
    /// `editor_inherit_terminal_style`: Terminal Style section inherits.
    pub editor_inherit_terminal_style: bool,
    /// `editor_inherit_sources`: page-level Inherit sources, ordered auth /
    /// login / proxy / tunnels / style (Host `EditorInheritSourceData` rows).
    pub editor_inherit_sources: Vec<EditorInheritSourceData>,
    /// `editor_parent_auth_summary_text`: resolved parent Authentication
    /// summary shown while Inherit is on; empty when nothing resolves.
    pub editor_parent_auth_summary_text: String,
    /// `editor_parent_proxy_summary_text`: resolved parent Proxy summary; empty
    /// when none.
    pub editor_parent_proxy_summary_text: String,
    /// `editor_parent_terminal_style_text`: resolved parent Terminal Style
    /// scheme display name; empty when none.
    pub editor_parent_terminal_style_text: String,
    /// `editor_parent_login_step_count`: number of steps in the resolved
    /// parent Login Script; `0` when none.
    pub editor_parent_login_step_count: i32,
    /// `editor_parent_tunnel_count`: number of forwards in the resolved parent
    /// Tunnels scope; `0` when none.
    pub editor_parent_tunnel_count: i32,
    /// `editor_login_steps`: Login Script step rows
    /// (Host `EditorLoginStepRowData` rows, in execution order).
    pub editor_login_steps: Vec<EditorLoginStepRowData>,
    /// `editor_selected_login_step`: 0-based selected step index; `-1` when no
    /// row is selected.
    pub editor_selected_login_step: i32,
    /// `editor_login_step_dialog_visible`: the Login Script step sub-dialog is
    /// open (add or edit).
    pub editor_login_step_dialog_visible: bool,
    /// `editor_login_step_is_edit`: the step dialog is editing an existing
    /// step (vs adding a new one).
    pub editor_login_step_is_edit: bool,
    /// `editor_login_step_kind_text`: step dialog kind — `keys` / `wait`; the
    /// closed-dialog default is `keys`.
    pub editor_login_step_kind_text: String,
    /// `editor_login_step_name_text`: step name input in the dialog.
    pub editor_login_step_name_text: String,
    /// `editor_login_step_keys_text`: raw Keys input in the dialog.
    pub editor_login_step_keys_text: String,
    /// `editor_login_step_tokens`: `{host}` / `{username}` session tokens are
    /// expanded for the Keys input.
    pub editor_login_step_tokens: bool,
    /// `editor_login_step_millis_text`: Wait duration input text (decimal ms);
    /// the closed-dialog default is `"500"`.
    pub editor_login_step_millis_text: String,
    /// `editor_tunnels`: tunnel list rows of the editor draft
    /// (Host `EditorTunnelRowData` rows, in config order).
    pub editor_tunnels: Vec<EditorTunnelRowData>,
    /// `editor_selected_tunnel`: 0-based selected tunnel index; `-1` when no
    /// row is selected.
    pub editor_selected_tunnel: i32,
    /// `editor_tunnel_dialog_visible`: the tunnel sub-dialog is open (add or
    /// edit).
    pub editor_tunnel_dialog_visible: bool,
    /// `editor_tunnel_is_edit`: the tunnel dialog is editing an existing row
    /// (vs adding a new one).
    pub editor_tunnel_is_edit: bool,
    /// `editor_tunnel_name_text`: tunnel name input in the dialog.
    pub editor_tunnel_name_text: String,
    /// `editor_tunnel_dialog_kind_text`: tunnel dialog kind — `local` /
    /// `remote` / `dynamic`; the closed-dialog default is `local`.
    pub editor_tunnel_dialog_kind_text: String,
    /// `editor_tunnel_dialog_bind_host_text`: bind host input; the
    /// closed-dialog default is `"127.0.0.1"`.
    pub editor_tunnel_dialog_bind_host_text: String,
    /// `editor_tunnel_dialog_bind_port_text`: bind port input (decimal text).
    pub editor_tunnel_dialog_bind_port_text: String,
    /// `editor_tunnel_dialog_target_host_text`: target host input.
    pub editor_tunnel_dialog_target_host_text: String,
    /// `editor_tunnel_dialog_target_port_text`: target port input (decimal
    /// text).
    pub editor_tunnel_dialog_target_port_text: String,
    /// `editor_tunnel_enabled`: the tunnel draft row is enabled; the Host
    /// projects `true` when the dialog is closed.
    pub editor_tunnel_enabled: bool,
    /// `editor_scheme_options`: Terminal Style scheme dropdown labels
    /// (built-in + user schemes).
    pub editor_scheme_options: Vec<String>,
    /// `editor_scheme_index`: selected entry in `editor_scheme_options`.
    pub editor_scheme_index: i32,
    /// `editor_proxy_option_labels`: proxy dropdown labels — `["no-proxy",
    /// ...managed profile labels]` (`no-proxy` is mapped to product copy by
    /// the UI).
    pub editor_proxy_option_labels: Vec<String>,
    /// `editor_proxy_option_index`: selected entry in
    /// `editor_proxy_option_labels`; `0` = `no-proxy`.
    pub editor_proxy_option_index: i32,

    // --- Phase 12: Folder Editor (`folder_editor_*` flat fields) ------------
    // Copied 1:1 from Host `AppProjection` (N5). Visibility and every draft
    // value are Host-owned; the wire never derives them. The three
    // `*_fields` lists reuse [`TriStateFieldData`] (Host `runtime/theme.rs`),
    // the same row shape as the Session Editor override slices above.
    /// `folder_editor_visible`: the Folder Editor modal is open.
    pub folder_editor_visible: bool,
    /// `folder_editor_is_new`: the Folder Editor is creating a new folder
    /// (`folder_editor_name_text` is then the editable name draft and the
    /// parent path is `folder_editor_path_text`); false = editing an existing
    /// folder's defaults.
    pub folder_editor_is_new: bool,
    /// `folder_editor_name_text`: name of the target folder.
    pub folder_editor_name_text: String,
    /// `folder_editor_path_text`: path/breadcrumb of the target folder.
    pub folder_editor_path_text: String,
    /// `folder_editor_status_text`: inline status English fallback; empty when
    /// there is nothing to report.
    pub folder_editor_status_text: String,
    /// `folder_editor_status_kind_text`: i18n template kind of the inline
    /// status (`folder-defaults-opened` / `folder-defaults-saved`); empty when
    /// there is nothing to report.
    pub folder_editor_status_kind_text: String,
    /// `folder_editor_status_param_1_text`: first status template parameter
    /// (currently the folder name).
    pub folder_editor_status_param_1_text: String,
    /// `folder_editor_status_param_2_text`: second status template parameter
    /// (currently always empty).
    pub folder_editor_status_param_2_text: String,
    /// `folder_editor_appearance_fields`: tri-state Appearance rows (theme
    /// reference + fonts; Host `TriStateFieldData` rows).
    pub folder_editor_appearance_fields: Vec<TriStateFieldData>,
    /// `folder_editor_terminal_fields`: tri-state Terminal rows (scrollback
    /// lines / memory cap; Host `TriStateFieldData` rows).
    pub folder_editor_terminal_fields: Vec<TriStateFieldData>,
    /// `folder_editor_logging_fields`: tri-state Logging rows (enabled /
    /// format / directory; Host `TriStateFieldData` rows).
    pub folder_editor_logging_fields: Vec<TriStateFieldData>,
    /// `folder_editor_inherit_appearance`: whole-page Inherit switch of the
    /// Appearance section (`true` = follow the parent chain, `false` = every
    /// field is an explicit folder override).
    pub folder_editor_inherit_appearance: bool,
    /// `folder_editor_inherit_terminal`: whole-page Inherit switch of the
    /// Terminal section (scrollback).
    pub folder_editor_inherit_terminal: bool,
    /// `folder_editor_inherit_logging`: whole-page Inherit switch of the
    /// Logging section.
    pub folder_editor_inherit_logging: bool,

    // Tunnels dock (active session's configured forwards + summary/empty kind).
    pub tunnels_summary_kind_text: String,
    pub tunnels_summary_rows_text: String,
    pub tunnel_rows: Vec<TunnelRow>,

    // Status bar.
    pub status_text: String,
    pub status_kind: String,
    pub status_param_1: String,
    pub status_param_2: String,
    pub status_connection_state_text: String,
    pub status_connection_target_text: String,
    pub status_connection_busy: bool,
    /// `terminal_sync_all_enabled`: terminal context menu `Sync Input for This
    /// Session` enablement (the focused terminal is connected).
    pub terminal_sync_all_enabled: bool,
    /// `terminal_sync_visible_enabled`: the focused terminal is already in the
    /// sync group (menu copy switches Enable/Disable; `input_sync_active` is
    /// "group non-empty").
    pub terminal_sync_visible_enabled: bool,
    /// `terminal_sync_stop_enabled`: terminal context menu `Pause` / `Stop Sync
    /// Input` enablement (the sync group is non-empty).
    pub terminal_sync_stop_enabled: bool,
    /// N9 input-sync status-bar chip: the sync group is non-empty.
    pub input_sync_active: bool,
    /// `input_sync_mode_text`: `""` (no group) / `group` / `paused`.
    pub input_sync_mode_text: String,
    /// Number of other sync-group members relative to the focused session
    /// (Host `SYNC -> n targets`); `0` when no group.
    pub input_sync_target_count: i32,
    /// `input_sync_source_name_text`: compatibility field; the group model has
    /// no "source session", so the Host always emits `""`.
    pub input_sync_source_name_text: String,
    /// `input_sync_notice_kind_text`: one-shot chip notice kind; `""` = no
    /// notice.
    pub input_sync_notice_kind_text: String,
    /// `input_sync_notice_param_text`: parameter for the chip notice kind;
    /// `""` when there is no notice / no parameter.
    pub input_sync_notice_param_text: String,
    /// N6 terminal logging: the active session is writing a log (REC chip).
    pub logging_active: bool,
    /// File name only (directory stripped) of the active/recent log, for the
    /// status-bar REC text; empty when there is no log path.
    pub logging_file_name_text: String,
    // --- Phase 7: N6 terminal logging (menu / dialog / status bar) ----------
    // `logging_active` and `logging_file_name_text` above belong to this Host
    // group; the remaining flat `logging_*` / `logging_dialog_*` /
    // `terminal_logging_*` fields are copied 1:1 from `AppProjection`.
    /// `logging_mode_text`: active session's logging mode id — `off` / `auto`
    /// / `manual` (Host `SessionLoggingMode::id`).
    pub logging_mode_text: String,
    /// `logging_path_text`: active or most recent log file path; empty = none.
    pub logging_path_text: String,
    /// `terminal_logging_start_enabled`: there is an active session (the menu
    /// item opens the start form or the stop prompt).
    pub terminal_logging_start_enabled: bool,
    /// `terminal_logging_stop_enabled`: the active session is writing a log.
    pub terminal_logging_stop_enabled: bool,
    /// `terminal_logging_open_file_enabled`: the active/recent log file exists.
    pub terminal_logging_open_file_enabled: bool,
    /// `terminal_logging_open_folder_enabled`: the log file's directory exists.
    pub terminal_logging_open_folder_enabled: bool,
    /// `logging_dialog_visible`: the terminal logging dialog is open (start
    /// form or stop prompt).
    pub logging_dialog_visible: bool,
    /// `logging_dialog_session_text`: display name of the target session.
    pub logging_dialog_session_text: String,
    /// `logging_dialog_directory_text`: directory input text.
    pub logging_dialog_directory_text: String,
    /// `logging_dialog_file_name_text`: file name input text.
    pub logging_dialog_file_name_text: String,
    /// `logging_dialog_file_name_error_text`: inline file-name validation error
    /// (Host `validate_log_file_name`); empty when valid.
    pub logging_dialog_file_name_error_text: String,
    /// `logging_dialog_path_error_text`: directory / open failure message
    /// (e.g. no folder chosen, session gone, file open failed); empty when
    /// clean.
    pub logging_dialog_path_error_text: String,
    /// `logging_dialog_file_exists`: the target file already exists (drives the
    /// overwrite confirmation).
    pub logging_dialog_file_exists: bool,
    /// `logging_dialog_raw_format`: `true` = raw (ANSI preserved), `false` =
    /// sanitized plain text (design default).
    pub logging_dialog_raw_format: bool,
    /// `logging_dialog_timestamps`: prefix lines with local `[HH:MM:SS]` (Host
    /// default `true`).
    pub logging_dialog_timestamps: bool,
    /// `logging_dialog_include_input`: record local input (design default off;
    /// enabling requires separate confirmation).
    pub logging_dialog_include_input: bool,
    /// `logging_dialog_input_confirmed`: the user confirmed recording input;
    /// the Host projects `include_input && input_confirmed`.
    pub logging_dialog_input_confirmed: bool,
    /// `logging_dialog_overwrite_confirmed`: the user confirmed overwriting an
    /// existing file (append otherwise).
    pub logging_dialog_overwrite_confirmed: bool,

    // Dock panel visibility (flat `*_visible` fields).
    pub sftp_visible: bool,
    pub tunnels_visible: bool,
    /// Mirrors `AppProjection.commands_visible` (`PanelId::QuickCommands`).
    ///
    /// The Host projects **no** Quick Commands rows and no Host-side empty-state
    /// text: only this visibility flag, `layout.quick_commands_frame` and the
    /// `quick_commands` stripe button exist. The Slint panel renders its own
    /// hardcoded empty copy ("Command presets are not available in this build
    /// yet."); this crate therefore deliberately models no command rows.
    pub commands_visible: bool,
    pub sessions_visible: bool,
    /// Mirrors `AppProjection.local_visible`, which is currently always `false`:
    /// Host `sanitize_layout` removes `PanelId::Local` from the dockable panels
    /// (`crates/yshell-app/src/runtime/panels.rs`), so `panel_visible(Local)` can
    /// never be true. Local files are rendered inside the SFTP panel.
    pub local_visible: bool,
    pub transfers_visible: bool,
    pub plugins_visible: bool,

    // --- SFTP workspace (`sftp_*` flat fields + `FileRowData` rows) ---------
    // Copied 1:1 from Host `AppProjection`
    // (`crates/yshell-app/src/runtime/projection.rs`). Row structs mirror
    // `sftp_view::FileRowData` (`SftpRowData` is a Host alias) and
    // `runtime::FileCrumbData` (`SftpCrumbData`).
    /// `sftp_available`: the SFTP lifecycle is `ready`; SFTP operation menu
    /// items are enabled from this flag.
    pub sftp_available: bool,
    /// `sftp_path_text`: current remote working directory text.
    pub sftp_path_text: String,
    /// `sftp_column_ratio`: per-SFTP-tab local/remote split ratio (`0..1`).
    pub sftp_column_ratio: f32,
    /// `sftp_listing_kind_text`: SFTP listing state kind — `connect-real` /
    /// `draft-disconnected` / `refresh-needs-session` / `empty-directory` /
    /// `rows` / `reconnect-failed` / `sync-missing-session` /
    /// `sync-disconnected` / `sync-reconnect` / `sync-failed`
    /// (`SftpListingState::kind_id`).
    pub sftp_listing_kind_text: String,
    /// `sftp_listing_rows_text`: Host-composed listing placeholder text for
    /// non-`rows` listing states; empty otherwise.
    pub sftp_listing_rows_text: String,
    /// `sftp_listing_session_key_text`: session key of a `sync-failed` listing
    /// state; empty otherwise.
    pub sftp_listing_session_key_text: String,
    /// `sftp_listing_path_text`: path of a `sync-failed` listing state; empty
    /// otherwise.
    pub sftp_listing_path_text: String,
    /// `sftp_listing_error_text`: error of a `sync-failed` listing state;
    /// empty otherwise.
    pub sftp_listing_error_text: String,
    /// `sftp_local_path_text`: local pane path shown in the SFTP workspace.
    pub sftp_local_path_text: String,
    /// `sftp_remote_target_text`: primary remote target text of the SFTP
    /// workspace.
    pub sftp_remote_target_text: String,
    /// `sftp_secondary_target_text`: secondary remote target text (second
    /// pane / tab); empty when absent.
    pub sftp_secondary_target_text: String,
    /// `sftp_permissions_text`: permissions summary of the selected remote
    /// entry.
    pub sftp_permissions_text: String,
    /// `sftp_session_status_kind_text`: SFTP session lifecycle kind —
    /// `disconnected` / `ready` / `failed` (`SftpSessionLifecycle::status_kind`).
    pub sftp_session_status_kind_text: String,
    /// `sftp_session_status_reason_text`: SFTP session status reason id; the
    /// current Host always projects `""`.
    pub sftp_session_status_reason_text: String,
    /// `sftp_session_status_detail_text`: SFTP session status detail/failure
    /// message; empty when the kind has no detail.
    pub sftp_session_status_detail_text: String,
    /// `sftp_session_status_session_key_text`: session key the SFTP session
    /// status belongs to; empty when unknown/disconnected.
    pub sftp_session_status_session_key_text: String,
    /// `sftp_remote_edit_remote_path_text`: remote path being edited in the
    /// remote-edit session; empty when no remote edit is active.
    pub sftp_remote_edit_remote_path_text: String,
    /// `sftp_remote_edit_local_path_text`: local path being edited in the
    /// remote-edit session; empty when no remote edit is active.
    pub sftp_remote_edit_local_path_text: String,
    /// `sftp_rows`: remote file-list rows, including the leading `..` marker
    /// (`FileRowData`).
    pub sftp_rows: Vec<FileRowData>,
    /// `sftp_crumbs`: remote breadcrumb segments (`FileCrumbData`).
    pub sftp_crumbs: Vec<FileCrumbData>,
    /// `sftp_selected_index`: 0-based selected remote row index; `-1` when no
    /// row is selected.
    pub sftp_selected_index: i32,
    /// `sftp_sort_column_text`: remote sort column id — `name` / `size` /
    /// `modified` / `permissions`.
    pub sftp_sort_column_text: String,
    /// `sftp_sort_ascending`: remote sort direction.
    pub sftp_sort_ascending: bool,
    /// `sftp_show_hidden`: remote pane shows hidden entries.
    pub sftp_show_hidden: bool,
    /// `sftp_show_local_directory`: show the local directory pane in the SFTP
    /// workspace. Missing in older Host payloads → visible (historical default).
    #[serde(default = "default_true")]
    pub sftp_show_local_directory: bool,
    /// `sftp_item_summary_text`: Host-composed remote item summary line.
    pub sftp_item_summary_text: String,
    /// `sftp_item_count`: number of remote file rows (excluding `..`).
    pub sftp_item_count: i32,
    /// `sftp_dir_count`: number of remote directory rows (excluding `..`).
    pub sftp_dir_count: i32,
    /// `sftp_empty_text`: Host-composed remote empty-state text; empty when
    /// rows exist.
    pub sftp_empty_text: String,
    /// `sftp_selected_name_text`: display name of the selected remote entry;
    /// empty when none.
    pub sftp_selected_name_text: String,
    /// `sftp_selected_path_text`: absolute path of the selected remote entry;
    /// empty when none.
    pub sftp_selected_path_text: String,
    /// `sftp_selected_permissions_text`: permissions text of the selected
    /// remote entry; empty when none.
    pub sftp_selected_permissions_text: String,
    /// `sftp_remote_edit_active`: a remote-edit session is active.
    pub sftp_remote_edit_active: bool,
    /// `sftp_remote_edit_loading`: a remote file download / listing load is in
    /// progress (drives the loading indicator).
    pub sftp_remote_edit_loading: bool,
    /// `sftp_remote_edit_loading_text`: file name of the remote file being
    /// downloaded; empty when not loading.
    pub sftp_remote_edit_loading_text: String,
    /// `sftp_spinner_phase`: Host-driven spinner phase (8 steps per turn).
    pub sftp_spinner_phase: i32,
    /// `sftp_selection_key_text`: joined selected remote paths (`\n`-joined),
    /// used as the drag/data binding key.
    pub sftp_selection_key_text: String,
    /// `sftp_selected_count`: remote multi-selection size (`0` = blank-area
    /// context menu).
    pub sftp_selected_count: i32,
    /// `sftp_menu_target_kind_text`: remote context-menu target kind — `file`
    /// / `dir` / `blank` / `multi`.
    pub sftp_menu_target_kind_text: String,
    /// `sftp_selection_single_file`: exactly one regular remote file is
    /// selected (enables single-file actions).
    pub sftp_selection_single_file: bool,

    // --- Local pane (`local_*` flat fields; shares `FileRowData`) -----------
    /// `local_path_text`: local pane path (lexically normalized absolute
    /// path).
    pub local_path_text: String,
    /// `local_rows`: local file-list rows, including the leading `..` marker
    /// (`FileRowData`; Host `LocalRowData` is an alias).
    pub local_rows: Vec<FileRowData>,
    /// `local_crumbs`: local breadcrumb segments (`FileCrumbData`).
    pub local_crumbs: Vec<FileCrumbData>,
    /// `local_path_separator`: separator between local breadcrumb segments
    /// (`\` on Windows, `/` elsewhere).
    pub local_path_separator: String,
    /// `local_sort_column_text`: local sort column id — `name` / `size` /
    /// `modified` / `permissions`.
    pub local_sort_column_text: String,
    /// `local_sort_ascending`: local sort direction.
    pub local_sort_ascending: bool,
    /// `local_show_hidden`: local pane shows hidden entries.
    pub local_show_hidden: bool,
    /// `local_item_count`: number of local file rows (excluding `..`).
    pub local_item_count: i32,
    /// `local_dir_count`: number of local directory rows (excluding `..`).
    pub local_dir_count: i32,
    /// `local_empty_text`: Host-composed local empty-state text; empty when
    /// rows exist.
    pub local_empty_text: String,
    /// `local_error_text`: Host-composed local pane error sentence; empty when
    /// clean.
    pub local_error_text: String,
    /// `local_error_kind_text`: stable local error kind id — `not-found` /
    /// `permission-denied` / `not-a-directory` / `invalid-path` / `other`;
    /// empty when clean.
    pub local_error_kind_text: String,
    /// `local_error_retryable`: the local error can be fixed by retrying
    /// (everything except `invalid-path`).
    pub local_error_retryable: bool,
    /// `local_selected_count`: local multi-selection size.
    pub local_selected_count: i32,
    /// `local_collapsed`: the local pane is collapsed.
    pub local_collapsed: bool,
    /// `local_selected_name_text`: names of up to three selected local entries
    /// (summary row); empty when none.
    pub local_selected_name_text: String,
    /// `local_selection_key_text`: joined selected local paths (`\n`-joined),
    /// used as the drag/data binding key.
    pub local_selection_key_text: String,

    // --- Transfers drawer (`transfer_*` flat fields + `TransferRowData`) -----
    /// `transfer_rows`: transfer drawer rows, newest first
    /// (`TransferRowData`).
    pub transfer_rows: Vec<TransferRowData>,
    /// `transfer_drawer_expanded`: the transfer drawer is expanded.
    pub transfer_drawer_expanded: bool,
    /// `transfer_total_count`: total number of queued/completed transfers.
    pub transfer_total_count: i32,
    /// `transfer_active_count`: queued + running + paused transfers.
    pub transfer_active_count: i32,
    /// `transfer_paused_count`: paused transfers.
    pub transfer_paused_count: i32,
    /// `transfer_failed_count`: failed transfers.
    pub transfer_failed_count: i32,
    /// `transfer_completed_count`: completed transfers.
    pub transfer_completed_count: i32,
    /// `transfer_retryable_count`: failed transfers that still have retries
    /// left.
    pub transfer_retryable_count: i32,
    /// `transfer_queue_empty`: the transfer queue has no rows.
    pub transfer_queue_empty: bool,
    /// `transfer_queue_rows_text`: Host-composed queue summary/empty text.
    pub transfer_queue_rows_text: String,

    // --- SFTP conflict prompt (`sftp_conflict_*`, Ask-policy overwrite) -----
    /// `sftp_conflict_visible`: an Ask-policy conflict prompt is pending.
    pub sftp_conflict_visible: bool,
    /// `sftp_conflict_source_text`: source side of the pending transfer.
    pub sftp_conflict_source_text: String,
    /// `sftp_conflict_destination_text`: destination side of the pending
    /// transfer.
    pub sftp_conflict_destination_text: String,
    /// `sftp_conflict_count`: number of conflicting paths (`0` when no prompt).
    pub sftp_conflict_count: i32,
    /// `sftp_conflict_paths_text`: up to the first eight conflicting paths,
    /// `\n`-joined; empty when no prompt.
    pub sftp_conflict_paths_text: String,

    // --- SFTP properties dialog (`sftp_properties_*`) ------------------------
    /// `sftp_properties_visible`: the remote Properties dialog is open.
    pub sftp_properties_visible: bool,
    /// `sftp_properties_name_text`: name of the selected remote entry.
    pub sftp_properties_name_text: String,
    /// `sftp_properties_path_text`: absolute path of the selected remote entry.
    pub sftp_properties_path_text: String,
    /// `sftp_properties_kind_text`: kind label (folder / file / symlink ...).
    pub sftp_properties_kind_text: String,
    /// `sftp_properties_size_text`: formatted size text.
    pub sftp_properties_size_text: String,
    /// `sftp_properties_modified_text`: formatted modification time.
    pub sftp_properties_modified_text: String,
    /// `sftp_properties_permissions_text`: permissions text.
    pub sftp_properties_permissions_text: String,

    // --- SFTP chmod dialog (`sftp_chmod_*`, compact) -------------------------
    /// `sftp_chmod_visible`: the remote chmod dialog is open.
    pub sftp_chmod_visible: bool,
    /// `sftp_chmod_path_text`: target path, or `"N selected item(s)"` for a
    /// multi-selection.
    pub sftp_chmod_path_text: String,
    /// `sftp_chmod_mode_text`: octal mode input text (e.g. `"755"`).
    pub sftp_chmod_mode_text: String,
    /// `sftp_chmod_error_text`: inline chmod error; empty when clean.
    pub sftp_chmod_error_text: String,

    // --- In-app file clipboard (`clipboard_*`) -------------------------------
    /// `clipboard_side_text`: clipboard side — `local` / `remote` / empty.
    pub clipboard_side_text: String,
    /// `clipboard_count`: number of clipboard entries.
    pub clipboard_count: i32,
    /// `clipboard_cut`: the clipboard holds a cut (vs copy).
    pub clipboard_cut: bool,

    // Panel geometry and frames.
    pub layout: LayoutProjection,

    // Split workspace.
    pub workspace_split: WorkspaceSplitProjection,

    // Quick Connect overlay (flat `quick_connect_*` fields).
    pub quick_connect_visible: bool,
    pub quick_connect_input_text: String,
    pub quick_connect_error_text: String,
    pub quick_connect_history_enabled: bool,
    pub quick_connect_summary_text: String,
    pub quick_connect_summary_kind_text: String,
    pub quick_connect_summary_param_1_text: String,
    pub quick_connect_summary_param_2_text: String,
    pub quick_connect_rows: Vec<QuickConnectRow>,
    /// Host `quick_connect_protocol`: active Quick Connect form protocol id.
    pub quick_connect_protocol: String,
    /// Host `quick_connect_fields`: form fields for the active protocol.
    pub quick_connect_fields: Vec<QuickConnectFieldData>,
    /// Host `connection_toolbar_disconnect_enabled`.
    pub connection_toolbar_disconnect_enabled: bool,
    /// Host `connection_toolbar_reconnect_enabled`.
    pub connection_toolbar_reconnect_enabled: bool,
    /// Host `connection_toolbar_save_session_enabled`.
    pub connection_toolbar_save_session_enabled: bool,
    /// Host `connection_toolbar_encoding_enabled`.
    pub connection_toolbar_encoding_enabled: bool,
    /// Host `connection_toolbar_encoding_id` (always a valid encoding id,
    /// `"utf-8"` when no remote terminal is focused).
    pub connection_toolbar_encoding_id: String,
    /// Host `serial_advanced_visible`: only the focused tab's connected serial
    /// terminal shows the advanced strip; local shell fallback, SSH/Telnet and
    /// SFTP report `false`.
    pub serial_advanced_visible: bool,
    /// Host `serial_dtr`: last successfully applied DTR line state.
    pub serial_dtr: bool,
    /// Host `serial_rts`: last successfully applied RTS line state.
    pub serial_rts: bool,
    /// Host `serial_hex_display`: whether the raw HEX log block is shown.
    pub serial_hex_display: bool,
    /// Host `serial_hex_text`: bounded formatted `RX`/`TX` raw-byte log.
    pub serial_hex_text: String,
    /// Host `serial_hex_send_newline_id`: `cr` / `lf` / `crlf`.
    pub serial_hex_send_newline_id: String,
    /// Host `serial_advanced_error_text`: latest advanced-operation error;
    /// empty when clean.
    pub serial_advanced_error_text: String,
    /// Host `new_page_quick_connect` (`[ui] new_page_quick_connect`). Missing
    /// legacy payloads default to `true`.
    #[serde(default = "default_true")]
    pub new_page_quick_connect: bool,

    // --- Quick Commands (Host-persisted user commands + dialog state) ------
    // Flat `quick_command_*` fields copied 1:1 from Host `AppProjection`.
    /// `quick_command_rows`: persisted rows in display order.
    pub quick_command_rows: Vec<QuickCommandRow>,
    /// `quick_command_count`: number of persisted rows.
    pub quick_command_count: i32,
    /// `quick_command_groups`: persisted groups in display order.
    pub quick_command_groups: Vec<QuickCommandGroup>,
    /// `quick_command_group_count`: number of persisted groups.
    pub quick_command_group_count: i32,
    /// `quick_command_run_enabled`: a focused terminal session is connected,
    /// so Run may send a command into it.
    pub quick_command_run_enabled: bool,
    /// `quick_command_editor_visible`: Host-projected add/edit dialog visible.
    pub quick_command_editor_visible: bool,
    /// `quick_command_editor_id_text`: edited row id; empty when adding.
    pub quick_command_editor_id_text: String,
    /// `quick_command_editor_label_text`: editor label seed / typed value.
    pub quick_command_editor_label_text: String,
    /// `quick_command_editor_command_text`: editor command seed / typed value.
    pub quick_command_editor_command_text: String,
    /// `quick_command_editor_error_text`: inline validation / save error.
    pub quick_command_editor_error_text: String,
    /// `quick_command_delete_visible`: Host-projected red delete confirm.
    pub quick_command_delete_visible: bool,
    /// `quick_command_delete_id_text`: row id awaiting confirmation.
    pub quick_command_delete_id_text: String,
    /// `quick_command_delete_label_text`: row label awaiting confirmation.
    pub quick_command_delete_label_text: String,
    /// `quick_command_group_editor_visible`: Host-projected add/rename group
    /// dialog visible.
    pub quick_command_group_editor_visible: bool,
    /// `quick_command_group_editor_id_text`: edited group id; empty when adding.
    pub quick_command_group_editor_id_text: String,
    /// `quick_command_group_editor_name_text`: group name seed / typed value.
    pub quick_command_group_editor_name_text: String,
    /// `quick_command_group_editor_error_text`: inline validation / save error.
    pub quick_command_group_editor_error_text: String,
    /// `quick_command_group_delete_visible`: Host-projected red delete confirm
    /// for one group (its commands are kept and become ungrouped).
    pub quick_command_group_delete_visible: bool,
    /// `quick_command_group_delete_id_text`: group id awaiting confirmation.
    pub quick_command_group_delete_id_text: String,
    /// `quick_command_group_delete_name_text`: group name awaiting confirmation.
    pub quick_command_group_delete_name_text: String,
    /// `quick_command_group_delete_command_count`: commands kept as ungrouped.
    pub quick_command_group_delete_command_count: i32,
    /// `quick_command_move_visible`: move-command-to-group picker visible.
    pub quick_command_move_visible: bool,
    /// `quick_command_move_id_text`: command id to move.
    pub quick_command_move_id_text: String,
    /// `quick_command_move_label_text`: command label shown in the picker.
    pub quick_command_move_label_text: String,

    pub app_version_text: String,

    // App theme / accent (flat `settings_appearance_*` projection fields).
    pub settings_appearance_mode_index: i32,
    pub settings_appearance_accent_index: i32,
    pub settings_appearance_active_accent_light: [u8; 3],
    pub settings_appearance_active_accent_dark: [u8; 3],
    pub settings_appearance_accent_light_swatches: Vec<[u8; 3]>,
    pub settings_appearance_accent_dark_swatches: Vec<[u8; 3]>,

    // --- Settings v1 (flat `settings_*` Host fields) ------------------------
    // General settings.
    /// `settings_confirm_close_session`: closing a session with an active
    /// connection asks for confirmation.
    pub settings_confirm_close_session: bool,
    /// `settings_confirm_quit_app`: quitting the application asks for
    /// confirmation.
    pub settings_confirm_quit_app: bool,
    /// `settings_debug_logging_enabled`: process debug logs are written under
    /// `{config_dir}/logs`.
    pub settings_debug_logging_enabled: bool,
    /// `settings_debug_log_dir_text`: absolute path of the debug log
    /// directory (the `{config_dir}/logs` directory above).
    pub settings_debug_log_dir_text: String,
    /// `settings_language_text`: UI language preference
    /// (`system` / `zh-CN` / `en-US`).
    pub settings_language_text: String,

    // Settings → Appearance (font row; app theme mode/accent are above).
    /// `settings_appearance_visible`: the Settings window is open on the
    /// Appearance section (Host-owned visibility, not Shell-local).
    pub settings_appearance_visible: bool,
    /// `settings_appearance_font_family_text`: selected font family display
    /// name.
    pub settings_appearance_font_family_text: String,
    /// `settings_appearance_font_options`: font family dropdown model
    /// (system mono preset, bundled DejaVu, optional imported path).
    pub settings_appearance_font_options: Vec<String>,
    /// `settings_appearance_font_index`: selected entry in
    /// `settings_appearance_font_options` (`-1` when unset).
    pub settings_appearance_font_index: i32,
    /// `settings_appearance_font_size_text`: logical pixel size as input text.
    pub settings_appearance_font_size_text: String,
    /// `settings_appearance_backup_font_text`: optional fallback font path
    /// (single value; empty = none).
    pub settings_appearance_backup_font_text: String,
    /// `settings_appearance_status_text`: inline Appearance status line
    /// (English fallback; empty when there is nothing to say).
    pub settings_appearance_status_text: String,
    /// `settings_appearance_preview`: Host-rendered terminal preview frame
    /// shown inline on Settings → Appearance; `None` while the Appearance
    /// section is not visible or the Host has no bitmap yet.
    pub settings_appearance_preview: Option<ThemePreviewFrame>,
    /// `settings_appearance_preview_background`: surface background RGB
    /// behind the Appearance preview (matches the previewed terminal palette).
    pub settings_appearance_preview_background: [u8; 3],
    /// `settings_reduce_motion`: persisted `[ui] reduce_motion` preference
    /// (Host `set_reduce_motion([bool])`; false / absent means motion allowed).
    pub settings_reduce_motion: bool,
    /// `keymap_overrides`: keyboard shortcut user overrides copied from Host
    /// `[ui.keymap]` (stable binding id -> canonical chord string, or `""` for
    /// an explicit clear). Missing field/empty map = built-in defaults.
    #[serde(default)]
    pub keymap_overrides: std::collections::BTreeMap<String, String>,

    // Settings → Terminal interaction / scrollback.
    /// `settings_terminal_middle_click_index`: `0` paste / `1` do nothing.
    pub settings_terminal_middle_click_index: i32,
    /// `settings_terminal_right_click_index`: `0` context menu / `1` paste /
    /// `2` do nothing.
    pub settings_terminal_right_click_index: i32,
    /// `settings_terminal_multi_line_paste_index`: `0` ask / `1` paste /
    /// `2` block.
    pub settings_terminal_multi_line_paste_index: i32,
    /// `settings_terminal_auto_copy`: copy on selection.
    pub settings_terminal_auto_copy: bool,
    /// `settings_terminal_wide_line_mode_index`: `0` truncate / `1` wrap.
    pub settings_terminal_wide_line_mode_index: i32,
    /// `settings_scrollback_lines_text`: scrollback line limit input text
    /// (decimal, e.g. `"10000"`).
    pub settings_scrollback_lines_text: String,
    /// `settings_scrollback_max_cells_text`: scrollback memory cap input text
    /// (decimal cells, e.g. `"2000000"`).
    pub settings_scrollback_max_cells_text: String,

    // Settings → SFTP defaults (live draft).
    /// `settings_sftp_show_hidden`: show hidden files by default.
    pub settings_sftp_show_hidden: bool,
    /// `settings_sftp_show_local_directory`: SFTP draft — show the local
    /// directory pane.
    pub settings_sftp_show_local_directory: bool,
    /// `settings_sftp_download_directory_text`: SFTP draft — default download
    /// directory text (empty = system Downloads folder).
    pub settings_sftp_download_directory_text: String,
    /// `settings_sftp_conflict_index`: `0` ask / `1` replace / `2` skip /
    /// `3` stop.
    pub settings_sftp_conflict_index: i32,
    /// `settings_sftp_editor_options`: external editor dropdown model
    /// (`system-default`, detected editor labels, `custom`).
    pub settings_sftp_editor_options: Vec<String>,
    /// `settings_sftp_editor_index`: selected entry in
    /// `settings_sftp_editor_options`.
    pub settings_sftp_editor_index: i32,
    /// `settings_sftp_editor_custom_visible`: the Custom editor path row is
    /// shown.
    pub settings_sftp_editor_custom_visible: bool,
    /// `settings_sftp_editor_path_text`: custom editor executable path.
    pub settings_sftp_editor_path_text: String,
    /// `settings_sftp_status_kind_text`: `hint` /
    /// `custom-editor-path-required` / `saved`.
    pub settings_sftp_status_kind_text: String,
    /// `settings_sftp_status_text`: inline SFTP status English fallback.
    pub settings_sftp_status_text: String,

    // Settings → Security: master password card + unlock dialog + manager
    // row counts.
    /// `settings_master_password_set`: a master password has been configured.
    pub settings_master_password_set: bool,
    /// `settings_master_password_locked`: the configured master password has
    /// not been supplied yet.
    pub settings_master_password_locked: bool,
    /// `settings_master_password_status_text`: card status English fallback
    /// (`Not set` / `Set`).
    pub settings_master_password_status_text: String,
    /// `settings_master_password_unlock_visible`: the master-password unlock
    /// window is open.
    pub settings_master_password_unlock_visible: bool,
    /// `settings_master_password_unlock_error_text`: stable unlock error id
    /// (`too-short` / `mismatch` / `current-required` / `wrong-current` /
    /// `not-set`); empty when clean.
    pub settings_master_password_unlock_error_text: String,
    /// `settings_master_password_dialog_visible`: a master-password sub-dialog
    /// (set / change / remove / reset) is open — from the Settings card or the
    /// startup unlock's "Forgot password?" reset flow.
    pub settings_master_password_dialog_visible: bool,
    /// `settings_master_password_dialog_kind_text`: which sub-dialog is open —
    /// `set` / `change` / `remove` / `reset` (`MasterPasswordDialogKind::id`);
    /// empty when closed.
    pub settings_master_password_dialog_kind_text: String,
    /// `settings_master_password_dialog_error_text`: stable dialog validation
    /// error id (`too-short` / `mismatch` / `current-required` /
    /// `wrong-current` / `not-set`); empty when clean.
    pub settings_master_password_dialog_error_text: String,
    /// `settings_master_password_dialog_current_visible`: the Current-password
    /// field is shown (`change` / `remove`).
    pub settings_master_password_dialog_current_visible: bool,
    /// `settings_master_password_dialog_new_visible`: the New / Confirm fields
    /// are shown (`set` / `change`).
    pub settings_master_password_dialog_new_visible: bool,
    /// `settings_security_known_hosts_count`: number of saved known hosts.
    pub settings_security_known_hosts_count: i32,
    /// `settings_security_private_keys_count`: number of managed private keys.
    pub settings_security_private_keys_count: i32,
    /// `settings_security_proxies_count`: number of proxy profiles.
    pub settings_security_proxies_count: i32,

    // Settings → MCP (all flat `settings_mcp_*` fields).
    /// `settings_resident_in_tray`: Windows-only 常驻托盘 — closing the last
    /// window keeps the Host (and an enabled MCP endpoint) running in the
    /// notification area. Independent of `settings_mcp_enabled`.
    #[serde(default)]
    pub settings_resident_in_tray: bool,
    /// `settings_mcp_enabled`: the GUI hosts the MCP IPC endpoint.
    pub settings_mcp_enabled: bool,
    /// `settings_mcp_port_text`: MCP port input text (decimal).
    pub settings_mcp_port_text: String,
    /// `settings_mcp_listen_lan`: MCP listens on LAN (vs localhost only).
    pub settings_mcp_listen_lan: bool,
    /// `settings_mcp_api_key_text`: API key text (may be empty for Local).
    pub settings_mcp_api_key_text: String,
    /// `settings_mcp_view_user_connections`: AI may view user connections.
    pub settings_mcp_view_user_connections: bool,
    /// `settings_mcp_control_user_connections`: AI may control user
    /// connections.
    pub settings_mcp_control_user_connections: bool,
    /// `settings_mcp_auto_approve_control`: `request_control` skips the consent
    /// dialog.
    pub settings_mcp_auto_approve_control: bool,
    /// `settings_mcp_control_grant_minutes_text`: same-conversation control
    /// grant lifetime input text (decimal minutes). Missing in older Host
    /// payloads → empty.
    #[serde(default)]
    pub settings_mcp_control_grant_minutes_text: String,
    /// `settings_mcp_consent_timeout_secs_text`: consent auto-timeout input
    /// text (decimal seconds). Missing in older Host payloads → empty.
    #[serde(default)]
    pub settings_mcp_consent_timeout_secs_text: String,
    /// `settings_mcp_consent_timeout_allow`: whether an unanswered MCP consent
    /// prompt allows (vs rejects) the pending request.
    #[serde(default)]
    pub settings_mcp_consent_timeout_allow: bool,
    /// `settings_mcp_status_text`: MCP status **kind id** (`disabled` /
    /// `starting` / `ready` / `failed` / `controlling` / `awaiting-consent`).
    pub settings_mcp_status_text: String,
    /// `settings_mcp_boundaries_text`: MCP status detail (listening `host:port`
    /// or failure message; empty when the kind has no detail). The name is
    /// historical: it no longer carries the long product-boundaries copy.
    pub settings_mcp_boundaries_text: String,
    /// `settings_mcp_host_config_text`: HTTP MCP client config snippet (JSON
    /// text) advertising the configured `mcp_listen` host, `mcp_port` and the
    /// `/mcp` Streamable HTTP endpoint.
    pub settings_mcp_host_config_text: String,
    /// `mcp_controlling`: AI currently holds the MCP control lock
    /// (Host `AppProjection.mcp_controlling`). Drives the status-bar exit chip
    /// and the terminal-workspace "AI is controlling" glow.
    #[serde(default)]
    pub mcp_controlling: bool,
    /// `mcp_controlling_tab_id`: Host id of the tab targeted by the active MCP
    /// control (empty when none). Unlike `mcp_controlling` (which is scoped to
    /// the projected window's active tab), this identifies the controlled tab
    /// even while it is in the background, so its tab-strip marker persists.
    #[serde(default)]
    pub mcp_controlling_tab_id: String,
    /// `mcp_consent_visible`: the Host is waiting for the user to approve an
    /// MCP `request_control`. Drives the modal consent dialog in every main
    /// window; the Host owns the pending state and only clears it when the
    /// user resolves it.
    #[serde(default)]
    pub mcp_consent_visible: bool,
    /// `mcp_controlling_agent_name`: display name of the agent currently
    /// controlling the projected window's active tab (empty when none).
    #[serde(default)]
    pub mcp_controlling_agent_name: String,
    /// `mcp_controlling_agent_icon`: icon id of the controlling agent (empty
    /// when none).
    #[serde(default)]
    pub mcp_controlling_agent_icon: String,
    /// `mcp_consent_agent_name`: display name of the agent waiting for consent
    /// (empty when none).
    #[serde(default)]
    pub mcp_consent_agent_name: String,
    /// `mcp_consent_agent_icon`: icon id of the agent waiting for consent
    /// (empty when none).
    #[serde(default)]
    pub mcp_consent_agent_icon: String,
    /// `mcp_consent_target_title`: title of the pending consent target (empty
    /// when none).
    #[serde(default)]
    pub mcp_consent_target_title: String,
    /// `mcp_consent_target_detail`: detail line for the pending consent target
    /// (empty when none).
    #[serde(default)]
    pub mcp_consent_target_detail: String,
    /// `mcp_consent_kind`: kind of the pending consent (`control` / `create` /
    /// `duplicate`); empty when none.
    #[serde(default)]
    pub mcp_consent_kind: String,
    /// `mcp_control_grant_minutes`: same-conversation lifetime of an MCP
    /// control grant, in minutes.
    #[serde(default)]
    pub mcp_control_grant_minutes: u32,
    /// `mcp_consent_timeout_secs`: seconds before an unanswered MCP consent
    /// prompt auto-resolves.
    #[serde(default)]
    pub mcp_consent_timeout_secs: u32,
    /// `mcp_consent_timeout_allow`: whether an unanswered MCP consent prompt
    /// allows (vs rejects) the pending request.
    #[serde(default)]
    pub mcp_consent_timeout_allow: bool,

    // --- Phase 13: Known Hosts manager (`host_keys_*`) + Add / Import /
    // Export sub-dialog fields (`hosts_*`). Copied 1:1 from Host
    // `AppProjection` (`crates/yshell-app/src/runtime/projection.rs`); the
    // row structs come from `runtime/auth.rs`.
    /// `host_keys_modal_visible`: the Known Hosts manager modal is open.
    pub host_keys_modal_visible: bool,
    /// `host_keys_groups`: saved known-host entries grouped by `(host, port)`;
    /// empty when nothing is saved.
    pub host_keys_groups: Vec<HostKeyGroupData>,
    /// `host_keys_selected_group`: selected group index; `-1` when none.
    pub host_keys_selected_group: i32,
    /// `host_keys_selected_entry`: selected entry index within the group;
    /// `-1` when none.
    pub host_keys_selected_entry: i32,
    /// `host_keys_key_count`: number of saved known-host entries shown.
    pub host_keys_key_count: i32,
    /// `host_keys_details_text`: full Host-composed details block (English
    /// fallback; renderers may use the split `host_keys_detail_*` fields).
    pub host_keys_details_text: String,
    /// `host_keys_detail_host_text`: selected entry's host.
    pub host_keys_detail_host_text: String,
    /// `host_keys_detail_port_text`: selected entry's port (decimal text).
    pub host_keys_detail_port_text: String,
    /// `host_keys_detail_algorithm_text`: selected entry's key algorithm.
    pub host_keys_detail_algorithm_text: String,
    /// `host_keys_detail_fingerprint_text`: selected entry's fingerprint
    /// (grouped format).
    pub host_keys_detail_fingerprint_text: String,
    /// `host_keys_detail_path_text`: `known_hosts.toml` path for the selected
    /// entry; empty when none.
    pub host_keys_detail_path_text: String,
    /// `host_keys_path_text`: path of the known-hosts store shown in the
    /// manager.
    pub host_keys_path_text: String,
    /// `host_keys_status_text`: inline status English fallback; empty when
    /// there is nothing to report.
    pub host_keys_status_text: String,
    /// `host_keys_status_kind_text`: i18n template kind of the inline status;
    /// empty when clean.
    pub host_keys_status_kind_text: String,
    /// `host_keys_status_param_1_text`: first status template parameter.
    pub host_keys_status_param_1_text: String,
    /// `host_keys_status_param_2_text`: second status template parameter.
    pub host_keys_status_param_2_text: String,
    /// `host_keys_import_visible`: Known Hosts Import sub-dialog is open
    /// (its path fields below are `hosts_import_path_text` /
    /// `hosts_import_error_text`).
    pub host_keys_import_visible: bool,
    /// `host_keys_import_text`: pasted known-hosts text in the import dialog.
    pub host_keys_import_text: String,
    /// `hosts_add_visible`: Known Hosts Add/Edit single-field dialog is open.
    pub hosts_add_visible: bool,
    /// `hosts_add_text`: Add/Edit known-host entry input text.
    pub hosts_add_text: String,
    /// `hosts_add_error_text`: Add/Edit validation error; empty when clean.
    pub hosts_add_error_text: String,
    /// `hosts_add_edit_mode`: the Add/Edit dialog is prefilled to edit an
    /// existing entry (vs. adding a new one).
    pub hosts_add_edit_mode: bool,
    /// `hosts_import_path_text`: path input of the Import dialog.
    pub hosts_import_path_text: String,
    /// `hosts_import_error_text`: Import error; empty when clean.
    pub hosts_import_error_text: String,
    /// `hosts_export_visible`: Known Hosts Export sub-dialog is open.
    pub hosts_export_visible: bool,
    /// `hosts_export_path_text`: path input of the Export dialog.
    pub hosts_export_path_text: String,
    /// `hosts_export_error_text`: Export error; empty when clean.
    pub hosts_export_error_text: String,

    // --- Phase 14: Proxies manager (`proxies_*`, NET-1) + Terminal Styles
    // (`theme_manager_*` / `theme_editor_*`, TERM-1). Copied 1:1 from Host
    // `AppProjection` (`crates/yshell-app/src/runtime/projection.rs`); row
    // structs come from `runtime/proxies.rs` / `runtime/theme.rs`.
    /// `proxies_modal_visible`: the Proxy Manager modal is open.
    pub proxies_modal_visible: bool,
    /// `proxies_editor_visible`: the proxy Add/Edit sub-dialog is open.
    pub proxies_editor_visible: bool,
    /// `proxies_editor_error_text`: proxy editor validation error; empty when
    /// clean.
    pub proxies_editor_error_text: String,
    /// `proxies_editor_session_seq`: draft-instance counter the Host increments
    /// (wrapping `i32`) whenever it opens a new proxy or loads one for editing.
    /// A changed value tells UI editors to reset their local draft fields
    /// (including password text) from the new projection.
    pub proxies_editor_session_seq: i32,
    /// `proxies_rows`: managed proxy profiles, ordered by lower-cased name then
    /// opaque id (Host `ProxyRowData` rows); empty when none exist.
    pub proxies_rows: Vec<ProxyRowData>,
    /// `proxies_selected_index`: selected row index; `-1` when none.
    pub proxies_selected_index: i32,
    /// `proxies_summary_text`: Host-composed summary, e.g.
    /// `"3 profile(s) · 2 referenced by saved sessions"`.
    pub proxies_summary_text: String,
    /// `proxies_status_text`: proxy page inline status English fallback.
    pub proxies_status_text: String,
    /// `proxies_status_kind_text`: i18n template kind of the inline status;
    /// empty when clean.
    pub proxies_status_kind_text: String,
    /// `proxies_status_param_1_text`: first status template parameter.
    pub proxies_status_param_1_text: String,
    /// `proxies_status_param_2_text`: second status template parameter.
    pub proxies_status_param_2_text: String,
    /// `proxies_test_result_text`: last proxy connection-test result text;
    /// empty when none.
    pub proxies_test_result_text: String,
    /// `proxies_remove_confirm_visible`: the remove-proxy confirmation dialog
    /// is open.
    pub proxies_remove_confirm_visible: bool,
    /// `proxies_remove_blocked`: removal is blocked because saved sessions
    /// still reference the profile (D8).
    pub proxies_remove_blocked: bool,
    /// `proxies_referencing_text`: comma-separated saved-session names
    /// referencing the blocked profile; empty when unused/unblocked.
    pub proxies_referencing_text: String,
    /// `proxies_editor_is_new`: the proxy editor is creating a new profile
    /// (`proxies_editor_id_text` is then `""`).
    pub proxies_editor_is_new: bool,
    /// `proxies_editor_id_text`: id of the profile being edited; empty for a
    /// new profile.
    pub proxies_editor_id_text: String,
    /// `proxies_editor_name_text`: profile name input.
    pub proxies_editor_name_text: String,
    /// `proxies_editor_protocol_index`: protocol combo index — `0` SOCKS4 /
    /// `1` SOCKS4a / `2` SOCKS5 / `3` HTTP CONNECT.
    pub proxies_editor_protocol_index: i32,
    /// `proxies_editor_host_text`: profile host input.
    pub proxies_editor_host_text: String,
    /// `proxies_editor_port_text`: profile port input (decimal text).
    pub proxies_editor_port_text: String,
    /// `proxies_editor_username_text`: profile username input.
    pub proxies_editor_username_text: String,
    /// `proxies_editor_password_text`: the Host always projects `""` (secret
    /// inputs are never sent over the wire).
    pub proxies_editor_password_text: String,
    /// `proxies_editor_dns_by_proxy`: resolve DNS through the proxy.
    pub proxies_editor_dns_by_proxy: bool,
    /// `proxies_editor_password_stored`: a password is already stored for the
    /// profile being edited.
    pub proxies_editor_password_stored: bool,
    /// `proxies_editor_save_enabled`: name, host and port are all non-blank.
    pub proxies_editor_save_enabled: bool,
    /// `proxies_test_in_flight`: a background proxy test is running.
    pub proxies_test_in_flight: bool,

    /// `theme_manager_visible`: the independent Theme Manager window is open.
    pub theme_manager_visible: bool,
    /// `theme_manager_rows`: built-in themes (sorted by id) then user themes
    /// (sorted by id), Host `ThemeManagerRowData` rows; empty when none exist.
    pub theme_manager_rows: Vec<ThemeManagerRowData>,
    /// `theme_manager_selected_index`: index of the row marked `selected`
    /// (live preview target); `-1` when none.
    pub theme_manager_selected_index: i32,
    /// `theme_manager_default_name_text`: display name of the global default
    /// theme (`terminal.color_scheme` resolved).
    pub theme_manager_default_name_text: String,
    /// `theme_manager_selected_is_default`: the selected theme is the current
    /// global default.
    pub theme_manager_selected_is_default: bool,
    /// `theme_manager_builtin_count`: number of built-in rows.
    pub theme_manager_builtin_count: i32,
    /// `theme_manager_user_count`: number of user-theme rows.
    pub theme_manager_user_count: i32,
    /// `theme_manager_preview`: Theme Manager live preview frame; `None` while
    /// the manager is closed (the Host sends `null`). Mirrors Host
    /// `Option<yshell_terminal::TerminalFrame>` with the wire
    /// [`ThemePreviewFrame`] (Host `surface_background` ignored).
    pub theme_manager_preview: Option<ThemePreviewFrame>,
    /// `theme_manager_preview_background`: surface background RGB behind the
    /// preview, following the preview palette.
    pub theme_manager_preview_background: [u8; 3],
    /// `theme_manager_remove_confirm_visible`: the theme remove-confirmation
    /// dialog is open.
    pub theme_manager_remove_confirm_visible: bool,
    /// `theme_manager_remove_name_text`: display name of the theme pending
    /// removal; empty when none.
    pub theme_manager_remove_name_text: String,
    /// `theme_manager_remove_reference_count`: number of saved sessions /
    /// scopes referencing the theme pending removal; `0` when none.
    pub theme_manager_remove_reference_count: i32,
    /// `theme_editor_open`: the theme editor (create / clone / edit) is open.
    pub theme_editor_open: bool,
    /// `theme_editor_builtin`: the edited theme is a built-in (immutable until
    /// cloned); `false` when the editor is closed.
    pub theme_editor_builtin: bool,
    /// `theme_editor_id`: id of the edited theme; empty when closed.
    pub theme_editor_id: String,
    /// `theme_editor_name`: theme name draft; empty when closed.
    pub theme_editor_name: String,
    /// `theme_editor_foreground`: foreground role color draft (hex string).
    pub theme_editor_foreground: String,
    /// `theme_editor_background`: background role color draft (hex string).
    pub theme_editor_background: String,
    /// `theme_editor_cursor`: cursor role color draft (hex string).
    pub theme_editor_cursor: String,
    /// `theme_editor_selection`: selection role color draft (hex string).
    pub theme_editor_selection: String,
    /// `theme_editor_ansi`: the 16 ANSI color drafts (hex strings, index
    /// 0..=15) while the editor is open; empty when closed.
    pub theme_editor_ansi: Vec<String>,

    // --- Phase 15: Private Keys manager (`private_keys_*`, N4) + Generate /
    // Import / Export / Deploy sub-dialogs (`keys_generate_*` / `keys_import_*`
    // / `keys_export_*` / `keys_deploy_*`). Copied 1:1 from Host
    // `AppProjection` (`crates/yshell-app/src/runtime/projection.rs`); rows
    // come from `runtime/auth.rs`.
    /// `private_keys_modal_visible`: the Private Keys manager modal is open.
    pub private_keys_modal_visible: bool,
    /// `private_keys_rows`: managed keys (Host `PrivateKeyRowData` rows); empty
    /// when none exist.
    pub private_keys_rows: Vec<PrivateKeyRowData>,
    /// `private_keys_selected_index`: index of the row flagged `selected`; the
    /// Host sends `-1` when none, while an absent wire field defaults to `0`.
    pub private_keys_selected_index: i32,
    /// `private_keys_summary_text`: Host-composed summary, e.g.
    /// `"3 key(s) · 1 passphrase saved · 2 referenced by saved sessions"`.
    pub private_keys_summary_text: String,
    /// `private_keys_details_text`: selected key's details block (English
    /// fallback); empty when none is selected.
    pub private_keys_details_text: String,
    /// `private_keys_public_key_text`: selected key's public key; empty when
    /// none is selected.
    pub private_keys_public_key_text: String,
    /// `private_keys_test_result_text`: last key test result text; empty when
    /// none.
    pub private_keys_test_result_text: String,
    /// `private_keys_status_text`: private-keys page inline status English
    /// fallback; empty when clean.
    pub private_keys_status_text: String,
    /// `private_keys_status_kind_text`: i18n template kind of the inline
    /// status; empty when clean.
    pub private_keys_status_kind_text: String,
    /// `private_keys_status_param_1_text`: first status template parameter.
    pub private_keys_status_param_1_text: String,
    /// `private_keys_status_param_2_text`: second status template parameter.
    pub private_keys_status_param_2_text: String,
    /// `private_keys_remove_confirm_visible`: the remove-key confirmation
    /// dialog is open.
    pub private_keys_remove_confirm_visible: bool,
    /// `private_keys_deploy_confirm_visible`: the deploy-key confirmation
    /// dialog is open.
    pub private_keys_deploy_confirm_visible: bool,
    /// `private_keys_deploy_command_text`: Host-composed remote deploy command
    /// for the selected key and active deploy target; empty when none.
    pub private_keys_deploy_command_text: String,
    /// `private_keys_deploy_summary_text`: deploy explanation for the active
    /// deploy target (or a hint to open a session when none is active).
    pub private_keys_deploy_summary_text: String,
    /// `private_keys_remove_warning_text`: warning naming what removing the
    /// selected key deletes and which sessions use it; a "select a key" hint
    /// when none is selected.
    pub private_keys_remove_warning_text: String,
    /// `private_keys_import_label_text`: Import dialog label draft; empty when
    /// the field is unset.
    pub private_keys_import_label_text: String,
    /// `private_keys_import_path_text`: Import dialog private-key file path
    /// draft; empty when unset.
    pub private_keys_import_path_text: String,
    /// `private_keys_import_passphrase_text`: the Host **always** projects `""`
    /// (secret input; never sent over the wire).
    pub private_keys_import_passphrase_text: String,
    /// `private_keys_remember_import_passphrase`: remember the passphrase when
    /// importing.
    pub private_keys_remember_import_passphrase: bool,
    /// `private_keys_import_enabled`: the import path is non-blank.
    pub private_keys_import_enabled: bool,
    /// `private_keys_passphrase_text`: the Host **always** projects `""`
    /// (secret input; never sent over the wire).
    pub private_keys_passphrase_text: String,
    /// `private_keys_passphrase_stored`: the selected key has a stored
    /// passphrase.
    pub private_keys_passphrase_stored: bool,
    /// `private_keys_passphrase_manage_enabled`: a managed key is selected.
    pub private_keys_passphrase_manage_enabled: bool,

    /// `keys_generate_visible`: the Generate form sub-dialog is open.
    pub keys_generate_visible: bool,
    /// `keys_generate_result_visible`: the Generate result page (public key +
    /// fingerprint) is shown instead of the form.
    pub keys_generate_result_visible: bool,
    /// `keys_generate_algorithm_index`: index into
    /// `keys_generate_algorithm_options` (`0` ED25519 / `1` RSA for the
    /// current Host).
    pub keys_generate_algorithm_index: i32,
    /// `keys_generate_algorithm_options`: algorithm dropdown labels; the Host
    /// projects `["ED25519", "RSA"]` (`PRIVATE_KEY_GENERATE_ALGORITHMS`) even
    /// while the dialog is closed.
    pub keys_generate_algorithm_options: Vec<String>,
    /// `keys_generate_label_text`: label input for the generated key.
    pub keys_generate_label_text: String,
    /// `keys_generate_comment_text`: comment input for the generated key.
    pub keys_generate_comment_text: String,
    /// `keys_generate_passphrase_text`: the Host **always** projects `""`
    /// (secret input; never sent over the wire).
    pub keys_generate_passphrase_text: String,
    /// `keys_generate_confirm_text`: the Host **always** projects `""`
    /// (secret confirmation input; never sent over the wire).
    pub keys_generate_confirm_text: String,
    /// `keys_generate_error_text`: Generate form error; empty when clean.
    pub keys_generate_error_text: String,
    /// `keys_generate_public_key_text`: public key shown on the result page;
    /// empty when none was generated.
    pub keys_generate_public_key_text: String,
    /// `keys_generate_fingerprint_text`: fingerprint shown on the result page;
    /// empty when none was generated.
    pub keys_generate_fingerprint_text: String,
    /// `keys_generate_result_label_text`: label of the generated key shown on
    /// the result page; empty when none.
    pub keys_generate_result_label_text: String,

    /// `keys_import_visible`: the Import (file / paste) sub-dialog is open.
    pub keys_import_visible: bool,
    /// `keys_import_tab`: Import tab index — `0` file / `1` paste (the Host
    /// normalizes any other value to `0`).
    pub keys_import_tab: i32,
    /// `keys_import_paste_text`: the Host **always** projects `""` (secret
    /// input; pasted private-key text never crosses the wire).
    pub keys_import_paste_text: String,
    /// `keys_import_error_text`: Import error; empty when clean.
    pub keys_import_error_text: String,

    /// `keys_export_visible`: the Export public key sub-dialog is open.
    pub keys_export_visible: bool,
    /// `keys_export_path_text`: Export destination path draft.
    pub keys_export_path_text: String,
    /// `keys_export_public_key_text`: public key of the selected managed key;
    /// empty when none is selected.
    pub keys_export_public_key_text: String,
    /// `keys_export_error_text`: Export error; empty when clean.
    pub keys_export_error_text: String,

    /// `keys_deploy_target_options`: labels of the active connected session
    /// deploy targets; empty when none.
    pub keys_deploy_target_options: Vec<String>,
    /// `keys_deploy_target_index`: selected index into
    /// `keys_deploy_target_options`.
    pub keys_deploy_target_index: i32,
    /// `keys_deploy_key_label_text`: label of the selected managed key; empty
    /// when none is selected.
    pub keys_deploy_key_label_text: String,
    /// `keys_deploy_error_text`: Deploy error; empty when clean.
    pub keys_deploy_error_text: String,

    /// Host-filled plugin slice (`plugin_ui` in the Host `AppProjection`).
    /// Missing in older Host payloads → empty projection.
    pub plugin_ui: yshell_plugin_wire::PluginUiProjection,
}

impl Default for ShellProjection {
    /// Matches an empty JSON object decoded through serde defaults. Hand
    /// written (instead of derived) so the historical `true` defaults of
    /// `sftp_show_local_directory` and `new_page_quick_connect` are also what
    /// `ShellProjection::default()` returns; serde's container `default`
    /// reuses this value for missing fields.
    fn default() -> Self {
        Self {
            tabs: Default::default(),
            active_tab_id: Default::default(),
            active_tab_mode_text: Default::default(),
            tab_name_text: Default::default(),
            tab_state_text: Default::default(),
            tab_has_session: Default::default(),
            tab_count: Default::default(),
            has_active_session: Default::default(),
            active_session_connected: Default::default(),
            has_saved_selection: Default::default(),
            close_tabs_confirm_visible: Default::default(),
            close_tabs_confirm_single: Default::default(),
            close_tabs_confirm_name_text: Default::default(),
            close_tabs_confirm_count: Default::default(),
            close_tabs_confirm_active_count: Default::default(),
            close_tabs_confirm_details: Default::default(),
            close_tabs_confirm_note_text: Default::default(),
            tab_menu_close_others_enabled: Default::default(),
            tab_menu_close_left_enabled: Default::default(),
            tab_menu_close_right_enabled: Default::default(),
            tab_menu_close_all_enabled: Default::default(),
            tab_menu_close_disconnected_enabled: Default::default(),
            tab_menu_reconnect_enabled: Default::default(),
            tab_menu_disconnect_enabled: Default::default(),
            tab_menu_move_to_new_window_enabled: Default::default(),
            tab_menu_move_to_main_window_enabled: Default::default(),
            tab_menu_mode_text: Default::default(),
            tab_menu_switch_mode_enabled: Default::default(),
            tab_menu_split_enabled: Default::default(),
            tab_menu_close_pane_enabled: Default::default(),
            tab_menu_receive_key_input_enabled: Default::default(),
            tab_menu_receives_key_input_checked: Default::default(),
            tab_menu_receive_key_input_reason_text: Default::default(),
            active_tab_can_switch_to_sftp: Default::default(),
            close_window_confirm_visible: Default::default(),
            close_window_confirm_active_count: Default::default(),
            window_close_requested: Default::default(),
            quit_confirm_details: Default::default(),
            quit_confirm_note_text: Default::default(),
            terminal_title_name_text: Default::default(),
            terminal_title_has_session: Default::default(),
            terminal_body_text: Default::default(),
            terminal_body_kind_text: Default::default(),
            terminal_frame_id: Default::default(),
            terminal_viewport_columns: Default::default(),
            terminal_viewport_rows: Default::default(),
            terminal_scroll_offset: Default::default(),
            terminal_scrollback_lines: Default::default(),
            terminal_selection_active: Default::default(),
            terminal_has_selection: Default::default(),
            terminal_selection_characters: Default::default(),
            terminal_selection_lines: Default::default(),
            terminal_input_activity: Default::default(),
            terminal_output_activity: Default::default(),
            terminal_has_scrollback: Default::default(),
            terminal_has_screen_content: Default::default(),
            terminal_search_query_text: Default::default(),
            terminal_search_case_sensitive: Default::default(),
            terminal_search_whole_word: Default::default(),
            terminal_search_regex: Default::default(),
            terminal_search_error_text: Default::default(),
            terminal_search_kind_text: Default::default(),
            terminal_search_match_count: Default::default(),
            terminal_search_current_index: Default::default(),
            terminal_search_across: Default::default(),
            terminal_find_across_rows: Default::default(),
            terminal_find_across_selected_index: Default::default(),
            session_tree_rows: Default::default(),
            session_search_text: Default::default(),
            saved_session_selection_id_text: Default::default(),
            saved_session_count: Default::default(),
            saved_session_status_rows: Default::default(),
            password_prompt_visible: Default::default(),
            password_prompt_host_text: Default::default(),
            host_key_prompt_visible: Default::default(),
            host_key_prompt_text: Default::default(),
            host_key_prompt_target_text: Default::default(),
            host_key_prompt_known_hosts_path_text: Default::default(),
            host_key_prompt_algorithm_text: Default::default(),
            host_key_prompt_fingerprint_text: Default::default(),
            host_key_prompt_expected_algorithm_text: Default::default(),
            host_key_prompt_expected_fingerprint_text: Default::default(),
            host_key_prompt_mode_text: Default::default(),
            auth_prompt_visible: Default::default(),
            auth_prompt_host_text: Default::default(),
            auth_prompt_problem_text: Default::default(),
            auth_prompt_has_usable_method: Default::default(),
            auth_prompt_selected_method: Default::default(),
            auth_prompt_password_visible: Default::default(),
            auth_prompt_publickey_visible: Default::default(),
            auth_prompt_keyboard_visible: Default::default(),
            auth_prompt_submit_enabled: Default::default(),
            auth_prompt_password_text: Default::default(),
            auth_prompt_remember_password: Default::default(),
            auth_prompt_key_options: Default::default(),
            auth_prompt_selected_key_index: Default::default(),
            auth_prompt_selected_key_label: Default::default(),
            auth_prompt_passphrase_text: Default::default(),
            auth_prompt_use_agent: Default::default(),
            auth_prompt_publickey_submit_enabled: Default::default(),
            auth_prompt_challenge_name: Default::default(),
            auth_prompt_challenge_instruction: Default::default(),
            auth_prompt_challenge_prompts: Default::default(),
            auth_prompt_challenge_round: Default::default(),
            auth_prompt_challenge_round_total: Default::default(),
            auth_prompt_keyboard_final_round: Default::default(),
            auth_prompt_keyboard_submit_enabled: Default::default(),
            editor_modal_visible: Default::default(),
            editor_discard_dialog_visible: Default::default(),
            editor_is_dirty: Default::default(),
            editor_target_editing: Default::default(),
            editor_target_session_id_text: Default::default(),
            editor_name_text: Default::default(),
            editor_host_text: Default::default(),
            editor_port_text: Default::default(),
            editor_username_text: Default::default(),
            editor_auth_method_text: Default::default(),
            editor_password_text: Default::default(),
            editor_passphrase_text: Default::default(),
            editor_has_stored_password: Default::default(),
            editor_selected_key_index: Default::default(),
            editor_key_options: Default::default(),
            editor_section_text: Default::default(),
            editor_selected_key_missing: Default::default(),
            editor_legacy_key_path_text: Default::default(),
            editor_legacy_key_has_passphrase: Default::default(),
            editor_folder_label_text: Default::default(),
            editor_folder_id_text: Default::default(),
            editor_folder_known: Default::default(),
            editor_auth_test_kind_text: Default::default(),
            editor_auth_test_host_text: Default::default(),
            editor_auth_test_backend_text: Default::default(),
            editor_auth_test_startup_text: Default::default(),
            editor_auth_test_error_text: Default::default(),
            editor_proxy_mode_text: Default::default(),
            editor_proxy_options: Default::default(),
            editor_selected_proxy_index: Default::default(),
            editor_proxy_selected_detail_text: Default::default(),
            editor_proxy_legacy_text: Default::default(),
            editor_proxy_selected_missing: Default::default(),
            editor_tunnel_summary_kind_text: Default::default(),
            editor_tunnel_summary_rows_text: Default::default(),
            editor_tunnel_summary_count: Default::default(),
            editor_session_type_text: Default::default(),
            editor_session_type_index: Default::default(),
            editor_session_type_locked: Default::default(),
            editor_session_type_options: Default::default(),
            editor_encoding_text: Default::default(),
            editor_encoding_index: Default::default(),
            editor_encoding_options: Default::default(),
            editor_telnet_local_echo_index: Default::default(),
            editor_telnet_local_echo_text: Default::default(),
            editor_serial_port_text: Default::default(),
            editor_serial_baud_rate_text: Default::default(),
            editor_serial_data_bits_text: Default::default(),
            editor_serial_parity_index: Default::default(),
            editor_serial_stop_bits_index: Default::default(),
            editor_serial_flow_control_index: Default::default(),
            editor_serial_newline_index: Default::default(),
            editor_serial_hex_send_newline_index: Default::default(),
            editor_serial_local_echo: Default::default(),
            editor_serial_dtr: Default::default(),
            editor_serial_rts: Default::default(),
            editor_serial_hex_display: Default::default(),
            editor_ssh_algorithm_rows: Default::default(),
            editor_ssh_algorithm_options: Default::default(),
            editor_appearance_fields: Default::default(),
            editor_terminal_fields: Default::default(),
            session_editor_preview: Default::default(),
            session_editor_preview_background: Default::default(),
            editor_tunnel_kind_text: Default::default(),
            editor_tunnel_bind_host_text: Default::default(),
            editor_tunnel_bind_port_text: Default::default(),
            editor_tunnel_target_host_text: Default::default(),
            editor_tunnel_target_port_text: Default::default(),
            editor_icon_index: Default::default(),
            editor_icon_custom_text: Default::default(),
            editor_notes_text: Default::default(),
            editor_inherit_auth: Default::default(),
            editor_inherit_connection: Default::default(),
            editor_folder_defaults_active: Default::default(),
            editor_inherit_login_script: Default::default(),
            editor_inherit_proxy: Default::default(),
            editor_inherit_tunnels: Default::default(),
            editor_inherit_terminal_style: Default::default(),
            editor_inherit_sources: Default::default(),
            editor_parent_auth_summary_text: Default::default(),
            editor_parent_proxy_summary_text: Default::default(),
            editor_parent_terminal_style_text: Default::default(),
            editor_parent_login_step_count: Default::default(),
            editor_parent_tunnel_count: Default::default(),
            editor_login_steps: Default::default(),
            editor_selected_login_step: Default::default(),
            editor_login_step_dialog_visible: Default::default(),
            editor_login_step_is_edit: Default::default(),
            editor_login_step_kind_text: Default::default(),
            editor_login_step_name_text: Default::default(),
            editor_login_step_keys_text: Default::default(),
            editor_login_step_tokens: Default::default(),
            editor_login_step_millis_text: Default::default(),
            editor_tunnels: Default::default(),
            editor_selected_tunnel: Default::default(),
            editor_tunnel_dialog_visible: Default::default(),
            editor_tunnel_is_edit: Default::default(),
            editor_tunnel_name_text: Default::default(),
            editor_tunnel_dialog_kind_text: Default::default(),
            editor_tunnel_dialog_bind_host_text: Default::default(),
            editor_tunnel_dialog_bind_port_text: Default::default(),
            editor_tunnel_dialog_target_host_text: Default::default(),
            editor_tunnel_dialog_target_port_text: Default::default(),
            editor_tunnel_enabled: Default::default(),
            editor_scheme_options: Default::default(),
            editor_scheme_index: Default::default(),
            editor_proxy_option_labels: Default::default(),
            editor_proxy_option_index: Default::default(),
            folder_editor_visible: Default::default(),
            folder_editor_is_new: Default::default(),
            folder_editor_name_text: Default::default(),
            folder_editor_path_text: Default::default(),
            folder_editor_status_text: Default::default(),
            folder_editor_status_kind_text: Default::default(),
            folder_editor_status_param_1_text: Default::default(),
            folder_editor_status_param_2_text: Default::default(),
            folder_editor_appearance_fields: Default::default(),
            folder_editor_terminal_fields: Default::default(),
            folder_editor_logging_fields: Default::default(),
            folder_editor_inherit_appearance: Default::default(),
            folder_editor_inherit_terminal: Default::default(),
            folder_editor_inherit_logging: Default::default(),
            tunnels_summary_kind_text: Default::default(),
            tunnels_summary_rows_text: Default::default(),
            tunnel_rows: Default::default(),
            status_text: Default::default(),
            status_kind: Default::default(),
            status_param_1: Default::default(),
            status_param_2: Default::default(),
            status_connection_state_text: Default::default(),
            status_connection_target_text: Default::default(),
            status_connection_busy: Default::default(),
            terminal_sync_all_enabled: Default::default(),
            terminal_sync_visible_enabled: Default::default(),
            terminal_sync_stop_enabled: Default::default(),
            input_sync_active: Default::default(),
            input_sync_mode_text: Default::default(),
            input_sync_target_count: Default::default(),
            input_sync_source_name_text: Default::default(),
            input_sync_notice_kind_text: Default::default(),
            input_sync_notice_param_text: Default::default(),
            logging_active: Default::default(),
            logging_file_name_text: Default::default(),
            logging_mode_text: Default::default(),
            logging_path_text: Default::default(),
            terminal_logging_start_enabled: Default::default(),
            terminal_logging_stop_enabled: Default::default(),
            terminal_logging_open_file_enabled: Default::default(),
            terminal_logging_open_folder_enabled: Default::default(),
            logging_dialog_visible: Default::default(),
            logging_dialog_session_text: Default::default(),
            logging_dialog_directory_text: Default::default(),
            logging_dialog_file_name_text: Default::default(),
            logging_dialog_file_name_error_text: Default::default(),
            logging_dialog_path_error_text: Default::default(),
            logging_dialog_file_exists: Default::default(),
            logging_dialog_raw_format: Default::default(),
            logging_dialog_timestamps: Default::default(),
            logging_dialog_include_input: Default::default(),
            logging_dialog_input_confirmed: Default::default(),
            logging_dialog_overwrite_confirmed: Default::default(),
            sftp_visible: Default::default(),
            tunnels_visible: Default::default(),
            commands_visible: Default::default(),
            sessions_visible: Default::default(),
            local_visible: Default::default(),
            transfers_visible: Default::default(),
            plugins_visible: Default::default(),
            sftp_available: Default::default(),
            sftp_path_text: Default::default(),
            sftp_column_ratio: Default::default(),
            sftp_listing_kind_text: Default::default(),
            sftp_listing_rows_text: Default::default(),
            sftp_listing_session_key_text: Default::default(),
            sftp_listing_path_text: Default::default(),
            sftp_listing_error_text: Default::default(),
            sftp_local_path_text: Default::default(),
            sftp_remote_target_text: Default::default(),
            sftp_secondary_target_text: Default::default(),
            sftp_permissions_text: Default::default(),
            sftp_session_status_kind_text: Default::default(),
            sftp_session_status_reason_text: Default::default(),
            sftp_session_status_detail_text: Default::default(),
            sftp_session_status_session_key_text: Default::default(),
            sftp_remote_edit_remote_path_text: Default::default(),
            sftp_remote_edit_local_path_text: Default::default(),
            sftp_rows: Default::default(),
            sftp_crumbs: Default::default(),
            sftp_selected_index: Default::default(),
            sftp_sort_column_text: Default::default(),
            sftp_sort_ascending: Default::default(),
            sftp_show_hidden: Default::default(),
            sftp_show_local_directory: true,
            sftp_item_summary_text: Default::default(),
            sftp_item_count: Default::default(),
            sftp_dir_count: Default::default(),
            sftp_empty_text: Default::default(),
            sftp_selected_name_text: Default::default(),
            sftp_selected_path_text: Default::default(),
            sftp_selected_permissions_text: Default::default(),
            sftp_remote_edit_active: Default::default(),
            sftp_remote_edit_loading: Default::default(),
            sftp_remote_edit_loading_text: Default::default(),
            sftp_spinner_phase: Default::default(),
            sftp_selection_key_text: Default::default(),
            sftp_selected_count: Default::default(),
            sftp_menu_target_kind_text: Default::default(),
            sftp_selection_single_file: Default::default(),
            local_path_text: Default::default(),
            local_rows: Default::default(),
            local_crumbs: Default::default(),
            local_path_separator: Default::default(),
            local_sort_column_text: Default::default(),
            local_sort_ascending: Default::default(),
            local_show_hidden: Default::default(),
            local_item_count: Default::default(),
            local_dir_count: Default::default(),
            local_empty_text: Default::default(),
            local_error_text: Default::default(),
            local_error_kind_text: Default::default(),
            local_error_retryable: Default::default(),
            local_selected_count: Default::default(),
            local_collapsed: Default::default(),
            local_selected_name_text: Default::default(),
            local_selection_key_text: Default::default(),
            transfer_rows: Default::default(),
            transfer_drawer_expanded: Default::default(),
            transfer_total_count: Default::default(),
            transfer_active_count: Default::default(),
            transfer_paused_count: Default::default(),
            transfer_failed_count: Default::default(),
            transfer_completed_count: Default::default(),
            transfer_retryable_count: Default::default(),
            transfer_queue_empty: Default::default(),
            transfer_queue_rows_text: Default::default(),
            sftp_conflict_visible: Default::default(),
            sftp_conflict_source_text: Default::default(),
            sftp_conflict_destination_text: Default::default(),
            sftp_conflict_count: Default::default(),
            sftp_conflict_paths_text: Default::default(),
            sftp_properties_visible: Default::default(),
            sftp_properties_name_text: Default::default(),
            sftp_properties_path_text: Default::default(),
            sftp_properties_kind_text: Default::default(),
            sftp_properties_size_text: Default::default(),
            sftp_properties_modified_text: Default::default(),
            sftp_properties_permissions_text: Default::default(),
            sftp_chmod_visible: Default::default(),
            sftp_chmod_path_text: Default::default(),
            sftp_chmod_mode_text: Default::default(),
            sftp_chmod_error_text: Default::default(),
            clipboard_side_text: Default::default(),
            clipboard_count: Default::default(),
            clipboard_cut: Default::default(),
            layout: Default::default(),
            workspace_split: Default::default(),
            quick_connect_visible: Default::default(),
            quick_connect_input_text: Default::default(),
            quick_connect_error_text: Default::default(),
            quick_connect_history_enabled: Default::default(),
            quick_connect_summary_text: Default::default(),
            quick_connect_summary_kind_text: Default::default(),
            quick_connect_summary_param_1_text: Default::default(),
            quick_connect_summary_param_2_text: Default::default(),
            quick_connect_rows: Default::default(),
            quick_connect_protocol: Default::default(),
            quick_connect_fields: Default::default(),
            connection_toolbar_disconnect_enabled: Default::default(),
            connection_toolbar_reconnect_enabled: Default::default(),
            connection_toolbar_save_session_enabled: Default::default(),
            connection_toolbar_encoding_enabled: Default::default(),
            connection_toolbar_encoding_id: Default::default(),
            serial_advanced_visible: Default::default(),
            serial_dtr: Default::default(),
            serial_rts: Default::default(),
            serial_hex_display: Default::default(),
            serial_hex_text: Default::default(),
            serial_hex_send_newline_id: Default::default(),
            serial_advanced_error_text: Default::default(),
            new_page_quick_connect: true,
            quick_command_rows: Default::default(),
            quick_command_count: Default::default(),
            quick_command_groups: Default::default(),
            quick_command_group_count: Default::default(),
            quick_command_run_enabled: Default::default(),
            quick_command_editor_visible: Default::default(),
            quick_command_editor_id_text: Default::default(),
            quick_command_editor_label_text: Default::default(),
            quick_command_editor_command_text: Default::default(),
            quick_command_editor_error_text: Default::default(),
            quick_command_delete_visible: Default::default(),
            quick_command_delete_id_text: Default::default(),
            quick_command_delete_label_text: Default::default(),
            quick_command_group_editor_visible: Default::default(),
            quick_command_group_editor_id_text: Default::default(),
            quick_command_group_editor_name_text: Default::default(),
            quick_command_group_editor_error_text: Default::default(),
            quick_command_group_delete_visible: Default::default(),
            quick_command_group_delete_id_text: Default::default(),
            quick_command_group_delete_name_text: Default::default(),
            quick_command_group_delete_command_count: Default::default(),
            quick_command_move_visible: Default::default(),
            quick_command_move_id_text: Default::default(),
            quick_command_move_label_text: Default::default(),
            app_version_text: Default::default(),
            settings_appearance_mode_index: Default::default(),
            settings_appearance_accent_index: Default::default(),
            settings_appearance_active_accent_light: Default::default(),
            settings_appearance_active_accent_dark: Default::default(),
            settings_appearance_accent_light_swatches: Default::default(),
            settings_appearance_accent_dark_swatches: Default::default(),
            settings_confirm_close_session: Default::default(),
            settings_confirm_quit_app: Default::default(),
            settings_debug_logging_enabled: Default::default(),
            settings_debug_log_dir_text: Default::default(),
            settings_language_text: Default::default(),
            settings_appearance_visible: Default::default(),
            settings_appearance_font_family_text: Default::default(),
            settings_appearance_font_options: Default::default(),
            settings_appearance_font_index: Default::default(),
            settings_appearance_font_size_text: Default::default(),
            settings_appearance_backup_font_text: Default::default(),
            settings_appearance_status_text: Default::default(),
            settings_appearance_preview: Default::default(),
            settings_appearance_preview_background: Default::default(),
            settings_reduce_motion: Default::default(),
            keymap_overrides: Default::default(),
            settings_terminal_middle_click_index: Default::default(),
            settings_terminal_right_click_index: Default::default(),
            settings_terminal_multi_line_paste_index: Default::default(),
            settings_terminal_auto_copy: Default::default(),
            settings_terminal_wide_line_mode_index: Default::default(),
            settings_scrollback_lines_text: Default::default(),
            settings_scrollback_max_cells_text: Default::default(),
            settings_sftp_show_hidden: Default::default(),
            settings_sftp_show_local_directory: Default::default(),
            settings_sftp_download_directory_text: Default::default(),
            settings_sftp_conflict_index: Default::default(),
            settings_sftp_editor_options: Default::default(),
            settings_sftp_editor_index: Default::default(),
            settings_sftp_editor_custom_visible: Default::default(),
            settings_sftp_editor_path_text: Default::default(),
            settings_sftp_status_kind_text: Default::default(),
            settings_sftp_status_text: Default::default(),
            settings_master_password_set: Default::default(),
            settings_master_password_locked: Default::default(),
            settings_master_password_status_text: Default::default(),
            settings_master_password_unlock_visible: Default::default(),
            settings_master_password_unlock_error_text: Default::default(),
            settings_master_password_dialog_visible: Default::default(),
            settings_master_password_dialog_kind_text: Default::default(),
            settings_master_password_dialog_error_text: Default::default(),
            settings_master_password_dialog_current_visible: Default::default(),
            settings_master_password_dialog_new_visible: Default::default(),
            settings_security_known_hosts_count: Default::default(),
            settings_security_private_keys_count: Default::default(),
            settings_security_proxies_count: Default::default(),
            settings_resident_in_tray: Default::default(),
            settings_mcp_enabled: Default::default(),
            settings_mcp_port_text: Default::default(),
            settings_mcp_listen_lan: Default::default(),
            settings_mcp_api_key_text: Default::default(),
            settings_mcp_view_user_connections: Default::default(),
            settings_mcp_control_user_connections: Default::default(),
            settings_mcp_auto_approve_control: Default::default(),
            settings_mcp_control_grant_minutes_text: Default::default(),
            settings_mcp_consent_timeout_secs_text: Default::default(),
            settings_mcp_consent_timeout_allow: Default::default(),
            settings_mcp_status_text: Default::default(),
            settings_mcp_boundaries_text: Default::default(),
            settings_mcp_host_config_text: Default::default(),
            mcp_controlling: Default::default(),
            mcp_controlling_tab_id: Default::default(),
            mcp_consent_visible: Default::default(),
            mcp_controlling_agent_name: Default::default(),
            mcp_controlling_agent_icon: Default::default(),
            mcp_consent_agent_name: Default::default(),
            mcp_consent_agent_icon: Default::default(),
            mcp_consent_target_title: Default::default(),
            mcp_consent_target_detail: Default::default(),
            mcp_consent_kind: Default::default(),
            mcp_control_grant_minutes: Default::default(),
            mcp_consent_timeout_secs: Default::default(),
            mcp_consent_timeout_allow: Default::default(),
            host_keys_modal_visible: Default::default(),
            host_keys_groups: Default::default(),
            host_keys_selected_group: Default::default(),
            host_keys_selected_entry: Default::default(),
            host_keys_key_count: Default::default(),
            host_keys_details_text: Default::default(),
            host_keys_detail_host_text: Default::default(),
            host_keys_detail_port_text: Default::default(),
            host_keys_detail_algorithm_text: Default::default(),
            host_keys_detail_fingerprint_text: Default::default(),
            host_keys_detail_path_text: Default::default(),
            host_keys_path_text: Default::default(),
            host_keys_status_text: Default::default(),
            host_keys_status_kind_text: Default::default(),
            host_keys_status_param_1_text: Default::default(),
            host_keys_status_param_2_text: Default::default(),
            host_keys_import_visible: Default::default(),
            host_keys_import_text: Default::default(),
            hosts_add_visible: Default::default(),
            hosts_add_text: Default::default(),
            hosts_add_error_text: Default::default(),
            hosts_add_edit_mode: Default::default(),
            hosts_import_path_text: Default::default(),
            hosts_import_error_text: Default::default(),
            hosts_export_visible: Default::default(),
            hosts_export_path_text: Default::default(),
            hosts_export_error_text: Default::default(),
            proxies_modal_visible: Default::default(),
            proxies_editor_visible: Default::default(),
            proxies_editor_error_text: Default::default(),
            proxies_editor_session_seq: Default::default(),
            proxies_rows: Default::default(),
            proxies_selected_index: Default::default(),
            proxies_summary_text: Default::default(),
            proxies_status_text: Default::default(),
            proxies_status_kind_text: Default::default(),
            proxies_status_param_1_text: Default::default(),
            proxies_status_param_2_text: Default::default(),
            proxies_test_result_text: Default::default(),
            proxies_remove_confirm_visible: Default::default(),
            proxies_remove_blocked: Default::default(),
            proxies_referencing_text: Default::default(),
            proxies_editor_is_new: Default::default(),
            proxies_editor_id_text: Default::default(),
            proxies_editor_name_text: Default::default(),
            proxies_editor_protocol_index: Default::default(),
            proxies_editor_host_text: Default::default(),
            proxies_editor_port_text: Default::default(),
            proxies_editor_username_text: Default::default(),
            proxies_editor_password_text: Default::default(),
            proxies_editor_dns_by_proxy: Default::default(),
            proxies_editor_password_stored: Default::default(),
            proxies_editor_save_enabled: Default::default(),
            proxies_test_in_flight: Default::default(),
            theme_manager_visible: Default::default(),
            theme_manager_rows: Default::default(),
            theme_manager_selected_index: Default::default(),
            theme_manager_default_name_text: Default::default(),
            theme_manager_selected_is_default: Default::default(),
            theme_manager_builtin_count: Default::default(),
            theme_manager_user_count: Default::default(),
            theme_manager_preview: Default::default(),
            theme_manager_preview_background: Default::default(),
            theme_manager_remove_confirm_visible: Default::default(),
            theme_manager_remove_name_text: Default::default(),
            theme_manager_remove_reference_count: Default::default(),
            theme_editor_open: Default::default(),
            theme_editor_builtin: Default::default(),
            theme_editor_id: Default::default(),
            theme_editor_name: Default::default(),
            theme_editor_foreground: Default::default(),
            theme_editor_background: Default::default(),
            theme_editor_cursor: Default::default(),
            theme_editor_selection: Default::default(),
            theme_editor_ansi: Default::default(),
            private_keys_modal_visible: Default::default(),
            private_keys_rows: Default::default(),
            private_keys_selected_index: Default::default(),
            private_keys_summary_text: Default::default(),
            private_keys_details_text: Default::default(),
            private_keys_public_key_text: Default::default(),
            private_keys_test_result_text: Default::default(),
            private_keys_status_text: Default::default(),
            private_keys_status_kind_text: Default::default(),
            private_keys_status_param_1_text: Default::default(),
            private_keys_status_param_2_text: Default::default(),
            private_keys_remove_confirm_visible: Default::default(),
            private_keys_deploy_confirm_visible: Default::default(),
            private_keys_deploy_command_text: Default::default(),
            private_keys_deploy_summary_text: Default::default(),
            private_keys_remove_warning_text: Default::default(),
            private_keys_import_label_text: Default::default(),
            private_keys_import_path_text: Default::default(),
            private_keys_import_passphrase_text: Default::default(),
            private_keys_remember_import_passphrase: Default::default(),
            private_keys_import_enabled: Default::default(),
            private_keys_passphrase_text: Default::default(),
            private_keys_passphrase_stored: Default::default(),
            private_keys_passphrase_manage_enabled: Default::default(),
            keys_generate_visible: Default::default(),
            keys_generate_result_visible: Default::default(),
            keys_generate_algorithm_index: Default::default(),
            keys_generate_algorithm_options: Default::default(),
            keys_generate_label_text: Default::default(),
            keys_generate_comment_text: Default::default(),
            keys_generate_passphrase_text: Default::default(),
            keys_generate_confirm_text: Default::default(),
            keys_generate_error_text: Default::default(),
            keys_generate_public_key_text: Default::default(),
            keys_generate_fingerprint_text: Default::default(),
            keys_generate_result_label_text: Default::default(),
            keys_import_visible: Default::default(),
            keys_import_tab: Default::default(),
            keys_import_paste_text: Default::default(),
            keys_import_error_text: Default::default(),
            keys_export_visible: Default::default(),
            keys_export_path_text: Default::default(),
            keys_export_public_key_text: Default::default(),
            keys_export_error_text: Default::default(),
            keys_deploy_target_options: Default::default(),
            keys_deploy_target_index: Default::default(),
            keys_deploy_key_label_text: Default::default(),
            keys_deploy_error_text: Default::default(),
            plugin_ui: Default::default(),
        }
    }
}

impl ShellProjection {
    /// Decode a projection slice from JSON text. Unknown fields are ignored and
    /// omitted fields take their defaults.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Decode from an already parsed JSON value.
    pub fn from_value(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(value)
    }

    /// Decode from JSON bytes.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }

    /// Active tab: `active_tab_id` when it names a tab, otherwise the first
    /// tab flagged `active` (Slint bounds the same two sources; no fabricated
    /// fallback if neither matches).
    pub fn active_tab(&self) -> Option<&TabProjection> {
        if !self.active_tab_id.is_empty() {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.id == self.active_tab_id) {
                return Some(tab);
            }
        }
        self.tabs.iter().find(|tab| tab.active)
    }

    /// OS window title. Currently the Slint-hardcoded `gTerm`; see
    /// [`APP_WINDOW_TITLE`].
    pub const fn window_title(&self) -> &'static str {
        APP_WINDOW_TITLE
    }

    /// Terminal-area title, mirroring `TextFormats.terminal-title-display`:
    /// `Terminal: {name}` with a session, else `gTerm terminal`.
    pub fn terminal_title(&self) -> String {
        if self.terminal_title_has_session {
            format!("Terminal: {}", self.terminal_title_name_text)
        } else {
            TERMINAL_TITLE_FALLBACK.to_owned()
        }
    }

    /// Quick Connect view assembled from the flat projection fields.
    pub fn quick_connect(&self) -> QuickConnectView {
        QuickConnectView {
            visible: self.quick_connect_visible,
            input_text: self.quick_connect_input_text.clone(),
            error_text: self.quick_connect_error_text.clone(),
            history_enabled: self.quick_connect_history_enabled,
            summary_text: self.quick_connect_summary_text.clone(),
            summary_kind_text: self.quick_connect_summary_kind_text.clone(),
            summary_param_1_text: self.quick_connect_summary_param_1_text.clone(),
            summary_param_2_text: self.quick_connect_summary_param_2_text.clone(),
            rows: self.quick_connect_rows.clone(),
            protocol: self.quick_connect_protocol.clone(),
            fields: self.quick_connect_fields.clone(),
        }
    }

    /// Dock panel visibility.
    pub fn panels(&self) -> DockVisibility {
        DockVisibility::from_projection(self)
    }

    /// Tunnels dock view assembled from `tunnel_rows` and the flat
    /// `tunnels_summary_*` fields.
    pub fn tunnels(&self) -> TunnelsView {
        TunnelsView {
            visible: self.tunnels_visible,
            summary_kind_text: self.tunnels_summary_kind_text.clone(),
            summary_rows_text: self.tunnels_summary_rows_text.clone(),
            rows: self.tunnel_rows.clone(),
        }
    }

    /// App theme / accent assembled from the flat `settings_appearance_*`
    /// fields. `AppThemeView::is_dark(system_dark)` resolves the follow-system
    /// mode; the projection itself carries no OS dark flag.
    pub fn app_theme(&self) -> AppThemeView {
        AppThemeView {
            mode_index: self.settings_appearance_mode_index,
            accent_index: self.settings_appearance_accent_index,
            active_accent_light: self.settings_appearance_active_accent_light,
            active_accent_dark: self.settings_appearance_active_accent_dark,
            accent_light_swatches: self.settings_appearance_accent_light_swatches.clone(),
            accent_dark_swatches: self.settings_appearance_accent_dark_swatches.clone(),
        }
    }

    /// Derived view for renderers: resolved active tab, split focus, panels,
    /// quick-connect state, tunnels, app theme, status and titles.
    pub fn read_model(&self) -> ShellReadModel {
        let active_tab = self.active_tab().cloned();
        let active_tab_id = active_tab
            .as_ref()
            .map(|tab| tab.id.clone())
            .unwrap_or_else(|| self.active_tab_id.clone());
        let split = SplitView::from_projection(&self.workspace_split);
        ShellReadModel {
            window_title: self.window_title().to_owned(),
            terminal_title: self.terminal_title(),
            tabs: self.tabs.clone(),
            active_tab_id,
            active_tab,
            quick_connect: self.quick_connect(),
            split,
            panels: self.panels(),
            tunnels: self.tunnels(),
            app_theme: self.app_theme(),
            status: StatusView {
                text: self.status_text.clone(),
                kind: self.status_kind.clone(),
                param_1: self.status_param_1.clone(),
                param_2: self.status_param_2.clone(),
                connection_state_text: self.status_connection_state_text.clone(),
                connection_target_text: self.status_connection_target_text.clone(),
                connection_busy: self.status_connection_busy,
            },
            layout: self.layout.clone(),
            app_version_text: self.app_version_text.clone(),
        }
    }
}

/// Derived split-workspace view: presence, focused leaf and leaves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SplitView {
    pub active: bool,
    pub orientation_text: String,
    pub ratio: f32,
    pub focused_pane: i32,
    pub pane_count: i32,
    pub can_split: bool,
    pub can_close_pane: bool,
    pub focused_leaf: Option<WorkspacePaneLeaf>,
    pub leaves: Vec<WorkspacePaneLeaf>,
    /// Draggable split handles with normalized geometry (`splitters` in Host
    /// `WorkspaceSplitProjection`).
    pub splitters: Vec<WorkspaceSplitter>,
}

impl SplitView {
    pub fn from_projection(split: &WorkspaceSplitProjection) -> Self {
        let focused_leaf = split.leaves.iter().find(|leaf| leaf.focused).cloned();
        Self {
            active: split.active,
            orientation_text: split.orientation_text.clone(),
            ratio: split.ratio,
            focused_pane: split.focused_pane,
            pane_count: split.pane_count,
            can_split: split.can_split,
            can_close_pane: split.can_close_pane,
            focused_leaf,
            leaves: split.leaves.clone(),
            splitters: split.splitters.clone(),
        }
    }

    /// The layout has an active split workspace (more than one pane).
    ///
    /// `workspace_split.active` is true whenever a split exists; `pane_count`
    /// is the authoritative leaf count reported by `WorkspaceSplit::pane_count`.
    pub fn is_split(&self) -> bool {
        self.active && self.pane_count > 1
    }

    /// Mode of the focused leaf (`new` / `terminal` / `sftp`), if reported.
    pub fn focused_mode_text(&self) -> Option<&str> {
        self.focused_leaf
            .as_ref()
            .map(|leaf| leaf.mode_text.as_str())
    }
}

/// Derived render model for the first GPUI main shell.
#[derive(Debug, Clone, PartialEq)]
pub struct ShellReadModel {
    /// OS window title; currently constant `gTerm`.
    pub window_title: String,
    /// Terminal-area title (`Terminal: {name}` or `gTerm terminal`).
    pub terminal_title: String,
    pub tabs: Vec<TabProjection>,
    /// Resolved active tab id (`active_tab_id`, else the `active` tab).
    pub active_tab_id: String,
    pub active_tab: Option<TabProjection>,
    pub quick_connect: QuickConnectView,
    pub split: SplitView,
    pub panels: DockVisibility,
    /// Tunnels dock rows + empty/summary state (`TunnelRow` / `TunnelsView`).
    pub tunnels: TunnelsView,
    /// App theme mode + accent from the flat `settings_appearance_*` fields.
    pub app_theme: AppThemeView,
    pub status: StatusView,
    pub layout: LayoutProjection,
    pub app_version_text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serial_advanced_fields_default_and_decode_from_minimal_json() {
        let empty = ShellProjection::from_value(json!({})).expect("empty projection");
        assert!(!empty.serial_advanced_visible);
        assert!(!empty.serial_dtr);
        assert!(!empty.serial_rts);
        assert!(!empty.serial_hex_display);
        assert!(empty.serial_hex_text.is_empty());
        assert!(empty.serial_hex_send_newline_id.is_empty());
        assert!(empty.serial_advanced_error_text.is_empty());

        let decoded = ShellProjection::from_value(json!({
            "serial_advanced_visible": true,
            "serial_dtr": true,
            "serial_rts": false,
            "serial_hex_display": true,
            "serial_hex_text": "TX 00 FF 0D\nRX 48 69",
            "serial_hex_send_newline_id": "crlf",
            "serial_advanced_error_text": "bad hex"
        }))
        .expect("serial projection");
        assert!(decoded.serial_advanced_visible);
        assert!(decoded.serial_dtr);
        assert!(!decoded.serial_rts);
        assert!(decoded.serial_hex_display);
        assert_eq!(decoded.serial_hex_text, "TX 00 FF 0D\nRX 48 69");
        assert_eq!(decoded.serial_hex_send_newline_id, "crlf");
        assert_eq!(decoded.serial_advanced_error_text, "bad hex");
    }

    #[test]
    fn serial_advanced_fields_use_the_exact_host_names() {
        let value = serde_json::to_value(ShellProjection::default()).expect("serialize");
        let object = value.as_object().expect("object");
        for key in [
            "serial_advanced_visible",
            "serial_dtr",
            "serial_rts",
            "serial_hex_display",
            "serial_hex_text",
            "serial_hex_send_newline_id",
            "serial_advanced_error_text",
        ] {
            assert!(object.contains_key(key), "missing wire key `{key}`");
        }
    }

    #[test]
    fn window_close_requested_defaults_false_and_decodes_from_json() {
        let empty = ShellProjection::from_value(json!({})).expect("empty projection");
        assert!(!empty.window_close_requested);
        let decoded = ShellProjection::from_value(json!({
            "window_close_requested": true
        }))
        .expect("projection with close request");
        assert!(decoded.window_close_requested);
        let encoded = serde_json::to_value(ShellProjection::default()).expect("serialize");
        assert_eq!(encoded["window_close_requested"], json!(false));
    }

    #[test]
    fn default_matches_empty_json_and_legacy_true_defaults() {
        let empty = ShellProjection::from_json("{}").expect("empty projection decodes");
        assert_eq!(empty, ShellProjection::default());
        assert!(ShellProjection::default().new_page_quick_connect);
        assert!(ShellProjection::default().sftp_show_local_directory);
        assert!(!ShellProjection::default().settings_sftp_show_local_directory);

        let encoded = serde_json::to_value(ShellProjection::default()).expect("serialize");
        assert_eq!(encoded["new_page_quick_connect"], json!(true));
        assert_eq!(encoded["sftp_show_local_directory"], json!(true));

        let explicit_off = ShellProjection::from_json(
            r#"{"new_page_quick_connect": false, "sftp_show_local_directory": false}"#,
        )
        .expect("explicit false flags decode");
        assert!(!explicit_off.new_page_quick_connect);
        assert!(!explicit_off.sftp_show_local_directory);
        assert_ne!(explicit_off, ShellProjection::default());
    }

    #[test]
    fn theme_preview_frame_rgba_round_trips_base64_and_accepts_legacy_array() {
        let frame = ThemePreviewFrame {
            width: 2,
            height: 1,
            cell_width: 8,
            cell_height: 16,
            rgba: vec![0x00, 0xff, 0x10, 0x20],
        };
        let encoded = serde_json::to_value(&frame).expect("serialize ThemePreviewFrame");
        assert_eq!(encoded["rgba"], json!("AP8QIA=="));
        assert!(
            encoded["rgba"].is_string(),
            "rgba must serialize as a compact base64 string"
        );
        assert_eq!(
            serde_json::from_value::<ThemePreviewFrame>(encoded).expect("decode base64 frame"),
            frame
        );

        let legacy = json!({
            "width": 2,
            "height": 1,
            "cell_width": 8,
            "cell_height": 16,
            "rgba": [0, 255, 16, 32]
        });
        assert_eq!(
            serde_json::from_value::<ThemePreviewFrame>(legacy)
                .expect("decode legacy JSON array frame"),
            frame
        );

        let empty = serde_json::to_value(ThemePreviewFrame::default()).expect("serialize empty");
        assert_eq!(empty["rgba"], json!(""));
        assert_eq!(
            serde_json::from_value::<ThemePreviewFrame>(empty)
                .expect("decode empty rgba")
                .rgba,
            Vec::<u8>::new()
        );

        assert!(serde_json::from_value::<ThemePreviewFrame>(json!({"rgba": [256]})).is_err());
        assert!(serde_json::from_value::<ThemePreviewFrame>(json!({"rgba": [-1]})).is_err());
        assert!(
            serde_json::from_value::<ThemePreviewFrame>(json!({"rgba": "not base64!"})).is_err()
        );
        assert!(serde_json::from_value::<ThemePreviewFrame>(json!({"rgba": 7})).is_err());
    }

    #[test]
    fn workspace_pane_leaf_terminal_frame_eligibility_covers_local_shell_new_tabs() {
        let leaf = |mode_text: &str, empty: bool, terminal_frame_id: u64| WorkspacePaneLeaf {
            mode_text: mode_text.to_owned(),
            empty,
            terminal_frame_id,
            ..Default::default()
        };
        assert!(leaf("terminal", false, 0).has_terminal_frame());
        assert!(leaf("terminal", false, 5).has_terminal_frame());
        // A New Tab page backed by a live local shell (frame id > 0) needs its
        // own per-pane frame when it is a non-focused split leaf.
        assert!(leaf("new", false, 3).has_terminal_frame());
        // A New Tab without a live terminal session and non-terminal leaves do
        // not request a terminal frame.
        assert!(!leaf("new", false, 0).has_terminal_frame());
        assert!(!leaf("sftp", false, 3).has_terminal_frame());
        assert!(!leaf("terminal", true, 5).has_terminal_frame());
        assert!(!leaf("new", true, 5).has_terminal_frame());
    }
}

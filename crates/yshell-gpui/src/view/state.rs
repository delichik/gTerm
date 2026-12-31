//! Pure, GPUI-independent state and actions for the gTerm main shell view.
//!
//! Everything in this module is plain Rust: the view (`ShellView` in
//! `shell.rs`) renders it and the Host bridge (in `main.rs`, owned by the
//! binary crate) projects Host replies into it with [`ShellState`] +
//! [`ShellAction`]. No GPUI type appears here, so the rules below are unit
//! tested with a plain `rustc --test` run (see the module tests).
//!
//! Scope/authority: `docs/product/yshell-current-status.md` (product scope)
//! and `docs/prototypes/main-shell/**` (interaction only). The GPUI spike
//! deliberately does **not** copy the old WinUI 3 / Fluent look from
//! `docs/prototypes/_theme.css`: visuals follow the vendored GPUI 0.3.0
//! examples' restrained neutral style, see `view/theme.rs`. This module
//! models the main shell; the D40 SFTP workspace and transfer queue have
//! their own projection view models (`SftpView` in `view::sftp_panel`,
//! `TransfersView` in `view::transfers_panel`) carried on [`ShellState`].
//! Quick Commands remains an honest empty panel here.
//!
//! No runtime demo data: every tab, session row, Quick Connect row and status
//! field is either reported by the Host projection or explicitly empty. The
//! test-only fixture at the bottom of this file never reaches the binary.

use std::collections::BTreeMap;

use super::auth_dialogs::AuthView;
use super::find_dialog::FindView;
use super::folder_editor::FolderEditorView;
use super::host_keys_dialog::KnownHostsView;
use super::logging_dialog::LoggingView;
use super::private_keys_dialog::PrivateKeysView;
use super::proxies_dialog::ProxiesView;
use super::quick_commands::{QuickCommandField, QuickCommandsView};
use super::session_editor::SessionEditorView;
use super::sessions_manager::SessionsManagerView;
use super::settings_dialog::SettingsView;
use super::sftp_panel::SftpView;
use super::split_workspace::SplitWorkspaceState;
use super::sync_input::SyncInputView;
use super::text_edit::Caret;
use super::theme_manager_dialog::ThemeManagerView;
use super::transfers_panel::TransfersView;

/// Layout metrics for the GPUI main shell.
///
/// These are compact defaults for the first shell, not WinUI / Fluent tokens
/// copied from `_theme.css`. Dock sizes reported by the Host layout
/// (`left_width_px`, `right_width_px`, `bottom_height_px`) replace them at
/// runtime through [`ShellState::left_dock_width`] and friends.
pub mod metrics {
    /// Tab strip height. The MVP uses the native OS titlebar (GPUI examples'
    /// default), so the in-window chrome starts here.
    pub const TABBAR_H: f32 = 38.0;
    /// Status bar height.
    pub const STATUS_H: f32 = 28.0;
    /// Default left dock width until the Host layout reports one.
    pub const SIDEBAR_W: f32 = 240.0;
    /// Default right dock width until the Host layout reports one.
    pub const RIGHT_DOCK_W: f32 = 260.0;
    /// Default bottom dock height until the Host layout reports one.
    pub const BOTTOM_DOCK_H: f32 = 220.0;
    /// Maximum width of one tab before it truncates.
    pub const TAB_MAX_W: f32 = 200.0;
}

/// A D40 tool-dock slot. The Host owns the six-slot layout: each panel is
/// pinned to one slot (`panel_slots` / `stripe_buttons[].slot`) and at most one
/// panel per slot is active (`active_slots`). [`DockPanel::slot`] is only the
/// fixed default used when the Host has not reported a layout yet; the live
/// assignment comes from [`ShellState::panel_slots`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockSlot {
    LeftTop,
    LeftBottom,
    RightTop,
    RightBottom,
    BottomLeft,
    BottomRight,
}

impl DockSlot {
    /// Parse the Host wire/config slot name (`DockSlot::as_str()` is
    /// snake_case: `left_top`, `bottom_right`, ...; hyphenated spellings are
    /// accepted too because the panel menu actions use `move-left-top`).
    pub fn from_host_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "left_top" | "left-top" => Some(DockSlot::LeftTop),
            "left_bottom" | "left-bottom" => Some(DockSlot::LeftBottom),
            "right_top" | "right-top" => Some(DockSlot::RightTop),
            "right_bottom" | "right-bottom" => Some(DockSlot::RightBottom),
            "bottom_left" | "bottom-left" => Some(DockSlot::BottomLeft),
            "bottom_right" | "bottom-right" => Some(DockSlot::BottomRight),
            _ => None,
        }
    }

    /// Whether the slot renders in the left or right side dock. Bottom-corner
    /// slots (`BottomLeft` / `BottomRight`) belong to the bottom dock row even
    /// though their stripe icon sits at the bottom of a side stripe.
    pub const fn is_side_dock(self, left: bool) -> bool {
        if left {
            matches!(self, DockSlot::LeftTop | DockSlot::LeftBottom)
        } else {
            matches!(self, DockSlot::RightTop | DockSlot::RightBottom)
        }
    }
}

/// One Host-projected D40 stripe entry (`projection.layout.stripe_buttons[]`).
///
/// The Host reports, for every dockable panel, its anchor slot
/// (`panel_slots`) and whether it is the active panel of that slot
/// (`active_slots`). [`DockLayout`] and the tool stripes render from these
/// entries so a `panel_action` move (Left/Right/Bottom or an explicit slot)
/// really moves the panel in the shell after the Host answers with a new
/// projection. An empty `ShellState::panel_slots` means the Host has not
/// reported a six-slot layout (yet): the view then falls back to the legacy
/// fixed `DockPanel::slot()` mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelSlot {
    pub panel: DockPanel,
    pub slot: DockSlot,
    /// Host-reported active state (`stripe_buttons[].active`): the panel is
    /// the one shown in its slot. Mirrors the panel's `*_visible` flag.
    pub active: bool,
}

/// A dock panel that the shell can display.
///
/// `Local` exists in the Host projection but is not one of the six main-shell
/// panels modelled by the prototype's tool dock, so it is intentionally not a
/// variant here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockPanel {
    /// Saved sessions tree — fixed slot LeftTop.
    Sessions,
    /// SFTP browser — fixed slot BottomLeft (hidden by default).
    Sftp,
    /// Transfer queue — fixed slot BottomRight (hidden by default).
    Transfers,
    /// Tunnels — fixed slot RightTop.
    Tunnels,
    /// Quick Commands — fixed slot RightBottom (empty state in this version).
    QuickCommands,
    /// Host-rendered panes contributed by `panel.provider` plugins — fixed
    /// slot LeftBottom (hidden by default).
    Plugins,
}

impl DockPanel {
    /// Every panel the six-panel tool dock can host, in prototype order
    /// (`PANEL_ORDER` in `docs/prototypes/main-shell/tool-dock.html`).
    pub const ALL: [DockPanel; 6] = [
        DockPanel::Sessions,
        DockPanel::Sftp,
        DockPanel::Transfers,
        DockPanel::Tunnels,
        DockPanel::QuickCommands,
        DockPanel::Plugins,
    ];

    /// Panel id used by the Host UI-call protocol (`toggle_panel_visible`).
    /// Note: Quick Commands is `quick_commands` on the wire, while the
    /// projection's visibility field is `commands_visible`/`commands`.
    pub const fn host_id(self) -> &'static str {
        match self {
            DockPanel::Sessions => "sessions",
            DockPanel::Sftp => "sftp",
            DockPanel::Transfers => "transfers",
            DockPanel::Tunnels => "tunnels",
            DockPanel::QuickCommands => "quick_commands",
            DockPanel::Plugins => "plugins",
        }
    }

    /// Panel id used by the projection visibility lookup
    /// (`DockVisibility::get`): `commands` for Quick Commands.
    pub const fn wire_id(self) -> &'static str {
        match self {
            DockPanel::Sessions => "sessions",
            DockPanel::Sftp => "sftp",
            DockPanel::Transfers => "transfers",
            DockPanel::Tunnels => "tunnels",
            DockPanel::QuickCommands => "commands",
            DockPanel::Plugins => "plugins",
        }
    }

    /// Visible panel header title (plain sentence case, not a WinUI header).
    pub const fn title(self) -> &'static str {
        match self {
            DockPanel::Sessions => "Sessions",
            DockPanel::Sftp => "SFTP",
            DockPanel::Transfers => "Transfers",
            DockPanel::Tunnels => "Tunnels",
            DockPanel::QuickCommands => "Quick Commands",
            DockPanel::Plugins => "Plugins",
        }
    }

    /// Fixed slot of the panel (tools dock `PANEL_SLOT`).
    pub const fn slot(self) -> DockSlot {
        match self {
            DockPanel::Sessions => DockSlot::LeftTop,
            DockPanel::Sftp => DockSlot::BottomLeft,
            DockPanel::Transfers => DockSlot::BottomRight,
            DockPanel::Tunnels => DockSlot::RightTop,
            DockPanel::QuickCommands => DockSlot::RightBottom,
            DockPanel::Plugins => DockSlot::LeftBottom,
        }
    }

    /// Look up a panel by wire/projection id (accepts both `commands` and
    /// `quick_commands`).
    pub fn from_wire_id(id: &str) -> Option<Self> {
        match id {
            "sessions" => Some(DockPanel::Sessions),
            "sftp" => Some(DockPanel::Sftp),
            "transfers" => Some(DockPanel::Transfers),
            "tunnels" => Some(DockPanel::Tunnels),
            "commands" | "quick_commands" => Some(DockPanel::QuickCommands),
            "plugins" => Some(DockPanel::Plugins),
            _ => None,
        }
    }
}

/// Whether each of the six dock panels is shown.
///
/// Default visibility follows the existing product layout: Sessions on the
/// left top, Tunnels on the right top, Quick Commands on the right bottom;
/// SFTP, Transfers and Plugins hidden. The Host projection overwrites these flags on
/// every update; they are only the starting point before the first projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockState {
    pub sessions: bool,
    pub sftp: bool,
    pub transfers: bool,
    pub tunnels: bool,
    pub quick_commands: bool,
    pub plugins: bool,
}

impl Default for DockState {
    fn default() -> Self {
        Self {
            sessions: true,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: true,
            plugins: false,
        }
    }
}

impl DockState {
    /// Visibility of one panel.
    pub const fn is_visible(&self, panel: DockPanel) -> bool {
        match panel {
            DockPanel::Sessions => self.sessions,
            DockPanel::Sftp => self.sftp,
            DockPanel::Transfers => self.transfers,
            DockPanel::Tunnels => self.tunnels,
            DockPanel::QuickCommands => self.quick_commands,
            DockPanel::Plugins => self.plugins,
        }
    }

    /// Set one panel's visibility.
    pub fn set(&mut self, panel: DockPanel, visible: bool) {
        match panel {
            DockPanel::Sessions => self.sessions = visible,
            DockPanel::Sftp => self.sftp = visible,
            DockPanel::Transfers => self.transfers = visible,
            DockPanel::Tunnels => self.tunnels = visible,
            DockPanel::QuickCommands => self.quick_commands = visible,
            DockPanel::Plugins => self.plugins = visible,
        }
    }

    /// Toggle one panel and report its new visibility.
    pub fn toggle(&mut self, panel: DockPanel) -> bool {
        let next = !self.is_visible(panel);
        self.set(panel, next);
        next
    }

    /// Any panel hosted on the left dock (Sessions / Plugins / SFTP).
    pub const fn any_left(&self) -> bool {
        self.sessions || self.sftp || self.plugins
    }

    /// Any panel hosted on the right dock (Tunnels / Commands).
    pub const fn any_right(&self) -> bool {
        self.tunnels || self.quick_commands
    }

    /// Any panel hosted on the bottom dock (SFTP / Transfers).
    pub const fn any_bottom(&self) -> bool {
        self.sftp || self.transfers
    }
}

/// Resolved visible panels per fixed slot, after applying the shell-level
/// visibility switches (sidebar toggle, right-dock toggle, focus mode).
///
/// This is the single place that encodes the docking rules from
/// `docs/prototypes/main-shell/tool-dock.html`:
/// - paired left/right slots split the side vertically when both are on and
///   fill the side when only one is on;
/// - paired bottom slots split the bottom row horizontally when both are on
///   and fill it when only one is on;
/// - focus mode collapses both side stripes and every dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DockLayout {
    pub left_top: Option<DockPanel>,
    pub left_bottom: Option<DockPanel>,
    pub right_top: Option<DockPanel>,
    pub right_bottom: Option<DockPanel>,
    pub bottom_left: Option<DockPanel>,
    pub bottom_right: Option<DockPanel>,
}

impl DockLayout {
    /// Left dock width occupies space (at least one left slot visible).
    pub const fn left_open(&self) -> bool {
        self.left_top.is_some() || self.left_bottom.is_some()
    }

    /// Right dock width occupies space.
    pub const fn right_open(&self) -> bool {
        self.right_top.is_some() || self.right_bottom.is_some()
    }

    /// Bottom dock height occupies space.
    pub const fn bottom_open(&self) -> bool {
        self.bottom_left.is_some() || self.bottom_right.is_some()
    }

    /// True when the left stripe should be drawn (it is always visible unless
    /// focus mode hides the chrome).
    pub const fn left_stripe_visible(&self, state: &ShellState) -> bool {
        !state.focus_mode
    }

    /// Right stripe is drawn whenever focus mode is off.
    pub const fn right_stripe_visible(&self, state: &ShellState) -> bool {
        !state.focus_mode
    }

    /// True when the resolved layout renders `panel` in any dock region.
    pub fn contains(&self, panel: DockPanel) -> bool {
        [
            self.left_top,
            self.left_bottom,
            self.right_top,
            self.right_bottom,
            self.bottom_left,
            self.bottom_right,
        ]
        .contains(&Some(panel))
    }

    /// Build the resolved layout for `state`.
    ///
    /// Two sources, in order:
    /// 1. **Host six-slot layout** (`state.panel_slots` non-empty, mapped from
    ///    `projection.layout.stripe_buttons[]`): each active panel renders in
    ///    the slot the Host assigned it. `LeftTop` / `LeftBottom` form the
    ///    left column (gated by the local sidebar switch), `RightTop` /
    ///    `RightBottom` the right column (gated by the local right-dock
    ///    switch), and `BottomLeft` / `BottomRight` the bottom dock row. A
    ///    move performed through `panel_action` changes the Host's
    ///    `panel_slots` / `active_slots`, so the next projection lands the
    ///    panel in its new dock.
    /// 2. **Legacy fixed-slot fallback** (no Host stripe buttons yet): the
    ///    original behaviour, with each panel rendered in its fixed
    ///    [`DockPanel::slot`] and SFTP mirrored into `left_bottom` for the old
    ///    side-pair rules. Existing default-state behaviour/tests rely on it.
    pub fn for_state(state: &ShellState) -> Self {
        if state.focus_mode {
            return Self::default();
        }
        if !state.panel_slots.is_empty() {
            return Self::from_host_slots(state);
        }
        let dock = &state.docks;
        let left = state.sidebar_visible;
        let right = state.right_dock_visible;
        Self {
            left_top: (left && dock.sessions).then_some(DockPanel::Sessions),
            left_bottom: if left && dock.plugins {
                Some(DockPanel::Plugins)
            } else {
                (left && dock.sftp).then_some(DockPanel::Sftp)
            },
            right_top: (right && dock.tunnels).then_some(DockPanel::Tunnels),
            right_bottom: (right && dock.quick_commands).then_some(DockPanel::QuickCommands),
            bottom_left: dock.sftp.then_some(DockPanel::Sftp),
            bottom_right: dock.transfers.then_some(DockPanel::Transfers),
        }
    }

    /// Resolve the Host six-slot layout into dock region slots.
    ///
    /// A panel renders only when the Host reports it active/visible
    /// (`state.docks`, which mirrors `*_visible` and also carries the local
    /// optimistic TogglePanel flip until the next projection). When several
    /// panels share one anchor slot, `DockPanel::ALL` order is the stable
    /// tie-break; the Host only ever keeps one of them active.
    fn from_host_slots(state: &ShellState) -> Self {
        let mut layout = Self::default();
        for panel in DockPanel::ALL {
            if !state.docks.is_visible(panel) {
                continue;
            }
            let slot = state.panel_slot(panel);
            let side_on = match slot {
                DockSlot::LeftTop | DockSlot::LeftBottom => state.sidebar_visible,
                DockSlot::RightTop | DockSlot::RightBottom => state.right_dock_visible,
                DockSlot::BottomLeft | DockSlot::BottomRight => true,
            };
            if !side_on {
                continue;
            }
            let target = match slot {
                DockSlot::LeftTop => &mut layout.left_top,
                DockSlot::LeftBottom => &mut layout.left_bottom,
                DockSlot::RightTop => &mut layout.right_top,
                DockSlot::RightBottom => &mut layout.right_bottom,
                DockSlot::BottomLeft => &mut layout.bottom_left,
                DockSlot::BottomRight => &mut layout.bottom_right,
            };
            if target.is_none() {
                *target = Some(panel);
            }
        }
        layout
    }

    /// Panels the view paints in the bottom dock row, in slot order.
    ///
    /// SFTP and Transfers are the only panels whose fixed slot lives on the
    /// bottom row. [`Self::for_state`] also mirrors SFTP into `left_bottom`
    /// for the side-pair rules, so the view must derive its columns from these
    /// helpers instead of painting `left_bottom` / `right_bottom` directly.
    pub fn bottom_panels(&self) -> Vec<DockPanel> {
        [self.bottom_left, self.bottom_right]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Panels the view paints in the left column, top to bottom.
    ///
    /// A panel that already renders in the bottom row is skipped so no panel
    /// is shown twice while SFTP is enabled with the left dock open.
    pub fn left_panels(&self) -> Vec<DockPanel> {
        let bottom = self.bottom_panels();
        [self.left_top, self.left_bottom]
            .into_iter()
            .flatten()
            .filter(|panel| !bottom.contains(panel))
            .collect()
    }

    /// Panels the view paints in the right column, top to bottom.
    ///
    /// Tunnels and Quick Commands are both right-dock panels, so the column
    /// stacks them vertically when both are visible.
    pub fn right_panels(&self) -> Vec<DockPanel> {
        let bottom = self.bottom_panels();
        [self.right_top, self.right_bottom]
            .into_iter()
            .flatten()
            .filter(|panel| !bottom.contains(panel))
            .collect()
    }
}

/// Tab content mode. Product scope keeps only `terminal` and `new`
/// (Quick Connect); the standalone SFTP tab was removed in the prototype.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMode {
    Terminal,
    New,
}

impl TabMode {
    pub fn from_wire(text: &str) -> Self {
        if text == "new" {
            TabMode::New
        } else {
            TabMode::Terminal
        }
    }
}

/// One tab row in the tab strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabItem {
    pub id: String,
    pub title: String,
    pub mode: TabMode,
    /// Tab was opened by the AI/MCP integration (prototype `ai-probe` chip).
    pub ai_origin: bool,
    /// Host reports the tab as connected (e.g. for a status dot).
    pub connected: bool,
    /// N9 input-sync membership badge (`tabs[].sync_role_text`): `"sync"` when
    /// the tab's session is in the sync group, else `""`.
    pub sync_role_text: String,
    /// Host-projected icon asset name for this tab (`tabs[].icon_name`):
    /// session icon, `upload` for SFTP, `connect` for new-tab payloads. Empty
    /// or unknown names fall back to `terminal` when rendered.
    pub icon_name: String,
    /// Host-projected connection badge (`connected` / `disconnected` / `failed`
    /// / empty). Disconnected local-shell fallback tabs show `disconnected`.
    pub connection_badge: String,
    /// Host: the remote connection dropped and this tab fell back to a local
    /// shell. The tab strip shows a disconnected badge plus a local-shell tag.
    pub local_shell_fallback: bool,
}

impl TabItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>, mode: TabMode) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            mode,
            ai_origin: false,
            connected: false,
            sync_role_text: String::new(),
            icon_name: "terminal".to_owned(),
            connection_badge: String::new(),
            local_shell_fallback: false,
        }
    }
}

/// One quick-connect recent/saved row (wire: `QuickConnectRow`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickConnectRow {
    /// `recent` (history) or `saved` (recently used saved sessions).
    pub kind: String,
    pub title: String,
    pub target: String,
    pub last_used: String,
}

/// One option of a quick-connect `choice` field (wire: `QuickConnectOptionData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickConnectOption {
    pub id: String,
    pub label: String,
}

/// One Host-projected quick-connect form field (wire: `QuickConnectFieldData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickConnectField {
    pub id: String,
    pub label: String,
    pub value: String,
    /// `"text"` (single-line input) or `"choice"` (`options` present).
    pub kind: String,
    pub placeholder: String,
    pub options: Vec<QuickConnectOption>,
}

impl QuickConnectField {
    /// Single-line editable text field.
    pub fn is_text(&self) -> bool {
        self.kind == "text"
    }

    /// Enumerated choice field (`options` contains the selectable entries).
    pub fn is_choice(&self) -> bool {
        self.kind == "choice"
    }
}

/// Keyboard focus stop of the Quick Connect layer (view-local).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickConnectFocus {
    /// One protocol tab (`"ssh"` / `"telnet"` / `"serial"`).
    Protocol(String),
    /// One Host-projected form field by id.
    Field(String),
    /// Serial-only refresh-ports button.
    RefreshSerialPorts,
    /// Primary "Connect" button (`submit_quick_connect_form`).
    Submit,
    /// Secondary "Save as Session" button (`save_quick_connect_as_session`).
    SaveAsSession,
    /// Close/collapse the overlay (`dismiss_quick_connect`).
    Dismiss,
}

/// Pending optimistic echo guard for one Quick Connect `text` field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickConnectPendingField {
    /// Latest locally sent text for this field. A matching Host echo confirms
    /// and clears the pending entry.
    pub value: String,
    /// Earlier values sent for the same field that are still in flight. A Host
    /// projection repeating one of them is an older echo: the local optimistic
    /// text is kept until the latest value / a Host-authored value arrives.
    pub stale: Vec<String>,
    /// Consecutive Host projections that still repeat a stale value. A bounded
    /// count makes an ambiguous Host clear/convergence win even when the old
    /// value was itself in the sent history (e.g. clearing a field that started
    /// empty). New local edits reset the count.
    pub unconfirmed_echoes: u8,
}

/// How many consecutive identical stale echoes a pending text field tolerates
/// before the Host value is treated as authoritative.
const QUICK_CONNECT_STALE_ECHO_LIMIT: u8 = 4;

/// Quick Connect overlay state (wire: flat `quick_connect_*` fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectState {
    pub visible: bool,
    pub input: String,
    pub error: Option<String>,
    pub history_enabled: bool,
    pub rows: Vec<QuickConnectRow>,
    /// View-local optimistic input waiting for the Host projection to confirm
    /// it. Every local keystroke sends `update_quick_connect_input` for a full
    /// prefix; older Host echoes can arrive after a newer keystroke. While this
    /// is `Some(text)`, a Host input equal to `text` confirms and clears it,
    /// while a different Host input is treated as a stale echo and must not
    /// roll the field back. `None` means the Host value is authoritative
    /// (including Host-initiated clears/shorter values). Not a wire field.
    pub pending_input: Option<String>,
    /// Host-projected protocol id: `"ssh"` / `"telnet"` / `"serial"`.
    pub protocol: String,
    /// Host-projected form fields for the current protocol.
    pub fields: Vec<QuickConnectField>,
    /// View-local optimistic echo guards, one per `text` field id. Each entry
    /// remembers the latest local value plus every earlier in-flight value, so
    /// fast multi-field typing preserves local text across stale Host echoes.
    /// A Host value outside that history (normalisation, clear, replacement)
    /// is authoritative and clears the entry; protocol switches, submit,
    /// refresh and Host errors clear all entries. Choice fields never use it.
    pub pending_fields: BTreeMap<String, QuickConnectPendingField>,
    /// View-local keyboard focus in the form. `None` while hidden / before the
    /// first projection; normalized to the first text field when the overlay
    /// opens or the projected fields change.
    pub focus: Option<QuickConnectFocus>,
    /// Caret + selection for the focused `text` field (shared `text_edit` model).
    pub caret: Caret,
}

impl Default for QuickConnectState {
    fn default() -> Self {
        Self {
            visible: false,
            input: String::new(),
            error: None,
            history_enabled: false,
            rows: Vec::new(),
            pending_input: None,
            protocol: "ssh".to_owned(),
            fields: Vec::new(),
            pending_fields: BTreeMap::new(),
            focus: None,
            caret: Caret::default(),
        }
    }
}

impl QuickConnectState {
    /// Drop every pending text-field echo guard. Host errors, protocol
    /// switches, submit/save/refresh and closing the layer call this.
    pub fn clear_pending_fields(&mut self) {
        self.pending_fields.clear();
    }

    /// Whether any text-field edit is waiting for its Host confirmation.
    pub fn has_pending_fields(&self) -> bool {
        !self.pending_fields.is_empty()
    }

    /// Canonical protocol id; unknown/empty values fall back to SSH.
    pub fn protocol_id(&self) -> &str {
        match self.protocol.as_str() {
            "telnet" | "serial" | "ssh" => self.protocol.as_str(),
            _ => "ssh",
        }
    }

    /// Field by id.
    pub fn field(&self, id: &str) -> Option<&QuickConnectField> {
        self.fields.iter().find(|field| field.id == id)
    }

    /// Field by id (mutable).
    pub fn field_mut(&mut self, id: &str) -> Option<&mut QuickConnectField> {
        self.fields.iter_mut().find(|field| field.id == id)
    }

    /// Focused form field, if the focus stop is a field.
    pub fn focused_field(&self) -> Option<&QuickConnectField> {
        match self.focus.as_ref()? {
            QuickConnectFocus::Field(id) => self.field(id),
            _ => None,
        }
    }

    /// Focused `text` field (the only surface that owns text editing / IME).
    pub fn focused_text_field(&self) -> Option<&QuickConnectField> {
        self.focused_field().filter(|field| field.is_text())
    }

    /// Ordered keyboard stops for the current projection: protocol tabs,
    /// fields, serial refresh, Connect, Save as Session, Close.
    pub fn focus_stops(&self) -> Vec<QuickConnectFocus> {
        let mut stops = vec![
            QuickConnectFocus::Protocol("ssh".to_owned()),
            QuickConnectFocus::Protocol("telnet".to_owned()),
            QuickConnectFocus::Protocol("serial".to_owned()),
        ];
        stops.extend(
            self.fields
                .iter()
                .map(|field| QuickConnectFocus::Field(field.id.clone())),
        );
        if self.protocol_id() == "serial" {
            stops.push(QuickConnectFocus::RefreshSerialPorts);
        }
        stops.extend([
            QuickConnectFocus::Submit,
            QuickConnectFocus::SaveAsSession,
            QuickConnectFocus::Dismiss,
        ]);
        stops
    }

    /// Clamp the shared caret to the focused text field (or reset it when the
    /// focus is not a text field).
    pub fn clamp_caret(&mut self) {
        match self.focused_text_field() {
            Some(field) => {
                let value = field.value.clone();
                self.caret.clamp(&value);
            }
            None => self.caret = Caret::default(),
        }
    }

    /// Put the caret at the end of the focused text field; reset otherwise.
    pub fn reset_caret_for_focus(&mut self) {
        self.caret = self
            .focused_text_field()
            .map(|field| Caret::end_of(&field.value))
            .unwrap_or_default();
    }

    /// Normalize view-local focus after the Host projection/render change:
    /// keep an existing valid stop, else focus the first text field, else the
    /// first field, else the current protocol tab.
    pub fn normalize_focus(&mut self) {
        let stops = self.focus_stops();
        let valid = self
            .focus
            .as_ref()
            .is_some_and(|focus| stops.contains(focus));
        if !valid {
            self.focus = self
                .fields
                .iter()
                .find(|field| field.is_text())
                .or_else(|| self.fields.first())
                .map(|field| QuickConnectFocus::Field(field.id.clone()))
                .or_else(|| Some(QuickConnectFocus::Protocol(self.protocol_id().to_owned())));
        }
        self.clamp_caret();
    }

    /// Move focus by one stop (Tab / Shift+Tab), wrapping.
    pub fn focus_step(&mut self, forward: bool) {
        let stops = self.focus_stops();
        if stops.is_empty() {
            return;
        }
        let current = self
            .focus
            .as_ref()
            .and_then(|focus| stops.iter().position(|stop| stop == focus));
        let len = stops.len() as isize;
        let next = match current {
            Some(position) => {
                (position as isize + if forward { 1 } else { -1 }).rem_euclid(len) as usize
            }
            None if forward => 0,
            None => stops.len() - 1,
        };
        self.focus = Some(stops[next].clone());
        self.reset_caret_for_focus();
    }

    /// Focus one stop directly (mouse click or programmatic focus).
    pub fn focus_stop(&mut self, focus: QuickConnectFocus) {
        self.focus = Some(focus);
        self.reset_caret_for_focus();
    }

    /// Replace the form with Host data while preserving per-field optimistic
    /// text across stale echoes.
    ///
    /// `force_host` is set when the Host value is authoritative (overlay just
    /// opened/closed, active tab changed, protocol changed, Host error or no
    /// local edit is pending). Otherwise, for each pending text field:
    /// * Host value == latest local value: confirmed, use it and drop the
    ///   pending entry;
    /// * Host value is an earlier in-flight value: stale echo, keep the local
    ///   optimistic text;
    /// * any other Host value (normalisation, clear, replacement): Host wins
    ///   and drops the pending entry.
    pub fn merge_host_fields(
        &mut self,
        protocol: String,
        host_fields: Vec<QuickConnectField>,
        force_host: bool,
    ) {
        let mut pending = std::mem::take(&mut self.pending_fields);
        let previous_fields = std::mem::take(&mut self.fields);
        let mut merged = Vec::with_capacity(host_fields.len());
        for mut field in host_fields {
            if field.is_text() {
                let entry = pending.get(&field.id).cloned();
                if let Some(entry) = entry {
                    if force_host || entry.value == field.value {
                        // Authoritative Host value or a confirmed echo.
                        pending.remove(&field.id);
                    } else if entry.stale.iter().any(|stale| stale == &field.value)
                        && entry.unconfirmed_echoes < QUICK_CONNECT_STALE_ECHO_LIMIT
                    {
                        // Stale echo for an earlier in-flight value: keep the
                        // local optimistic text; the latest echo confirms.
                        if let Some(live) = pending.get_mut(&field.id) {
                            live.unconfirmed_echoes = live.unconfirmed_echoes.saturating_add(1);
                        }
                        if let Some(previous) =
                            previous_fields.iter().find(|old| old.id == field.id)
                        {
                            field.value = previous.value.clone();
                        } else {
                            field.value = entry.value.clone();
                        }
                    } else {
                        // Host-authored normalisation / clear / replacement.
                        pending.remove(&field.id);
                    }
                }
            }
            merged.push(field);
        }
        self.protocol = protocol;
        self.fields = merged;
        // Entries for fields removed from the Host projection are dropped too
        // (protocol switch / field list change).
        pending.retain(|id, _| {
            self.fields
                .iter()
                .any(|field| field.id == *id && field.is_text())
        });
        self.pending_fields = if force_host { BTreeMap::new() } else { pending };
        if self.visible {
            self.normalize_focus();
        } else {
            self.focus = None;
            self.caret = Caret::default();
        }
    }
}

/// Host-projected enablement and current selection of the connection toolbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionToolbarState {
    pub disconnect_enabled: bool,
    pub reconnect_enabled: bool,
    pub save_session_enabled: bool,
    pub encoding_enabled: bool,
    /// Selected character encoding id; the Host always reports a valid id and
    /// falls back to `"utf-8"` when there is no active remote terminal.
    pub encoding_id: String,
}

impl Default for ConnectionToolbarState {
    fn default() -> Self {
        Self {
            disconnect_enabled: false,
            reconnect_enabled: false,
            save_session_enabled: false,
            encoding_enabled: false,
            encoding_id: "utf-8".to_owned(),
        }
    }
}

/// Host-projected serial advanced strip (only the focused tab's *connected*
/// serial terminal; a local shell fallback, SSH/Telnet or SFTP projects
/// `visible == false` with empty defaults). Every field mirrors a Host
/// `serial_*` projection field; the view never toggles them optimistically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialAdvancedState {
    pub visible: bool,
    pub dtr: bool,
    pub rts: bool,
    pub hex_display: bool,
    /// Host-formatted bounded raw RX/TX log (`RX 48 65` / `TX 0D 0A` lines).
    pub hex_text: String,
    /// Stable newline id: `cr` / `lf` / `crlf` (Host defaults to `cr`).
    pub hex_send_newline_id: String,
    /// Inline Host error from the latest advanced operation; empty when clean.
    pub error_text: String,
}

impl Default for SerialAdvancedState {
    fn default() -> Self {
        Self {
            visible: false,
            dtr: false,
            rts: false,
            hex_display: false,
            hex_text: String::new(),
            hex_send_newline_id: "cr".to_owned(),
            error_text: String::new(),
        }
    }
}

/// The five fixed connection-toolbar actions, in visual order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionToolbarAction {
    NewConnection,
    Disconnect,
    Reconnect,
    SaveSession,
    Encoding,
}

impl ConnectionToolbarAction {
    pub const ALL: [Self; 5] = [
        Self::NewConnection,
        Self::Disconnect,
        Self::Reconnect,
        Self::SaveSession,
        Self::Encoding,
    ];

    /// Stable English msgid / accessible label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::NewConnection => "New Connection",
            Self::Disconnect => "Disconnect",
            Self::Reconnect => "Reconnect",
            Self::SaveSession => "Save as Session",
            Self::Encoding => "Character Encoding",
        }
    }

    /// Embedded SVG asset name (`ui/icons/svg`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::NewConnection => "plus",
            Self::Disconnect => "clear",
            Self::Reconnect => "refresh",
            Self::SaveSession => "session-backup",
            Self::Encoding => "globe",
        }
    }

    /// Host-projected enablement. New Connection is always available; the other
    /// four mirror `connection_toolbar_*_enabled` without local guesses.
    pub fn enabled(self, state: &ShellState) -> bool {
        match self {
            Self::NewConnection => true,
            Self::Disconnect => state.connection_toolbar.disconnect_enabled,
            Self::Reconnect => state.connection_toolbar.reconnect_enabled,
            Self::SaveSession => state.connection_toolbar.save_session_enabled,
            Self::Encoding => state.connection_toolbar.encoding_enabled,
        }
    }

    /// Short reason shown in the tooltip / accessible description when disabled.
    pub fn disabled_reason(self, state: &ShellState) -> &'static str {
        match self {
            Self::NewConnection => "",
            Self::Disconnect => "No active remote connection to disconnect.",
            Self::Reconnect => "The current connection cannot be reconnected.",
            Self::SaveSession => "Only manual connections can be saved.",
            Self::Encoding => {
                let local_shell = state
                    .active_tab()
                    .is_some_and(|tab| tab.mode == TabMode::New || tab.local_shell_fallback);
                if local_shell {
                    "Local terminals do not use character encoding."
                } else {
                    "Character encoding is unavailable for the current connection."
                }
            }
        }
    }
}

/// Host-driven "close tab(s)?" confirmation (wire: `close_tabs_confirm_*`).
///
/// The Host owns whether the dialog is shown and what it says: `single` /
/// `name_text` for one tab, `count` / `active_count` for a batch, plus the
/// Host-composed consequence lines (`details`) and optional `note_text`. The
/// dialog is not a blocking security prompt: Esc / the scrim / Cancel all take
/// the same `cancel_close_tabs` path, and Enter never confirms it (the Slint
/// `CompactConfirmWindow` has no Enter-to-confirm default).
///
/// `dont_ask_again` is the view-local state of the "Don't ask again" checkbox.
/// The Host projection has no field for the in-dialog checkbox (Slint keeps it
/// on the confirm window, initialised unchecked from the main window's
/// never-set flag). It is preserved across projections while the same confirm
/// stays visible and reset to `false` whenever a new confirm appears.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CloseTabsConfirmState {
    pub visible: bool,
    pub single: bool,
    pub name_text: String,
    pub count: i32,
    pub active_count: i32,
    pub details: Vec<String>,
    pub note_text: String,
    /// View-local "Don't ask again" checkbox; sent as the bool argument of
    /// `confirm_close_tabs_with`.
    pub dont_ask_again: bool,
}

impl CloseTabsConfirmState {
    /// Title copy from `TextFormats.close-tabs-confirm-title` (Slint).
    pub fn title(&self) -> &'static str {
        if self.single {
            "Close Session"
        } else {
            "Close Tabs"
        }
    }

    /// Message copy from `TextFormats.close-tabs-confirm-message` (Slint),
    /// built from the Host's single/name/count/active_count fields:
    ///
    /// * single: ``Close `{name}`? Its active connection will be disconnected.``
    /// * batch: `Close {n} tab(s)  {n} of them has/have an active connection(s)…`
    ///   (two spaces between the sentences, singular/plural chosen by count).
    pub fn message(&self) -> String {
        if self.single {
            format!(
                "Close `{}`? Its active connection will be disconnected.",
                self.name_text
            )
        } else {
            let tabs = if self.count == 1 {
                "Close 1 tab".to_owned()
            } else {
                format!("Close {} tabs", self.count)
            };
            let active = if self.active_count == 1 {
                "1 of them has an active connection and will be disconnected.".to_owned()
            } else {
                format!(
                    "{} of them have active connections and will be disconnected.",
                    self.active_count
                )
            };
            format!("{tabs}  {active}")
        }
    }

    /// Confirm button label (`TextFormats.close-tabs-confirm-label`): `Close`.
    pub fn confirm_label(&self) -> &'static str {
        "Close"
    }

    /// Cancel button label (Slint `CompactConfirmWindow` default `Cancel`).
    pub fn cancel_label(&self) -> &'static str {
        "Cancel"
    }
}

/// One row of the Host's saved-session tree (wire: `SessionTreeRow`).
///
/// The Host sends a **flat array in display order**: collapsed folders emit no
/// children, so the view only indents by `depth` and never builds the tree or
/// fabricates rows itself. `id` is an opaque JSON string (legacy values and
/// generated ids alike) and must never be parsed as a number.
///
/// `kind` is `"folder"` or `"session"`; folder rows carry the visible-session
/// count in `detail`, session rows carry `user@host`, `icon_name` and their
/// saved `session_type` (`ssh` / `telnet` / `serial`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionTreeRow {
    pub kind: String,
    /// Nesting level; `0` is a top-level folder.
    pub depth: i32,
    /// Folder name or session name.
    pub label: String,
    /// Folder: visible-session count as text. Session: `user@host` (or host).
    pub detail: String,
    /// Opaque folder / saved-session id. Never numeric.
    pub id: String,
    /// Whether a folder row is expanded (always `false` for sessions).
    pub expanded: bool,
    /// Whether the Host currently marks this row as selected.
    pub selected: bool,
    /// Slint `Icon` name for session rows; empty for folders. Kept so the
    /// mapping is lossless even though this shell has no icon set yet.
    pub icon_name: String,
    /// Host `SessionTreeRow.session_type`: `ssh` / `telnet` / `serial` for
    /// session rows; empty for folders (and for older projections).
    pub session_type: String,
}

impl SessionTreeRow {
    pub fn is_folder(&self) -> bool {
        self.kind == "folder"
    }

    pub fn is_session(&self) -> bool {
        self.kind == "session"
    }

    /// Clamped indentation depth so malformed negative values cannot move a
    /// row out of the panel.
    pub fn indent_depth(&self) -> usize {
        usize::try_from(self.depth.max(0)).unwrap_or(0)
    }
}

/// One configured tunnel for the active Host session (wire: `TunnelRow`).
///
/// The Host owns the runtime status; this view only mirrors the row and emits
/// `start_tunnel` / `stop_tunnel` when the Host says the action is enabled
/// (`can_start` / `can_stop` come from the real SessionWorker forwarder).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TunnelRow {
    /// Opaque `TunnelConfig.id` string.
    pub id: String,
    /// Host display name (e.g. `Local :8080`).
    pub name_text: String,
    /// `local` / `remote` / `dynamic`.
    pub kind_id: String,
    /// `Local` / `Remote` / `Dynamic`.
    pub kind_text: String,
    /// Host endpoint summary (`listen -> target`).
    pub summary_text: String,
    /// `idle` / `starting` / `active` / `error`.
    pub status_id: String,
    /// Host status text (`Idle`, `Active`, ...).
    pub status_text: String,
    /// Raw technical detail: real bound `host:port` while listening/active, or
    /// the real error text on failure; empty when idle.
    pub detail_text: String,
    pub can_start: bool,
    pub can_stop: bool,
}

impl TunnelRow {
    /// Listening or actively forwarding (`active`), or an in-flight start
    /// (`starting`): the row is owned by the forwarder, not idle.
    pub fn is_active(&self) -> bool {
        matches!(self.status_id.as_str(), "active" | "starting")
    }

    pub fn is_error(&self) -> bool {
        self.status_id == "error"
    }
}

/// Tunnels dock view assembled from the Host's `tunnel_rows` and
/// `tunnels_summary_*` projection fields.
///
/// Empty-state selection mirrors `ui/components/tunnel_panel.slint`: with no
/// rows, `summary_kind_text == "none"` means the active session has no
/// configured tunnels; any other value (`no-active`, absent, unknown) means
/// there is no active session to show tunnels for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TunnelsState {
    /// `no-active` / `none` / `rows` (Host summary kind id).
    pub summary_kind_text: String,
    /// Host summary lines (`tunnels_summary_rows_text`), unused by the flat
    /// row rendering but kept so the view never loses Host data.
    pub summary_rows_text: String,
    pub rows: Vec<TunnelRow>,
}

impl TunnelsState {
    pub fn shows_no_configured_tunnels(&self) -> bool {
        self.rows.is_empty() && self.summary_kind_text == "none"
    }

    pub fn shows_no_active_session(&self) -> bool {
        self.rows.is_empty() && !self.shows_no_configured_tunnels()
    }
}

/// Host app-theme fields mirrored from `AppThemeView`.
///
/// `mode_index`: `0` follow the OS appearance, `1` light, `2` dark. The
/// accent RGB values are already resolved by the Host for the light and dark
/// palettes; the OS dark flag comes from GPUI's `Window::appearance()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppThemeState {
    pub mode_index: i32,
    pub accent_light: [u8; 3],
    pub accent_dark: [u8; 3],
}

impl Default for AppThemeState {
    fn default() -> Self {
        // Same defaults as the Host's built-in "follow system" appearance:
        // Ink & Paper mist blue (light #2e5d80, dark #93b9e0).
        Self {
            mode_index: 0,
            accent_light: [0x2e, 0x5d, 0x80],
            accent_dark: [0x93, 0xb9, 0xe0],
        }
    }
}

impl AppThemeState {
    /// `mode == 2` is explicit dark; `mode == 0` follows the OS flag; any
    /// other value (light 1 / unknown) resolves light, like the Slint Theme.
    pub fn is_dark(&self, system_dark: bool) -> bool {
        self.mode_index == 2 || (self.mode_index == 0 && system_dark)
    }

    /// Accent RGB for the resolved palette.
    pub fn accent_rgb(&self, system_dark: bool) -> [u8; 3] {
        if self.is_dark(system_dark) {
            self.accent_dark
        } else {
            self.accent_light
        }
    }
}

/// Connection state shown by the status bar dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Pending,
    Failed,
}

impl ConnectionState {
    /// Parse the Host's `status_connection_state_text` (case-insensitive).
    pub fn from_wire(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "connected" => ConnectionState::Connected,
            "connecting" => ConnectionState::Connecting,
            "pending" => ConnectionState::Pending,
            "failed" => ConnectionState::Failed,
            _ => ConnectionState::Disconnected,
        }
    }

    /// Short human label.
    pub const fn label(self) -> &'static str {
        match self {
            ConnectionState::Disconnected => "Disconnected",
            ConnectionState::Connecting => "Connecting",
            ConnectionState::Connected => "Connected",
            ConnectionState::Pending => "Pending",
            ConnectionState::Failed => "Failed",
        }
    }

    /// Token name in [`crate::view::Theme`] used for the status dot.
    pub const fn tone(self) -> StatusTone {
        match self {
            ConnectionState::Connected => StatusTone::Success,
            ConnectionState::Connecting | ConnectionState::Pending => StatusTone::Caution,
            ConnectionState::Failed => StatusTone::Critical,
            ConnectionState::Disconnected => StatusTone::Neutral,
        }
    }
}

/// Semantic colour role of the status dot (mapped to theme colours by the view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Success,
    Caution,
    Critical,
    Neutral,
}

/// Status bar data. All text fields are Host-projection text (already
/// localized/formatted by the Host where applicable); the view never invents
/// connection state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusInfo {
    pub connection: ConnectionState,
    /// Connection state line, e.g. `Connected` / `Disconnected`.
    pub connection_text: String,
    /// Target of the focused connection, e.g. `alice@edge-01`.
    pub connection_target: String,
    /// Generic status message from the Host (`status_text`).
    pub status_text: String,
    /// Stable Host status kind (`status_kind`) for sentences that have a
    /// catalog template; empty when the Host keeps only the raw `status_text`.
    pub status_kind: String,
    /// First Host template parameter (`status_param_1`).
    pub status_param_1: String,
    /// Second Host template parameter (`status_param_2`).
    pub status_param_2: String,
    /// Focused terminal selection: number of Unicode characters in the
    /// selected text (Host `terminal_selection_characters`, same count as
    /// `terminal_selection_text().chars().count()`). `0` without a selection.
    pub terminal_selection_characters: i32,
    /// Focused terminal selection: display/grid rows covered by the selection
    /// (Host `terminal_selection_lines`; inclusive, blank rows count). `0`
    /// means no selection and hides the status-bar selection chip.
    pub terminal_selection_lines: i32,
    /// Host-projected terminal data-flow (uplink): true while the focused
    /// terminal of the projected window accepted non-empty input bytes inside
    /// the Host's short activity-hold window. Drives the ↑ ("sending input")
    /// arrow of the status-bar data-flow indicator; false for a non-terminal
    /// active tab (New Tab / Quick Connect / SFTP) or an idle session.
    pub terminal_input_activity: bool,
    /// Host-projected terminal data-flow (downlink): true while the focused
    /// terminal received non-empty output bytes inside the Host's short
    /// activity-hold window. Drives the ↓ ("receiving output") arrow; false
    /// for a non-terminal active tab or an idle session.
    pub terminal_output_activity: bool,
    /// Focused terminal grid size from the Host. `0` means "not reported"
    /// (no focused terminal yet); the view hides the dimensions unless both
    /// values are positive instead of showing an invented `80x24`.
    pub cols: u16,
    pub rows: u16,
    /// Optional Host-reported encoding. Empty means "not reported" and is
    /// hidden by the status bar rather than defaulting to a guessed value.
    pub encoding: String,
    /// Optional trailing backend label, e.g. `native SSH`.
    pub backend: String,
}

impl Default for StatusInfo {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Disconnected,
            connection_text: String::new(),
            connection_target: String::new(),
            status_text: String::new(),
            status_kind: String::new(),
            status_param_1: String::new(),
            status_param_2: String::new(),
            terminal_selection_characters: 0,
            terminal_selection_lines: 0,
            terminal_input_activity: false,
            terminal_output_activity: false,
            cols: 0,
            rows: 0,
            encoding: String::new(),
            backend: String::new(),
        }
    }
}

impl StatusInfo {
    /// Text shown right after the status dot: Host state text, else the state
    /// label. Empty connection target/text is never replaced by fake data.
    pub fn connection_label(&self) -> &str {
        let text = self.connection_text.as_str();
        if text.is_empty() {
            self.connection.label()
        } else {
            text
        }
    }

    /// Primary status bar sentence in the active UI language.
    ///
    /// Covered Host `status_kind`s render through the shared catalog with the
    /// projected parameters; any other kind (or empty kind) keeps the raw
    /// English `status_text` verbatim. This is presentation only: the stored
    /// `status_text` stays the Host string so completion/error detectors keep
    /// comparing the authoritative value.
    #[must_use]
    pub fn display_status_text(&self) -> String {
        crate::view::language::localize_status(
            &self.status_kind,
            &self.status_param_1,
            &self.status_param_2,
            &self.status_text,
        )
    }

    /// Status-bar selection readout while the focused terminal has a
    /// selection: `已选择 N 个字符 · M 行` / `Selected N characters · M lines`.
    /// `None` when the Host reports no selected display rows (no selection,
    /// non-terminal tab, or disconnected session), so no stale count lingers.
    #[must_use]
    pub fn selection_summary_text(&self) -> Option<String> {
        if self.terminal_selection_lines <= 0 {
            return None;
        }
        let characters = usize::try_from(self.terminal_selection_characters.max(0)).unwrap_or(0);
        let lines = usize::try_from(self.terminal_selection_lines).unwrap_or(0);
        Some(crate::view::language::selection_summary_text(
            characters, lines,
        ))
    }
}

/// A menu opened from the titlebar. Only File and View have wired items; the
/// other titlebar menus are rendered disabled by the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuId {
    File,
    View,
}

/// What the workspace area is showing, derived from state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceContent {
    /// No tab at all: show the welcome/empty state.
    NoTabs,
    /// Quick Connect overlay is visible.
    QuickConnect,
    /// Active tab shows a terminal (including a `new` tab whose local shell
    /// runs under the hidden Quick Connect overlay).
    Terminal { tab_id: String },
}

/// Every user intent the main shell can emit.
///
/// `ShellView::dispatch` first applies the view-local part of the action
/// (optimistically for view-only chrome such as dock toggles, focus mode,
/// menus and the Quick Connect overlay) and then hands the action to the
/// registered `on_action` listener. The binary crate maps actions to Host
/// `ui_call`s; see [`ShellAction::suggested_host_call`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellAction {
    // ---- Tabs (Host-owned) ----
    /// Open a tab. Host: `handle_new_tab_default` (opens Quick Connect by
    /// default in product scope).
    NewTab,
    /// Open a real local terminal tab through the Host's local PTY pipeline.
    /// Host: `open_local_terminal` (default platform shell -> `SessionRuntime`).
    /// No Shell-side PTY, no fake terminal rows: the next Host projection
    /// carries the new local tab and terminal frames.
    NewLocalTerminal,
    /// Request closing a tab. Host: `request_close_tab` with the tab id.
    CloseTab {
        tab_id: String,
    },
    /// Activate a tab. Host: `activate_tab` with the tab id.
    SelectTab {
        tab_id: String,
    },
    /// Commit one splitter drag to the Host: `set_split_ratio([split_id,
    /// ratio])` where `ratio = ratio_permille / 1000` (clamped 200..=800).
    /// The binary special-cases this variant because the Host decodes a JSON
    /// float ratio (an integer/string would be rejected); the Host clamps and
    /// owns the resulting layout, the view only sends the request.
    SetSplitRatio {
        split_id: i32,
        ratio_permille: i32,
    },

    // ---- View-local chrome ----
    ToggleSidebar,
    ToggleRightDock,
    ToggleFocusMode,
    /// Toggle one dock panel. Host: `toggle_panel_visible` (except focus mode,
    /// which is shell-local).
    TogglePanel(DockPanel),

    // ---- Quick Connect ----
    OpenQuickConnect,
    CloseQuickConnect,
    ClearQuickConnect,
    /// Switch the Quick Connect protocol tab. Host: `set_quick_connect_protocol`.
    /// No optimistic protocol/field mutation: the Host projection is
    /// authoritative.
    QuickConnectProtocol {
        protocol: String,
    },
    /// Edit one text field (view-local optimistic echo guarded by the Host
    /// projection) or pick a choice option (Host authoritative). Host:
    /// `update_quick_connect_field`.
    QuickConnectField {
        field_id: String,
        value: String,
    },
    /// Serial-only "Refresh ports". Host: `refresh_quick_connect_serial_ports`.
    RefreshQuickConnectSerialPorts,
    /// Primary "Connect" button. Host: `submit_quick_connect_form`.
    QuickConnectFormSubmit,
    /// "Save as Session" button (before connecting). Host:
    /// `save_quick_connect_as_session`.
    QuickConnectSaveSession,
    /// Local-only form focus move (keyboard / pointer); no Host call.
    QuickConnectFocus {
        focus: QuickConnectFocus,
    },
    /// The Quick Connect target text changed (view-local typing). Host:
    /// `update_quick_connect_input`.
    QuickConnectInput {
        text: String,
    },
    /// Submit the current Quick Connect input. Host: `handle_quick_connect`.
    QuickConnectSubmit,
    /// Submit a specific recent/saved target. Host: `handle_quick_connect`.
    QuickConnectSubmitTarget {
        target: String,
    },

    // ---- Close-tabs confirmation (Host-owned dialog state) ----
    /// Confirm closing the pending tab(s). Host:
    /// `confirm_close_tabs_with([dont_ask: bool])` - a **JSON bool** argument,
    /// never the string `"true"`/`"false"` (the binary special-cases this
    /// action; see `suggested_host_call`'s note on the bool placeholder).
    ConfirmCloseTabs {
        dont_ask: bool,
    },
    /// Cancel the pending close and keep the tab(s). Host: `cancel_close_tabs`.
    CancelCloseTabs,
    /// Toggle the view-local "Don't ask again" checkbox of the confirm dialog.
    /// No Host call of its own; its value travels in `ConfirmCloseTabs`.
    SetCloseTabsDontAskAgain {
        value: bool,
    },

    // ---- Saved sessions tree ----
    /// Select a saved session row. Host: `select_saved_session_by_id`.
    SelectSavedSession {
        id: String,
    },
    /// Activate (open/connect) a saved session row. Host:
    /// `activate_saved_session_tree_node`.
    OpenSavedSession {
        id: String,
    },
    /// Expand/collapse a saved folder. Host: `toggle_saved_folder`.
    ToggleFolder {
        id: String,
    },

    // ---- Other dock panels ----
    /// Add a tunnel from the Tunnels panel. Host: `add_tunnel_from_dock_panel`.
    AddTunnel,
    /// Start one configured tunnel. Host: `start_tunnel` with the opaque id.
    StartTunnel {
        id: String,
    },
    /// Stop one configured tunnel. Host: `stop_tunnel` with the opaque id.
    StopTunnel {
        id: String,
    },

    // ---- Main shell menus / context menus (Host-backed or local) ----
    /// File > Save Active Session. Host: `save_active_session`.
    SaveActiveSession,
    /// Connection toolbar > Save as Session. Host:
    /// `save_active_connection_as_session`.
    SaveActiveConnectionAsSession,
    /// Connection toolbar > Character Encoding selection. Host:
    /// `set_active_connection_encoding([id])`.
    SetActiveConnectionEncoding {
        id: String,
    },
    /// Edit > Copy / terminal menu > Copy. The binary maps this to the
    /// existing `HostCommand::CopySelection` (copy + read clipboard text).
    CopyTerminalSelection,
    /// Edit > Paste / terminal menu > Paste. The binary reads the OS
    /// clipboard and sends `paste_text_into_terminal`.
    PasteClipboard,
    /// Paste as bracketed text. Host: `paste_text_into_terminal_bracketed`.
    PasteBracketed,
    /// Select the whole active terminal. Host: `select_all_active_terminal`.
    SelectAllTerminal,
    /// Clear the active terminal. Host: `clear_active_terminal`.
    ClearTerminal,
    /// Clear the active terminal scrollback. Host:
    /// `clear_active_terminal_scrollback`.
    ClearScrollback,
    /// Session > Disconnect. Host: `disconnect_active_session`.
    DisconnectActiveSession,
    /// Session > Reconnect. Host: `reconnect_active_session`.
    ReconnectActiveSession,
    /// Session > Connect: open the currently selected saved session. Host:
    /// `open_selected_saved_session`.
    OpenSelectedSavedSession,
    /// Duplicate one tab. Host: `duplicate_tab` with the opaque tab id.
    DuplicateActiveTab {
        tab_id: String,
    },
    /// Tab context menu > Rename...: open the local tab-title text prompt
    /// (seeded with the tab's current title). Submitting sends Host
    /// `rename_tab([tab_id, title])`; the title is never changed optimistically
    /// and only follows the next Host projection. Purely view-local until the
    /// prompt is submitted.
    RenameTabPrompt {
        id: String,
        name: String,
    },
    /// Tab context menu > Reconnect. Host: `reconnect_tab_session`.
    ReconnectTab {
        tab_id: String,
    },
    /// Tab context menu > Disconnect. Host: `disconnect_tab_session`.
    DisconnectTab {
        tab_id: String,
    },
    /// Tab context menu > Close Others (scope `others:<id>`).
    CloseOtherTabs {
        tab_id: String,
    },
    /// Tab context menu > Close Tabs to the Left (scope `left:<id>`).
    CloseLeftTabs {
        tab_id: String,
    },
    /// Tab context menu > Close Tabs to the Right (scope `right:<id>`).
    CloseRightTabs {
        tab_id: String,
    },
    /// Tab context menu > Close All Tabs (scope `all`).
    CloseAllTabs,
    /// Tab context menu > Close Disconnected Tabs (scope `disconnected`).
    CloseDisconnectedTabs,
    /// Sessions toolbar > Refresh. Host: `refresh_saved_sessions`.
    RefreshSavedSessions,
    /// Sessions toolbar > Expand all folders. Host: `expand_all_saved_folders`.
    ExpandAllSavedFolders,
    /// Sessions toolbar > Collapse all folders. Host: `collapse_all_saved_folders`.
    CollapseAllSavedFolders,
    /// Help > About gTerm: local in-shell dialog (no Host call).
    About,
    /// Close the local About dialog.
    CloseAbout,
    /// File > Settings...: open the in-shell Settings dialog.
    OpenSettings,
    /// File > Sessions... / Session > Sessions Manager...: open the local
    /// in-shell Sessions Manager modal (no Host call; visibility is local
    /// like Find).
    OpenSessionsManager,
    /// Edit/Terminal menu > Find...: open the local in-shell Find dialog.
    OpenFind,
    /// Tools > Keyboard Shortcuts...: open the native modeless Keyboard
    /// Shortcuts tool window (Shell-local, no Host call).
    OpenShortcuts,
    /// Tools > Plugin Manager...: open the native Plugin Manager tool window
    /// (Shell-local, no Host call; management actions use the plugin_* calls).
    OpenPluginsManager,
    /// Terminal context menu > Open Link: open the detected http(s) URL under
    /// the right-click pointer in the system browser. Shell-local (GPUI
    /// `App::open_url`); no Host call. Only present when the context menu was
    /// opened over a visible detected URL.
    OpenTerminalLink {
        url: String,
    },
    /// Tools > Logging...: Host `open_logging_dialog` (projection drives modal).
    OpenLogging,
    /// File > New Session...: open Host Session Editor (`editor_modal_visible`).
    NewSession,
    /// Folder context menu > New Session Here...: Host
    /// `start_new_saved_session_editor_in_folder([folder_id])`.
    NewSessionHere {
        folder_id: String,
    },
    /// Folder context menu > Edit Folder Defaults…: Host
    /// `open_folder_editor([folder_id])`. The Host owns the modal projection
    /// (`folder_editor_visible`); nothing is opened optimistically here.
    EditFolderDefaults {
        folder_id: String,
    },
    /// Session context menu > Edit...: select the row, then load it into the
    /// Host Session Editor (`load_selected_saved_session_into_editor`).
    EditSavedSession {
        id: String,
    },
    /// Session menu > Edit Session: Host `load_selected_saved_session_into_editor`.
    EditSelectedSavedSession,
    /// Saved Sessions toolbar > New Folder...: open the Host Folder Editor in
    /// new-folder mode at the session tree root
    /// (`open_new_folder_editor([])`). The Host projects `folder_editor_visible`
    /// + `folder_editor_is_new`; nothing is created until Save succeeds.
    NewFolder,
    /// Folder context menu > New Folder Here...: open the Host Folder Editor in
    /// new-folder mode under `parent_id`
    /// (`open_new_folder_editor([parent_id])`).
    NewFolderIn {
        parent_id: String,
        parent_name: String,
    },
    /// Folder context menu > Rename...: open the local rename prompt.
    RenameFolderPrompt {
        id: String,
        name: String,
    },
    /// Saved-session context menu > Rename...: open the local rename prompt.
    RenameSessionPrompt {
        id: String,
        name: String,
    },
    /// Folder context menu > Delete...: open the local destructive confirm.
    DeleteFolderPrompt {
        id: String,
        name: String,
    },
    /// Saved-session context menu > Delete...: open the local destructive confirm.
    DeleteSessionPrompt {
        id: String,
        name: String,
    },
    /// Cancel whichever local text/confirm prompt is open.
    CancelPrompt,
    /// Confirm the pending destructive prompt (delete folder/session).
    ConfirmPrompt,
    /// Saved-session context menu > Duplicate (selects the row, then calls
    /// `duplicate_selected_saved_session`).
    DuplicateSavedSession {
        id: String,
    },
    /// Saved-session context menu > Open in New Tab (selects the row, then
    /// calls `open_selected_saved_session_in_new_tab`).
    OpenSavedInNewTab {
        id: String,
    },
    /// Saved-session context menu > Update from Active Session (selects the
    /// row, then calls `update_selected_saved_session_from_active`).
    UpdateSavedFromActive {
        id: String,
    },
    /// Cancel the local New Folder prompt.
    CancelNewFolder,
    /// Create a folder under the Saved Sessions root. Host:
    /// `create_root_saved_folder([name])`.
    CreateRootFolder {
        name: String,
    },
    // ---- Quick Commands (Host-backed rows + dialogs) ----
    /// Move keyboard focus between the editor fields (view-local only).
    QuickCommandFocusField {
        field: QuickCommandField,
    },
    /// The focused editor field changed locally. Applied to the local echo
    /// draft first, then sent to the Host as `update_quick_command_editor_field`
    /// with the **full** field value (`[field, text]`); the Host remains the
    /// authority and validates on Save.
    QuickCommandEditorInput {
        field: QuickCommandField,
        text: String,
    },
    /// The single-line group-name draft changed locally (add/rename group
    /// dialog). Applied to the local echo first, then sent to the Host as
    /// `update_quick_command_group_editor_field(["name", text])`.
    QuickCommandGroupEditorInput {
        text: String,
    },
    /// Generic Host UI call emitted by the new dialog modules (auth, settings).
    /// The binary builds the JSON argument array from [`HostArg`] and sends the
    /// existing `UiCall`; no Host protocol change.
    HostUiCall {
        method: &'static str,
        args: Vec<HostArg>,
    },
    /// Ask the Host to prepare its sticky tab-context target for `tab_id`
    /// (`prepare_tab_context_menu`). The GPUI menu itself opens immediately
    /// using local tab state; this call keeps Host-side scope/pane bookkeeping
    /// correct before any close/reconnect action is chosen.
    PrepareTabContextMenu {
        tab_id: String,
    },
    /// File > Quit: local application quit (the binary also shuts down the
    /// worker so the Host is released).
    Quit,

    // ---- Window controls (handled by the view on `Window`) ----
    MinimizeWindow,
    ToggleMaximizeWindow,
    CloseWindow,
    ToggleFullScreen,

    // ---- Multi-window (task-48 / B2): native OS windows, Host-owned ids ----
    /// File > New Window: the binary asks the Host to allocate/register a new
    /// window (`allocate_window`) and opens a native GPUI window for the
    /// returned Host window id. No Host state is fabricated locally.
    NewWindow,
    /// Tab context menu > Move to New Window. The binary sends the Host
    /// `move_tab_to_new_window([tab_id])` and opens the OS window for the
    /// returned `window_id`.
    MoveTabToNewWindow {
        tab_id: String,
    },
    /// Tab context menu > Move to Main Window. The binary asks the Host for
    /// `main_window_id` and sends `move_tab_to_window([tab_id, main_id])`.
    MoveTabToMainWindow {
        tab_id: String,
    },
    /// Window-close confirmation (non-last window, Host-driven
    /// `close_window_confirm_visible`): the binary supplies the dispatching
    /// window's Host id and sends `confirm_close_window([id, dont_ask])`.
    ConfirmCloseWindow {
        dont_ask: bool,
    },
    /// Window-close confirmation: cancel (`cancel_close_window([id])`).
    CancelCloseWindow,
    /// Last-window quit confirmation (Shell-local; Host `request_close_window`
    /// answered `confirm_quit`): confirm closes the Host window's tabs via
    /// `confirm_close_window([id, false])` and then quits the application.
    ConfirmQuitWindow,
    /// Last-window quit confirmation: cancel (keeps the window open).
    CancelQuitWindow,
    /// Non-last-window close confirmation "Don't ask again" checkbox: local
    /// transient state only. The value is carried by
    /// `ConfirmCloseWindow { dont_ask }` -> `confirm_close_window([id, bool])`;
    /// the Host persists `confirm_close_session = false` when it is true.
    SetCloseWindowDontAsk {
        value: bool,
    },
}

/// One JSON argument for [`ShellAction::HostUiCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostArg {
    Str(String),
    Bool(bool),
    Int(i64),
    /// A list of strings (e.g. OS-dropped local file paths) sent as a JSON
    /// array of strings.
    StrList(Vec<String>),
}

/// A suggested Host `ui_call` for an action: method name + string arguments.
///
/// The Host remains the source of truth; this is a convenience mapping for the
/// binary's bridge, derived from the existing `runtime_dispatch` method table.
/// Actions that are purely shell-local return `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCall {
    pub method: &'static str,
    pub args: Vec<String>,
}

impl ShellAction {
    /// Map this action to the existing Host UI-call method, when one exists.
    pub fn suggested_host_call(&self) -> Option<HostCall> {
        let call = |method: &'static str, args: Vec<String>| HostCall { method, args };
        match self {
            ShellAction::NewTab => Some(call("handle_new_tab_default", vec![])),
            ShellAction::NewLocalTerminal => Some(call("open_local_terminal", vec![])),
            ShellAction::CloseTab { tab_id } => {
                Some(call("request_close_tab", vec![tab_id.clone()]))
            }
            ShellAction::SelectTab { tab_id } => Some(call("activate_tab", vec![tab_id.clone()])),
            ShellAction::TogglePanel(panel) => Some(call(
                "toggle_panel_visible",
                vec![panel.host_id().to_owned()],
            )),
            ShellAction::OpenQuickConnect => Some(call("open_quick_connect", vec![])),
            ShellAction::CloseQuickConnect => Some(call("dismiss_quick_connect", vec![])),
            ShellAction::ClearQuickConnect => {
                Some(call("update_quick_connect_input", vec![String::new()]))
            }
            ShellAction::QuickConnectInput { text } => {
                Some(call("update_quick_connect_input", vec![text.clone()]))
            }
            ShellAction::QuickConnectSubmit => None,
            ShellAction::QuickConnectSubmitTarget { target } => {
                Some(call("handle_quick_connect", vec![target.clone()]))
            }
            ShellAction::QuickConnectProtocol { protocol } => {
                Some(call("set_quick_connect_protocol", vec![protocol.clone()]))
            }
            ShellAction::QuickConnectField { field_id, value } => Some(call(
                "update_quick_connect_field",
                vec![field_id.clone(), value.clone()],
            )),
            ShellAction::RefreshQuickConnectSerialPorts => {
                Some(call("refresh_quick_connect_serial_ports", vec![]))
            }
            ShellAction::QuickConnectFormSubmit => Some(call("submit_quick_connect_form", vec![])),
            ShellAction::QuickConnectSaveSession => {
                Some(call("save_quick_connect_as_session", vec![]))
            }
            ShellAction::QuickConnectFocus { .. } => None,
            // Bool argument: `HostCall` only carries strings, so this is the
            // method + a string placeholder. The binary (`main.rs::
            // host_call_for_action`) MUST special-case `ConfirmCloseTabs` and
            // send `Value::Array([Value::Bool(dont_ask)])`; sending the
            // placeholder string `"false"` would make the Host's `arg_bool`
            // reject the call. Covered by a main.rs unit test.
            ShellAction::ConfirmCloseTabs { dont_ask } => {
                Some(call("confirm_close_tabs_with", vec![dont_ask.to_string()]))
            }
            ShellAction::CancelCloseTabs => Some(call("cancel_close_tabs", vec![])),
            ShellAction::SetCloseTabsDontAskAgain { .. } => None,
            ShellAction::SelectSavedSession { id } => {
                Some(call("select_saved_session_by_id", vec![id.clone()]))
            }
            ShellAction::OpenSavedSession { id } => {
                Some(call("activate_saved_session_tree_node", vec![id.clone()]))
            }
            ShellAction::ToggleFolder { id } => Some(call("toggle_saved_folder", vec![id.clone()])),
            ShellAction::AddTunnel => Some(call("add_tunnel_from_dock_panel", vec![])),
            ShellAction::StartTunnel { id } => Some(call("start_tunnel", vec![id.clone()])),
            ShellAction::StopTunnel { id } => Some(call("stop_tunnel", vec![id.clone()])),
            ShellAction::SaveActiveSession => Some(call("save_active_session", vec![])),
            ShellAction::SaveActiveConnectionAsSession => {
                Some(call("save_active_connection_as_session", vec![]))
            }
            ShellAction::SetActiveConnectionEncoding { id } => {
                Some(call("set_active_connection_encoding", vec![id.clone()]))
            }
            ShellAction::SelectAllTerminal => Some(call("select_all_active_terminal", vec![])),
            ShellAction::ClearTerminal => Some(call("clear_active_terminal", vec![])),
            ShellAction::ClearScrollback => Some(call("clear_active_terminal_scrollback", vec![])),
            ShellAction::PasteBracketed => {
                // The text argument is supplied by the binary after reading
                // the OS clipboard (see `main.rs`); this placeholder documents
                // the Host method and is never sent directly.
                Some(call(
                    "paste_text_into_terminal_bracketed",
                    vec![String::new()],
                ))
            }
            ShellAction::DisconnectActiveSession => Some(call("disconnect_active_session", vec![])),
            ShellAction::ReconnectActiveSession => Some(call("reconnect_active_session", vec![])),
            ShellAction::OpenSelectedSavedSession => {
                Some(call("open_selected_saved_session", vec![]))
            }
            ShellAction::DuplicateActiveTab { tab_id } => {
                Some(call("duplicate_tab", vec![tab_id.clone()]))
            }
            ShellAction::ReconnectTab { tab_id } => {
                Some(call("reconnect_tab_session", vec![tab_id.clone()]))
            }
            ShellAction::DisconnectTab { tab_id } => {
                Some(call("disconnect_tab_session", vec![tab_id.clone()]))
            }
            ShellAction::CloseOtherTabs { tab_id } => {
                Some(call("request_close_tabs", vec![format!("others:{tab_id}")]))
            }
            ShellAction::CloseLeftTabs { tab_id } => {
                Some(call("request_close_tabs", vec![format!("left:{tab_id}")]))
            }
            ShellAction::CloseRightTabs { tab_id } => {
                Some(call("request_close_tabs", vec![format!("right:{tab_id}")]))
            }
            ShellAction::CloseAllTabs => Some(call("request_close_tabs", vec!["all".to_owned()])),
            ShellAction::CloseDisconnectedTabs => {
                Some(call("request_close_tabs", vec!["disconnected".to_owned()]))
            }
            ShellAction::RefreshSavedSessions => Some(call("refresh_saved_sessions", vec![])),
            ShellAction::ExpandAllSavedFolders => Some(call("expand_all_saved_folders", vec![])),
            ShellAction::CollapseAllSavedFolders => {
                Some(call("collapse_all_saved_folders", vec![]))
            }
            ShellAction::PrepareTabContextMenu { tab_id } => {
                Some(call("prepare_tab_context_menu", vec![tab_id.clone()]))
            }
            ShellAction::CreateRootFolder { name } => {
                Some(call("create_root_saved_folder", vec![name.clone()]))
            }
            ShellAction::QuickCommandEditorInput { field, text } => Some(call(
                "update_quick_command_editor_field",
                vec![field.id().to_owned(), text.clone()],
            )),
            ShellAction::QuickCommandGroupEditorInput { text } => Some(call(
                "update_quick_command_group_editor_field",
                vec!["name".to_owned(), text.clone()],
            )),
            ShellAction::NewSession => Some(call("start_new_saved_session_editor", vec![])),
            ShellAction::OpenLogging => Some(call("open_logging_dialog", vec![])),
            ShellAction::NewSessionHere { folder_id } => Some(call(
                "start_new_saved_session_editor_in_folder",
                vec![folder_id.clone()],
            )),
            ShellAction::EditFolderDefaults { folder_id } => {
                Some(call("open_folder_editor", vec![folder_id.clone()]))
            }
            ShellAction::NewFolder => Some(call("open_new_folder_editor", vec![])),
            ShellAction::NewFolderIn {
                parent_id,
                parent_name,
            } => {
                // `parent_name` is menu metadata only; the Host resolves the
                // parent by id when it opens the Folder Editor.
                let _ = parent_name;
                Some(call("open_new_folder_editor", vec![parent_id.clone()]))
            }
            ShellAction::EditSelectedSavedSession => {
                Some(call("load_selected_saved_session_into_editor", vec![]))
            }
            ShellAction::ToggleSidebar
            | ShellAction::QuickCommandFocusField { .. }
            | ShellAction::ToggleRightDock
            | ShellAction::ToggleFocusMode
            | ShellAction::CopyTerminalSelection
            | ShellAction::PasteClipboard
            | ShellAction::About
            | ShellAction::CloseAbout
            | ShellAction::OpenSettings
            | ShellAction::OpenSessionsManager
            | ShellAction::OpenFind
            | ShellAction::OpenShortcuts
            | ShellAction::OpenPluginsManager
            | ShellAction::OpenTerminalLink { .. }
            | ShellAction::CancelNewFolder
            | ShellAction::EditSavedSession { .. }
            | ShellAction::RenameFolderPrompt { .. }
            | ShellAction::RenameSessionPrompt { .. }
            | ShellAction::RenameTabPrompt { .. }
            | ShellAction::DeleteFolderPrompt { .. }
            | ShellAction::DeleteSessionPrompt { .. }
            | ShellAction::CancelPrompt
            | ShellAction::ConfirmPrompt
            | ShellAction::DuplicateSavedSession { .. }
            | ShellAction::OpenSavedInNewTab { .. }
            | ShellAction::UpdateSavedFromActive { .. }
            | ShellAction::HostUiCall { .. }
            | ShellAction::Quit
            | ShellAction::MinimizeWindow
            | ShellAction::ToggleMaximizeWindow
            | ShellAction::CloseWindow
            | ShellAction::SetSplitRatio { .. }
            | ShellAction::ToggleFullScreen
            | ShellAction::NewWindow
            | ShellAction::MoveTabToNewWindow { .. }
            | ShellAction::MoveTabToMainWindow { .. }
            | ShellAction::ConfirmCloseWindow { .. }
            | ShellAction::CancelCloseWindow
            | ShellAction::ConfirmQuitWindow
            | ShellAction::CancelQuitWindow
            | ShellAction::SetCloseWindowDontAsk { .. } => None,
        }
    }
}

/// Host-reported enablement / status flags used by the main-shell menus,
/// context menus and status bar. Every field is a mirror of a real Host
/// `AppProjection` field (or a simple OR of two selection flags); nothing here
/// is invented. Mapped in `terminal_frame::state_from_projection`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellFlags {
    pub has_active_session: bool,
    pub active_session_connected: bool,
    pub has_saved_selection: bool,
    pub terminal_has_selection: bool,
    pub terminal_has_scrollback: bool,
    pub terminal_has_screen_content: bool,
    pub active_tab_can_switch_to_sftp: bool,
    pub close_window_confirm_visible: bool,
    pub close_window_confirm_active_count: i32,
    pub session_search_text: String,
    pub saved_session_selection_id_text: String,
    // Tab-context-menu enablement (Host `tab_menu_*`; computed for the
    // right-clicked tab by `prepare_tab_context_menu`).
    pub tab_menu_close_others_enabled: bool,
    pub tab_menu_close_left_enabled: bool,
    pub tab_menu_close_right_enabled: bool,
    pub tab_menu_close_all_enabled: bool,
    pub tab_menu_close_disconnected_enabled: bool,
    pub tab_menu_reconnect_enabled: bool,
    pub tab_menu_disconnect_enabled: bool,
    pub tab_menu_move_to_new_window_enabled: bool,
    pub tab_menu_move_to_main_window_enabled: bool,
    pub tab_menu_mode_text: String,
    pub tab_menu_switch_mode_enabled: bool,
    pub tab_menu_split_enabled: bool,
    pub tab_menu_close_pane_enabled: bool,
    pub tab_menu_receive_key_input_enabled: bool,
    pub tab_menu_receives_key_input_checked: bool,
    pub tab_menu_receive_key_input_reason_text: String,
    // Status-bar chips.
    pub input_sync_active: bool,
    pub input_sync_mode_text: String,
    pub input_sync_target_count: i32,
    pub logging_active: bool,
    pub logging_file_name_text: String,
    pub terminal_logging_start_enabled: bool,
    pub terminal_logging_stop_enabled: bool,
    // Window close / quit confirmation data (not all surfaced in UI yet).
    pub quit_confirm_details: Vec<String>,
    pub quit_confirm_note_text: String,
    pub app_version_text: String,
}

/// Top-level state rendered by the main shell.
///
/// `Default` is an empty, disconnected shell (no tabs, default dock layout).
/// Real data comes only from the Host projection (`state_from_projection` in
/// `terminal_frame.rs` / the binary bridge). The view never fabricates tabs,
/// sessions, tunnels, Quick Connect rows or terminal dimensions.
///
/// `session_tree` is fed verbatim from the wire's flat `session_tree_rows`
/// (order, `depth`, string ids and `expanded`/`selected` flags unchanged).
/// When the Host reports no rows the Sessions dock shows an explicit empty
/// state; tests build their own fixture inside `#[cfg(test)]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShellState {
    /// Host-projected window title. The MVP keeps the native OS titlebar, so
    /// the binary sets `TitlebarOptions` from this; the view draws no caption.
    pub window_title: String,
    pub tabs: Vec<TabItem>,
    pub active_tab: Option<String>,
    pub docks: DockState,
    /// Host-projected D40 six-slot anchor layout (`layout.stripe_buttons[]`):
    /// which slot each panel is pinned to and whether it is active. Empty
    /// means the Host has not reported a layout yet; the view then falls back
    /// to the fixed [`DockPanel::slot`] mapping.
    pub panel_slots: Vec<PanelSlot>,
    /// Left rail toggle ("hide-sidebar" in the prototype). Default shown.
    pub sidebar_visible: bool,
    /// Right dock toggle (`show-right` in the prototype). Default shown.
    pub right_dock_visible: bool,
    /// Focus mode collapses the side stripes and every dock; the underlying
    /// visibility flags are preserved and restored when focus mode ends.
    pub focus_mode: bool,
    pub quick_connect: QuickConnectState,
    /// Host-projected connection-toolbar enablement + selected encoding.
    pub connection_toolbar: ConnectionToolbarState,
    /// Host-projected serial advanced strip (DTR / RTS / BREAK / HEX log and
    /// HEX send). Hidden unless the focused tab is a connected serial terminal.
    pub serial_advanced: SerialAdvancedState,
    /// Host-driven close-tab(s) confirmation modal (`close_tabs_confirm_*`).
    /// `visible == false` means no dialog; the Host projection is authoritative.
    pub close_tabs_confirm: CloseTabsConfirmState,
    /// Flat saved-session tree from the Host projection (`session_tree_rows`),
    /// in display order. Empty means "the Host reported no rows": the Sessions
    /// dock then shows an explicit empty state instead of demo rows.
    pub session_tree: Vec<SessionTreeRow>,
    /// Live tunnels for the active session from Host `tunnel_rows` /
    /// `tunnels_summary_*`. Empty means "the Host reported no rows"; the
    /// Tunnels dock shows the Host summary-kind empty state.
    pub tunnels: TunnelsState,
    /// Host app theme mode / resolved accent, applied to the shell chrome only
    /// (terminal cells keep the Host snapshot palette).
    pub app_theme: AppThemeState,
    /// Host-reported enablement / status flags for menus and the status bar.
    pub flags: ShellFlags,
    /// Host-projected auth prompt state (password / host key / master unlock).
    pub auth: AuthView,
    /// Host-projected Settings values for the in-shell Settings dialog.
    pub settings: SettingsView,
    /// Host-projected Session Editor state (new/edit saved session modal).
    pub editor: SessionEditorView,
    /// Host-projected Folder Editor state (per-folder Appearance / Terminal /
    /// Logging defaults modal, `folder_editor_*`). The Host projects its row
    /// slices even while hidden; every render/key/input gate checks
    /// `folder_editor.visible`.
    pub folder_editor: FolderEditorView,
    /// Host-projected Known Hosts manager modal (`host_keys_*`) and its
    /// Add / Import / Export sub-dialogs (`hosts_add_*`, `hosts_import_*`,
    /// `hosts_export_*`). The Host projects the rows even while hidden, so
    /// every render/key/input gate checks `known_hosts.visible`.
    pub known_hosts: KnownHostsView,
    /// Host-projected Proxies manager (`proxies_*`) with its Host-projected
    /// editor and remove confirmation / blocked warning. Rows and drafts are
    /// projected even while hidden; every render/key/input gate checks
    /// `proxies.visible`.
    pub proxies: ProxiesView,
    /// Host-projected Terminal Styles manager (`theme_manager_*`) with its
    /// Host-projected editor draft (`theme_editor_*`) and remove confirmation.
    /// Rows, preview and draft are projected even while hidden; every
    /// render/key/input gate checks `theme_manager.visible`.
    pub theme_manager: ThemeManagerView,
    /// Host-projected Private Keys manager (`private_keys_*`, 24 fields) with
    /// its Host-projected Generate / Import / Export / Deploy sub-dialogs
    /// (`keys_generate_*`, `keys_import_*`, `keys_export_*`, `keys_deploy_*`)
    /// and remove confirmation. All 48 fields and the rows are projected even
    /// while hidden; every render/key/input gate checks
    /// `private_keys.private_keys_modal_visible`.
    pub private_keys: PrivateKeysView,
    /// Host-projected terminal search state (Find dialog).
    pub find: FindView,
    /// Host-projected session logging state/dialog.
    pub logging: LoggingView,
    /// Host-projected SFTP dock workspace: remote rows/crumbs/selection/
    /// session status, the local pane slice, the Ask-policy conflict prompt
    /// and the properties/chmod dialogs (`sftp_*` / `local_*` /
    /// `sftp_conflict_*` / `sftp_properties_*` / `sftp_chmod_*`).
    pub sftp: SftpView,
    /// Host-projected transfer queue for the Transfers dock
    /// (`transfer_rows` + `transfer_*` counts).
    pub transfers: TransfersView,
    /// Host-projected Sessions Manager data: saved-session count and live
    /// per-saved-session status rows (`saved_session_status_rows`).
    pub sessions_manager: SessionsManagerView,
    /// Host-projected N9 Sync Input state: active / mode (`group` / `paused`)
    /// / target count / compatibility source / one-shot notice / menu gates
    /// (`terminal_sync_*`) and per-leaf membership rows.
    pub sync_input: SyncInputView,
    /// Host-backed Quick Commands panel: persisted rows + Host-projected
    /// add/edit dialog and delete confirmation, plus the local typing echo.
    pub quick_commands: QuickCommandsView,
    /// Host-projected split-workspace state (`workspace_split`): active flag,
    /// focused pane, laid-out leaves with their own tab rows, and draggable
    /// splitters. Mapped from the Host projection in `state_from_projection`;
    /// nothing here is locally invented (see `view::split_workspace`).
    pub split: SplitWorkspaceState,
    /// Host-projected: AI currently holds the MCP control lock
    /// (`mcp_controlling`). Drives the status-bar "AI controlling — Exit" chip
    /// and the terminal-workspace control glow.
    pub mcp_controlling: bool,
    /// Host-projected: id of the controlled tab (`mcp_controlling_tab_id`),
    /// even while it is not the active tab. Empty when no AI control is active.
    pub mcp_controlling_tab_id: String,
    /// Host-projected: an MCP `request_control` is waiting for the user
    /// (`mcp_consent_visible`). Drives the modal consent dialog; the Host is
    /// authoritative and keeps this true until the dialog is resolved.
    pub mcp_consent_visible: bool,
    /// Host-projected: display name of the agent currently controlling the
    /// projected window's active tab (`mcp_controlling_agent_name`). Empty when
    /// none.
    pub mcp_controlling_agent_name: String,
    /// Host-projected: icon id of the controlling agent
    /// (`mcp_controlling_agent_icon`). Empty when none.
    pub mcp_controlling_agent_icon: String,
    /// Host-projected: display name of the agent waiting for consent
    /// (`mcp_consent_agent_name`). Empty when none.
    pub mcp_consent_agent_name: String,
    /// Host-projected: icon id of the agent waiting for consent
    /// (`mcp_consent_agent_icon`). Empty when none.
    pub mcp_consent_agent_icon: String,
    /// Host-projected: title of the target the pending consent would affect
    /// (`mcp_consent_target_title`). Empty when none.
    pub mcp_consent_target_title: String,
    /// Host-projected: detail line for the pending consent target
    /// (`mcp_consent_target_detail`). Empty when none.
    pub mcp_consent_target_detail: String,
    /// Host-projected: pending consent kind (`control` / `create` /
    /// `duplicate`), or empty when no consent is pending.
    pub mcp_consent_kind: String,
    /// Host-projected: same-conversation lifetime of an MCP control grant, in
    /// minutes (`mcp_control_grant_minutes`).
    pub mcp_control_grant_minutes: u32,
    /// Host-projected: seconds before an unanswered MCP consent prompt
    /// auto-resolves (`mcp_consent_timeout_secs`).
    pub mcp_consent_timeout_secs: u32,
    /// Host-projected: whether an unanswered MCP consent prompt allows
    /// (`true`) or denies (`false`) the pending request.
    pub mcp_consent_timeout_allow: bool,
    /// Host-projected plugin slice (`plugin_ui`): installed plugin cards, the
    /// active plugin prompt and open plugin panes. Pure projection; the view
    /// never invents plugin rows or patches this optimistically.
    pub plugin_ui: yshell_plugin_wire::PluginUiProjection,
    pub status: StatusInfo,
    /// Host-projected terminal middle-click action index
    /// (`settings_terminal_middle_click_index`): `0` paste, `1` do nothing.
    /// Mirrors the Settings → Terminal dropdown; mapped in
    /// `state_from_projection` and read by the terminal surface pointer
    /// handler (`middle_click_action`).
    pub terminal_middle_click_index: i32,
    /// Host-projected terminal right-click action index
    /// (`settings_terminal_right_click_index`): `0` context menu, `1` paste,
    /// `2` do nothing. Read by the terminal surface pointer handler
    /// (`right_click_action`).
    pub terminal_right_click_index: i32,
    /// Host-projected focused-terminal scroll offset from the live bottom
    /// (`terminal_scroll_offset`; `0` = live view). With
    /// [`Self::terminal_scrollback_lines`] and the viewport rows in
    /// [`StatusInfo::rows`] this positions the overlay scrollbar thumb.
    pub terminal_scroll_offset: u64,
    /// Host-projected total addressable lines of the focused terminal
    /// (`terminal_scrollback_lines` = scrollback + viewport rows; `0` without
    /// a focused terminal). A scrollbar is shown only when this exceeds the
    /// viewport rows.
    pub terminal_scrollback_lines: i32,
    /// Left dock width in px (from Host layout; default [`metrics::SIDEBAR_W`]).
    pub left_dock_width: f32,
    /// Right dock width in px (from Host layout; default [`metrics::RIGHT_DOCK_W`]).
    pub right_dock_width: f32,
    /// Bottom dock height in px (from Host layout; default [`metrics::BOTTOM_DOCK_H`]).
    pub bottom_dock_height: f32,
    /// Left column vertical split ratio: LeftTop share (0.20..0.80) from the
    /// Host `layout.left_split_ratio`.
    pub left_split_ratio: f32,
    /// Right column vertical split ratio: RightTop share (0.20..0.80).
    pub right_split_ratio: f32,
    /// Bottom row horizontal split ratio: BottomLeft share (0.20..0.80).
    pub bottom_split_ratio: f32,
    /// Host-computed effective left dock width (0 when the Host collapses the
    /// side). Used only to map the bottom split drag pointer to the Host's
    /// content-area coordinates.
    pub left_effective_width: f32,
    /// Host-computed effective right dock width (0 when collapsed).
    pub right_effective_width: f32,
    /// Effective keyboard shortcut table (built-in Xshell 8 defaults + Host
    /// `keymap_overrides`). `docs/design/shortcuts.md`.
    pub keymap: crate::view::shortcuts::ResolvedKeymap,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            window_title: "gTerm".to_owned(),
            tabs: Vec::new(),
            active_tab: None,
            docks: DockState::default(),
            panel_slots: Vec::new(),
            sidebar_visible: true,
            right_dock_visible: true,
            focus_mode: false,
            quick_connect: QuickConnectState::default(),
            connection_toolbar: ConnectionToolbarState::default(),
            serial_advanced: SerialAdvancedState::default(),
            close_tabs_confirm: CloseTabsConfirmState::default(),
            session_tree: Vec::new(),
            tunnels: TunnelsState::default(),
            app_theme: AppThemeState::default(),
            flags: ShellFlags::default(),
            auth: AuthView::default(),
            settings: SettingsView::default(),
            editor: SessionEditorView::default(),
            folder_editor: FolderEditorView::default(),
            known_hosts: KnownHostsView::default(),
            proxies: ProxiesView::default(),
            theme_manager: ThemeManagerView::default(),
            private_keys: PrivateKeysView::default(),
            find: FindView::default(),
            logging: LoggingView::default(),
            sftp: SftpView::default(),
            transfers: TransfersView::default(),
            sessions_manager: SessionsManagerView::default(),
            sync_input: SyncInputView::default(),
            quick_commands: QuickCommandsView::default(),
            split: SplitWorkspaceState::default(),
            mcp_controlling: false,
            mcp_controlling_tab_id: String::new(),
            mcp_consent_visible: false,
            mcp_controlling_agent_name: String::new(),
            mcp_controlling_agent_icon: String::new(),
            mcp_consent_agent_name: String::new(),
            mcp_consent_agent_icon: String::new(),
            mcp_consent_target_title: String::new(),
            mcp_consent_target_detail: String::new(),
            mcp_consent_kind: String::new(),
            mcp_control_grant_minutes: 0,
            mcp_consent_timeout_secs: 0,
            mcp_consent_timeout_allow: false,
            plugin_ui: Default::default(),
            status: StatusInfo::default(),
            terminal_middle_click_index: 0,
            terminal_right_click_index: 0,
            terminal_scroll_offset: 0,
            terminal_scrollback_lines: 0,
            left_dock_width: metrics::SIDEBAR_W,
            right_dock_width: metrics::RIGHT_DOCK_W,
            bottom_dock_height: metrics::BOTTOM_DOCK_H,
            left_split_ratio: 0.5,
            right_split_ratio: 0.5,
            keymap: crate::view::shortcuts::ResolvedKeymap::from_overrides(
                &std::collections::BTreeMap::new(),
            ),
            bottom_split_ratio: 0.62,
            left_effective_width: 0.0,
            right_effective_width: 0.0,
        }
    }
}

impl ShellState {
    /// Whether AI control is active for any tab in this window projection,
    /// including when the controlled tab is in the background.
    pub fn mcp_control_active(&self) -> bool {
        self.mcp_controlling || !self.mcp_controlling_tab_id.is_empty()
    }

    /// Active tab resolved by id, falling back to the first tab.
    pub fn active_tab(&self) -> Option<&TabItem> {
        if let Some(id) = self.active_tab.as_deref() {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) {
                return Some(tab);
            }
        }
        self.tabs.first()
    }

    /// Resolved visible panels for the current chrome switches.
    pub fn layout(&self) -> DockLayout {
        DockLayout::for_state(self)
    }

    /// Effective D40 anchor slot of `panel`: the Host-reported slot
    /// (`panel_slots`, mapped from `layout.stripe_buttons[]`) when available,
    /// otherwise the legacy fixed [`DockPanel::slot`].
    pub fn panel_slot(&self, panel: DockPanel) -> DockSlot {
        self.panel_slots
            .iter()
            .find(|entry| entry.panel == panel)
            .map_or_else(|| panel.slot(), |entry| entry.slot)
    }

    /// Whether the Host reports `panel` as the active panel of its slot
    /// (`stripe_buttons[].active`). Without Host stripe entries this falls back
    /// to the resolved layout visibility, so default-state behaviour (and
    /// local optimistic toggles) stays unchanged.
    pub fn panel_active(&self, panel: DockPanel) -> bool {
        self.panel_slots
            .iter()
            .find(|entry| entry.panel == panel)
            .map_or_else(|| self.layout().contains(panel), |entry| entry.active)
    }

    /// Whether `panel` renders in any dock region of the resolved layout
    /// (Host six-slot placement when reported, fixed-slot fallback otherwise).
    #[allow(dead_code)] // resolved-layout helper used by tests / future callers
    pub fn panel_visible(&self, panel: DockPanel) -> bool {
        self.layout().contains(panel)
    }

    /// Estimated content width (logical px) available to one dock panel at a
    /// window viewport of `viewport_width` px.
    ///
    /// The view has no per-dock container-query hook in GPUI 0.3.0, so the
    /// SFTP panel chooses its Wide / Compact / Stacked layout from this
    /// estimate. It mirrors the exact widths `ShellView::render` applies:
    /// both tool stripes (36 px each, hidden in focus mode), the left/right
    /// dock columns when they have panels, and an equal share of the bottom
    /// dock row (minus 1 px separators) for the bottom panels. A panel that
    /// renders in a side column gets that column's width. Unknown placements
    /// fall back to the center column width.
    pub fn estimated_panel_width(&self, panel: DockPanel, viewport_width: f32) -> f32 {
        let layout = self.layout();
        let stripes = if self.focus_mode { 0.0 } else { 72.0 };
        // Only panels actually painted by `left_panels()` / `right_panels()`
        // make the view render a side column. The legacy fallback mirrors SFTP
        // into `left_bottom` while it is also a bottom-row panel; that mirror
        // must not reserve a left-column width (the left column is empty then).
        let left_panels = layout.left_panels();
        let right_panels = layout.right_panels();
        let left_w = if !left_panels.is_empty() {
            self.left_dock_width.max(160.0)
        } else {
            0.0
        };
        let right_w = if !right_panels.is_empty() {
            self.right_dock_width.max(180.0)
        } else {
            0.0
        };
        if left_panels.contains(&panel) {
            return left_w;
        }
        if right_panels.contains(&panel) {
            return right_w;
        }
        let center = (viewport_width - stripes - left_w - right_w).max(0.0);
        let bottom = layout.bottom_panels();
        if bottom.contains(&panel) {
            let count = bottom.len() as f32;
            let separators = (count - 1.0).max(0.0);
            return ((center - separators) / count).max(0.0);
        }
        center
    }

    /// True when at least one visible panel sits in the left / right side
    /// dock under the effective slot assignment (bottom-corner slots are part
    /// of the bottom dock row, not the side columns).
    fn any_visible_side_panel(&self, left: bool) -> bool {
        DockPanel::ALL
            .iter()
            .any(|&panel| self.docks.is_visible(panel) && self.panel_slot(panel).is_side_dock(left))
    }

    /// What the workspace area currently shows.
    pub fn workspace_content(&self) -> WorkspaceContent {
        if self.quick_connect.visible {
            return WorkspaceContent::QuickConnect;
        }
        match self.active_tab() {
            None => WorkspaceContent::NoTabs,
            // New-page tabs run a local shell under the Quick Connect layer:
            // with the layer hidden the workspace always shows that terminal.
            Some(tab) => WorkspaceContent::Terminal {
                tab_id: tab.id.clone(),
            },
        }
    }

    /// Focus mode hides both side stripes and all docks, so the tool stripes
    /// only respond when focus mode is off.
    pub fn stripes_visible(&self) -> bool {
        !self.focus_mode
    }

    /// Replace tabs while keeping the active tab valid. Used by the bridge
    /// after decoding a Host projection.
    pub fn set_tabs(&mut self, tabs: Vec<TabItem>, active_tab: Option<String>) {
        self.tabs = tabs;
        self.active_tab = active_tab.filter(|id| self.tabs.iter().any(|tab| &tab.id == id));
        if self.active_tab.is_none() {
            self.active_tab = self.tabs.first().map(|tab| tab.id.clone());
        }
    }

    /// Apply the view-local effects of `action`; returns `true` when the
    /// state changed and the view should re-render.
    ///
    /// Host-owned content (tabs, sessions, connections, quick-connect rows)
    /// is ultimately owned by the Host projection. To keep the UI responsive
    /// until the next projection arrives, `ShellView::dispatch` applies the
    /// view-local / optimistic part of every action here first: dock toggles
    /// and focus mode, tab highlight/close, the Quick Connect overlay and its
    /// typed text. NewTab, submits and opens are never fabricated locally: they
    /// only reach the Host.
    pub fn apply_local(&mut self, action: &ShellAction) -> bool {
        match action {
            ShellAction::NewTab | ShellAction::NewLocalTerminal => false,
            ShellAction::CloseTab { tab_id } => {
                let before = self.tabs.len();
                self.tabs.retain(|tab| &tab.id != tab_id);
                if self.tabs.len() == before {
                    return false;
                }
                if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                    // Prefer the neighbour at the closed index, else the last.
                    let idx = self
                        .tabs
                        .iter()
                        .position(|tab| tab.id.as_str() > tab_id.as_str())
                        .unwrap_or_else(|| self.tabs.len().saturating_sub(1));
                    self.active_tab = self.tabs.get(idx).map(|tab| tab.id.clone());
                }
                true
            }
            ShellAction::SelectTab { tab_id } => {
                if self.tabs.iter().any(|tab| &tab.id == tab_id) {
                    if self.active_tab.as_deref() == Some(tab_id.as_str()) {
                        return false;
                    }
                    self.active_tab = Some(tab_id.clone());
                    true
                } else {
                    false
                }
            }
            ShellAction::ToggleSidebar => {
                if self.focus_mode {
                    return false;
                }
                self.sidebar_visible = !self.sidebar_visible;
                // With no left panel enabled the sidebar would stay an empty
                // strip; restore the default Sessions panel when switching on.
                if self.sidebar_visible && !self.docks.any_left() {
                    self.docks.sessions = true;
                }
                true
            }
            ShellAction::ToggleRightDock => {
                if self.focus_mode {
                    return false;
                }
                // Docks is a pure local show/hide switch for right panels the
                // Host already reports. It never fabricates panels: with no
                // right panel active the view leaves `docks` untouched and
                // `ShellView::dispatch` forwards a Host `toggle_panel_visible`
                // for the default Tunnels panel instead. That keeps the Host
                // authoritative and avoids a transient 74<->102 column resize.
                if self.layout().right_open() {
                    self.right_dock_visible = false;
                    true
                } else if self.docks.any_right() {
                    let changed = !self.right_dock_visible;
                    self.right_dock_visible = true;
                    changed
                } else {
                    // Nothing on the right in the Host projection yet: make
                    // sure the dock flag is on so the Host's answer (Tunnels
                    // becoming visible) is rendered when the projection lands.
                    let changed = !self.right_dock_visible;
                    self.right_dock_visible = true;
                    changed
                }
            }
            ShellAction::ToggleFocusMode => {
                self.focus_mode = !self.focus_mode;
                true
            }
            ShellAction::TogglePanel(panel) => {
                if self.focus_mode {
                    return false;
                }
                let visible = self.docks.toggle(*panel);
                // Effective D40 slot: the Host-reported six-slot anchor when
                // available, otherwise the legacy fixed default slot.
                let slot = self.panel_slot(*panel);
                let host_slots = !self.panel_slots.is_empty();
                if visible {
                    // Showing a panel makes its host stack/dock visible.
                    match slot {
                        DockSlot::LeftTop | DockSlot::LeftBottom => self.sidebar_visible = true,
                        DockSlot::RightTop | DockSlot::RightBottom => {
                            self.right_dock_visible = true;
                        }
                        DockSlot::BottomLeft | DockSlot::BottomRight => {}
                    }
                } else {
                    // Hiding the last panel of a side stack drops its switch
                    // too, so one toggle brings the default panel back instead
                    // of the switch being left on with nothing to render.
                    // Under Host slots the "last panel" check follows the
                    // panels' effective slots; the legacy path keeps its
                    // fixed-panel `any_left` / `any_right` semantics.
                    let left_empty = if host_slots {
                        !self.any_visible_side_panel(true)
                    } else {
                        !self.docks.any_left()
                    };
                    let right_empty = if host_slots {
                        !self.any_visible_side_panel(false)
                    } else {
                        !self.docks.any_right()
                    };
                    match slot {
                        DockSlot::LeftTop | DockSlot::LeftBottom if left_empty => {
                            self.sidebar_visible = false;
                        }
                        DockSlot::RightTop | DockSlot::RightBottom if right_empty => {
                            self.right_dock_visible = false;
                        }
                        _ => {}
                    }
                }
                true
            }
            ShellAction::OpenQuickConnect => {
                let changed = !self.quick_connect.visible;
                self.quick_connect.visible = true;
                self.quick_connect.error = None;
                let had_pending = self.quick_connect.pending_input.take().is_some();
                let had_pending_field = self.quick_connect.has_pending_fields();
                self.quick_connect.clear_pending_fields();
                if !self.quick_connect.fields.is_empty() {
                    self.quick_connect.normalize_focus();
                }
                changed || had_pending || had_pending_field
            }
            ShellAction::CloseQuickConnect => {
                if !self.quick_connect.visible
                    && self.quick_connect.error.is_none()
                    && self.quick_connect.pending_input.is_none()
                    && !self.quick_connect.has_pending_fields()
                    && self.quick_connect.focus.is_none()
                {
                    return false;
                }
                self.quick_connect.visible = false;
                self.quick_connect.error = None;
                self.quick_connect.pending_input = None;
                self.quick_connect.clear_pending_fields();
                self.quick_connect.focus = None;
                self.quick_connect.caret = Caret::default();
                true
            }
            ShellAction::QuickConnectProtocol { .. } => {
                // Protocol switching is Host-owned; the field list, focus and
                // pending echo are reconciled when the projection arrives.
                self.quick_connect.clear_pending_fields();
                false
            }
            ShellAction::QuickConnectField { field_id, value } => {
                let Some(field) = self.quick_connect.field(field_id) else {
                    return false;
                };
                if !field.is_text() {
                    // Choice options wait for the Host projection; no
                    // optimistic selection.
                    return false;
                }
                let previous_value = field.value.clone();
                let already_pending = self
                    .quick_connect
                    .pending_fields
                    .get(field_id)
                    .is_some_and(|pending| pending.value == *value);
                if field.value == *value && already_pending {
                    return false;
                }
                if let Some(field) = self.quick_connect.field_mut(field_id) {
                    field.value = value.clone();
                }
                let entry = self
                    .quick_connect
                    .pending_fields
                    .entry(field_id.clone())
                    .or_insert_with(|| QuickConnectPendingField {
                        value: value.clone(),
                        stale: vec![previous_value.clone()],
                        unconfirmed_echoes: 0,
                    });
                if entry.value != *value {
                    if !entry.stale.contains(&entry.value) {
                        entry.stale.push(entry.value.clone());
                    }
                    // Bound the history so a long fast-typing burst cannot grow
                    // it without limit; the latest in-flight values are kept.
                    if entry.stale.len() > 64 {
                        entry.stale.remove(0);
                    }
                    entry.value = value.clone();
                    entry.unconfirmed_echoes = 0;
                }
                self.quick_connect.clamp_caret();
                true
            }
            ShellAction::QuickConnectFocus { focus } => {
                let stops = self.quick_connect.focus_stops();
                if !stops.contains(focus) || self.quick_connect.focus.as_ref() == Some(focus) {
                    return false;
                }
                self.quick_connect.focus_stop(focus.clone());
                true
            }
            ShellAction::QuickConnectFormSubmit
            | ShellAction::QuickConnectSaveSession
            | ShellAction::RefreshQuickConnectSerialPorts => {
                // Host owns the outcome; drop the local echo guard so the
                // response is accepted verbatim (same as legacy submit).
                self.quick_connect.clear_pending_fields();
                false
            }
            ShellAction::ClearQuickConnect => {
                if self.quick_connect.input.is_empty() && self.quick_connect.error.is_none() {
                    return false;
                }
                self.quick_connect.input.clear();
                self.quick_connect.error = None;
                // Expect the Host echo for the cleared field; stale non-empty
                // echoes that arrive first must not put the text back.
                self.quick_connect.pending_input = Some(String::new());
                true
            }
            ShellAction::QuickConnectInput { text } => {
                if self.quick_connect.input == *text
                    && self.quick_connect.pending_input.as_deref() == Some(text.as_str())
                    && self.quick_connect.error.is_none()
                {
                    return false;
                }
                self.quick_connect.input = text.clone();
                self.quick_connect.pending_input = Some(text.clone());
                self.quick_connect.error = None;
                true
            }
            ShellAction::QuickConnectSubmit => {
                // After submit the Host owns the outcome (success hides the
                // overlay, an invalid target echoes the trimmed input + error).
                // Drop the optimistic pending guard so that response is
                // accepted verbatim; the input itself stays intact until then.
                self.quick_connect.pending_input = None;
                self.quick_connect.clear_pending_fields();
                false
            }
            ShellAction::QuickConnectSubmitTarget { target } => {
                if self.quick_connect.input == *target
                    && self.quick_connect.pending_input.as_deref() == Some(target.as_str())
                    && self.quick_connect.error.is_none()
                {
                    return false;
                }
                self.quick_connect.input = target.clone();
                self.quick_connect.pending_input = Some(target.clone());
                self.quick_connect.error = None;
                true
            }
            // The Host owns the dialog lifecycle: the modal stays visible until
            // the projection after `confirm_close_tabs_with` / `cancel_close_tabs`
            // clears `close_tabs_confirm_visible` (the Slint confirm window also
            // hides only when the Host projection says the confirm is gone).
            ShellAction::ConfirmCloseTabs { .. } | ShellAction::CancelCloseTabs => false,
            ShellAction::SetCloseTabsDontAskAgain { value } => {
                if !self.close_tabs_confirm.visible
                    || self.close_tabs_confirm.dont_ask_again == *value
                {
                    return false;
                }
                self.close_tabs_confirm.dont_ask_again = *value;
                true
            }
            ShellAction::SelectSavedSession { id } | ShellAction::OpenSavedSession { id } => {
                // Optimistic highlight only; the next Host projection replaces
                // the rows (and therefore their `selected` flags).
                let Some(target) = self
                    .session_tree
                    .iter()
                    .find(|row| row.is_session() && &row.id == id)
                else {
                    return false;
                };
                let already_only_selected = target.selected
                    && self.session_tree.iter().filter(|row| row.selected).count() == 1;
                if already_only_selected {
                    return false;
                }
                for row in &mut self.session_tree {
                    row.selected = row.is_session() && &row.id == id;
                }
                true
            }
            ShellAction::ToggleFolder { id } => {
                // Only the chevron flips immediately; children are emitted by
                // the Host (collapsed folders emit none), so the new rows arrive
                // with the next projection.
                if let Some(folder) = self
                    .session_tree
                    .iter_mut()
                    .find(|row| row.is_folder() && &row.id == id)
                {
                    folder.expanded = !folder.expanded;
                    true
                } else {
                    false
                }
            }
            ShellAction::QuickCommandFocusField { field } => {
                if self.quick_commands.focus == *field {
                    return false;
                }
                self.quick_commands.focus = *field;
                true
            }
            ShellAction::QuickCommandEditorInput { field, text } => {
                // Optimistic local echo only while the Host-projected editor is
                // open and no delete confirmation owns the panel. The next Host
                // projection reconciles the draft.
                if !self.quick_commands.editor_visible || self.quick_commands.delete_visible {
                    return false;
                }
                if self.quick_commands.field_text(*field) == text.as_str()
                    && self.quick_commands.pending_for(*field) == Some(text.as_str())
                {
                    return false;
                }
                self.quick_commands.set_field_text(*field, text.clone());
                true
            }
            ShellAction::QuickCommandGroupEditorInput { text } => {
                // Optimistic local echo for the group-name draft only while the
                // Host-projected group editor is open; the next projection
                // reconciles it.
                if !self.quick_commands.group_editor_visible {
                    return false;
                }
                if self.quick_commands.group_editor_name == *text
                    && self.quick_commands.pending_group_name.as_deref() == Some(text.as_str())
                {
                    return false;
                }
                self.quick_commands.set_group_editor_text(text.clone());
                true
            }
            ShellAction::AddTunnel
            | ShellAction::StartTunnel { .. }
            | ShellAction::StopTunnel { .. }
            | ShellAction::SaveActiveSession
            | ShellAction::SaveActiveConnectionAsSession
            | ShellAction::SetActiveConnectionEncoding { .. }
            | ShellAction::CopyTerminalSelection
            | ShellAction::PasteClipboard
            | ShellAction::PasteBracketed
            | ShellAction::SelectAllTerminal
            | ShellAction::ClearTerminal
            | ShellAction::ClearScrollback
            | ShellAction::DisconnectActiveSession
            | ShellAction::ReconnectActiveSession
            | ShellAction::OpenSelectedSavedSession
            | ShellAction::DuplicateActiveTab { .. }
            | ShellAction::RenameTabPrompt { .. }
            | ShellAction::ReconnectTab { .. }
            | ShellAction::DisconnectTab { .. }
            | ShellAction::CloseOtherTabs { .. }
            | ShellAction::CloseLeftTabs { .. }
            | ShellAction::CloseRightTabs { .. }
            | ShellAction::CloseAllTabs
            | ShellAction::CloseDisconnectedTabs
            | ShellAction::RefreshSavedSessions
            | ShellAction::ExpandAllSavedFolders
            | ShellAction::CollapseAllSavedFolders
            | ShellAction::PrepareTabContextMenu { .. }
            | ShellAction::About
            | ShellAction::CloseAbout
            | ShellAction::OpenSettings
            | ShellAction::OpenSessionsManager
            | ShellAction::OpenFind
            | ShellAction::OpenShortcuts
            | ShellAction::OpenPluginsManager
            | ShellAction::OpenTerminalLink { .. }
            | ShellAction::OpenLogging
            | ShellAction::NewFolder
            | ShellAction::CancelNewFolder
            | ShellAction::CreateRootFolder { .. }
            | ShellAction::NewSession
            | ShellAction::NewSessionHere { .. }
            | ShellAction::EditFolderDefaults { .. }
            | ShellAction::EditSavedSession { .. }
            | ShellAction::EditSelectedSavedSession
            | ShellAction::NewFolderIn { .. }
            | ShellAction::RenameFolderPrompt { .. }
            | ShellAction::RenameSessionPrompt { .. }
            | ShellAction::DeleteFolderPrompt { .. }
            | ShellAction::DeleteSessionPrompt { .. }
            | ShellAction::CancelPrompt
            | ShellAction::ConfirmPrompt
            | ShellAction::DuplicateSavedSession { .. }
            | ShellAction::OpenSavedInNewTab { .. }
            | ShellAction::UpdateSavedFromActive { .. }
            | ShellAction::HostUiCall { .. }
            | ShellAction::Quit
            | ShellAction::MinimizeWindow
            | ShellAction::ToggleMaximizeWindow
            | ShellAction::CloseWindow
            | ShellAction::SetSplitRatio { .. }
            | ShellAction::ToggleFullScreen
            | ShellAction::NewWindow
            | ShellAction::MoveTabToNewWindow { .. }
            | ShellAction::MoveTabToMainWindow { .. }
            | ShellAction::ConfirmCloseWindow { .. }
            | ShellAction::CancelCloseWindow
            | ShellAction::ConfirmQuitWindow
            | ShellAction::CancelQuitWindow
            | ShellAction::SetCloseWindowDontAsk { .. } => false,
        }
    }
}

/// `Ctrl+Alt+]` ("escape to local shell", shown by the connection notice) in
/// the main terminal workspace. Maps to the same action as the connection
/// toolbar's Disconnect button (Host `disconnect_active_session`), and only
/// when the focused tab is a connected remote terminal
/// (`connection_toolbar.disconnect_enabled` + `active_tab_can_switch_to_sftp`,
/// the Host's connected remote-terminal flag; a connected SFTP tab is not a
/// terminal escape). `context_allowed` is the view's gate for no modal /
/// Quick Connect / text input / menu / dock / tool window.
#[must_use]
pub fn local_shell_escape_action(
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
    state: &ShellState,
    context_allowed: bool,
) -> Option<ShellAction> {
    if !context_allowed
        || !crate::terminal_input::is_local_shell_escape_chord(key, ctrl, alt, shift, platform)
    {
        return None;
    }
    if !matches!(state.workspace_content(), WorkspaceContent::Terminal { .. }) {
        return None;
    }
    if !state.connection_toolbar.disconnect_enabled || !state.flags.active_tab_can_switch_to_sftp {
        return None;
    }
    Some(ShellAction::DisconnectActiveSession)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test-only fixture. It is never compiled into the binary; runtime state
    /// comes from the Host projection only.
    fn sample_state() -> ShellState {
        let row = |kind: &str, depth: i32, id: &str, label: &str, detail: &str, expanded: bool| {
            SessionTreeRow {
                kind: kind.to_owned(),
                depth,
                label: label.to_owned(),
                detail: detail.to_owned(),
                id: id.to_owned(),
                expanded,
                selected: false,
                icon_name: String::new(),
                session_type: String::new(),
            }
        };
        let session_tree = vec![
            row("folder", 0, "folder-prod", "Production", "2", true),
            row(
                "session",
                1,
                "saved-edge-01",
                "edge-01",
                "alice@edge-01",
                false,
            ),
            row(
                "session",
                1,
                "saved-db-primary",
                "db-primary",
                "db-primary",
                false,
            ),
            row("folder", 0, "folder-staging", "Staging", "2", true),
            row(
                "session",
                1,
                "saved-staging-web",
                "staging-web",
                "staging-web",
                false,
            ),
            row(
                "session",
                1,
                "saved-jump-host",
                "jump-host",
                "jump-host",
                false,
            ),
        ];
        let mut ai_tab = TabItem::new("t2", "ai-probe", TabMode::Terminal);
        ai_tab.ai_origin = true;
        ShellState {
            tabs: vec![
                TabItem::new("t1", "edge-01", TabMode::Terminal),
                ai_tab,
                TabItem::new("t3", "jump-host", TabMode::Terminal),
                TabItem::new("t4", "New Tab", TabMode::New),
            ],
            active_tab: Some("t1".to_owned()),
            session_tree,
            status: StatusInfo {
                connection: ConnectionState::Connected,
                connection_text: "Connected".to_owned(),
                connection_target: "edge-01".to_owned(),
                ..StatusInfo::default()
            },
            ..ShellState::default()
        }
    }

    #[test]
    fn default_dock_layout_matches_prototype() {
        let state = ShellState::default();
        let layout = state.layout();
        assert_eq!(layout.left_top, Some(DockPanel::Sessions));
        assert_eq!(layout.left_bottom, None);
        assert_eq!(layout.right_top, Some(DockPanel::Tunnels));
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));
        assert_eq!(layout.bottom_left, None);
        assert_eq!(layout.bottom_right, None);
        assert!(layout.left_open() && layout.right_open() && !layout.bottom_open());
    }

    #[test]
    fn fixed_slots_follow_panel_order() {
        assert_eq!(DockPanel::Sessions.slot(), DockSlot::LeftTop);
        assert_eq!(DockPanel::Sftp.slot(), DockSlot::BottomLeft);
        assert_eq!(DockPanel::Transfers.slot(), DockSlot::BottomRight);
        assert_eq!(DockPanel::Tunnels.slot(), DockSlot::RightTop);
        assert_eq!(DockPanel::QuickCommands.slot(), DockSlot::RightBottom);
        assert_eq!(DockPanel::Plugins.slot(), DockSlot::LeftBottom);
        assert_eq!(DockPanel::QuickCommands.host_id(), "quick_commands");
        assert_eq!(DockPanel::QuickCommands.wire_id(), "commands");
        assert_eq!(DockPanel::Plugins.host_id(), "plugins");
        assert_eq!(DockPanel::Plugins.wire_id(), "plugins");
        assert_eq!(
            DockPanel::from_wire_id("commands"),
            Some(DockPanel::QuickCommands)
        );
        assert_eq!(
            DockPanel::from_wire_id("quick_commands"),
            Some(DockPanel::QuickCommands)
        );
        assert_eq!(DockPanel::from_wire_id("plugins"), Some(DockPanel::Plugins));
    }

    #[test]
    fn plugins_panel_is_hidden_by_default_and_opens_in_left_bottom() {
        let mut state = ShellState::default();
        assert!(!state.docks.plugins);
        assert!(!state.panel_visible(DockPanel::Plugins));
        assert_eq!(state.panel_slot(DockPanel::Plugins), DockSlot::LeftBottom);
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Plugins)));
        assert!(state.docks.plugins);
        let layout = state.layout();
        assert_eq!(layout.left_bottom, Some(DockPanel::Plugins));
        assert_eq!(
            layout.left_panels(),
            vec![DockPanel::Sessions, DockPanel::Plugins]
        );
    }

    #[test]
    fn toggling_sftp_and_transfers_shows_and_splits_bottom_dock() {
        let mut state = ShellState::default();
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Sftp)));
        let l = state.layout();
        assert_eq!(l.bottom_left, Some(DockPanel::Sftp));
        assert_eq!(l.left_bottom, Some(DockPanel::Sftp));
        assert_eq!(l.bottom_right, None);
        assert!(l.bottom_open());

        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Transfers)));
        let l = state.layout();
        assert_eq!(l.bottom_left, Some(DockPanel::Sftp));
        assert_eq!(l.bottom_right, Some(DockPanel::Transfers));

        // Turning SFTP off leaves Transfers filling the bottom row alone.
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Sftp)));
        let l = state.layout();
        assert_eq!(l.bottom_left, None);
        assert_eq!(l.bottom_right, Some(DockPanel::Transfers));
        assert!(l.bottom_open());
        assert_eq!(l.left_bottom, None);
    }

    #[test]
    fn left_pair_splits_when_both_open() {
        let mut state = ShellState::default();
        state.docks.sftp = true;
        let l = state.layout();
        assert_eq!(l.left_top, Some(DockPanel::Sessions));
        assert_eq!(l.left_bottom, Some(DockPanel::Sftp));

        assert!(state.apply_local(&ShellAction::ToggleSidebar));
        let l = state.layout();
        assert!(l.left_top.is_none() && l.left_bottom.is_none());
        assert!(!l.left_open());
        // Bottom SFTP stays visible even when the left dock is hidden.
        assert_eq!(l.bottom_left, Some(DockPanel::Sftp));
    }

    #[test]
    fn right_dock_toggle_hides_and_restores_pair() {
        let mut state = ShellState::default();
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        let l = state.layout();
        assert!(l.right_top.is_none() && l.right_bottom.is_none());
        assert!(!l.right_open());
        // Visibility flags survive being collapsed.
        assert!(state.docks.tunnels && state.docks.quick_commands);

        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        let l = state.layout();
        assert_eq!(l.right_top, Some(DockPanel::Tunnels));
        assert_eq!(l.right_bottom, Some(DockPanel::QuickCommands));

        // With both right panels off the local switch may still be on; it
        // renders nothing (`layout().right_open()` is flag && any_right()). A
        // Docks click must not fabricate panels locally: the view leaves the
        // Host-owned rows untouched and lets the dispatch rewrite ask the Host
        // for the default Tunnels panel.
        state.docks.tunnels = false;
        state.docks.quick_commands = false;
        assert!(state.right_dock_visible);
        assert!(!state.apply_local(&ShellAction::ToggleRightDock));
        assert!(state.right_dock_visible);
        assert!(!state.layout().right_open());
        assert!(!state.docks.tunnels && !state.docks.quick_commands);

        // When the Host's projection reports the opened panel it is rendered.
        state.docks.tunnels = true;
        assert_eq!(state.layout().right_top, Some(DockPanel::Tunnels));
    }

    #[test]
    fn toggle_right_dock_never_fabricates_a_stale_right_stack() {
        let mut state = ShellState::default();
        state.docks.tunnels = false;
        state.docks.quick_commands = false;
        // Precondition: the local switch is still on although neither right
        // panel can render, which is what the Host projection can leave behind.
        assert!(state.right_dock_visible);
        assert!(!state.layout().right_open());

        // No local panel is fabricated and the switch stays a real toggle;
        // the view dispatch sends `toggle_panel_visible(["tunnels"])` to ask
        // the Host for the default panel instead.
        assert!(!state.apply_local(&ShellAction::ToggleRightDock));
        assert!(state.right_dock_visible);
        assert!(!state.layout().right_open());
        assert!(!state.docks.tunnels && !state.docks.quick_commands);

        state.docks.tunnels = true;
        assert_eq!(state.layout().right_top, Some(DockPanel::Tunnels));
    }

    #[test]
    fn hiding_the_last_right_panel_closes_the_stack_switch() {
        let mut state = ShellState::default();

        // Hiding one of two right panels keeps the stack open for the other.
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Tunnels)));
        assert!(state.right_dock_visible);
        assert_eq!(state.layout().right_top, None);
        assert_eq!(state.layout().right_bottom, Some(DockPanel::QuickCommands));

        // Hiding the last right panel drops the switch too. Clicking Docks
        // turns the local flag back on, but it does not fabricate panels: the
        // Host projection (Tunnels visible) decides what is rendered.
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::QuickCommands)));
        assert!(!state.right_dock_visible);
        assert!(!state.layout().right_open());
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        assert!(state.right_dock_visible);
        assert!(!state.layout().right_open());
        assert!(!state.docks.any_right());

        state.docks.tunnels = true;
        assert_eq!(state.layout().right_top, Some(DockPanel::Tunnels));
    }

    #[test]
    fn hiding_the_last_left_panel_closes_the_sidebar_switch() {
        let mut state = ShellState::default();
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Sessions)));
        assert!(!state.docks.sessions);
        assert!(!state.sidebar_visible);
        assert!(!state.layout().left_open());

        // One ToggleSidebar restores the default Sessions panel.
        assert!(state.apply_local(&ShellAction::ToggleSidebar));
        assert!(state.sidebar_visible);
        assert_eq!(state.layout().left_top, Some(DockPanel::Sessions));
    }

    #[test]
    fn rendered_columns_do_not_duplicate_bottom_panels() {
        let mut state = ShellState::default();
        let layout = state.layout();
        assert!(layout.bottom_panels().is_empty());
        assert_eq!(layout.left_panels(), vec![DockPanel::Sessions]);
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Tunnels, DockPanel::QuickCommands]
        );

        state.docks.sftp = true;
        state.docks.transfers = true;
        let layout = state.layout();
        assert_eq!(
            layout.bottom_panels(),
            vec![DockPanel::Sftp, DockPanel::Transfers]
        );
        // `for_state` still mirrors SFTP into left_bottom (side-pair rules),
        // but the rendered left column must not paint it a second time.
        assert_eq!(layout.left_bottom, Some(DockPanel::Sftp));
        assert_eq!(layout.left_panels(), vec![DockPanel::Sessions]);
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Tunnels, DockPanel::QuickCommands]
        );

        // Hiding the sidebar removes the left column; SFTP stays in the bottom
        // row and must not reappear in a phantom left column.
        assert!(state.apply_local(&ShellAction::ToggleSidebar));
        let layout = state.layout();
        assert!(layout.left_panels().is_empty());
        assert_eq!(
            layout.bottom_panels(),
            vec![DockPanel::Sftp, DockPanel::Transfers]
        );
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Tunnels, DockPanel::QuickCommands]
        );
    }

    #[test]
    fn focus_mode_collapses_chrome_and_restores_it() {
        let mut state = ShellState::default();
        state.docks.sftp = true;
        state.docks.transfers = true;
        let before = state.layout();
        assert!(state.apply_local(&ShellAction::ToggleFocusMode));
        assert!(state.focus_mode);
        assert_eq!(state.layout(), DockLayout::default());
        assert!(!state.stripes_visible());
        // Docks and stripe toggles are ignored while focus mode is on.
        assert!(!state.apply_local(&ShellAction::TogglePanel(DockPanel::Sessions)));
        assert!(!state.apply_local(&ShellAction::ToggleSidebar));
        assert!(!state.apply_local(&ShellAction::ToggleRightDock));
        assert_eq!(state.docks.sessions, true);

        assert!(state.apply_local(&ShellAction::ToggleFocusMode));
        assert!(!state.focus_mode);
        assert_eq!(state.layout(), before);
        assert!(state.stripes_visible());
    }

    #[test]
    fn tab_lifecycle_select_close_and_empty_state() {
        let mut state = sample_state();
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("t1"));

        assert!(state.apply_local(&ShellAction::SelectTab {
            tab_id: "t3".to_owned()
        }));
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("t3"));
        assert!(!state.apply_local(&ShellAction::SelectTab {
            tab_id: "t3".to_owned()
        }));
        assert!(!state.apply_local(&ShellAction::SelectTab {
            tab_id: "missing".to_owned()
        }));

        // Closing the active tab picks the next tab in strip order.
        assert!(state.apply_local(&ShellAction::CloseTab {
            tab_id: "t3".to_owned()
        }));
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("t4"));
        assert_eq!(state.tabs.len(), 3);

        // Closing an inactive tab keeps the active tab.
        assert!(state.apply_local(&ShellAction::CloseTab {
            tab_id: "t1".to_owned()
        }));
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("t4"));

        assert!(state.apply_local(&ShellAction::CloseTab {
            tab_id: "t2".to_owned()
        }));
        assert!(state.apply_local(&ShellAction::CloseTab {
            tab_id: "t4".to_owned()
        }));
        assert!(state.tabs.is_empty());
        assert_eq!(state.active_tab(), None);
        assert_eq!(state.workspace_content(), WorkspaceContent::NoTabs);
        assert!(!state.apply_local(&ShellAction::CloseTab {
            tab_id: "t4".to_owned()
        }));
    }

    #[test]
    fn new_tab_is_never_fabricated_locally() {
        let mut state = ShellState::default();
        assert!(!state.apply_local(&ShellAction::NewTab));
        assert!(state.tabs.is_empty());
        assert_eq!(state.workspace_content(), WorkspaceContent::NoTabs);
    }

    #[test]
    fn workspace_content_follows_overlay_and_tab_mode() {
        let mut state = sample_state();
        assert_eq!(
            state.workspace_content(),
            WorkspaceContent::Terminal {
                tab_id: "t1".to_owned()
            }
        );
        assert!(state.apply_local(&ShellAction::SelectTab {
            tab_id: "t4".to_owned()
        }));
        assert_eq!(
            state.workspace_content(),
            WorkspaceContent::Terminal {
                tab_id: "t4".to_owned()
            }
        );

        assert!(state.apply_local(&ShellAction::OpenQuickConnect));
        assert_eq!(state.workspace_content(), WorkspaceContent::QuickConnect);
        assert!(state.quick_connect.visible);
        assert!(!state.apply_local(&ShellAction::OpenQuickConnect));

        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "alice@edge.example.com:22".to_owned()
        }));
        assert_eq!(state.quick_connect.input, "alice@edge.example.com:22");
        assert!(state.apply_local(&ShellAction::ClearQuickConnect));
        assert!(state.quick_connect.input.is_empty());
        assert!(!state.apply_local(&ShellAction::ClearQuickConnect));

        assert!(state.apply_local(&ShellAction::CloseQuickConnect));
        assert!(!state.quick_connect.visible);
        assert_eq!(
            state.workspace_content(),
            WorkspaceContent::Terminal {
                tab_id: "t4".to_owned()
            }
        );
    }

    #[test]
    fn local_shell_escape_chord_maps_to_disconnect_only_for_a_remote_terminal() {
        let mut state = sample_state();
        // Not connected remotely (local shell / disconnected): not claimed.
        assert_eq!(
            local_shell_escape_action("]", true, true, false, false, &state, true),
            None
        );
        state.connection_toolbar.disconnect_enabled = true;
        // Disconnectable but not a terminal (connected SFTP): not claimed.
        assert_eq!(
            local_shell_escape_action("]", true, true, false, false, &state, true),
            None
        );
        state.flags.active_tab_can_switch_to_sftp = true;
        assert_eq!(
            local_shell_escape_action("]", true, true, false, false, &state, true),
            Some(ShellAction::DisconnectActiveSession)
        );
        // Modal / Quick Connect / menu / text input / tool window gate.
        assert_eq!(
            local_shell_escape_action("]", true, true, false, false, &state, false),
            None
        );
        state.quick_connect.visible = true;
        assert_eq!(
            local_shell_escape_action("]", true, true, false, false, &state, true),
            None
        );
        state.quick_connect.visible = false;
        // Not the exact chord: Ctrl+] / Alt+] / Ctrl+Shift+] / plain ] / other keys.
        for (key, ctrl, alt, shift, platform) in [
            ("]", true, false, false, false),
            ("]", false, true, false, false),
            ("]", true, true, true, false),
            ("}", true, true, false, false),
            ("]", true, true, false, true),
            ("[", true, true, false, false),
        ] {
            assert_eq!(
                local_shell_escape_action(key, ctrl, alt, shift, platform, &state, true),
                None,
                "{key} ctrl={ctrl} alt={alt} shift={shift} platform={platform}"
            );
        }
    }

    #[test]
    fn quick_connect_selection_and_errors() {
        let mut state = ShellState::default();
        state.apply_local(&ShellAction::OpenQuickConnect);
        state.quick_connect.error = Some("Host refused".to_owned());
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "x".to_owned()
        }));
        assert_eq!(state.quick_connect.error, None);
        state.quick_connect.error = Some("bad".to_owned());
        assert!(state.apply_local(&ShellAction::QuickConnectSubmitTarget {
            target: "bob@jump".to_owned()
        }));
        assert_eq!(state.quick_connect.input, "bob@jump");
        assert_eq!(state.quick_connect.error, None);
        // Submit does not mutate locally: the Host drives the outcome.
        assert!(!state.apply_local(&ShellAction::QuickConnectSubmit));
    }

    #[test]
    fn saved_tree_selection_and_folder_toggle() {
        let mut state = sample_state();
        assert_eq!(state.session_tree.len(), 6);
        assert!(state.session_tree[0].is_folder());
        assert!(state.session_tree[0].expanded);
        assert_eq!(state.session_tree[1].indent_depth(), 1);
        // A negative Host depth is clamped so a malformed row cannot leave the panel.
        let malformed = SessionTreeRow {
            depth: -3,
            ..SessionTreeRow::default()
        };
        assert_eq!(malformed.indent_depth(), 0);

        assert!(state.apply_local(&ShellAction::ToggleFolder {
            id: "folder-prod".to_owned()
        }));
        assert!(!state.session_tree[0].expanded);
        // Clicking a session id as a folder (or an unknown id) is not local.
        assert!(!state.apply_local(&ShellAction::ToggleFolder {
            id: "saved-edge-01".to_owned()
        }));
        assert!(!state.apply_local(&ShellAction::ToggleFolder {
            id: "missing".to_owned()
        }));

        // Selecting a session highlights exactly one row locally.
        assert!(state.apply_local(&ShellAction::SelectSavedSession {
            id: "saved-edge-01".to_owned()
        }));
        assert!(state.session_tree[1].selected);
        assert_eq!(
            state.session_tree.iter().filter(|row| row.selected).count(),
            1
        );
        // Re-selecting the same row changes nothing locally.
        assert!(!state.apply_local(&ShellAction::SelectSavedSession {
            id: "saved-edge-01".to_owned()
        }));
        // Folder rows and unknown ids are not selectable locally.
        assert!(!state.apply_local(&ShellAction::SelectSavedSession {
            id: "folder-prod".to_owned()
        }));
        assert!(!state.apply_local(&ShellAction::SelectSavedSession {
            id: "missing".to_owned()
        }));

        // Double-clicking an already selected row is a Host open with no
        // local highlight change; another row moves the highlight.
        assert!(!state.apply_local(&ShellAction::OpenSavedSession {
            id: "saved-edge-01".to_owned()
        }));
        assert!(state.apply_local(&ShellAction::OpenSavedSession {
            id: "saved-jump-host".to_owned()
        }));
        assert!(state.session_tree[5].selected);
        assert!(!state.session_tree[1].selected);
        assert_eq!(
            state.session_tree.iter().filter(|row| row.selected).count(),
            1
        );
    }

    #[test]
    fn connection_state_parsing_and_tones() {
        assert_eq!(
            ConnectionState::from_wire("Connected"),
            ConnectionState::Connected
        );
        assert_eq!(
            ConnectionState::from_wire("connecting"),
            ConnectionState::Connecting
        );
        assert_eq!(
            ConnectionState::from_wire("pending"),
            ConnectionState::Pending
        );
        assert_eq!(
            ConnectionState::from_wire("failed"),
            ConnectionState::Failed
        );
        assert_eq!(
            ConnectionState::from_wire(""),
            ConnectionState::Disconnected
        );
        assert_eq!(
            ConnectionState::from_wire("weird"),
            ConnectionState::Disconnected
        );
        assert_eq!(ConnectionState::Connected.tone(), StatusTone::Success);
        assert_eq!(ConnectionState::Connecting.tone(), StatusTone::Caution);
        assert_eq!(ConnectionState::Pending.tone(), StatusTone::Caution);
        assert_eq!(ConnectionState::Failed.tone(), StatusTone::Critical);
        assert_eq!(ConnectionState::Disconnected.tone(), StatusTone::Neutral);

        let mut status = StatusInfo::default();
        assert_eq!(status.connection_label(), "Disconnected");
        status.connection = ConnectionState::Connected;
        status.connection_text = "Connected".to_owned();
        assert_eq!(status.connection_label(), "Connected");
        status.connection_text.clear();
        assert_eq!(status.connection_label(), "Connected");
    }

    #[test]
    fn suggested_host_calls_cover_host_owned_actions() {
        let call = |action: ShellAction| action.suggested_host_call();
        assert_eq!(
            call(ShellAction::NewTab).map(|c| c.method),
            Some("handle_new_tab_default")
        );
        let c = call(ShellAction::CloseTab {
            tab_id: "t1".to_owned(),
        })
        .unwrap();
        assert_eq!(
            (c.method, c.args),
            ("request_close_tab", vec!["t1".to_owned()])
        );
        let c = call(ShellAction::SelectTab {
            tab_id: "t2".to_owned(),
        })
        .unwrap();
        assert_eq!((c.method, c.args), ("activate_tab", vec!["t2".to_owned()]));
        let c = call(ShellAction::TogglePanel(DockPanel::QuickCommands)).unwrap();
        assert_eq!(
            (c.method, c.args),
            ("toggle_panel_visible", vec!["quick_commands".to_owned()])
        );
        let c = call(ShellAction::TogglePanel(DockPanel::Tunnels)).unwrap();
        assert_eq!(
            (c.method, c.args),
            ("toggle_panel_visible", vec!["tunnels".to_owned()])
        );
        let c = call(ShellAction::OpenQuickConnect).unwrap();
        assert_eq!(c.method, "open_quick_connect");
        let c = call(ShellAction::QuickConnectSubmitTarget {
            target: "alice@edge:22".to_owned(),
        })
        .unwrap();
        assert_eq!(
            (c.method, c.args),
            ("handle_quick_connect", vec!["alice@edge:22".to_owned()])
        );
        let c = call(ShellAction::AddTunnel).unwrap();
        assert_eq!(c.method, "add_tunnel_from_dock_panel");
        let c = call(ShellAction::StartTunnel {
            id: "local-127-0-0-1-8080".to_owned(),
        })
        .unwrap();
        assert_eq!(
            (c.method, c.args),
            ("start_tunnel", vec!["local-127-0-0-1-8080".to_owned()])
        );
        let c = call(ShellAction::StopTunnel {
            id: "local-127-0-0-1-8080".to_owned(),
        })
        .unwrap();
        assert_eq!(
            (c.method, c.args),
            ("stop_tunnel", vec!["local-127-0-0-1-8080".to_owned()])
        );
        assert!(call(ShellAction::ToggleFocusMode).is_none());
        assert!(call(ShellAction::ToggleSidebar).is_none());
        assert!(call(ShellAction::ToggleRightDock).is_none());
        assert!(call(ShellAction::QuickConnectSubmit).is_none());
        assert!(call(ShellAction::CloseWindow).is_none());
    }

    #[test]
    fn set_tabs_keeps_active_valid() {
        let mut state = ShellState::default();
        state.set_tabs(
            vec![
                TabItem::new("a", "alpha", TabMode::Terminal),
                TabItem::new("b", "beta", TabMode::New),
            ],
            Some("missing".to_owned()),
        );
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("a"));
        state.set_tabs(
            vec![TabItem::new("a", "alpha", TabMode::Terminal)],
            Some("a".to_owned()),
        );
        assert_eq!(state.active_tab().map(|t| t.id.as_str()), Some("a"));
        state.set_tabs(vec![], Some("a".to_owned()));
        assert_eq!(state.active_tab(), None);
    }

    #[test]
    fn test_fixture_covers_tabs_folders_and_status() {
        let state = sample_state();
        assert_eq!(state.tabs.len(), 4);
        assert_eq!(state.active_tab, Some("t1".to_owned()));
        assert!(state.tabs[1].ai_origin);
        assert_eq!(
            state.workspace_content(),
            WorkspaceContent::Terminal {
                tab_id: "t1".to_owned()
            }
        );
        assert_eq!(state.status.connection, ConnectionState::Connected);
        assert_eq!(state.session_tree.len(), 6);
    }

    #[test]
    fn default_state_invents_no_host_data() {
        let state = ShellState::default();
        assert!(state.tabs.is_empty());
        assert!(state.session_tree.is_empty());
        assert!(state.quick_connect.rows.is_empty());
        assert!(!state.quick_connect.visible);
        // No focused terminal yet: dimensions and optional status strings must
        // stay unreported instead of defaulting to a fake 80x24 / UTF-8.
        assert_eq!((state.status.cols, state.status.rows), (0, 0));
        assert!(state.status.encoding.is_empty());
        assert!(state.status.backend.is_empty());
        assert!(state.status.connection_target.is_empty());
        assert!(state.status.status_text.is_empty());
        assert_eq!(state.workspace_content(), WorkspaceContent::NoTabs);
    }

    #[test]
    fn tunnels_empty_state_follows_the_host_summary_kind() {
        let mut tunnels = TunnelsState::default();
        // Absent/unknown summary kind -> no active session (Slint fallback).
        assert!(tunnels.shows_no_active_session());
        assert!(!tunnels.shows_no_configured_tunnels());

        tunnels.summary_kind_text = "no-active".to_owned();
        assert!(tunnels.shows_no_active_session());
        assert!(!tunnels.shows_no_configured_tunnels());

        tunnels.summary_kind_text = "none".to_owned();
        assert!(tunnels.shows_no_configured_tunnels());
        assert!(!tunnels.shows_no_active_session());

        tunnels.rows.push(TunnelRow {
            id: "local-127-0-0-1-8080".to_owned(),
            name_text: "Local :8080".to_owned(),
            kind_id: "local".to_owned(),
            kind_text: "Local".to_owned(),
            summary_text: "127.0.0.1:8080 → 127.0.0.1:80".to_owned(),
            status_id: "idle".to_owned(),
            status_text: "Idle".to_owned(),
            detail_text: String::new(),
            can_start: false,
            can_stop: false,
        });
        assert!(!tunnels.shows_no_active_session());
        assert!(!tunnels.shows_no_configured_tunnels());
    }

    #[test]
    fn app_theme_resolves_mode_accent_against_system_dark() {
        let mut app = AppThemeState::default();
        assert!(!app.is_dark(false));
        assert!(app.is_dark(true));
        assert_eq!(app.accent_rgb(false), [0x2e, 0x5d, 0x80]);
        assert_eq!(app.accent_rgb(true), [0x93, 0xb9, 0xe0]);

        app.mode_index = 1; // explicit light
        assert!(!app.is_dark(true));
        assert_eq!(app.accent_rgb(true), [0x2e, 0x5d, 0x80]);

        app.mode_index = 2; // explicit dark
        assert!(app.is_dark(false));
        assert_eq!(app.accent_rgb(false), [0x93, 0xb9, 0xe0]);

        app.accent_light = [0x10, 0x20, 0x30];
        app.accent_dark = [0x40, 0x50, 0x60];
        assert_eq!(app.accent_rgb(false), [0x40, 0x50, 0x60]);
        app.mode_index = 1;
        assert_eq!(app.accent_rgb(true), [0x10, 0x20, 0x30]);
    }

    #[test]
    fn close_tabs_confirm_copy_matches_slint_text_formats() {
        // Single tab: Slint `close-tabs-confirm-title/message` (TextFormats).
        let single = CloseTabsConfirmState {
            visible: true,
            single: true,
            name_text: "web-01".to_owned(),
            count: 1,
            active_count: 1,
            details: vec![
                "Disconnect 1 active SSH session(s) on the closing tab(s).".to_owned(),
                "Unsaved terminal buffer content is not preserved.".to_owned(),
            ],
            note_text: "Port forwards tied to those sessions stop with them (see Tunnels panel)."
                .to_owned(),
            dont_ask_again: false,
        };
        assert_eq!(single.title(), "Close Session");
        assert_eq!(
            single.message(),
            "Close `web-01`? Its active connection will be disconnected."
        );
        assert_eq!(single.confirm_label(), "Close");
        assert_eq!(single.cancel_label(), "Cancel");

        // Batch: two spaces between the sentences; plural forms for count != 1.
        let batch = CloseTabsConfirmState {
            visible: true,
            single: false,
            name_text: String::new(),
            count: 3,
            active_count: 2,
            details: vec!["Disconnect 2 active SSH session(s) on the closing tab(s).".to_owned()],
            note_text: String::new(),
            dont_ask_again: false,
        };
        assert_eq!(batch.title(), "Close Tabs");
        assert_eq!(
            batch.message(),
            "Close 3 tabs  2 of them have active connections and will be disconnected."
        );

        // One-tab batch: singular wording for both counts.
        let one = CloseTabsConfirmState {
            single: false,
            count: 1,
            active_count: 1,
            ..batch.clone()
        };
        assert_eq!(
            one.message(),
            "Close 1 tab  1 of them has an active connection and will be disconnected."
        );

        // Default/idle state is not visible and carries no invented copy data.
        let idle = CloseTabsConfirmState::default();
        assert!(!idle.visible);
        assert!(idle.details.is_empty());
        assert!(idle.note_text.is_empty());
    }

    #[test]
    fn close_tabs_confirm_actions_map_to_host_and_checkbox_is_view_local() {
        // The checkbox action is a no-op unless the confirm is visible.
        let mut state = ShellState::default();
        assert!(!state.apply_local(&ShellAction::SetCloseTabsDontAskAgain { value: true }));
        assert!(!state.close_tabs_confirm.dont_ask_again);

        state.close_tabs_confirm.visible = true;
        assert!(state.apply_local(&ShellAction::SetCloseTabsDontAskAgain { value: true }));
        assert!(state.close_tabs_confirm.dont_ask_again);
        assert!(!state.apply_local(&ShellAction::SetCloseTabsDontAskAgain { value: true }));
        assert!(state.apply_local(&ShellAction::SetCloseTabsDontAskAgain { value: false }));
        assert!(!state.close_tabs_confirm.dont_ask_again);

        // Confirm/Cancel are Host-driven: no optimistic hide and no checkbox
        // reset here; the next Host projection clears the dialog.
        state.close_tabs_confirm.dont_ask_again = true;
        assert!(!state.apply_local(&ShellAction::ConfirmCloseTabs { dont_ask: true }));
        assert!(state.close_tabs_confirm.visible);
        assert!(state.close_tabs_confirm.dont_ask_again);
        assert!(!state.apply_local(&ShellAction::CancelCloseTabs));
        assert!(state.close_tabs_confirm.visible);

        // Host-call mapping. The Confirm args are a string placeholder only;
        // main.rs::host_call_for_action must encode the bool as JSON (tested in
        // main.rs). The method names here are the single mapping table.
        let c = ShellAction::ConfirmCloseTabs { dont_ask: false }
            .suggested_host_call()
            .expect("confirm maps");
        assert_eq!(
            (c.method, c.args),
            ("confirm_close_tabs_with", vec!["false".to_owned()])
        );
        let c = ShellAction::ConfirmCloseTabs { dont_ask: true }
            .suggested_host_call()
            .expect("confirm maps");
        assert_eq!(
            (c.method, c.args),
            ("confirm_close_tabs_with", vec!["true".to_owned()])
        );
        let c = ShellAction::CancelCloseTabs
            .suggested_host_call()
            .expect("cancel maps");
        assert_eq!((c.method, c.args), ("cancel_close_tabs", Vec::new()));
        assert!(ShellAction::SetCloseTabsDontAskAgain { value: true }
            .suggested_host_call()
            .is_none());
        // Stage D / S1: the window-close "Don't ask again" checkbox is likewise
        // view-local; the bool travels in `ConfirmCloseWindow { dont_ask }`
        // (handled per window in main.rs -> HostCommand::ConfirmCloseWindow).
        assert!(ShellAction::SetCloseWindowDontAsk { value: true }
            .suggested_host_call()
            .is_none());
        assert!(ShellAction::SetCloseWindowDontAsk { value: false }
            .suggested_host_call()
            .is_none());
        assert_ne!(
            ShellAction::ConfirmCloseWindow { dont_ask: true },
            ShellAction::ConfirmCloseWindow { dont_ask: false }
        );

        // The dialog is an overlay: it does not change what the workspace is.
        state.set_tabs(
            vec![TabItem::new("t1", "web-01", TabMode::Terminal)],
            Some("t1".to_owned()),
        );
        assert_eq!(
            state.workspace_content(),
            WorkspaceContent::Terminal {
                tab_id: "t1".to_owned()
            }
        );
    }

    /// Test-only: build the Host `panel_slots` vector for a six-slot layout.
    fn host_slots(entries: &[(DockPanel, DockSlot, bool)]) -> Vec<PanelSlot> {
        entries
            .iter()
            .map(|&(panel, slot, active)| PanelSlot {
                panel,
                slot,
                active,
            })
            .collect()
    }

    #[test]
    fn host_six_slot_layout_places_active_panels_in_left_right_and_bottom_docks() {
        // Host reported: Sessions moved to RightTop and active there (replacing
        // Tunnels); Quick Commands remains active at RightBottom.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: true,
            sftp: false,
            transfers: false,
            tunnels: false,
            quick_commands: true,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::RightTop, true),
            (DockPanel::Sftp, DockSlot::BottomLeft, false),
            (DockPanel::Transfers, DockSlot::BottomRight, false),
            (DockPanel::Tunnels, DockSlot::RightTop, false),
            (DockPanel::QuickCommands, DockSlot::RightBottom, true),
        ]);
        assert_eq!(state.panel_slot(DockPanel::Sessions), DockSlot::RightTop);
        assert_eq!(state.panel_slot(DockPanel::Tunnels), DockSlot::RightTop);
        assert_eq!(
            state.panel_slot(DockPanel::QuickCommands),
            DockSlot::RightBottom
        );
        assert!(state.panel_active(DockPanel::Sessions));
        assert!(!state.panel_active(DockPanel::Tunnels));
        assert!(state.panel_visible(DockPanel::Sessions));
        let layout = state.layout();
        assert_eq!(layout.left_top, None);
        assert_eq!(layout.left_bottom, None);
        assert_eq!(layout.right_top, Some(DockPanel::Sessions));
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));
        assert_eq!(layout.bottom_left, None);
        assert_eq!(layout.bottom_right, None);
        assert!(layout.left_panels().is_empty());
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Sessions, DockPanel::QuickCommands]
        );
        assert!(layout.right_open() && !layout.left_open() && !layout.bottom_open());

        // Move Tunnels to LeftTop (replacing Sessions): left column shows
        // Tunnels; right column keeps only Quick Commands.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: false,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: true,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::LeftTop, false),
            (DockPanel::Sftp, DockSlot::BottomLeft, false),
            (DockPanel::Transfers, DockSlot::BottomRight, false),
            (DockPanel::Tunnels, DockSlot::LeftTop, true),
            (DockPanel::QuickCommands, DockSlot::RightBottom, true),
        ]);
        let layout = state.layout();
        assert_eq!(layout.left_top, Some(DockPanel::Tunnels));
        assert_eq!(layout.right_top, None);
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));
        assert_eq!(layout.left_panels(), vec![DockPanel::Tunnels]);
        assert_eq!(layout.right_panels(), vec![DockPanel::QuickCommands]);
        assert!(layout.left_open() && layout.right_open() && !layout.bottom_open());

        // Move Sessions to BottomLeft: it renders in the bottom dock row, not
        // in the left or right column.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: true,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: true,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::BottomLeft, true),
            (DockPanel::Sftp, DockSlot::BottomLeft, false),
            (DockPanel::Transfers, DockSlot::BottomRight, false),
            (DockPanel::Tunnels, DockSlot::RightTop, true),
            (DockPanel::QuickCommands, DockSlot::RightBottom, true),
        ]);
        let layout = state.layout();
        assert_eq!(layout.bottom_left, Some(DockPanel::Sessions));
        assert_eq!(layout.bottom_panels(), vec![DockPanel::Sessions]);
        assert_eq!(layout.left_top, None);
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Tunnels, DockPanel::QuickCommands]
        );
        assert!(!layout.left_open() && layout.right_open() && layout.bottom_open());

        // Quick Commands to LeftBottom and Tunnels to BottomRight: the left
        // column stacks LeftTop then LeftBottom; the bottom row follows the
        // bottom_left / bottom_right slot order.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: true,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: true,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::LeftTop, true),
            (DockPanel::Sftp, DockSlot::BottomLeft, false),
            (DockPanel::Transfers, DockSlot::BottomRight, false),
            (DockPanel::Tunnels, DockSlot::BottomRight, true),
            (DockPanel::QuickCommands, DockSlot::LeftBottom, true),
        ]);
        let layout = state.layout();
        assert_eq!(layout.left_top, Some(DockPanel::Sessions));
        assert_eq!(layout.left_bottom, Some(DockPanel::QuickCommands));
        assert_eq!(
            layout.left_panels(),
            vec![DockPanel::Sessions, DockPanel::QuickCommands]
        );
        assert_eq!(layout.bottom_right, Some(DockPanel::Tunnels));
        assert_eq!(layout.bottom_panels(), vec![DockPanel::Tunnels]);
        assert_eq!(layout.right_top, None);
        assert_eq!(layout.right_bottom, None);
        assert!(!layout.right_open());
    }

    #[test]
    fn host_six_slot_layout_respects_switches_and_shared_slots() {
        // Shared RightTop anchor: Sessions active, Tunnels inactive. Only the
        // Host-active panel renders in the right column.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: true,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: true,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::RightTop, true),
            (DockPanel::Tunnels, DockSlot::RightTop, false),
            (DockPanel::QuickCommands, DockSlot::RightBottom, true),
        ]);
        let layout = state.layout();
        assert_eq!(layout.right_top, Some(DockPanel::Sessions));
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));
        assert!(!layout.contains(DockPanel::Tunnels));
        // Local right-dock switch hides the whole right column...
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        assert!(state.layout().right_panels().is_empty());
        assert!(!state.layout().right_open());
        // ...and restoring it brings back the Host-placed panels, not fixed slots.
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        assert_eq!(state.layout().right_top, Some(DockPanel::Sessions));

        // Left/right switches only gate side slots; bottom-corner panels stay;
        // focus mode hides everything and restores on exit.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: false,
            sftp: true,
            transfers: false,
            tunnels: true,
            quick_commands: false,
            plugins: false,
        };
        state.panel_slots = host_slots(&[
            (DockPanel::Tunnels, DockSlot::LeftTop, true),
            (DockPanel::Sftp, DockSlot::BottomLeft, true),
        ]);
        assert_eq!(state.layout().left_top, Some(DockPanel::Tunnels));
        assert_eq!(state.layout().bottom_left, Some(DockPanel::Sftp));
        assert!(state.apply_local(&ShellAction::ToggleSidebar));
        let hidden_left = state.layout();
        assert_eq!(hidden_left.left_top, None);
        assert!(hidden_left.left_panels().is_empty());
        // Bottom-corner panel stays visible while the left column is hidden.
        assert_eq!(hidden_left.bottom_panels(), vec![DockPanel::Sftp]);
        assert!(state.apply_local(&ShellAction::ToggleFocusMode));
        assert_eq!(state.layout(), DockLayout::default());
        assert!(state.apply_local(&ShellAction::ToggleFocusMode));
        assert_eq!(state.layout().left_top, None);
        assert_eq!(state.layout().bottom_left, Some(DockPanel::Sftp));
    }

    #[test]
    fn toggling_a_host_placed_panel_uses_its_effective_slot_for_the_switches() {
        // Tunnels moved to LeftTop while the local sidebar switch is off; the
        // Host reports it active. Clicking its stripe (TogglePanel) must use
        // the effective LeftTop slot, not the fixed default RightTop.
        let mut state = ShellState::default();
        state.docks = DockState {
            sessions: false,
            sftp: false,
            transfers: false,
            tunnels: true,
            quick_commands: false,
            plugins: false,
        };
        state.sidebar_visible = false;
        state.panel_slots = host_slots(&[
            (DockPanel::Sessions, DockSlot::LeftTop, false),
            (DockPanel::Tunnels, DockSlot::LeftTop, true),
        ]);
        // Sidebar hidden: the active Host Tunnels panel renders nowhere yet.
        assert_eq!(state.layout().left_top, None);
        // Optimistic local toggle hides it in its effective LeftTop slot.
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Tunnels)));
        assert!(!state.docks.tunnels);
        // Nothing visible on the left any more: the sidebar switch drops too.
        assert!(!state.sidebar_visible);
        assert_eq!(state.layout().left_top, None);
        // Showing it again turns the left dock back on (effective slot is
        // LeftTop, not the fixed default RightTop).
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Tunnels)));
        assert!(state.docks.tunnels);
        assert!(state.sidebar_visible);
        assert_eq!(state.layout().left_top, Some(DockPanel::Tunnels));
    }

    #[test]
    fn host_slot_names_parse_and_side_membership_is_explicit() {
        for (name, slot) in [
            ("left_top", DockSlot::LeftTop),
            ("left-top", DockSlot::LeftTop),
            ("left_bottom", DockSlot::LeftBottom),
            ("left-bottom", DockSlot::LeftBottom),
            ("right_top", DockSlot::RightTop),
            ("right-top", DockSlot::RightTop),
            ("right_bottom", DockSlot::RightBottom),
            ("right-bottom", DockSlot::RightBottom),
            ("bottom_left", DockSlot::BottomLeft),
            ("bottom-left", DockSlot::BottomLeft),
            ("bottom_right", DockSlot::BottomRight),
            ("bottom-right", DockSlot::BottomRight),
        ] {
            assert_eq!(DockSlot::from_host_name(name), Some(slot), "{name}");
        }
        assert_eq!(DockSlot::from_host_name("nowhere"), None);
        assert_eq!(DockSlot::from_host_name(""), None);
        assert!(DockSlot::LeftTop.is_side_dock(true));
        assert!(DockSlot::LeftBottom.is_side_dock(true));
        assert!(!DockSlot::BottomLeft.is_side_dock(true));
        assert!(DockSlot::RightTop.is_side_dock(false));
        assert!(DockSlot::RightBottom.is_side_dock(false));
        assert!(!DockSlot::BottomRight.is_side_dock(false));
        // Without Host stripe data the effective slot is the legacy fixed one.
        let state = ShellState::default();
        assert!(state.panel_slots.is_empty());
        assert_eq!(state.panel_slot(DockPanel::Sessions), DockSlot::LeftTop);
        assert_eq!(state.panel_slot(DockPanel::Sftp), DockSlot::BottomLeft);
        assert_eq!(state.panel_slot(DockPanel::Tunnels), DockSlot::RightTop);
        assert_eq!(
            state.panel_slot(DockPanel::QuickCommands),
            DockSlot::RightBottom
        );
        assert_eq!(
            state.panel_slot(DockPanel::Transfers),
            DockSlot::BottomRight
        );
        assert_eq!(state.panel_slot(DockPanel::Plugins), DockSlot::LeftBottom);
    }

    #[test]
    fn rename_tab_prompt_is_local_only_and_never_patches_the_title() {
        let mut state = ShellState::default();
        state.tabs = vec![TabItem::new("tab-1", "alpha", TabMode::Terminal)];
        state.active_tab = Some("tab-1".to_owned());
        let action = ShellAction::RenameTabPrompt {
            id: "tab-1".to_owned(),
            name: "alpha".to_owned(),
        };
        // Opening the prompt never patches the tab title optimistically and
        // has no Host call of its own: only the submitted HostUiCall
        // `rename_tab([id, name])` reaches the Host.
        assert!(!state.apply_local(&action));
        assert_eq!(state.tabs[0].title, "alpha");
        assert!(action.suggested_host_call().is_none());
    }

    /// D40 SFTP and Transfers are dock panels, not tabs: a default shell
    /// carries empty Host-projected view models (no fabricated rows).
    #[test]
    fn default_shell_state_carries_empty_host_projected_sftp_and_transfers_views() {
        let state = ShellState::default();
        assert!(!state.sftp.available);
        assert!(state.sftp.rows.is_empty());
        assert!(state.sftp.local.rows.is_empty());
        assert!(!state.sftp.subdialog_visible());
        assert!(state.transfers.rows.is_empty());
        assert!(state.transfers.is_empty());
        assert!(!state.transfers.pause_all_enabled());
        // Default fixed-slot layout keeps both bottom panels hidden.
        assert!(!state.panel_visible(DockPanel::Sftp));
        assert!(!state.panel_visible(DockPanel::Transfers));
    }

    /// The SFTP panel picks Wide / Compact / Stacked from the width estimate;
    /// the estimate must follow the exact dock geometry `ShellView::render`
    /// applies: 36 px tool stripes, left/right columns when open, and equal
    /// shares (minus 1 px separators) for the bottom dock row.
    #[test]
    fn estimated_panel_width_follows_the_dock_layout_geometry() {
        let approx = |actual: f32, expected: f32| {
            assert!(
                (actual - expected).abs() < 0.01,
                "expected {expected}, got {actual}"
            );
        };
        let mut state = ShellState::default();
        state.docks.sftp = true;
        state.docks.transfers = true;

        // 1280 px window, both stripes (72), left 240, right 260 -> center 708;
        // SFTP and Transfers share the bottom row (minus the 1 px separator).
        approx(state.estimated_panel_width(DockPanel::Sftp, 1280.0), 353.5);
        approx(
            state.estimated_panel_width(DockPanel::Transfers, 1280.0),
            353.5,
        );
        approx(
            state.estimated_panel_width(DockPanel::Sessions, 1280.0),
            240.0,
        );
        approx(
            state.estimated_panel_width(DockPanel::Tunnels, 1280.0),
            260.0,
        );
        approx(
            state.estimated_panel_width(DockPanel::QuickCommands, 1280.0),
            260.0,
        );
        // The default window gives the Compact (side-by-side) SFTP layout.
        assert_eq!(
            crate::view::sftp_panel::SftpLayoutMode::from_width(
                state.estimated_panel_width(DockPanel::Sftp, 1280.0)
            ),
            crate::view::sftp_panel::SftpLayoutMode::Compact
        );

        // With Transfers hidden the SFTP panel owns the whole bottom row.
        state.docks.transfers = false;
        approx(state.estimated_panel_width(DockPanel::Sftp, 1280.0), 708.0);
        // Wide window + Transfers hidden -> Wide SFTP layout.
        assert_eq!(
            crate::view::sftp_panel::SftpLayoutMode::from_width(
                state.estimated_panel_width(DockPanel::Sftp, 1600.0)
            ),
            crate::view::sftp_panel::SftpLayoutMode::Wide
        );

        // Widening the window grows the center column, never the side docks.
        state.docks.transfers = true;
        approx(state.estimated_panel_width(DockPanel::Sftp, 1600.0), 513.5);
        approx(
            state.estimated_panel_width(DockPanel::Sessions, 1600.0),
            240.0,
        );

        // Hiding the left column frees its width for the bottom row.
        state.docks.sessions = false;
        state.sidebar_visible = false;
        approx(state.estimated_panel_width(DockPanel::Sftp, 1280.0), 473.5);

        // Default dock sizes apply when the Host reported zero widths.
        let mut defaults = ShellState::default();
        defaults.docks.sftp = true;
        defaults.docks.transfers = false;
        defaults.docks.sessions = false;
        defaults.docks.tunnels = false;
        defaults.docks.quick_commands = false;
        defaults.left_dock_width = 0.0;
        defaults.right_dock_width = 0.0;
        approx(
            defaults.estimated_panel_width(DockPanel::Sftp, 1280.0),
            1280.0 - 72.0,
        );
    }

    /// When the Host moves SFTP out of the bottom row into a side slot, the
    /// estimate follows that column width (and the sf/full-height Stacked
    /// layout kicks in for the default 240 px left dock).
    #[test]
    fn estimated_panel_width_follows_host_six_slot_placement() {
        let approx = |actual: f32, expected: f32| {
            assert!(
                (actual - expected).abs() < 0.01,
                "expected {expected}, got {actual}"
            );
        };
        let mut state = ShellState::default();
        state.docks.sftp = true;
        state.docks.sessions = true;
        state.docks.transfers = false;
        state.docks.tunnels = false;
        state.docks.quick_commands = false;
        state.panel_slots = vec![
            PanelSlot {
                panel: DockPanel::Sftp,
                slot: DockSlot::LeftTop,
                active: true,
            },
            PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::RightTop,
                active: true,
            },
        ];
        let layout = state.layout();
        assert_eq!(layout.left_panels(), vec![DockPanel::Sftp]);
        assert_eq!(layout.right_panels(), vec![DockPanel::Sessions]);
        assert!(layout.bottom_panels().is_empty());
        approx(state.estimated_panel_width(DockPanel::Sftp, 1280.0), 240.0);
        approx(
            state.estimated_panel_width(DockPanel::Sessions, 1280.0),
            260.0,
        );
        assert_eq!(
            crate::view::sftp_panel::SftpLayoutMode::from_width(
                state.estimated_panel_width(DockPanel::Sftp, 1280.0)
            ),
            crate::view::sftp_panel::SftpLayoutMode::Stacked
        );
    }

    #[test]
    fn connection_toolbar_follows_host_flags_and_static_order() {
        use ConnectionToolbarAction as A;
        assert_eq!(
            A::ALL,
            [
                A::NewConnection,
                A::Disconnect,
                A::Reconnect,
                A::SaveSession,
                A::Encoding,
            ]
        );
        let state = ShellState::default();
        assert_eq!(state.connection_toolbar.encoding_id, "utf-8");
        assert!(A::NewConnection.enabled(&state));
        assert!(!A::Disconnect.enabled(&state));
        assert!(!A::Reconnect.enabled(&state));
        assert!(!A::SaveSession.enabled(&state));
        assert!(!A::Encoding.enabled(&state));
        assert_eq!(
            A::Disconnect.disabled_reason(&state),
            "No active remote connection to disconnect."
        );
        assert_eq!(
            A::Reconnect.disabled_reason(&state),
            "The current connection cannot be reconnected."
        );
        assert_eq!(
            A::SaveSession.disabled_reason(&state),
            "Only manual connections can be saved."
        );
        assert_eq!(
            A::Encoding.disabled_reason(&state),
            "Character encoding is unavailable for the current connection."
        );

        // Every enabled flag is mirrored verbatim from the Host; no local
        // guess turns one button on because another is on.
        let mut host = state.clone();
        host.connection_toolbar = ConnectionToolbarState {
            disconnect_enabled: true,
            reconnect_enabled: false,
            save_session_enabled: true,
            encoding_enabled: false,
            encoding_id: "gbk".to_owned(),
        };
        assert!(A::Disconnect.enabled(&host));
        assert!(!A::Reconnect.enabled(&host));
        assert!(A::SaveSession.enabled(&host));
        assert!(!A::Encoding.enabled(&host));
        assert_eq!(host.connection_toolbar.encoding_id, "gbk");

        // Local-shell surfaces get the local encoding reason.
        let mut local = ShellState::default();
        local.tabs = vec![TabItem::new("t-new", "New Tab", TabMode::New)];
        local.active_tab = Some("t-new".to_owned());
        assert_eq!(
            A::Encoding.disabled_reason(&local),
            "Local terminals do not use character encoding."
        );
        let mut fallback = ShellState::default();
        let mut tab = TabItem::new("t-fb", "edge-01", TabMode::Terminal);
        tab.local_shell_fallback = true;
        tab.connected = false;
        tab.connection_badge = "disconnected".to_owned();
        fallback.tabs = vec![tab];
        fallback.active_tab = Some("t-fb".to_owned());
        assert_eq!(
            A::Encoding.disabled_reason(&fallback),
            "Local terminals do not use character encoding."
        );
    }

    #[test]
    fn quick_connect_form_actions_map_to_host_calls() {
        let call = |action: ShellAction| action.suggested_host_call().unwrap();
        let c = call(ShellAction::QuickConnectProtocol {
            protocol: "telnet".to_owned(),
        });
        assert_eq!(
            (c.method, c.args),
            ("set_quick_connect_protocol", vec!["telnet".to_owned()])
        );
        let c = call(ShellAction::QuickConnectField {
            field_id: "host".to_owned(),
            value: "edge-01".to_owned(),
        });
        assert_eq!(
            (c.method, c.args),
            (
                "update_quick_connect_field",
                vec!["host".to_owned(), "edge-01".to_owned()]
            )
        );
        assert_eq!(
            call(ShellAction::RefreshQuickConnectSerialPorts).method,
            "refresh_quick_connect_serial_ports"
        );
        assert_eq!(
            call(ShellAction::QuickConnectFormSubmit).method,
            "submit_quick_connect_form"
        );
        assert_eq!(
            call(ShellAction::QuickConnectSaveSession).method,
            "save_quick_connect_as_session"
        );
        assert_eq!(
            call(ShellAction::SaveActiveConnectionAsSession).method,
            "save_active_connection_as_session"
        );
        let c = call(ShellAction::SetActiveConnectionEncoding {
            id: "gbk".to_owned(),
        });
        assert_eq!(
            (c.method, c.args),
            ("set_active_connection_encoding", vec!["gbk".to_owned()])
        );
        assert!(ShellAction::QuickConnectFocus {
            focus: QuickConnectFocus::Submit
        }
        .suggested_host_call()
        .is_none());
    }

    #[test]
    fn quick_connect_text_fields_are_optimistic_and_choices_are_host_owned() {
        let mut state = ShellState::default();
        state.quick_connect.visible = true;
        state.quick_connect.protocol = "ssh".to_owned();
        state.quick_connect.fields = vec![
            QuickConnectField {
                id: "host".to_owned(),
                label: "Host".to_owned(),
                value: String::new(),
                kind: "text".to_owned(),
                placeholder: "example.com".to_owned(),
                options: Vec::new(),
            },
            QuickConnectField {
                id: "local_echo".to_owned(),
                label: "Local echo".to_owned(),
                value: "yes".to_owned(),
                kind: "choice".to_owned(),
                placeholder: String::new(),
                options: vec![
                    QuickConnectOption {
                        id: "yes".to_owned(),
                        label: "Yes".to_owned(),
                    },
                    QuickConnectOption {
                        id: "no".to_owned(),
                        label: "No".to_owned(),
                    },
                ],
            },
        ];
        state.quick_connect.normalize_focus();
        assert_eq!(
            state.quick_connect.focus,
            Some(QuickConnectFocus::Field("host".to_owned()))
        );

        // Protocol switch is not applied locally.
        assert!(!state.apply_local(&ShellAction::QuickConnectProtocol {
            protocol: "telnet".to_owned(),
        }));
        assert_eq!(state.quick_connect.protocol, "ssh");

        // Choice selection waits for the Host projection.
        assert!(!state.apply_local(&ShellAction::QuickConnectField {
            field_id: "local_echo".to_owned(),
            value: "no".to_owned(),
        }));
        assert_eq!(
            state.quick_connect.field("local_echo").unwrap().value,
            "yes"
        );
        assert!(!state.quick_connect.has_pending_fields());

        // Text edit updates the local value immediately, guarded by a pending
        // echo for that field only.
        assert!(state.apply_local(&ShellAction::QuickConnectField {
            field_id: "host".to_owned(),
            value: "e".to_owned(),
        }));
        assert!(state.apply_local(&ShellAction::QuickConnectField {
            field_id: "host".to_owned(),
            value: "ed".to_owned(),
        }));
        assert_eq!(state.quick_connect.field("host").unwrap().value, "ed");
        let pending = state.quick_connect.pending_fields.get("host").unwrap();
        assert_eq!(pending.value, "ed");
        assert!(pending.stale.contains(&"e".to_owned()));

        // Stale echo ("e") must not roll the field back; matching echo confirms.
        let stale = vec![
            QuickConnectField {
                id: "host".to_owned(),
                label: "Host".to_owned(),
                value: "e".to_owned(),
                kind: "text".to_owned(),
                placeholder: String::new(),
                options: Vec::new(),
            },
            state.quick_connect.fields[1].clone(),
        ];
        let mut next = state.clone();
        next.quick_connect
            .merge_host_fields("ssh".to_owned(), stale, false);
        assert_eq!(next.quick_connect.field("host").unwrap().value, "ed");
        assert_eq!(
            next.quick_connect
                .pending_fields
                .get("host")
                .map(|pending| pending.value.as_str()),
            Some("ed")
        );
        let confirmed = vec![
            QuickConnectField {
                id: "host".to_owned(),
                value: "ed".to_owned(),
                ..next.quick_connect.fields[0].clone()
            },
            next.quick_connect.fields[1].clone(),
        ];
        next.quick_connect
            .merge_host_fields("ssh".to_owned(), confirmed, false);
        assert_eq!(next.quick_connect.field("host").unwrap().value, "ed");
        assert!(!next.quick_connect.has_pending_fields());

        // Submit drops the echo guard so the Host outcome is accepted verbatim.
        state.apply_local(&ShellAction::QuickConnectField {
            field_id: "host".to_owned(),
            value: "edge".to_owned(),
        });
        assert!(!state.apply_local(&ShellAction::QuickConnectFormSubmit));
        assert!(!state.quick_connect.has_pending_fields());
        assert!(!state.apply_local(&ShellAction::QuickConnectSaveSession));
        assert!(!state.apply_local(&ShellAction::RefreshQuickConnectSerialPorts));
    }

    #[test]
    fn quick_connect_pending_echo_guard_is_per_field_and_host_values_converge() {
        fn field(id: &str, value: &str, kind: &str) -> QuickConnectField {
            QuickConnectField {
                id: id.to_owned(),
                label: id.to_owned(),
                value: value.to_owned(),
                kind: kind.to_owned(),
                placeholder: String::new(),
                options: Vec::new(),
            }
        }
        let mut state = ShellState::default();
        state.quick_connect.visible = true;
        state.quick_connect.protocol = "ssh".to_owned();
        state.quick_connect.fields = vec![
            field("host", "old.example", "text"),
            field("port", "", "text"),
            field("username", "", "text"),
        ];
        // Fast typing in two fields keeps one independent guard per field.
        for (id, value) in [
            ("host", "old.example2"),
            ("port", "2"),
            ("host", "old.example22"),
            ("port", "22"),
        ] {
            assert!(state.apply_local(&ShellAction::QuickConnectField {
                field_id: id.to_owned(),
                value: value.to_owned(),
            }));
        }
        assert_eq!(state.quick_connect.pending_fields.len(), 2);
        assert_eq!(
            state.quick_connect.field("host").unwrap().value,
            "old.example22"
        );
        assert_eq!(state.quick_connect.field("port").unwrap().value, "22");

        // Stale echoes for earlier in-flight values preserve the local text.
        state.quick_connect.merge_host_fields(
            "ssh".to_owned(),
            vec![
                field("host", "old.example2", "text"),
                field("port", "2", "text"),
                field("username", "", "text"),
            ],
            false,
        );
        assert_eq!(
            state.quick_connect.field("host").unwrap().value,
            "old.example22"
        );
        assert_eq!(state.quick_connect.field("port").unwrap().value, "22");

        // A Host-authored clear (a value not in that field's sent history)
        // wins immediately and drops only that field's guard.
        state.quick_connect.merge_host_fields(
            "ssh".to_owned(),
            vec![
                field("host", "", "text"),
                field("port", "2", "text"),
                field("username", "", "text"),
            ],
            false,
        );
        assert_eq!(state.quick_connect.field("host").unwrap().value, "");
        assert!(!state.quick_connect.pending_fields.contains_key("host"));
        assert_eq!(state.quick_connect.field("port").unwrap().value, "22");

        // Host normalisation (not an earlier value) is also authoritative.
        assert!(state.apply_local(&ShellAction::QuickConnectField {
            field_id: "username".to_owned(),
            value: "alice ".to_owned(),
        }));
        state.quick_connect.merge_host_fields(
            "ssh".to_owned(),
            vec![
                field("host", "", "text"),
                field("port", "22", "text"),
                field("username", "alice", "text"),
            ],
            false,
        );
        assert_eq!(
            state.quick_connect.field("username").unwrap().value,
            "alice"
        );
        assert!(!state.quick_connect.pending_fields.contains_key("username"));
        assert_eq!(state.quick_connect.field("port").unwrap().value, "22");
        // The same Host projection confirms port with its latest local value
        // "22", so that field's guard clears even though username normalised.
        assert!(!state.quick_connect.pending_fields.contains_key("port"));
        state.quick_connect.clear_pending_fields();

        // Even an ambiguous Host clear (same value as the initial empty field,
        // i.e. present in the stale history) converges after the bounded
        // tolerance instead of permanently overriding the Host.
        let mut converging = ShellState::default();
        converging.quick_connect.visible = true;
        converging.quick_connect.fields = vec![field("host", "", "text")];
        assert!(converging.apply_local(&ShellAction::QuickConnectField {
            field_id: "host".to_owned(),
            value: "typed".to_owned(),
        }));
        for _ in 0..QUICK_CONNECT_STALE_ECHO_LIMIT {
            converging.quick_connect.merge_host_fields(
                "ssh".to_owned(),
                vec![field("host", "", "text")],
                false,
            );
            assert_eq!(
                converging.quick_connect.field("host").unwrap().value,
                "typed"
            );
        }
        converging.quick_connect.merge_host_fields(
            "ssh".to_owned(),
            vec![field("host", "", "text")],
            false,
        );
        assert_eq!(converging.quick_connect.field("host").unwrap().value, "");
        assert!(!converging.quick_connect.has_pending_fields());

        // Submit / save / refresh and protocol switches drop every guard.
        for action in [
            ShellAction::QuickConnectFormSubmit,
            ShellAction::QuickConnectSaveSession,
            ShellAction::RefreshQuickConnectSerialPorts,
            ShellAction::QuickConnectProtocol {
                protocol: "telnet".to_owned(),
            },
        ] {
            assert!(state.apply_local(&ShellAction::QuickConnectField {
                field_id: "username".to_owned(),
                value: "alice".to_owned(),
            }));
            assert!(state.quick_connect.has_pending_fields());
            state.apply_local(&action);
            assert!(!state.quick_connect.has_pending_fields());
        }
        // Forced Host values (overlay/tab/protocol change or Host error)
        // replace the optimistic text and clear the guard.
        assert!(state.apply_local(&ShellAction::QuickConnectField {
            field_id: "username".to_owned(),
            value: "bob".to_owned(),
        }));
        state.quick_connect.merge_host_fields(
            "ssh".to_owned(),
            vec![
                field("host", "", "text"),
                field("port", "22", "text"),
                field("username", "host-value", "text"),
            ],
            true,
        );
        assert_eq!(
            state.quick_connect.field("username").unwrap().value,
            "host-value"
        );
        assert!(!state.quick_connect.has_pending_fields());
    }

    #[test]
    fn quick_connect_focus_order_wraps_and_serial_adds_refresh() {
        let mut state = ShellState::default();
        state.quick_connect.visible = true;
        state.quick_connect.protocol = "telnet".to_owned();
        state.quick_connect.fields = vec![
            QuickConnectField {
                id: "host".to_owned(),
                value: "h".to_owned(),
                kind: "text".to_owned(),
                ..QuickConnectField::default()
            },
            QuickConnectField {
                id: "local_echo".to_owned(),
                value: "yes".to_owned(),
                kind: "choice".to_owned(),
                options: vec![QuickConnectOption {
                    id: "yes".to_owned(),
                    label: "Yes".to_owned(),
                }],
                ..QuickConnectField::default()
            },
        ];
        state.quick_connect.normalize_focus();
        assert_eq!(
            state.quick_connect.focus,
            Some(QuickConnectFocus::Field("host".to_owned()))
        );
        let expected = vec![
            QuickConnectFocus::Protocol("ssh".to_owned()),
            QuickConnectFocus::Protocol("telnet".to_owned()),
            QuickConnectFocus::Protocol("serial".to_owned()),
            QuickConnectFocus::Field("host".to_owned()),
            QuickConnectFocus::Field("local_echo".to_owned()),
            QuickConnectFocus::Submit,
            QuickConnectFocus::SaveAsSession,
            QuickConnectFocus::Dismiss,
        ];
        assert_eq!(state.quick_connect.focus_stops(), expected);
        // Tab steps forward from the default text field through the form and
        // wraps back to SSH.
        let mut focus = state.quick_connect.focus.clone();
        let mut visited = vec![focus.clone().unwrap()];
        for _ in 1..expected.len() {
            state.quick_connect.focus_step(true);
            focus = state.quick_connect.focus.clone();
            visited.push(focus.clone().unwrap());
        }
        let mut ordered = expected.clone();
        ordered.rotate_left(3); // starts at Field("host")
        assert_eq!(visited, ordered);
        state.quick_connect.focus_step(true);
        assert_eq!(
            state.quick_connect.focus,
            Some(QuickConnectFocus::Field("host".to_owned()))
        );
        // Serial adds the refresh-ports stop before the action buttons.
        state.quick_connect.protocol = "serial".to_owned();
        state.quick_connect.fields.clear();
        let serial = state.quick_connect.focus_stops();
        let refresh = serial
            .iter()
            .position(|stop| *stop == QuickConnectFocus::RefreshSerialPorts)
            .expect("serial refresh stop");
        assert_eq!(serial[refresh + 1], QuickConnectFocus::Submit);
        // Invalid stop cannot be focused through the local action.
        assert!(!state.apply_local(&ShellAction::QuickConnectFocus {
            focus: QuickConnectFocus::Field("missing".to_owned()),
        }));
    }

    #[test]
    fn tab_local_shell_fallback_maps_disconnected_badge() {
        let tab = TabItem::new("t-fb", "edge-01", TabMode::Terminal);
        assert!(!tab.local_shell_fallback);
        assert_eq!(tab.connection_badge, "");
        let mut tab = tab;
        tab.local_shell_fallback = true;
        tab.connection_badge = "disconnected".to_owned();
        tab.connected = false;
        assert!(tab.local_shell_fallback);
        assert_eq!(tab.connection_badge, "disconnected");
        // The Host title/custom title is kept verbatim; fallback state does not
        // rewrite it.
        assert_eq!(tab.title, "edge-01");
    }
}

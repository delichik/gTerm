//! `gterm-ui`: the GPUI desktop shell binary.
//!
//! This binary owns only the UI process: one or more real native OS windows
//! (GPUI `Window`s), each with its own `ShellView` entity, sharing one Host
//! attachment through a single blocking IPC worker (`host_worker`) talking to
//! the already-running Host over `host-bridge.json`. It never starts a Host and
//! never parses terminals itself: terminal frames come from Host snapshots
//! through the native `yshell-terminal` renderer.
//!
//! # Multi-window (Stage B / B2)
//!
//! * Every main window is a real top-level OS window with the **native OS
//!   titlebar** (D47: no custom caption/drag strip). The Host is the only owner
//!   of window ids (`allocate_window`, `move_tab_to_new_window`,
//!   `main_window_id`, ...); the worker polls `projection_for_window(id)` +
//!   active/secondary snapshots per Host window id and the pump routes every
//!   event to the matching window view.
//! * File > New Window (`HostCommand::AllocateWindow`) and the tab context
//!   menu's Move to New Window / Move to Main Window are the real entry points.
//!   A second `yshell` launch arrives as the Host `OpenWindow` notification and
//!   allocates a real window too.
//! * Native close (OS X) and the legacy `ShellAction::CloseWindow` ask the Host
//!   `request_close_window`; the window is removed only after the Host's
//!   decision is confirmed (`view/window_manager.rs`: Host-pending per-window
//!   `confirm_close`, or the Shell-local last-window quit prompt).
//! * Independent native OS tool windows (`view/tool_window.rs`, D47) — Stage
//!   D / S1: Settings, Logging, Find, Sessions Manager, Known Hosts, Proxies,
//!   Terminal Styles, Private Keys, Session Editor, Folder Editor and the Auth
//!   prompts. One native window per kind. Host-projected dialogs open/close
//!   from the authoritative projection (`ensure_projected_tool_windows` /
//!   `sync_tool_windows_lifecycle`); Find / Sessions Manager open from their
//!   menu/action handler. While a kind is hosted natively the main window
//!   suppresses that in-shell overlay and stays usable
//!   (`sync_native_tool_ownership`). Quick Connect, About, window/close
//!   confirmations, Quick Commands dialogs and the SFTP sub-dialogs remain
//!   in-shell in the main window.
//! * Plain Ctrl+Q is an ordinary keymap command (`app.quit`, App scope,
//!   docs/design/shortcuts.md) resolved by the main window's single key router.
//!   There is no GPUI `KeyBinding` / `intercept_keystrokes` pre-dispatch guard:
//!   modal/popup handlers consume the key before the router, tool windows own
//!   their own keys, and Quick Connect / Dock keep the existing pass-through.
//! * All other keyboard / IME / clipboard / pointer behaviour of a main window
//!   is the existing single-window implementation, now per window. Before any
//!   input the binary tells the Host `focus_window([id])` so Host tab/session
//!   actions always target the interactive window.

// GUI subsystem: never show a console window for the GPUI Shell (it has no
// stdout CLI; its only arguments are `--config-dir` / attach protocol).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod assets;
mod host_worker;
mod terminal_frame;
mod terminal_input;
mod terminal_links;
mod terminal_pointer;
mod terminal_scrollbar;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    point, prelude::*, px, size, AnyWindowHandle, App, Bounds, ClipboardItem, Entity, ScrollDelta,
    TitlebarOptions, Window, WindowBounds, WindowId, WindowKind, WindowOptions,
};
use gpui_platform::application;
use serde_json::Value;
use yshell_gpui_host::WireTerminalSnapshot;
use yshell_gpui_wire::ShellProjection;

use host_worker::{CloseWindowAction, HostCommand, HostEvent, HostWorker};
use terminal_frame::{state_from_projection, terminal_input_state, TerminalPainter};
use terminal_input::{
    claims_keydown, map_key, paste_ui_call, GpuiKey, TerminalInputAction, TerminalInputState,
    WheelDelta, WheelScroll,
};
use terminal_pointer::TerminalPointerCommand;
use view::sessions_manager::{folder_ids_of, locate_created_folder};
use view::tool_window::{
    place_window_rect, tool_window_size_needs_correction, PlacementRect, ToolWindowKind,
    TOOL_WINDOW_MARGIN, TOOL_WINDOW_SIZE_TOLERANCE,
};
use view::{
    HostArg, SessionTreeRow, ShellAction, ShellState, ShellView, TerminalSlot, WorkspaceContent,
};

/// GPUI event-pump cadence while the worker has no events ready.
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(16);
/// Terminal viewport re-sync cadence (DPI / appearance changes can alter cell
/// metrics without a Host-dirty tick).
const VIEWPORT_SYNC_INTERVAL: Duration = Duration::from_millis(192);

/// The current terminal frame ready to hand to the view, at its natural
/// logical size and with the Host-rendered surface background.
fn terminal_slot(painter: &TerminalPainter) -> TerminalSlot {
    let Some(image) = painter.image() else {
        return TerminalSlot::Empty;
    };
    let Some((logical_width, logical_height)) = painter.logical_size() else {
        return TerminalSlot::Empty;
    };
    TerminalSlot::Image {
        image,
        logical_width,
        logical_height,
        cell_size: painter.cell_size(),
        background: painter.background(),
        // Stage F / task-4: Host cursor cell, used by the view's inline IME
        // preedit overlay and the candidate-window placement hint.
        cursor: painter.cursor(),
        links: painter.links(),
    }
}

/// Whether the projection renders a real multi-leaf split workspace (same rule
/// as `SplitWorkspaceState::is_split`: active split with at least two leaves).
fn split_is_rendered(projection: &ShellProjection) -> bool {
    projection.workspace_split.active && projection.workspace_split.leaves.len() > 1
}

/// The focused leaf of a rendered split, mirroring
/// `SplitWorkspaceState::focused_leaf`: the Host's per-leaf `focused` flag
/// first, then the leaf whose `pane_id` matches `focused_pane`. `None` when the
/// projection is not a rendered split (the single-pane workspace uses the
/// primary slot anyway).
fn focused_split_pane(projection: &ShellProjection) -> Option<i32> {
    if !split_is_rendered(projection) {
        return None;
    }
    let split = &projection.workspace_split;
    split
        .leaves
        .iter()
        .find(|leaf| leaf.focused)
        .or_else(|| {
            split
                .leaves
                .iter()
                .find(|leaf| leaf.pane_id == split.focused_pane)
        })
        .map(|leaf| leaf.pane_id)
}

/// A split leaf's frames are carried by the primary painter/terminal slot when
/// it is the focused leaf: leaf events for it would only rasterize an unused
/// second bitmap.
fn leaf_carried_by_primary(projection: Option<&ShellProjection>, pane_id: i32) -> bool {
    projection.and_then(focused_split_pane) == Some(pane_id)
}

/// A pane the new projection still renders as a live terminal leaf (the same
/// rule the Host worker uses before fetching a leaf frame: real terminal
/// leaves, plus New Tab leaves backed by a live local shell). A pane that was
/// closed or switched to a non-terminal mode must never be re-seeded from the
/// previous focused pane's stale primary snapshot.
fn split_leaf_is_live_terminal(projection: &ShellProjection, pane_id: i32) -> bool {
    split_is_rendered(projection)
        && projection
            .workspace_split
            .leaves
            .iter()
            .any(|leaf| leaf.pane_id == pane_id && leaf.has_terminal_frame())
}

fn config_dir_from_args() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config-dir" {
            if let Some(value) = args.next() {
                return Some(PathBuf::from(value));
            }
        } else if let Some(value) = arg.strip_prefix("--config-dir=") {
            return Some(PathBuf::from(value));
        }
    }
    None
}

fn default_config_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.is_empty() {
            return PathBuf::from(profile).join("Documents").join("gTerm");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("yshell");
        }
    }
    PathBuf::from("yshell-config")
}

fn send_ui_call(worker: &HostWorker, method: &str, args: Value) {
    worker.send(HostCommand::UiCall {
        method: method.to_owned(),
        args,
    });
}

/// Translate one view action into the Host UI call the worker sends.
///
/// Most actions come from the string-argument `ShellAction::suggested_host_call`
/// table. Special cases handled here:
///
/// * `ConfirmCloseTabs { dont_ask }` -> `confirm_close_tabs_with([dont_ask])`
///   with a **JSON boolean**. The Host decodes `arg_bool`; sending the string
///   `"true"`/`"false"` (what the generic string bridge would do with the
///   `suggested_host_call` placeholder) is rejected. Never encode this bool as
///   text.
/// * `CancelCloseTabs` -> `cancel_close_tabs([])`.
/// * `QuickConnectSubmit`: `ShellView::dispatch` rewrites a bare submit (Enter
///   in the Quick Connect field / the Connect button) into
///   `QuickConnectSubmitTarget` carrying the input that was current when the
///   action was dispatched, so this handler never reads the `ShellView` entity
///   (reading it back while it is being updated panics). The bare variant is
///   only a defensive fallback for a direct handler call that bypassed
///   `dispatch`: with no view read available it must not guess an input, so it
///   sends nothing. Do not reintroduce an entity read here.
/// * `SetSplitRatio { split_id, ratio_permille }` (B1): the Host decodes
///   `arg_i32` + `arg_f32`, so the ratio must be a JSON float
///   (`ratio_permille / 1000.0`), never an integer/string.
/// * Toolbar and Quick Connect form intents (`DisconnectActiveSession`,
///   `ReconnectActiveSession`, `SaveActiveConnectionAsSession`,
///   `SetActiveConnectionEncoding { id }`, `QuickConnectProtocol { protocol }`,
///   `QuickConnectField { field_id, value }`, `RefreshQuickConnectSerialPorts`,
///   `QuickConnectFormSubmit`, `QuickConnectSaveSession`) arrive through
///   `suggested_host_call` and keep JSON string arguments. Settings'
///   `set_new_page_quick_connect([bool])` arrives as a typed `HostUiCall` with
///   `HostArg::Bool`, which this function encodes as a JSON boolean.
///
/// Multi-window actions (`NewWindow`, `MoveTabToNewWindow`,
/// `MoveTabToMainWindow`, window close confirm/cancel) are handled in
/// `handle_main_action` because they need the dispatching window's Host id.
fn host_call_for_action(action: &ShellAction) -> Option<(&'static str, Value)> {
    match action {
        ShellAction::QuickConnectSubmit => None,
        ShellAction::QuickConnectSubmitTarget { target } => Some((
            "handle_quick_connect",
            Value::Array(vec![Value::String(target.clone())]),
        )),
        ShellAction::ConfirmCloseTabs { dont_ask } => Some((
            "confirm_close_tabs_with",
            Value::Array(vec![Value::Bool(*dont_ask)]),
        )),
        ShellAction::CancelCloseTabs => Some(("cancel_close_tabs", Value::Array(Vec::new()))),
        ShellAction::SetSplitRatio {
            split_id,
            ratio_permille,
        } => Some((
            "set_split_ratio",
            Value::Array(vec![
                serde_json::json!(*split_id),
                serde_json::json!(f64::from(*ratio_permille) / 1000.0),
            ]),
        )),
        ShellAction::HostUiCall { method, args } => Some((
            *method,
            Value::Array(
                args.iter()
                    .map(|arg| match arg {
                        HostArg::Str(value) => Value::String(value.clone()),
                        HostArg::Bool(value) => Value::Bool(*value),
                        HostArg::Int(value) => Value::from(*value),
                        HostArg::StrList(values) => Value::Array(
                            values
                                .iter()
                                .map(|value| Value::String(value.clone()))
                                .collect(),
                        ),
                    })
                    .collect(),
            ),
        )),
        other => other.suggested_host_call().map(|call| {
            (
                call.method,
                Value::Array(
                    call.args
                        .iter()
                        .map(|arg| Value::String(arg.clone()))
                        .collect(),
                ),
            )
        }),
    }
}

/// Tell the Host which viewport/grid a window currently has. The Host owns the
/// PTY size and the terminal snapshot dimensions; we only report the measured
/// workspace and renderer metrics, exactly like the Slint Shell's
/// `sync_window_viewport`. The window id is the Host-allocated id for the
/// window whose workspace was measured (per-window PTY sizing).
fn sync_window_viewport(
    worker: &HostWorker,
    window_id: u64,
    last_sync: &mut Option<(u16, u16, f32)>,
    columns: u16,
    rows: u16,
    scale: f32,
) {
    let key = (columns, rows, scale);
    if *last_sync == Some(key) {
        return;
    }
    *last_sync = Some(key);
    send_ui_call(worker, "note_ui_scale_factor", serde_json::json!([scale]));
    send_ui_call(
        worker,
        "note_terminal_viewport_size",
        serde_json::json!([columns, rows]),
    );
    send_ui_call(
        worker,
        "sync_window_terminal_size",
        serde_json::json!([window_id, columns, rows]),
    );
}

// ---------------------------------------------------------------------------
// Shared multi-window UI state
// ---------------------------------------------------------------------------

/// One real main window: its GPUI root view plus the per-window terminal
/// rendering state owned by the event pump.
struct MainWindow {
    handle: AnyWindowHandle,
    view: Entity<ShellView>,
    input_state: Rc<Cell<TerminalInputState>>,
    painter: TerminalPainter,
    secondary_painter: TerminalPainter,
    /// Stage F (Q7): one terminal painter per split leaf pane id (all leaves,
    /// including the focused one; the focused leaf is still painted from
    /// `painter`). Non-focused leaves render their own entry, never a shared
    /// secondary frame.
    leaf_painters: BTreeMap<i32, TerminalPainter>,
    latest_projection: Option<ShellProjection>,
    last_viewport_sync: Option<(u16, u16, f32)>,
    last_secondary_viewport_sync: Option<(u16, u16, f32)>,
    /// Stage F (Q7): last PTY viewport sync key per split leaf pane id.
    last_leaf_viewport_sync: BTreeMap<i32, (u16, u16, f32)>,
    /// Stage F (Q7): session key of each leaf's last installed snapshot; a
    /// different session forces a fresh PTY size sync for that leaf.
    leaf_session_keys: BTreeMap<i32, String>,
    last_session_key: Option<String>,
    last_repaint_check: Instant,
    /// Guard for the native-close round trip: `true` from the moment the OS X
    /// (or `ShellAction::CloseWindow`) asks the Host until the Host-pending
    /// close prompt is gone / the local quit prompt is cancelled / the window
    /// closes. Repeated X clicks while `true` are ignored.
    close_request_pending: Rc<Cell<bool>>,
    /// Set when the Host answered `confirm_close` (per-window pending flag).
    /// Once such a projection is observed, a later projection without the flag
    /// (cancel) releases `close_request_pending`.
    close_prompt_armed: bool,
    /// We already asked the Host to classify closing this emptied non-main
    /// window (one request per window).
    empty_close_requested: bool,
    /// The current Host `window_close_requested` episode (last tab closed) has
    /// already been acted on. Reset when the flag drops so a later last-tab
    /// close can request the window close again.
    window_close_notified: bool,
}

/// One independent native tool window (D47).
struct ToolSlot {
    handle: AnyWindowHandle,
    view: Entity<ShellView>,
    /// Task-86: last content-fitted logical size applied to this native window
    /// (Auth resizes between compact password / taller multi-method prompts).
    last_size: Option<(f32, f32)>,
    /// Host window id of the main window that owns this tool surface (the
    /// projection / prompt / close decision this window presents belongs to
    /// it). `None` only if the owning main window vanished while the tool
    /// window was being built. Stage E / E5: Host calls from a tool window
    /// first re-focus this owner, projections only refresh the owner's tool
    /// windows, and per-window confirmations target the owner id.
    owner: Option<u64>,
}

/// Main-thread shared state between the window builders, the action handlers
/// and the event pump. All fields are only touched on the GPUI foreground
/// thread.
#[derive(Default)]
struct SharedUi {
    worker: Option<Rc<HostWorker>>,
    /// Stage D / S1: the most recently received Host projection (any window).
    /// Seeds newly built native tool windows so they start from the same
    /// authoritative state that made their dialog visible, instead of whichever
    /// window's older cached projection happens to be first.
    latest_projection: Option<ShellProjection>,
    /// Live main windows by Host window id (BTreeMap → smallest id = main).
    main_windows: BTreeMap<u64, MainWindow>,
    /// GPUI window id → Host window id (for the `on_window_closed` cleanup).
    gpui_to_host: BTreeMap<WindowId, u64>,
    /// Independent native tool windows by kind (one instance per kind).
    tool_windows: BTreeMap<ToolWindowKind, ToolSlot>,
    /// GPUI window id → tool kind.
    gpui_to_tool: BTreeMap<WindowId, ToolWindowKind>,
    /// Latest Host projection per window id. Used to seed a window whose
    /// projection arrived before its GPUI build closure ran.
    cached_projections: BTreeMap<u64, ShellProjection>,
    /// Latest primary / secondary terminal snapshots per window id (same
    /// late-build seeding). Written only while the GPUI window has not been
    /// built yet, then taken by `build_main_window` and shared as `Arc` with
    /// the painter so seeding never deep-clones the cell grid.
    cached_snapshots: BTreeMap<u64, Option<Arc<WireTerminalSnapshot>>>,
    cached_secondary_snapshots: BTreeMap<u64, Option<Arc<WireTerminalSnapshot>>>,
    /// Stage F (Q7): latest per-split-leaf snapshots per window id, keyed by
    /// Host pane id (late-build seeding, parallel to `cached_snapshots`).
    cached_leaf_snapshots: BTreeMap<u64, BTreeMap<i32, Option<Arc<WireTerminalSnapshot>>>>,
    /// Host window ids whose GPUI window build is in flight.
    opening: BTreeSet<u64>,
    /// Tool kinds whose native window build is in flight.
    opening_tools: BTreeSet<ToolWindowKind>,
    /// Host window ids already closed on the GPUI side: events the worker still
    /// emits for them before it processes `ForgetWindow` are ignored.
    forgotten: BTreeSet<u64>,
    /// Host window id most recently reported with `focus_window`.
    last_focused: Option<u64>,
    /// A Sessions-Manager-originated New Folder waiting to return to the
    /// manager (reopen after Folder Editor save/cancel/Esc/X; when a folder
    /// was created, clear search / expand / select it and reveal its row).
    /// `None` for main-menu New Folder and every other flow.
    pending_folder_manager_return: Option<PendingFolderManagerReturn>,
}

type Shared = Rc<RefCell<SharedUi>>;

/// How long a Sessions-Manager-originated New Folder waits for the Host to
/// project the new-folder Folder Editor. When it never appears (e.g.
/// `open_new_folder_editor` failed), the pending return is dropped and the
/// manager reopened so the user is not left outside it.
const FOLDER_RETURN_EDITOR_OPEN_TIMEOUT: Duration = Duration::from_secs(6);
/// How long the locate / select round-trips for a created folder may take
/// before the manager is reopened anyway (never stuck outside the manager).
const FOLDER_RETURN_FINISH_TIMEOUT: Duration = Duration::from_secs(4);
/// Host `folder_editor_status_kind_text` set only by a successful
/// `save_new_folder_editor` (reset when a new-folder draft opens/edits, never
/// set by cancel), so a closing Folder Editor carrying it created a folder.
const FOLDER_EDITOR_CREATED_STATUS_KIND: &str = "folder-defaults-created";

/// Phase of the Sessions Manager New Folder return state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FolderReturnPhase {
    /// `open_new_folder_editor` sent; waiting for the Host projection that
    /// shows the new-folder Folder Editor (`visible && is_new`).
    AwaitingEditor,
    /// The new-folder Folder Editor is/was visible; waiting for its close.
    EditorOpen,
    /// The editor created a folder. The Host is clearing search / expanding
    /// folders; waiting for the owner projection that carries the new row.
    LocatingCreated { created_name: String },
    /// `select_saved_session_by_id` sent; waiting for the selected row.
    SelectingCreated { folder_id: String },
}

/// Pending return armed only by a New Folder action emitted from the Sessions
/// Manager tool window. One at a time; the latest manager action replaces an
/// older unfinished return.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingFolderManagerReturn {
    /// Host id of the main window the manager belonged to (projection owner).
    owner: u64,
    /// `None` = tree root (toolbar / blank-area New Folder), `Some(id)` =
    /// inside that folder (folder context menu New Folder Here).
    parent_id: Option<String>,
    /// Folder ids visible in the owner projection when the manager action was
    /// emitted; a newly created folder id is never in this snapshot.
    before_folder_ids: BTreeSet<String>,
    phase: FolderReturnPhase,
    /// When the current finish phase was entered (finish timeout anchor).
    phase_since: Instant,
    /// When the manager action was emitted (editor-open timeout anchor).
    sent_at: Instant,
}

/// Side effects of advancing the return state machine; executed by the pump
/// (the pure transition itself sends nothing and touches no window).
#[derive(Debug, Clone, PartialEq, Eq)]
enum FolderReturnEffect {
    /// Host `update_session_search([""])` (only when the query is non-empty).
    ClearSessionSearch,
    /// Host `expand_all_saved_folders([])`.
    ExpandAllFolders,
    /// Host `select_saved_session_by_id([folder_id])`.
    SelectFolder(String),
    /// Reopen the Sessions Manager for the pending owner (and clear pending).
    ReopenManager,
}

/// Parent folder a manager New Folder action targets: `Some(None)` = root,
/// `Some(Some(parent_id))` = New Folder Here inside that folder, `None` for
/// every other action.
fn new_folder_parent_for_action(action: &ShellAction) -> Option<Option<String>> {
    match action {
        ShellAction::NewFolder => Some(None),
        ShellAction::NewFolderIn { parent_id, .. } => Some(Some(parent_id.clone())),
        _ => None,
    }
}

/// Build the pending return for a New Folder action, but only when it came
/// from the Sessions Manager tool window for a known owner main window. The
/// main menu and every other window/action return `None`, so they never
/// trigger a manager reopen.
fn arm_folder_manager_return(
    kind: ToolWindowKind,
    owner: Option<u64>,
    action: &ShellAction,
    before_tree: &[SessionTreeRow],
    now: Instant,
) -> Option<PendingFolderManagerReturn> {
    if kind != ToolWindowKind::SessionsManager {
        return None;
    }
    let parent_id = new_folder_parent_for_action(action)?;
    let owner = owner?;
    Some(PendingFolderManagerReturn {
        owner,
        parent_id,
        before_folder_ids: folder_ids_of(before_tree),
        phase: FolderReturnPhase::AwaitingEditor,
        phase_since: now,
        sent_at: now,
    })
}

/// If the Host rejected `open_new_folder_editor` while the return is still
/// waiting for the editor, drop the pending return and return the owner so the
/// manager can be reopened at once. Any other error / phase keeps the state
/// untouched.
fn folder_return_on_open_error(
    pending: &mut Option<PendingFolderManagerReturn>,
    message: &str,
) -> Option<u64> {
    if !message.starts_with("open_new_folder_editor:") {
        return None;
    }
    let current = pending.as_ref()?;
    if current.phase != FolderReturnPhase::AwaitingEditor {
        return None;
    }
    let owner = current.owner;
    *pending = None;
    Some(owner)
}

/// The view-model rows of a Host projection, identical to what
/// `set_state` writes into `ShellState::session_tree`.
fn session_tree_of_projection(projection: &ShellProjection) -> Vec<SessionTreeRow> {
    projection
        .session_tree_rows
        .iter()
        .map(|row| SessionTreeRow {
            kind: row.kind.clone(),
            depth: row.depth,
            label: row.label.clone(),
            detail: row.detail.clone(),
            id: row.id.clone(),
            expanded: row.expanded,
            selected: row.selected,
            icon_name: row.icon_name.clone(),
            session_type: row.session_type.clone(),
        })
        .collect()
}

/// Pure transition for the manager New Folder return. Advances `pending`
/// against the owner's latest projection and returns the effects to execute.
/// `pending` is consumed (set to `None`) when the manager should reopen or the
/// return is abandoned.
fn advance_pending_folder_manager_return(
    pending: &mut Option<PendingFolderManagerReturn>,
    projection: Option<&ShellProjection>,
    now: Instant,
) -> Vec<FolderReturnEffect> {
    let Some(current) = pending.as_ref().cloned() else {
        return Vec::new();
    };
    let phase_elapsed = now.saturating_duration_since(current.phase_since);
    match current.phase.clone() {
        FolderReturnPhase::AwaitingEditor => {
            if let Some(proj) = projection {
                if proj.folder_editor_visible && proj.folder_editor_is_new {
                    if let Some(p) = pending.as_mut() {
                        p.phase = FolderReturnPhase::EditorOpen;
                        p.phase_since = now;
                    }
                    return Vec::new();
                }
            }
            // An existing edit-mode editor (`folder_editor_is_new == false`)
            // is never taken for the new-folder editor requested here.
            if now.saturating_duration_since(current.sent_at) >= FOLDER_RETURN_EDITOR_OPEN_TIMEOUT {
                *pending = None;
                return vec![FolderReturnEffect::ReopenManager];
            }
            Vec::new()
        }
        FolderReturnPhase::EditorOpen => {
            let Some(proj) = projection else {
                return Vec::new();
            };
            if proj.folder_editor_visible {
                return Vec::new();
            }
            if proj.folder_editor_status_kind_text != FOLDER_EDITOR_CREATED_STATUS_KIND {
                // Cancel / Esc / X (or a validation-error draft): nothing was
                // created, so return to the manager with search/selection
                // untouched.
                *pending = None;
                return vec![FolderReturnEffect::ReopenManager];
            }
            let created_name = proj.folder_editor_status_param_1_text.clone();
            if proj.session_search_text.trim().is_empty() {
                let tree = session_tree_of_projection(proj);
                if let Some(folder_id) = locate_created_folder(
                    &tree,
                    &created_name,
                    current.parent_id.as_deref(),
                    &current.before_folder_ids,
                ) {
                    if tree
                        .iter()
                        .any(|row| row.is_folder() && row.id == folder_id && row.selected)
                    {
                        *pending = None;
                        return vec![FolderReturnEffect::ReopenManager];
                    }
                    if let Some(p) = pending.as_mut() {
                        p.phase = FolderReturnPhase::SelectingCreated {
                            folder_id: folder_id.clone(),
                        };
                        p.phase_since = now;
                    }
                    return vec![FolderReturnEffect::SelectFolder(folder_id)];
                }
            }
            // The new folder is hidden by the search filter / a collapsed
            // tree, or its row has not arrived yet: clear search when needed,
            // expand all folders, then locate it in the next projection.
            let mut effects = Vec::new();
            if !proj.session_search_text.trim().is_empty() {
                effects.push(FolderReturnEffect::ClearSessionSearch);
            }
            effects.push(FolderReturnEffect::ExpandAllFolders);
            if let Some(p) = pending.as_mut() {
                p.phase = FolderReturnPhase::LocatingCreated { created_name };
                p.phase_since = now;
            }
            effects
        }
        FolderReturnPhase::LocatingCreated { created_name } => {
            if let Some(proj) = projection {
                if !proj.folder_editor_visible && proj.session_search_text.trim().is_empty() {
                    let tree = session_tree_of_projection(proj);
                    if let Some(folder_id) = locate_created_folder(
                        &tree,
                        &created_name,
                        current.parent_id.as_deref(),
                        &current.before_folder_ids,
                    ) {
                        if tree
                            .iter()
                            .any(|row| row.is_folder() && row.id == folder_id && row.selected)
                        {
                            *pending = None;
                            return vec![FolderReturnEffect::ReopenManager];
                        }
                        if let Some(p) = pending.as_mut() {
                            p.phase = FolderReturnPhase::SelectingCreated {
                                folder_id: folder_id.clone(),
                            };
                            p.phase_since = now;
                        }
                        return vec![FolderReturnEffect::SelectFolder(folder_id)];
                    }
                }
            }
            if phase_elapsed >= FOLDER_RETURN_FINISH_TIMEOUT {
                *pending = None;
                return vec![FolderReturnEffect::ReopenManager];
            }
            Vec::new()
        }
        FolderReturnPhase::SelectingCreated { folder_id } => {
            if let Some(proj) = projection {
                if !proj.folder_editor_visible && proj.session_search_text.trim().is_empty() {
                    let tree = session_tree_of_projection(proj);
                    if tree
                        .iter()
                        .any(|row| row.is_folder() && row.id == folder_id && row.selected)
                    {
                        *pending = None;
                        return vec![FolderReturnEffect::ReopenManager];
                    }
                }
            }
            if phase_elapsed >= FOLDER_RETURN_FINISH_TIMEOUT {
                *pending = None;
                return vec![FolderReturnEffect::ReopenManager];
            }
            Vec::new()
        }
    }
}

fn worker_of(shared: &Shared) -> Rc<HostWorker> {
    shared
        .borrow()
        .worker
        .clone()
        .expect("worker is installed before any window opens")
}

/// Tell the Host which window the user is interacting with before any Host
/// action from that window, so Host tab/session methods target its active tab.
/// Sent at most once per focus change (key/pointer/IME/actions all call this).
fn focus_host_window(host_id: u64, worker: &HostWorker, shared: &Shared) {
    let changed = {
        let mut state = shared.borrow_mut();
        if state.last_focused == Some(host_id) {
            false
        } else {
            state.last_focused = Some(host_id);
            true
        }
    };
    if changed {
        send_ui_call(worker, "focus_window", serde_json::json!([host_id]));
    }
}

// ---------------------------------------------------------------------------
// Main windows
// ---------------------------------------------------------------------------

fn open_main_window(app: &mut App, host_id: u64, shared: &Shared) {
    {
        let mut state = shared.borrow_mut();
        if state.main_windows.contains_key(&host_id) || state.forgotten.contains(&host_id) {
            return;
        }
        if !state.opening.insert(host_id) {
            return;
        }
    }
    let worker = worker_of(shared);
    let shared_for_build = shared.clone();
    let bounds = if host_id == host_worker::WINDOW_ID {
        Bounds::centered(None, size(px(1280.0), px(800.0)), app)
    } else {
        // Cascade secondary windows from the primary monitor's centred bounds.
        let mut bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), app);
        let offset = 36.0 * f32::from(u8::try_from(host_id.min(8)).unwrap_or(8));
        bounds.origin.x += px(offset);
        bounds.origin.y += px(offset);
        bounds
    };
    let task = app.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // D47: native OS titlebar only. No custom chrome / drag strip.
            titlebar: Some(TitlebarOptions {
                title: Some("gTerm".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(720.0), px(480.0))),
            ..Default::default()
        },
        move |window, cx| build_main_window(window, cx, host_id, worker, shared_for_build),
    );
    task.detach_and_log_err(app);
}

fn build_main_window(
    window: &mut Window,
    cx: &mut App,
    host_id: u64,
    worker: Rc<HostWorker>,
    shared: Shared,
) -> Entity<ShellView> {
    // The snapshot maps are late-build seeds only: take them (Arc-shared, so
    // the first repaint does not deep-clone the grid) and drop the seed entries
    // so a built window no longer retains these build-only copies.
    let (cached_projection, cached_snapshot, cached_secondary, cached_leaf_snapshots) = {
        let mut state = shared.borrow_mut();
        let cached_projection = state.cached_projections.get(&host_id).cloned();
        let cached_snapshot = state.cached_snapshots.remove(&host_id).flatten();
        let cached_secondary = state.cached_secondary_snapshots.remove(&host_id).flatten();
        let cached_leaf_snapshots = state
            .cached_leaf_snapshots
            .remove(&host_id)
            .unwrap_or_default();
        (
            cached_projection,
            cached_snapshot,
            cached_secondary,
            cached_leaf_snapshots,
        )
    };
    let initial_state = cached_projection
        .as_ref()
        .map(|projection| state_from_projection(projection, &ShellState::default()))
        .unwrap_or_default();
    let view: Entity<ShellView> = cx.new(|cx| ShellView::with_state(cx, initial_state));
    // Plugin prompt ownership: this main window's Host id, plus an initial
    // `plugin_ui_asset` fetch when the cached projection already shows a prompt
    // with an image.
    let asset_request = view.update(cx, |this, _cx| {
        this.set_host_window_id(host_id);
        this.take_plugin_asset_request()
    });
    if let Some((asset_id, revision)) = asset_request {
        worker.send(HostCommand::PluginUiAsset { asset_id, revision });
    }
    // Resolve the chrome theme from Host app-theme fields + live OS light/dark
    // flag; keep observing so an OS theme switch repaints even when idle.
    view.update(cx, |this, cx| this.observe_appearance(window, cx));
    let handle = window.window_handle();

    // Seed the painters with the window's current DPI before the first frame.
    // The periodic sync below keeps it current, but wheel pixel deltas can
    // arrive before that sync; without this initial scale the logical cell
    // height would be wrong on high-DPI displays until the next tick.
    let initial_scale = window.scale_factor();
    let mut painter = TerminalPainter::new();
    painter.set_scale(initial_scale);
    let mut secondary_painter = TerminalPainter::new();
    secondary_painter.set_scale(initial_scale);
    let mut initial_primary_slot = TerminalSlot::Empty;
    let mut initial_secondary_slot = TerminalSlot::Empty;
    // Stage F (Q7): rebuild one painter + slot per split leaf from the cached
    // per-leaf snapshots (seed only; live frames keep arriving via
    // `HostEvent::LeafSnapshot`).
    let mut leaf_painters: BTreeMap<i32, TerminalPainter> = BTreeMap::new();
    let mut initial_leaf_slots: BTreeMap<i32, TerminalSlot> = BTreeMap::new();
    // The focused leaf is carried by the primary painter/terminal slot (the
    // view renders it from `self.terminal`), so never seed a second leaf frame
    // or slot for it.
    let focused_leaf_pane = cached_projection.as_ref().and_then(focused_split_pane);
    for (pane_id, snapshot) in cached_leaf_snapshots {
        let Some(snapshot) = snapshot else {
            continue;
        };
        if focused_leaf_pane == Some(pane_id) {
            continue;
        }
        let mut leaf_painter = TerminalPainter::new();
        leaf_painter.set_scale(initial_scale);
        if leaf_painter.update_shared_snapshot(&snapshot) {
            initial_leaf_slots.insert(pane_id, terminal_slot(&leaf_painter));
        }
        leaf_painters.insert(pane_id, leaf_painter);
    }
    let mut last_session_key = None;
    if let Some(snapshot) = cached_snapshot {
        last_session_key = Some(snapshot.session_key.clone());
        if painter.update_shared_snapshot(&snapshot) {
            initial_primary_slot = terminal_slot(&painter);
        }
    }
    if let Some(snapshot) = cached_secondary {
        if secondary_painter.update_shared_snapshot(&snapshot) {
            initial_secondary_slot = terminal_slot(&secondary_painter);
        }
    }

    // Latest terminal input context (selection, viewport rows), shared between
    // the IPC pump (writer) and this window's key handler (reader). Until the
    // first Host projection says the workspace is a terminal, keys must not be
    // forwarded to a Host session.
    let input_state = Rc::new(Cell::new(TerminalInputState {
        focused: false,
        // The unified keymap routes terminal copy/paste (Xshell 8 defaults);
        // the terminal adapter must not also claim Ctrl+C/V behind it.
        clipboard_shortcuts: false,
        ..Default::default()
    }));
    let close_request_pending = Rc::new(Cell::new(false));

    // Forward every ShellAction to the Host worker (or the native-window
    // manager for multi-window actions). Local chrome toggles are applied
    // inside ShellView. The closure is per window: it knows this window's Host
    // id and close-request guard.
    {
        let worker_for_actions = worker.clone();
        let shared_for_actions = shared.clone();
        let close_pending_for_actions = close_request_pending.clone();
        view.update(cx, |this, _cx| {
            this.on_action(Rc::new(move |action, _window, app| {
                handle_main_action(
                    action,
                    host_id,
                    app,
                    &worker_for_actions,
                    &shared_for_actions,
                    &close_pending_for_actions,
                );
            }));
        });
    }

    // Fractional wheel-line carry for this window. Every wheel event that
    // completes whole lines sends that batch to the Host in one call; a
    // terminal key press or scrollbar drag/track jump drops any leftover
    // sub-line carry.
    let wheel_carry = Rc::new(RefCell::new(WheelScroll::new()));

    // Terminal keyboard input: raw keys -> Host VT encoder (same mapping as the
    // single-window shell; focus is synced before any Host call).
    {
        let worker_for_keys = worker.clone();
        let input_state_for_keys = input_state.clone();
        let shared_for_keys = shared.clone();
        let wheel_for_keys = wheel_carry.clone();
        view.update(cx, |this, _cx| {
            this.set_key_handler(Rc::new(move |ev, _window, cx| {
                let keystroke = &ev.keystroke;
                let modifiers = keystroke.modifiers;
                let key = GpuiKey {
                    key: keystroke.key.as_str(),
                    key_char: keystroke.key_char.as_deref(),
                    ctrl: modifiers.control,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                    meta: modifiers.platform,
                    prefer_character_input: ev.prefer_character_input,
                };
                let input = input_state_for_keys.get();
                // Claim every keydown this path handles (typed text, special
                // keys, clipboard chords, and swallowed dead-key/AltGr starts)
                // so Windows does not also run TranslateMessage → WM_CHAR →
                // `EntityInputHandler::replace_text_in_range`, which would type
                // the same character a second time now that the IME handler is
                // installed. `claims_keydown` is false while the terminal does
                // not own text input (QC / modal / non-terminal).
                if claims_keydown(&input, &key) {
                    cx.stop_propagation();
                }
                // Any terminal key press drops leftover fractional wheel carry
                // so a reversed scroll starts immediately.
                if input.focused {
                    wheel_for_keys.borrow_mut().cancel();
                }
                match map_key(&input, &key) {
                    TerminalInputAction::None => {}
                    TerminalInputAction::CopySelection => {
                        worker_for_keys.send(HostCommand::CopySelection);
                    }
                    TerminalInputAction::Paste => {
                        let text = cx.read_from_clipboard().and_then(|item| item.text());
                        let (method, args) = paste_ui_call(text.as_deref());
                        focus_host_window(host_id, &worker_for_keys, &shared_for_keys);
                        send_ui_call(&worker_for_keys, method, args);
                    }
                    other => {
                        if let Some((method, args)) = other.to_ui_call() {
                            focus_host_window(host_id, &worker_for_keys, &shared_for_keys);
                            send_ui_call(&worker_for_keys, method, args);
                        }
                    }
                }
            }));
        });
    }

    // Platform text input (IME commit-only + platform paste): the view's
    // `EntityInputHandler` only forwards committed text or Host paste calls;
    // this sink sends them to the worker. Plain keydown typing never goes
    // through here (it stays on the key handler above and claims its keydown to
    // avoid WM_CHAR double-typing).
    {
        let worker_for_ime = worker.clone();
        let shared_for_ime = shared.clone();
        view.update(cx, |this, _cx| {
            this.set_ime_handler(Rc::new(move |method, args| {
                focus_host_window(host_id, &worker_for_ime, &shared_for_ime);
                send_ui_call(&worker_for_ime, method, args);
            }));
        });
    }

    // Wheel scroll: one Host call per wheel event. On Windows GPUI delivers a
    // mouse wheel notch as `ScrollDelta::Lines(y)` already scaled by the OS
    // wheel setting (default 3), so `y` is the line delta directly and is
    // never multiplied by 3 again. Precision-touchpad `ScrollDelta::Pixels` is
    // divided by the active terminal's logical cell height so panning moves
    // the view by the distance the content moved. `WheelScroll` keeps only
    // the sub-line remainder; the resulting whole line delta is sent
    // immediately as one `scroll_active_terminal_fast` call (positive = wheel
    // up / into scrollback, the Host direction). There is no smoothing timer
    // or momentum queue, so nothing animates and `[ui] reduce_motion` needs no
    // special wheel branch. Host-side scroll clamping still owns both bounds.
    {
        let worker_for_scroll = worker.clone();
        let shared_for_scroll = shared.clone();
        let wheel_for_scroll = wheel_carry.clone();
        view.update(cx, |this, _cx| {
            this.set_scroll_handler(Rc::new(move |ev, _window, _cx| {
                let delta = match ev.delta {
                    ScrollDelta::Lines(point) => WheelDelta::Lines(point.y),
                    ScrollDelta::Pixels(point) => WheelDelta::Pixels(point.y.as_f32()),
                };
                // One terminal row is one rendered cell height. The painter
                // measures cells in physical pixels; GPUI's pixel wheel delta
                // is logical, so divide by the scale factor.
                let line_height = shared_for_scroll
                    .borrow()
                    .main_windows
                    .get(&host_id)
                    .map_or(terminal_input::WHEEL_PIXELS_PER_LINE, |main_window| {
                        let (_, cell_height) = main_window.painter.cell_size();
                        cell_height as f32 / main_window.painter.scale()
                    });
                let lines = wheel_for_scroll.borrow_mut().take_lines(delta, line_height);
                if lines == 0 {
                    return;
                }
                focus_host_window(host_id, &worker_for_scroll, &shared_for_scroll);
                if let Some((method, args)) = (TerminalInputAction::Scroll { lines }).to_ui_call() {
                    send_ui_call(&worker_for_scroll, method, args);
                }
            }));
        });
    }

    // Terminal pointer selection: the view maps GPUI mouse events to the Host
    // viewport grid and emits these intents; the worker owns the Host
    // conversation (identical mapping to the single-window shell).
    {
        let worker_for_pointer = worker.clone();
        let shared_for_pointer = shared.clone();
        let wheel_for_pointer = wheel_carry.clone();
        view.update(cx, |this, _cx| {
            this.set_pointer_handler(Rc::new(move |command| {
                focus_host_window(host_id, &worker_for_pointer, &shared_for_pointer);
                match command {
                    TerminalPointerCommand::Begin { column, row } => send_ui_call(
                        &worker_for_pointer,
                        "begin_active_terminal_selection_at_fast",
                        serde_json::json!([column, row]),
                    ),
                    TerminalPointerCommand::Update { column, row } => send_ui_call(
                        &worker_for_pointer,
                        "update_active_terminal_selection_at_fast",
                        serde_json::json!([column, row]),
                    ),
                    TerminalPointerCommand::SelectWord { column, row } => send_ui_call(
                        &worker_for_pointer,
                        "select_word_in_active_terminal_at_fast",
                        serde_json::json!([column, row]),
                    ),
                    // Triple-click: select the whole visual line under the
                    // release cell (Host runtime `select_line_at`).
                    TerminalPointerCommand::SelectLine { column, row } => send_ui_call(
                        &worker_for_pointer,
                        "select_line_in_active_terminal_at_fast",
                        serde_json::json!([column, row]),
                    ),
                    // Scrollbar drag / track click: make `line` the absolute
                    // viewport top line (0 = oldest scrollback line). Drop any
                    // fractional wheel carry first.
                    TerminalPointerCommand::ScrollToLine { line, pane_id } => {
                        wheel_for_pointer.borrow_mut().cancel();
                        match pane_id {
                            // Split leaf scrollbar: scroll that leaf's own
                            // session (`scroll_pane_terminal_to_line_fast`);
                            // the focused pane (and its keyboard target) does
                            // not change.
                            Some(pane_id) => send_ui_call(
                                &worker_for_pointer,
                                "scroll_pane_terminal_to_line_fast",
                                serde_json::json!([host_id, pane_id, line]),
                            ),
                            // Single-pane / focused-leaf scrollbar: the focused
                            // terminal is the active one.
                            None => send_ui_call(
                                &worker_for_pointer,
                                "scroll_active_terminal_to_line_fast",
                                serde_json::json!([line]),
                            ),
                        }
                    }
                    // Slint `on_terminal_selection_end`: apply the release cell
                    // (done by the view's `Update` before this), finish the
                    // selection, then read the auto-copy text with the quiet
                    // `auto_copy_terminal_selection` call. The worker answers
                    // `HostEvent::Clipboard(Some(text))` only for non-empty text.
                    TerminalPointerCommand::Finish => {
                        send_ui_call(
                            &worker_for_pointer,
                            "finish_active_terminal_selection_fast",
                            Value::Array(Vec::new()),
                        );
                        worker_for_pointer.send(HostCommand::AutoCopySelection);
                    }
                }
            }));
        });
    }

    // Native OS close button: never close the GPUI window directly. Return
    // `false` (keep the window alive) and let the Host classify the request:
    // close_now / confirm_close (Host-pending projection) / confirm_quit
    // (Shell-local prompt). Repeated X clicks while a request is pending are
    // ignored. The window is removed only on `CloseWindowDecision(CloseNow)`
    // or `CloseWindowNow` after the Host acknowledged a confirmation.
    {
        let worker_for_close = worker.clone();
        let pending_for_close = close_request_pending.clone();
        window.on_window_should_close(cx, move |_window, _cx| {
            if !pending_for_close.replace(true) {
                worker_for_close.send(HostCommand::RequestCloseWindow { window_id: host_id });
            }
            false
        });
    }

    view.update(cx, |this, cx| {
        if !matches!(initial_primary_slot, TerminalSlot::Empty) {
            this.set_terminal_slot(initial_primary_slot, cx);
        }
        if !matches!(initial_secondary_slot, TerminalSlot::Empty) {
            this.set_terminal_slot_secondary(initial_secondary_slot, cx);
        }
        for (pane_id, slot) in initial_leaf_slots {
            this.set_terminal_slot_leaf(pane_id, slot, cx);
        }
        this.focus_terminal(window, cx);
    });

    {
        let mut state = shared.borrow_mut();
        state.opening.remove(&host_id);
        state.gpui_to_host.insert(handle.window_id(), host_id);
        state.main_windows.insert(
            host_id,
            MainWindow {
                handle,
                view: view.clone(),
                input_state,
                painter,
                secondary_painter,
                leaf_painters,
                latest_projection: cached_projection,
                last_viewport_sync: None,
                last_secondary_viewport_sync: None,
                last_leaf_viewport_sync: BTreeMap::new(),
                leaf_session_keys: BTreeMap::new(),
                last_session_key,
                last_repaint_check: Instant::now(),
                close_request_pending,
                close_prompt_armed: false,
                empty_close_requested: false,
                window_close_notified: false,
            },
        );
    }

    if host_id != host_worker::WINDOW_ID {
        // A secondary window opened from File > New Window (or a second
        // launch) comes to the foreground like the Slint `open_window`.
        window.activate_window();
    }
    view
}

/// Every action emitted by a main window's `ShellView` lands here. The closure
/// is per window and knows the Host window id.
fn handle_main_action(
    action: ShellAction,
    host_id: u64,
    app: &mut App,
    worker: &Rc<HostWorker>,
    shared: &Shared,
    close_request_pending: &Rc<Cell<bool>>,
) {
    focus_host_window(host_id, worker, shared);
    match &action {
        ShellAction::CopyTerminalSelection => {
            worker.send(HostCommand::CopySelection);
        }
        // HostUiCall normally only refreshes, but the line/screen copy items
        // also populate the Host clipboard mirror; read it back like the legacy
        // CopySelection path or the OS clipboard would stay stale.
        ShellAction::HostUiCall {
            method: "copy_active_terminal_current_line",
            ..
        } => {
            worker.send(HostCommand::CopyCurrentLine);
        }
        ShellAction::HostUiCall {
            method: "copy_active_terminal_visible_text",
            ..
        } => {
            worker.send(HostCommand::CopyVisibleText);
        }
        ShellAction::PasteClipboard => {
            let text = app.read_from_clipboard().and_then(|item| item.text());
            let (method, args) = paste_ui_call(text.as_deref());
            send_ui_call(worker, method, args);
        }
        ShellAction::PasteBracketed => {
            if let Some(text) = app.read_from_clipboard().and_then(|item| item.text()) {
                send_ui_call(
                    worker,
                    "paste_text_into_terminal_bracketed",
                    Value::Array(vec![Value::String(text)]),
                );
            }
        }
        ShellAction::Quit => {
            // Explicit quit (File → Quit / menu / Ctrl+Q / unlock dialog's
            // Quit): also ends a resident Host, its MCP and tray.
            worker.quit_application();
            app.quit();
        }
        // ---- Task-48 / B2 multi-window ----
        ShellAction::NewWindow => {
            // Host-authoritative: `allocate_window` returns the new window id;
            // the worker emits `WindowOpened` and the pump opens the OS window.
            worker.send(HostCommand::AllocateWindow);
        }
        ShellAction::MoveTabToNewWindow { tab_id } => {
            worker.send(HostCommand::MoveTabToNewWindow {
                tab_id: tab_id.clone(),
            });
        }
        ShellAction::MoveTabToMainWindow { tab_id } => {
            worker.send(HostCommand::MoveTabToMainWindow {
                tab_id: tab_id.clone(),
            });
        }
        ShellAction::ConfirmCloseWindow { dont_ask } => {
            worker.send(HostCommand::ConfirmCloseWindow {
                window_id: host_id,
                dont_ask: *dont_ask,
            });
        }
        ShellAction::CancelCloseWindow => {
            // The prompt clears when the Host projection drops
            // `close_window_confirm_visible`; the request guard is released
            // when that projection is observed (or when the window closes).
            worker.send(HostCommand::CancelCloseWindow { window_id: host_id });
        }
        ShellAction::ConfirmQuitWindow => {
            // Last window, `confirm_quit`: close its Host tabs; the worker
            // answers `CloseWindowNow` only after the Host acknowledged, and the
            // pump then removes the window and quits the app.
            worker.send(HostCommand::ConfirmCloseWindow {
                window_id: host_id,
                dont_ask: false,
            });
        }
        ShellAction::CancelQuitWindow => {
            // Shell-local quit prompt: nothing pending on the Host, release the
            // X guard immediately so another OS close click can prompt again.
            close_request_pending.set(false);
        }
        ShellAction::OpenSettings => {
            // D47: Settings is an independent native OS tool window.
            open_tool_window(app, ToolWindowKind::Settings, worker, shared, Some(host_id));
        }
        // Stage D / S1: Find and Sessions Manager are Shell-local dialogs with
        // no Host open/close call; their native windows are opened here instead
        // of the historical in-shell overlay (the view's dispatch routes both
        // actions to this handler whenever one is attached).
        ShellAction::OpenFind => {
            open_tool_window(app, ToolWindowKind::Find, worker, shared, Some(host_id));
        }
        ShellAction::OpenShortcuts => {
            open_tool_window(
                app,
                ToolWindowKind::Shortcuts,
                worker,
                shared,
                Some(host_id),
            );
        }
        ShellAction::OpenPluginsManager => {
            open_tool_window(app, ToolWindowKind::Plugins, worker, shared, Some(host_id));
        }
        ShellAction::OpenSessionsManager => {
            open_tool_window(
                app,
                ToolWindowKind::SessionsManager,
                worker,
                shared,
                Some(host_id),
            );
        }
        ShellAction::CloseWindow => {
            // The legacy in-window close intent takes the same Host-decided
            // path as the native OS X button (never a direct unconfirmed close).
            if !close_request_pending.replace(true) {
                worker.send(HostCommand::RequestCloseWindow { window_id: host_id });
            }
        }
        _ => {
            if let Some((method, args)) = host_call_for_action(&action) {
                send_ui_call(worker, method, args);
            }
        }
    }
}

/// Remove the native GPUI window of a closed/confirmed-close Host window and
/// forget its Host id in the worker. Closing the last main window closes the
/// independent tool windows, shuts the worker down and quits the application.
fn close_main_window(app: &mut App, window_id: u64, shared: &Shared) {
    let removed = {
        let mut state = shared.borrow_mut();
        let Some(window) = state.main_windows.remove(&window_id) else {
            return;
        };
        state.gpui_to_host.remove(&window.handle.window_id());
        state.cached_projections.remove(&window_id);
        state.cached_snapshots.remove(&window_id);
        state.cached_secondary_snapshots.remove(&window_id);
        state.cached_leaf_snapshots.remove(&window_id);
        state.forgotten.insert(window_id);
        if state
            .pending_folder_manager_return
            .as_ref()
            .is_some_and(|pending| pending.owner == window_id)
        {
            state.pending_folder_manager_return = None;
        }
        if state.last_focused == Some(window_id) {
            state.last_focused = None;
        }
        window
    };
    // `remove_window` only marks the window; GPUI removes it at the end of the
    // frame and fires `on_window_closed` then.
    let _ = removed
        .handle
        .update(app, |_, window, _| window.remove_window());
    let worker = worker_of(shared);
    worker.send(HostCommand::ForgetWindow { window_id });

    // Stage E / E5: independent tool windows are bound to the main window that
    // owns them. When that main window is confirmed closed / closes now, drop
    // its tool windows too — a native prompt/confirmation must never outlive
    // its owner. Other main windows keep their own tool windows and stay usable.
    let owned_tool_handles: Vec<AnyWindowHandle> = {
        let mut state = shared.borrow_mut();
        let owned: Vec<ToolWindowKind> = state
            .tool_windows
            .iter()
            .filter(|(_, slot)| slot.owner == Some(window_id))
            .map(|(kind, _)| *kind)
            .collect();
        let mut handles = Vec::new();
        for kind in owned {
            if let Some(slot) = state.tool_windows.remove(&kind) {
                state.gpui_to_tool.remove(&slot.handle.window_id());
                handles.push(slot.handle);
            }
        }
        handles
    };
    for handle in owned_tool_handles {
        let _ = handle.update(app, |_, window, _| window.remove_window());
    }

    let last_main_window = shared.borrow().main_windows.is_empty();
    if last_main_window {
        // Closing the last main window ends the application. Its independent
        // tool windows are closed too; the worker is released gracefully.
        let tool_handles: Vec<AnyWindowHandle> = {
            let mut state = shared.borrow_mut();
            let handles: Vec<AnyWindowHandle> = state
                .tool_windows
                .values()
                .map(|slot| slot.handle)
                .collect();
            for handle in &handles {
                state.gpui_to_tool.remove(&handle.window_id());
            }
            state.tool_windows.clear();
            state.opening_tools.clear();
            handles
        };
        for handle in tool_handles {
            let _ = handle.update(app, |_, window, _| window.remove_window());
        }
        worker.shutdown();
        app.quit();
    }
}

/// One step of the Host-driven "last tab closed → close the window" signal.
///
/// Returns `(send_request_close_window, notified_after)`. The `true` projection
/// flag is acted on once per episode; repeated projections are ignored while
/// the native-X close guard is in flight, and the episode resets when the Host
/// clears the flag (Close All new page / cancel). `already_notified` keeps the
/// request one-shot even if a Host decision changes nothing yet.
#[must_use]
fn requested_window_close_step(
    window_close_requested: bool,
    already_notified: bool,
    close_request_pending: bool,
) -> (bool, bool) {
    if !window_close_requested {
        return (false, false);
    }
    if already_notified {
        return (false, true);
    }
    (!close_request_pending, true)
}

/// Apply [`requested_window_close_step`] to one live main window and report
/// whether the binary must send `HostCommand::RequestCloseWindow`.
fn note_requested_window_close(window: &mut MainWindow, window_close_requested: bool) -> bool {
    let (send_close, notified) = requested_window_close_step(
        window_close_requested,
        window.window_close_notified,
        window.close_request_pending.get(),
    );
    window.window_close_notified = notified;
    if send_close {
        window.close_request_pending.set(true);
    }
    send_close
}

// ---------------------------------------------------------------------------
// Independent native OS tool windows (D47)
// ---------------------------------------------------------------------------

/// Outer-frame bounds (logical px, including the native titlebar/borders) and
/// actual display of the main window a tool window should anchor to.
///
/// When the tool's owning main window (`owner`) is known it is authoritative:
/// a modal tool disables its owner (so the owner is not the *active* window
/// any more) and another main window may be focused meanwhile. Without an
/// owner, fall back to the active main window, then the last Host-focused one,
/// then the first live main window. The outer-frame bounds are read live, so
/// moving / resizing / maximizing the main window changes the anchor of the
/// next tool window opened from it, and a tool window's visible frame centre
/// can be aligned with the parent window's visible frame centre (not just its
/// client-area centre, which differs by the titlebar/border asymmetry). The
/// display id comes from the window's real monitor
/// (`Window::display`), which is reliable even on mixed-DPI setups where the
/// per-display logical coordinate spaces overlap geometrically.
fn active_main_window_anchor(
    app: &mut App,
    shared: &Shared,
    owner: Option<u64>,
) -> (Option<Bounds<gpui::Pixels>>, Option<gpui::DisplayId>) {
    let (windows, last_focused, owner_handle): (
        Vec<(u64, AnyWindowHandle)>,
        Option<u64>,
        Option<AnyWindowHandle>,
    ) = {
        let state = shared.borrow();
        (
            state
                .main_windows
                .iter()
                .map(|(id, window)| (*id, window.handle))
                .collect(),
            state.last_focused,
            owner.and_then(|id| state.main_windows.get(&id).map(|window| window.handle)),
        )
    };
    if let Some(handle) = owner_handle {
        if let Ok((bounds, display)) = handle.update(app, |_, window, app| {
            (
                window.outer_bounds(),
                window.display(app).map(|display| display.id()),
            )
        }) {
            return (Some(bounds), display);
        }
    }
    let mut fallback = None;
    for (id, handle) in windows {
        let Ok((active, bounds, display)) = handle.update(app, |_, window, app| {
            (
                window.is_window_active(),
                window.outer_bounds(),
                window.display(app).map(|display| display.id()),
            )
        }) else {
            continue;
        };
        if active {
            return (Some(bounds), display);
        }
        if last_focused == Some(id) {
            fallback = Some((bounds, display));
        } else if fallback.is_none() {
            fallback = Some((bounds, display));
        }
    }
    match fallback {
        Some((bounds, display)) => (Some(bounds), display),
        None => (None, None),
    }
}

/// Stage E / E5: DPI-aware, multi-monitor-aware tool-window placement.
///
/// GPUI window/display bounds are logical pixels (per-monitor DPI aware), so
/// clamping the preferred logical size to the *logical* visible work area of
/// the display the owner main window is on keeps the window fully on-screen at
/// any scale factor. The window is centred on its owner main window, which
/// makes it open on the monitor where the user is actually working (secondary
/// monitors, including mixed-DPI setups) instead of always on the primary
/// display, and clamps inside the work area so it never overlaps the taskbar
/// edge or spills off the monitor. Falls back to the primary display /
/// GPUI-centred placement when no main window bounds are available.
fn tool_window_bounds(
    app: &mut App,
    shared: &Shared,
    kind: ToolWindowKind,
    preferred: (f32, f32),
    owner: Option<u64>,
) -> (Bounds<gpui::Pixels>, Option<gpui::DisplayId>) {
    let (preferred_w, preferred_h) = preferred;
    let (anchor_bounds, anchor_display_id) = active_main_window_anchor(app, shared, owner);
    let displays: Vec<(gpui::DisplayId, Bounds<gpui::Pixels>, Bounds<gpui::Pixels>)> = app
        .displays()
        .iter()
        .map(|display| (display.id(), display.bounds(), display.visible_bounds()))
        .collect();
    if displays.is_empty() {
        return (
            Bounds::centered(None, size(px(preferred_w), px(preferred_h)), app),
            None,
        );
    }
    // The display the owner main window is on: its real monitor first, then
    // (fallback) the display containing the anchor centre ...
    let anchor_display = anchor_display_id
        .and_then(|id| displays.iter().position(|(did, _, _)| *did == id))
        .or_else(|| {
            anchor_bounds.and_then(|anchor| {
                let center = anchor.center();
                let (ax, ay) = (center.x.as_f32(), center.y.as_f32());
                displays
                    .iter()
                    .position(|(_, bounds, _)| {
                        let (dx, dy) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                        ax >= dx
                            && ax <= dx + bounds.size.width.as_f32()
                            && ay >= dy
                            && ay <= dy + bounds.size.height.as_f32()
                    })
                    // ... or the display with the largest overlap if the centre is between
                    // monitors / the main window straddles two displays.
                    .or_else(|| {
                        displays
                            .iter()
                            .enumerate()
                            .max_by(|(_, (_, a, _)), (_, (_, b, _))| {
                                let overlap = |bounds: &Bounds<gpui::Pixels>| {
                                    let x0 = anchor.origin.x.as_f32().max(bounds.origin.x.as_f32());
                                    let y0 = anchor.origin.y.as_f32().max(bounds.origin.y.as_f32());
                                    let x1 = (anchor.origin.x.as_f32()
                                        + anchor.size.width.as_f32())
                                    .min(bounds.origin.x.as_f32() + bounds.size.width.as_f32());
                                    let y1 = (anchor.origin.y.as_f32()
                                        + anchor.size.height.as_f32())
                                    .min(bounds.origin.y.as_f32() + bounds.size.height.as_f32());
                                    (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
                                };
                                overlap(a)
                                    .partial_cmp(&overlap(b))
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .map(|(index, _)| index)
                    })
            })
        });
    let primary_display = app.primary_display().map(|display| display.id());
    let chosen = anchor_display
        .or_else(|| {
            primary_display.and_then(|id| displays.iter().position(|(did, _, _)| *did == id))
        })
        .unwrap_or(0);
    let (display_id, _, visible) = displays[chosen];
    let visible_rect = PlacementRect::new(
        visible.origin.x.as_f32(),
        visible.origin.y.as_f32(),
        visible.size.width.as_f32(),
        visible.size.height.as_f32(),
    );
    let anchor_center = anchor_bounds.map(|anchor| {
        let center = anchor.center();
        (center.x.as_f32(), center.y.as_f32())
    });
    let rect = place_window_rect(
        preferred,
        kind.min_size(),
        visible_rect,
        anchor_center,
        TOOL_WINDOW_MARGIN,
    );
    (
        Bounds::new(
            point(px(rect.x), px(rect.y)),
            size(px(rect.width), px(rect.height)),
        ),
        Some(display_id),
    )
}

fn open_tool_window(
    app: &mut App,
    kind: ToolWindowKind,
    worker: &Rc<HostWorker>,
    shared: &Shared,
    owner: Option<u64>,
) {
    // One native window per tool kind: a second invocation focuses the existing
    // window instead of opening a duplicate (and an in-flight build is left to
    // complete).
    let existing = shared
        .borrow()
        .tool_windows
        .get(&kind)
        .map(|slot| slot.handle);
    if let Some(handle) = existing {
        let _ = handle.update(app, |_, window, _| window.activate_window());
        return;
    }
    {
        let mut state = shared.borrow_mut();
        if state.tool_windows.contains_key(&kind) || !state.opening_tools.insert(kind) {
            return;
        }
    }
    // Settings is Shell-local: ask the Host to reload its Settings drafts (and
    // mark the dialog visible) before the new window is built (BUG-B4-1: the
    // first cold-start open needed this). Every Host-projected dialog is
    // already visible in the projection that triggered this open, so it sends
    // no extra open call (which would reset the Host draft).
    if let Some(method) = kind.open_method() {
        send_ui_call(worker, method, Value::Array(Vec::new()));
    }
    let worker_for_build = worker.clone();
    let shared_for_build = shared.clone();
    let (min_width, min_height) = kind.min_size();
    // Task-86: content-fitted size for the surface the latest projection shows
    // (Auth is compact per prompt kind; Find grows for the across-tabs list;
    // every other kind uses its static size).
    let content = shared
        .borrow()
        .latest_projection
        .as_ref()
        .map(|projection| {
            kind.content_size(&state_from_projection(projection, &ShellState::default()))
        })
        .unwrap_or_else(|| kind.window_size());
    // The vendored Windows platform expands `WindowKind::Dialog` bounds to
    // include the native titlebar/frame, so the client area equals this
    // content size (the GPUI viewport and layout match the visible client).
    let preferred = content;
    let (bounds, display_id) = tool_window_bounds(app, shared, kind, preferred, owner);
    // Stage E / E6 (task-86): dialog/modal tool windows are fixed-size native
    // dialogs — no resize frame, no minimize button, no maximize button (the
    // vendored Windows platform only adds WS_THICKFRAME / WS_MAXIMIZEBOX when
    // `is_resizable` is true and WS_MINIMIZEBOX only when `is_minimizable` is
    // true; `WindowKind::Dialog` also disables the active owner window while
    // the dialog lives and re-enables + refocuses it on destroy).
    //
    // The modeless compact tools (Find / Sessions Manager / Quick Commands)
    // keep `WindowKind::Normal` so the owner main window stays usable, but
    // their content-sized frames are fixed too (`is_fixed_size`): no resize
    // frame and no minimize / maximize buttons, only the native titlebar close.
    let modal = kind.is_modal();
    let fixed = modal || kind.is_fixed_size();
    let task = app.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Anchor the platform's placement and per-monitor DPI conversion to
            // the owner main window's display. Without this Windows treats the
            // dialog as primary-display placed, sees the computed bounds on a
            // secondary monitor as off-screen, and falls back to the primary
            // monitor's default position.
            display_id,
            // D47: native OS titlebar for the independent tool window too.
            titlebar: Some(kind.native_titlebar()),
            window_min_size: Some(size(px(min_width), px(min_height))),
            kind: if modal {
                WindowKind::Dialog
            } else {
                WindowKind::Normal
            },
            is_resizable: !fixed,
            is_minimizable: !fixed,
            ..Default::default()
        },
        move |window, cx| {
            build_tool_window(window, cx, kind, owner, worker_for_build, shared_for_build)
        },
    );
    task.detach_and_log_err(app);
}

fn build_tool_window(
    window: &mut Window,
    cx: &mut App,
    kind: ToolWindowKind,
    owner: Option<u64>,
    worker: Rc<HostWorker>,
    shared: Shared,
) -> Entity<ShellView> {
    // Stage E / E5: the owning main view is the source of truth for this tool
    // window: its projection state (per-window close confirmation, SFTP dock
    // state, ...) and its Shell-local prompt drafts (About / text prompt /
    // destructive confirm / last-window quit prompt). Host-projected kinds are
    // then refreshed only from the owner's projections, so a second main
    // window cannot clear or replace this window's dialog.
    let owner_view: Option<Entity<ShellView>> = owner.and_then(|host_id| {
        shared
            .borrow()
            .main_windows
            .get(&host_id)
            .map(|window| window.view.clone())
    });
    let (base_state, local_seed) = match &owner_view {
        Some(view) => (
            view.read_with(cx, |this, _| this.state().clone()),
            view.read_with(cx, |this, _| this.local_prompt_seed()),
        ),
        None => (
            ShellState::default(),
            view::shell::LocalPromptSeed::default(),
        ),
    };
    let initial_state = {
        let shared_state = shared.borrow();
        // Prefer the owning main window's own projection so a reopened tool
        // window seeds from the state that belongs to it (e.g. the Sessions
        // Manager return seeded with the newly selected folder) even when
        // another main window emitted the most recent projection.
        let projection = owner
            .and_then(|host_id| shared_state.cached_projections.get(&host_id))
            .or(shared_state.latest_projection.as_ref());
        projection
            .map(|projection| state_from_projection(projection, &base_state))
            .unwrap_or(base_state)
    };
    let desired_size = kind.content_size(&initial_state);
    // Host-projected kinds seed their local buffers through the same `set_state`
    // the in-shell overlay ran on its first projection; `with_tool` already
    // seeded the Shell-local Settings / Find / Sessions Manager overlays.
    let seeded_state = kind
        .projected_visible(&initial_state)
        .then(|| initial_state.clone());
    let view: Entity<ShellView> = cx.new(|cx| ShellView::with_tool(cx, kind, initial_state));
    let asset_request = view.update(cx, |this, _cx| {
        this.set_host_window_id(owner.unwrap_or(0));
        this.take_plugin_asset_request()
    });
    if let Some((asset_id, revision)) = asset_request {
        worker.send(HostCommand::PluginUiAsset { asset_id, revision });
    }
    view.update(cx, |this, cx| this.observe_appearance(window, cx));
    if let Some(state) = seeded_state {
        view.update(cx, |this, cx| this.set_state(state, cx));
    }
    // Local prompt cards adopt the owner's draft once (after the projection
    // seed; `set_state` may legitimately clear unrelated local prompts when a
    // Host modal is visible). Only done when the owner exists.
    if owner_view.is_some() {
        view.update(cx, |this, _cx| this.apply_local_prompt_seed(local_seed));
    }
    // Defensive size guard: the platform may hand a freshly created tool
    // window a larger client area than requested (e.g. a cross-DPI first show
    // that Windows answered with a scaled suggested rect, or a stray zoom).
    // Pull it back to the content-fitted size immediately. A window that is
    // merely smaller than desired is left alone: that is the deliberate clamp
    // to a small / high-DPI work area done by `place_window_rect`.
    let actual = window.bounds().size;
    if tool_window_size_needs_correction(
        (actual.width.as_f32(), actual.height.as_f32()),
        desired_size,
        window.is_maximized(),
        TOOL_WINDOW_SIZE_TOLERANCE,
    ) {
        window.resize(size(px(desired_size.0), px(desired_size.1)));
    }
    let handle = window.window_handle();

    {
        let worker_for_actions = worker.clone();
        let shared_for_actions = shared.clone();
        let owner_for_actions = owner;
        view.update(cx, |this, _cx| {
            this.on_action(Rc::new(move |action, window, app| {
                // Stage E / E5: every Host call emitted by a tool window targets
                // the owning main window (it must not depend on whichever main
                // window happened to be focused last).
                if let Some(host_id) = owner_for_actions {
                    focus_host_window(host_id, &worker_for_actions, &shared_for_actions);
                }
                handle_tool_action(
                    action,
                    kind,
                    owner_for_actions,
                    window,
                    app,
                    &worker_for_actions,
                    &shared_for_actions,
                );
            }));
        });
    }

    // The native X of a tool window needs no tab/session confirmation.
    //  * Shell-local tools (Find / Sessions Manager): no Host call, the
    //    platform closes the window now; the `on_window_closed` observer drops
    //    the registry entry.
    //  * Settings: sends its immediate `close_settings_appearance` and closes.
    //  * Host-driven dialogs: send the same close/cancel method as Esc (Auth:
    //    the active prompt's cancel) and keep the window alive until the
    //    authoritative projection hides the dialog. Pending guards,
    //    Save-completes-close and the Session Editor dirty-discard sub-dialog
    //    therefore behave exactly like the in-shell dialog.
    {
        let worker_for_close = worker.clone();
        let shared_for_close = shared.clone();
        let owner_view_for_close = owner_view.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            // Stage E / E5: the per-window close / quit confirmation treats the
            // native X as Cancel.
            //  * Host-pending per-window confirmation: send the owner's
            //    `cancel_close_window([owner])` and wait for the projection to
            //    clear the pending flag (then the pump removes this window).
            //  * Shell-local last-window quit prompt: the platform closes the
            //    window; `on_window_closed` clears the owner's local prompt and
            //    releases its X guard.
            if kind == ToolWindowKind::WindowClose {
                let host_pending = owner_view_for_close
                    .as_ref()
                    .is_some_and(|view| view.read(cx).state().flags.close_window_confirm_visible);
                if host_pending {
                    if let Some(host_id) = owner {
                        worker_for_close
                            .send(HostCommand::CancelCloseWindow { window_id: host_id });
                    }
                    return false;
                }
                return true;
            }
            if kind.closes_immediately() {
                if let Some(method) = kind.close_method() {
                    send_ui_call(&worker_for_close, method, Value::Array(Vec::new()));
                }
                return true;
            }
            // Host-driven dialogs: send the same close/cancel method as Esc for
            // the active prompt / sub-dialog of the owning window, and stay
            // alive until the authoritative projection hides the dialog.
            let state = owner_view_for_close
                .as_ref()
                .map(|view| view.read(cx).state().clone())
                .or_else(|| {
                    shared_for_close
                        .borrow()
                        .latest_projection
                        .as_ref()
                        .map(|projection| state_from_projection(projection, &ShellState::default()))
                })
                .unwrap_or_default();
            if let Some(method) = kind.x_close_method(&state) {
                send_ui_call(&worker_for_close, method, Value::Array(Vec::new()));
            }
            false
        });
    }

    {
        let mut state = shared.borrow_mut();
        state.opening_tools.remove(&kind);
        state.gpui_to_tool.insert(handle.window_id(), kind);
        state.tool_windows.insert(
            kind,
            ToolSlot {
                handle,
                view: view.clone(),
                owner,
                last_size: Some(desired_size),
            },
        );
    }
    view.update(cx, |this, cx| this.focus_terminal(window, cx));
    window.activate_window();
    view
}

/// Actions emitted by an independent native tool window's `ShellView`.
fn handle_tool_action(
    action: ShellAction,
    kind: ToolWindowKind,
    owner: Option<u64>,
    window: &mut Window,
    app: &mut App,
    worker: &Rc<HostWorker>,
    shared: &Shared,
) {
    // Sessions Manager New Folder… (toolbar / blank menu / folder menu): arm
    // the return to the manager. Only this tool window's `NewFolder` /
    // `NewFolderIn` arm it; main-menu New Folder and every other action pass
    // through untouched.
    if kind == ToolWindowKind::SessionsManager && new_folder_parent_for_action(&action).is_some() {
        let before_tree = owner
            .and_then(|host_id| {
                shared
                    .borrow()
                    .cached_projections
                    .get(&host_id)
                    .map(session_tree_of_projection)
            })
            .unwrap_or_default();
        let armed = arm_folder_manager_return(kind, owner, &action, &before_tree, Instant::now());
        // One pending return at a time: a fresh manager New Folder replaces
        // any older unfinished one (the latest user intent wins).
        shared.borrow_mut().pending_folder_manager_return = armed;
    }
    match &action {
        ShellAction::Quit => {
            // The per-window Ctrl+Q interceptor already swallows Ctrl+Q while
            // a tool window owns the keyboard; an explicit Quit action still
            // shuts the worker down cleanly.
            worker.quit_application();
            app.quit();
        }
        // In-tool Close intent: the same Host close method as Esc / the native
        // X. Settings / Shell-local tools tear down immediately; Host-driven
        // dialogs wait for the authoritative projection to drop their visible
        // flag (pending guards / save outcomes / dirty-discard stay intact).
        ShellAction::CloseWindow => {
            if let Some(method) = kind.close_method() {
                send_ui_call(worker, method, Value::Array(Vec::new()));
            }
            if kind.closes_immediately() {
                dismiss_tool_window(kind, window, shared);
            }
        }
        // Esc / scrim / Close of the tool surface: the view already routed the
        // Host close/cancel call; forward it and mirror the Close lifecycle.
        // Settings' close call tears the window down at once; Host-driven
        // dialogs close when the projection drops their visible flag.
        ShellAction::HostUiCall { method, .. }
            if kind.close_method().is_some_and(|close| close == *method) =>
        {
            if let Some((method, args)) = host_call_for_action(&action) {
                send_ui_call(worker, method, args);
            }
            if kind.closes_immediately() {
                dismiss_tool_window(kind, window, shared);
            }
        }
        // Stage E / E5: per-window close / quit confirmation actions target
        // the owning main window's Host id, never whichever window was focused
        // last. `ConfirmQuitWindow` sends the fixed `dont_ask=false` payload;
        // `CancelCloseWindow` is the Host cancel for the pending per-window
        // prompt; `CancelQuitWindow` only clears the owner's X guard (the
        // local quit prompt itself is cleared when the tool window finishes).
        ShellAction::ConfirmCloseWindow { dont_ask } => {
            if let Some(host_id) = owner {
                worker.send(HostCommand::ConfirmCloseWindow {
                    window_id: host_id,
                    dont_ask: *dont_ask,
                });
            }
        }
        ShellAction::CancelCloseWindow => {
            if let Some(host_id) = owner {
                worker.send(HostCommand::CancelCloseWindow { window_id: host_id });
            }
        }
        ShellAction::ConfirmQuitWindow => {
            if let Some(host_id) = owner {
                worker.send(HostCommand::ConfirmCloseWindow {
                    window_id: host_id,
                    dont_ask: false,
                });
            }
        }
        ShellAction::CancelQuitWindow => {
            if let Some(host_id) = owner {
                let pending = shared
                    .borrow()
                    .main_windows
                    .get(&host_id)
                    .map(|window| window.close_request_pending.clone());
                if let Some(pending) = pending {
                    pending.set(false);
                }
            }
        }
        // Opening a tool from inside another tool window: focus the existing
        // native window or open the missing one (one instance per kind). The
        // same kind is already focused, so it is a no-op.
        ShellAction::OpenSettings => {
            open_other_tool(app, kind, ToolWindowKind::Settings, owner, worker, shared);
        }
        ShellAction::OpenFind => {
            open_other_tool(app, kind, ToolWindowKind::Find, owner, worker, shared);
        }
        ShellAction::OpenShortcuts => {
            open_other_tool(app, kind, ToolWindowKind::Shortcuts, owner, worker, shared);
        }
        ShellAction::OpenPluginsManager => {
            open_other_tool(app, kind, ToolWindowKind::Plugins, owner, worker, shared);
        }
        ShellAction::OpenSessionsManager => {
            open_other_tool(
                app,
                kind,
                ToolWindowKind::SessionsManager,
                owner,
                worker,
                shared,
            );
        }
        _ => {
            if let Some((method, args)) = host_call_for_action(&action) {
                send_ui_call(worker, method, args);
            }
        }
    }
}

/// Open (or focus) a different native tool window from inside a tool window.
/// Same-kind invocations are no-ops: that window already has focus and calling
/// `open_tool_window` would re-enter its own window update.
fn open_other_tool(
    app: &mut App,
    current: ToolWindowKind,
    target: ToolWindowKind,
    owner: Option<u64>,
    worker: &Rc<HostWorker>,
    shared: &Shared,
) {
    if current != target {
        open_tool_window(app, target, worker, shared, owner);
    }
}

/// Close the native window hosting a tool surface and drop its registry entry.
fn dismiss_tool_window(kind: ToolWindowKind, window: &mut Window, shared: &Shared) {
    let removed = {
        let mut state = shared.borrow_mut();
        let tool = state.tool_windows.remove(&kind);
        if let Some(slot) = &tool {
            state.gpui_to_tool.remove(&slot.handle.window_id());
        }
        tool.is_some()
    };
    if removed {
        window.remove_window();
    }
}

// ---------------------------------------------------------------------------
// Event pump
// ---------------------------------------------------------------------------

/// Ensure a native GPUI window exists for a Host window id the worker just
/// announced (or whose projection arrived first). `open_main_window`'s
/// `opening` guard makes this idempotent.
fn ensure_main_window_opened(window_id: u64, cx: &mut gpui::AsyncApp, shared: &Shared) {
    let needed = {
        let state = shared.borrow();
        !state.main_windows.contains_key(&window_id)
            && !state.forgotten.contains(&window_id)
            && !state.opening.contains(&window_id)
    };
    if needed {
        let shared_for_open = shared.clone();
        cx.update(|app| open_main_window(app, window_id, &shared_for_open));
    }
}

/// Remove one native tool window from the registry, close its GPUI window and
/// hand a Shell-local prompt back to its owning main window: clear the owner's
/// local prompt (so it never re-opens / never shows a stale overlay) and, for
/// the per-window close confirmation, release the owner's native-X guard.
fn finish_tool_window(
    kind: ToolWindowKind,
    window_id: WindowId,
    handle: AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
    shared: &Shared,
) {
    let _ = handle.update(cx, |_, window, _| window.remove_window());
    let removed = {
        let mut state = shared.borrow_mut();
        state.gpui_to_tool.remove(&window_id);
        state.tool_windows.remove(&kind)
    };
    let Some(slot) = removed else {
        return;
    };
    if !matches!(
        kind,
        ToolWindowKind::About
            | ToolWindowKind::TextPrompt
            | ToolWindowKind::ConfirmPrompt
            | ToolWindowKind::SftpLocalPrompt
            | ToolWindowKind::WindowClose
    ) {
        return;
    }
    let Some(owner_id) = slot.owner else {
        return;
    };
    let (owner_view, pending) = {
        let state = shared.borrow();
        match state.main_windows.get(&owner_id) {
            Some(main) => (
                Some(main.view.clone()),
                Some(main.close_request_pending.clone()),
            ),
            None => (None, None),
        }
    };
    if let Some(view) = owner_view {
        let _ = view.update(cx, |this, cx| this.clear_local_prompt_for(kind, cx));
    }
    if kind == ToolWindowKind::WindowClose {
        if let Some(pending) = pending {
            pending.set(false);
        }
    }
}

/// Apply one Host projection to the tool windows owned by the window it came
/// from, and remove the native window of a tool whose dialog has finished
/// (e.g. Settings Save succeeded). Stage E / E5: a tool window is bound to its
/// owning main window; projections of another main window never rewrite it
/// (per-window close flags / SFTP dock state / prompts stay correct). The
/// Shell-local prompt cards are seeded once from the owner and are not touched
/// by projections at all.
fn sync_tool_windows_from_projection(
    window_id: u64,
    projection: &ShellProjection,
    cx: &mut gpui::AsyncApp,
    shared: &Shared,
) {
    let tools: Vec<(
        ToolWindowKind,
        Entity<ShellView>,
        AnyWindowHandle,
        Option<u64>,
    )> = shared
        .borrow()
        .tool_windows
        .iter()
        .map(|(kind, slot)| (*kind, slot.view.clone(), slot.handle, slot.owner))
        .collect();
    for (kind, view, handle, owner) in tools {
        if matches!(
            kind,
            ToolWindowKind::About
                | ToolWindowKind::TextPrompt
                | ToolWindowKind::ConfirmPrompt
                | ToolWindowKind::SftpLocalPrompt
        ) {
            continue;
        }
        if let Some(owner_id) = owner {
            if owner_id != window_id {
                continue;
            }
        }
        if kind == ToolWindowKind::WindowClose {
            // The per-window close / quit confirmation follows the owning main
            // window's authoritative state (its own projection).
            let Some(owner_id) = owner else { continue };
            let owner_view = shared
                .borrow()
                .main_windows
                .get(&owner_id)
                .map(|window| window.view.clone());
            let Some(owner_view) = owner_view else {
                continue;
            };
            let state = owner_view.read_with(&*cx, |this, _| this.state().clone());
            let asset_request = view.update(cx, |this, cx| {
                this.set_state(state, cx);
                this.take_plugin_asset_request()
            });
            if let Some((asset_id, revision)) = asset_request {
                worker_of(shared).send(HostCommand::PluginUiAsset { asset_id, revision });
            }
        } else {
            let prev = view.read_with(&*cx, |this, _| this.state().clone());
            let state = state_from_projection(projection, &prev);
            let asset_request = view.update(cx, |this, cx| {
                this.set_state(state, cx);
                this.take_plugin_asset_request()
            });
            if let Some((asset_id, revision)) = asset_request {
                worker_of(shared).send(HostCommand::PluginUiAsset { asset_id, revision });
            }
        }
        // Task-86: content-fit the Auth window to the active prompt (compact
        // password / taller host-key / multi-method) and the modeless Find
        // window to across-tabs mode (compact form / taller result list).
        // Resize only on a real size change so a steady projection stream
        // never jitters the window.
        let desired = view.read_with(&*cx, |this, _| kind.content_size(this.state()));
        let needs_resize = shared
            .borrow()
            .tool_windows
            .get(&kind)
            .is_some_and(|slot| slot.last_size != Some(desired));
        if needs_resize {
            let _ = handle.update(cx, |_, window, _| {
                window.resize(size(px(desired.0), px(desired.1)));
            });
            if let Some(slot) = shared.borrow_mut().tool_windows.get_mut(&kind) {
                slot.last_size = Some(desired);
            }
        } else {
            // Steady state: still verify the real client size against the
            // content-fitted size. A window that became larger than desired
            // (or got zoomed by the platform, e.g. after a WM_DPICHANGED
            // suggested-rect round trip) is pulled back; a smaller window is
            // the legitimate work-area clamp and is left untouched.
            let oversized = handle
                .update(cx, |_, window, _| {
                    let actual = window.bounds().size;
                    tool_window_size_needs_correction(
                        (actual.width.as_f32(), actual.height.as_f32()),
                        desired,
                        window.is_maximized(),
                        TOOL_WINDOW_SIZE_TOLERANCE,
                    )
                })
                .unwrap_or(false);
            if oversized {
                let _ = handle.update(cx, |_, window, _| {
                    window.resize(size(px(desired.0), px(desired.1)));
                });
            }
        }
        let should_close = view.read_with(&*cx, |this, _| this.tool_should_close());
        if should_close {
            finish_tool_window(kind, handle.window_id(), handle, cx, shared);
        }
    }
}

/// Stage D / S1: open one native tool window for every Host-projected dialog
/// the latest projection reports visible (single instance per kind). Settings,
/// Find and Sessions Manager are Shell-local and never appear here. Runs in the
/// projection handler so every entry path — menu, shortcut, context menu, a
/// Sessions Manager action or a connection prompt — opens the native window.
fn ensure_projected_tool_windows(
    projection: &ShellProjection,
    window_id: u64,
    cx: &mut gpui::AsyncApp,
    shared: &Shared,
) {
    let wanted_state = state_from_projection(projection, &ShellState::default());
    let missing: Vec<ToolWindowKind> = {
        let state = shared.borrow();
        ToolWindowKind::ALL
            .iter()
            .copied()
            .filter(|kind| kind.projected_visible(&wanted_state))
            .filter(|kind| {
                !state.tool_windows.contains_key(kind) && !state.opening_tools.contains(kind)
            })
            .collect()
    };
    if missing.is_empty() {
        return;
    }
    let shared_for_open = shared.clone();
    cx.update(|app| {
        let worker = worker_of(&shared_for_open);
        for kind in missing {
            open_tool_window(app, kind, &worker, &shared_for_open, Some(window_id));
        }
    });
}

/// Stage E / E5: open one native window per Shell-local prompt the main views
/// currently present: About, the new-folder / rename text prompt, the
/// delete-folder / delete-session destructive confirmation and the last-window
/// `confirm_quit` prompt. The prompt state stays owned by the main view (draft,
/// submit intent, local flags); the native window is seeded from it once and
/// hands it back when it finishes. The Host-pending per-window close
/// confirmation is opened from the projection path like every other
/// Host-projected dialog.
fn ensure_local_prompt_tool_windows(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let main_views: Vec<(u64, Entity<ShellView>)> = shared
        .borrow()
        .main_windows
        .iter()
        .map(|(host_id, window)| (*host_id, window.view.clone()))
        .collect();
    let mut wanted: Vec<(u64, ToolWindowKind)> = Vec::new();
    {
        let state = shared.borrow();
        for (host_id, view) in &main_views {
            for kind in view.read_with(&*cx, |this, _| this.local_prompt_tool_kinds()) {
                if !state.tool_windows.contains_key(&kind) && !state.opening_tools.contains(&kind) {
                    wanted.push((*host_id, kind));
                }
            }
        }
    }
    if wanted.is_empty() {
        return;
    }
    let shared_for_open = shared.clone();
    cx.update(|app| {
        let worker = worker_of(&shared_for_open);
        for (owner, kind) in wanted {
            open_tool_window(app, kind, &worker, &shared_for_open, Some(owner));
        }
    });
}

/// Stage D / S1: drop the native window of every tool whose surface has
/// finished in the view's own state. Host-projected dialogs are updated by
/// `sync_tool_windows_from_projection`; this also covers the Shell-local Find /
/// Sessions Manager closes (Esc / Close / native X) that send no Host call and
/// therefore no projection. Runs every pump tick (cheap: map lookup only).
fn sync_tool_windows_lifecycle(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let tools: Vec<(
        ToolWindowKind,
        Entity<ShellView>,
        AnyWindowHandle,
        Option<u64>,
    )> = shared
        .borrow()
        .tool_windows
        .iter()
        .map(|(kind, slot)| (*kind, slot.view.clone(), slot.handle, slot.owner))
        .collect();
    let main_views: BTreeMap<u64, Entity<ShellView>> = shared
        .borrow()
        .main_windows
        .iter()
        .map(|(host_id, window)| (*host_id, window.view.clone()))
        .collect();
    let mut finished: Vec<(ToolWindowKind, WindowId, AnyWindowHandle)> = Vec::new();
    for (kind, view, handle, owner) in tools {
        // A tool window never outlives its owning main window: if the owner is
        // gone (close-now / platform destroy) drop the tool on the next tick
        // even when its own seeded state still looks open.
        let owner_gone = owner.is_some_and(|owner_id| !main_views.contains_key(&owner_id));
        let mut should_close =
            owner_gone || view.read_with(&*cx, |this, _| this.tool_should_close());
        // Shell-local prompt windows also close when the owner stops wanting
        // them (e.g. a Host modal took over and cleared the owner's local
        // prompt in `set_state`), even though this window's own seeded copy
        // still exists.
        if !should_close
            && matches!(
                kind,
                ToolWindowKind::About
                    | ToolWindowKind::TextPrompt
                    | ToolWindowKind::ConfirmPrompt
                    | ToolWindowKind::SftpLocalPrompt
            )
        {
            if let Some(owner_id) = owner {
                should_close = match main_views.get(&owner_id) {
                    Some(main) => !main.read_with(&*cx, |this, _| {
                        this.local_prompt_tool_kinds().contains(&kind)
                    }),
                    None => true,
                };
            }
        }
        if should_close {
            finished.push((kind, handle.window_id(), handle));
        }
    }
    for (kind, window_id, handle) in finished {
        finish_tool_window(kind, window_id, handle, cx, shared);
    }
}

/// Drive the Sessions Manager New Folder return once per pump tick (after
/// events and tool-window lifecycle): read the owner's latest projection,
/// send the Host calls that clear search / expand / select the created folder,
/// and reopen the Sessions Manager once the selected row is in that projection
/// (or when a cancel/close/timeout means there is nothing to select).
fn advance_folder_manager_return(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let (owner, effects) = {
        let mut state = shared.borrow_mut();
        let Some(owner) = state
            .pending_folder_manager_return
            .as_ref()
            .map(|pending| pending.owner)
        else {
            return;
        };
        // The owning main window vanished (close-now / platform destroy): the
        // pending return must never reopen the manager for it.
        if !state.main_windows.contains_key(&owner) {
            state.pending_folder_manager_return = None;
            return;
        }
        let projection = state.cached_projections.get(&owner).cloned();
        let effects = advance_pending_folder_manager_return(
            &mut state.pending_folder_manager_return,
            projection.as_ref(),
            Instant::now(),
        );
        (owner, effects)
    };
    if effects.is_empty() {
        return;
    }
    let worker = worker_of(shared);
    let mut reopen = false;
    for effect in effects {
        match effect {
            FolderReturnEffect::ClearSessionSearch => {
                send_ui_call(&worker, "update_session_search", serde_json::json!([""]));
            }
            FolderReturnEffect::ExpandAllFolders => {
                send_ui_call(&worker, "expand_all_saved_folders", serde_json::json!([]));
            }
            FolderReturnEffect::SelectFolder(folder_id) => {
                send_ui_call(
                    &worker,
                    "select_saved_session_by_id",
                    serde_json::json!([folder_id]),
                );
            }
            FolderReturnEffect::ReopenManager => reopen = true,
        }
    }
    if reopen {
        // If the manager was already reopened manually while this return was
        // in flight, refresh its local cursor / reveal from the Host-selected
        // row instead of relying on a fresh window build.
        let existing = shared
            .borrow()
            .tool_windows
            .get(&ToolWindowKind::SessionsManager)
            .map(|slot| slot.view.clone());
        if let Some(view) = existing {
            let _ = view.update(cx, |this, cx| this.sessions_manager_focus_selected_row(cx));
        }
        let shared_for_open = shared.clone();
        cx.update(|app| {
            let worker = worker_of(&shared_for_open);
            open_tool_window(
                app,
                ToolWindowKind::SessionsManager,
                &worker,
                &shared_for_open,
                Some(owner),
            );
        });
    }
}

/// Stage D / S1: push the set of native-hosted tool kinds to every main window
/// so it suppresses those in-shell overlays and key/text-input paths (and
/// stays usable). `set_native_tool_windows` notifies only on a real change.
fn sync_native_tool_ownership(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let kinds: BTreeSet<ToolWindowKind> = {
        let state = shared.borrow();
        state
            .tool_windows
            .keys()
            .copied()
            .chain(state.opening_tools.iter().copied())
            .collect()
    };
    let views: Vec<Entity<ShellView>> = shared
        .borrow()
        .main_windows
        .values()
        .map(|window| window.view.clone())
        .collect();
    for view in views {
        let kinds = kinds.clone();
        let _ = view.update(cx, |this, cx| this.set_native_tool_windows(kinds, cx));
    }
}

fn handle_host_event(event: HostEvent, cx: &mut gpui::AsyncApp, shared: &Shared) {
    match event {
        HostEvent::Projection {
            window_id,
            projection,
        } => {
            let projection = *projection;
            let forgotten = {
                let mut state = shared.borrow_mut();
                if state.forgotten.contains(&window_id) {
                    true
                } else {
                    state
                        .cached_projections
                        .insert(window_id, projection.clone());
                    state.latest_projection = Some(projection.clone());
                    false
                }
            };
            if forgotten {
                return;
            }
            // Stage D / S1: open one native tool window for every Host-projected
            // dialog that just became visible (single instance per kind),
            // before the main window's state is refreshed so the same frame
            // never paints the overlay twice.
            ensure_projected_tool_windows(&projection, window_id, cx, shared);
            let existing_view = shared
                .borrow()
                .main_windows
                .get(&window_id)
                .map(|window| window.view.clone());
            let Some(view) = existing_view else {
                ensure_main_window_opened(window_id, cx, shared);
                let send_close = {
                    let mut state = shared.borrow_mut();
                    state
                        .main_windows
                        .get_mut(&window_id)
                        .is_some_and(|window| {
                            note_requested_window_close(window, projection.window_close_requested)
                        })
                };
                if send_close {
                    let worker = worker_of(shared);
                    worker.send(HostCommand::RequestCloseWindow { window_id });
                }
                sync_tool_windows_from_projection(window_id, &projection, cx, shared);
                return;
            };
            let previous = view.read_with(&*cx, |this, _| this.state().clone());
            let state = state_from_projection(&projection, &previous);
            let empty = state.tabs.is_empty() && !state.close_tabs_confirm.visible;
            let terminal_focused =
                matches!(state.workspace_content(), WorkspaceContent::Terminal { .. });
            let _ = view.update(cx, |this, cx| this.set_state(state, cx));
            let asset_request = view.update(cx, |this, _cx| this.take_plugin_asset_request());
            if let Some((asset_id, revision)) = asset_request {
                worker_of(shared).send(HostCommand::PluginUiAsset { asset_id, revision });
            }

            // Stage F (Q7): panes the Host still reports in its split layout.
            // Any cached per-leaf frame for another pane is dropped with the
            // projection (closed leaf / split collapsed) so a stale bitmap can
            // never resurface under a reused pane id.
            let live_leaf_panes: BTreeSet<i32> = if projection.workspace_split.active {
                projection
                    .workspace_split
                    .leaves
                    .iter()
                    .map(|leaf| leaf.pane_id)
                    .collect()
            } else {
                BTreeSet::new()
            };
            let mut stale_leaf_panes: Vec<i32> = Vec::new();
            let mut request_empty_close = false;
            let mut request_window_close_from_flag = false;
            let mut unfocused_leaf_seed: Option<(i32, Arc<WireTerminalSnapshot>)> = None;
            let mut newly_focused_leaf: Option<i32> = None;
            {
                let mut shared_state = shared.borrow_mut();
                let main_id = shared_state.main_windows.keys().next().copied();
                if let Some(window) = shared_state.main_windows.get_mut(&window_id) {
                    // Split focus may move between projections while the Host
                    // leaf dedup will not resend an unchanged leaf frame. When
                    // a pane leaves focus, take the shared primary snapshot so
                    // its leaf painter/slot can be re-seeded below without a
                    // second raster per event; a pane entering focus drops its
                    // unused leaf pixels (the view shows the primary slot).
                    let old_focused = window
                        .latest_projection
                        .as_ref()
                        .and_then(focused_split_pane);
                    let new_focused = focused_split_pane(&projection);
                    if old_focused != new_focused {
                        if let Some(old_pane_id) = old_focused {
                            if split_is_rendered(&projection) {
                                if let Some(snapshot) = window.painter.shared_snapshot() {
                                    unfocused_leaf_seed = Some((old_pane_id, snapshot));
                                }
                            }
                        }
                        newly_focused_leaf = new_focused;
                        if let Some(new_pane_id) = new_focused {
                            if let Some(painter) = window.leaf_painters.get_mut(&new_pane_id) {
                                painter.clear();
                            }
                        }
                    }
                    window.latest_projection = Some(projection.clone());
                    let stale: Vec<i32> = window
                        .leaf_painters
                        .keys()
                        .copied()
                        .filter(|pane_id| !live_leaf_panes.contains(pane_id))
                        .collect();
                    for pane_id in stale {
                        window.leaf_painters.remove(&pane_id);
                        window.last_leaf_viewport_sync.remove(&pane_id);
                        window.leaf_session_keys.remove(&pane_id);
                        stale_leaf_panes.push(pane_id);
                    }
                    // Host-driven per-window close confirmation lifecycle:
                    // `confirm_close` arms `close_prompt_armed` (also set at the
                    // decision); a later projection without the pending flag
                    // (cancel) releases the X guard so the window can prompt again.
                    if projection.close_window_confirm_visible {
                        window.close_prompt_armed = true;
                    } else if window.close_prompt_armed {
                        window.close_prompt_armed = false;
                        window.close_request_pending.set(false);
                    }
                    // Last tab closed in this Host window: take the normal
                    // window-close path exactly once. The native-X guard makes
                    // this race-free with an in-flight `request_close_window`;
                    // repeated projections of the same `true` flag do nothing.
                    // Close All Tabs clears the request (new page) and the
                    // initial empty workspace / failed new page never set it.
                    if note_requested_window_close(window, projection.window_close_requested) {
                        request_window_close_from_flag = true;
                    }
                    // An emptied non-main window closes itself (mirrors Slint's
                    // `close_empty_secondary_window` after moving/closing its last
                    // tab). The main window keeps its empty "no tabs" state.
                    if empty
                        && main_id != Some(window_id)
                        && !window.empty_close_requested
                        && !window.close_request_pending.get()
                    {
                        window.empty_close_requested = true;
                        request_empty_close = true;
                    }
                    if let Some(latest) = window.latest_projection.as_ref() {
                        let next = terminal_input_state(latest, &window.painter, terminal_focused);
                        window.input_state.set(next);
                    }
                }
                if let Some(cached) = shared_state.cached_leaf_snapshots.get_mut(&window_id) {
                    cached.retain(|pane_id, _| live_leaf_panes.contains(pane_id));
                }
            }
            for pane_id in stale_leaf_panes {
                let _ = view.update(cx, |this, cx| {
                    this.set_terminal_slot_leaf(pane_id, TerminalSlot::Empty, cx);
                });
            }
            if let Some(pane_id) = newly_focused_leaf {
                let _ = view.update(cx, |this, cx| {
                    this.set_terminal_slot_leaf(pane_id, TerminalSlot::Empty, cx);
                });
            }
            if let Some((pane_id, snapshot)) = unfocused_leaf_seed {
                // The newly unfocused pane is no longer carried by the primary
                // slot; seed its leaf frame from the shared primary snapshot at
                // its own leaf scale (no Host re-fetch, no grid clone).
                let leaf_scale = view
                    .read_with(&*cx, |this, _| {
                        this.leaf_viewport_metrics()
                            .get(&pane_id)
                            .map(|(_, _, scale)| *scale)
                    })
                    .unwrap_or_else(|| {
                        shared
                            .borrow()
                            .main_windows
                            .get(&window_id)
                            .map_or(1.0, |window| window.painter.scale())
                    });
                let mut seeded_slot: Option<TerminalSlot> = None;
                {
                    let mut shared_state = shared.borrow_mut();
                    if let Some(window) = shared_state.main_windows.get_mut(&window_id) {
                        // Focus may have moved again while this event was handled.
                        if !leaf_carried_by_primary(window.latest_projection.as_ref(), pane_id)
                            && window.latest_projection.as_ref().is_some_and(|projection| {
                                split_leaf_is_live_terminal(projection, pane_id)
                            })
                        {
                            let painter = window.leaf_painters.entry(pane_id).or_default();
                            painter.set_scale(leaf_scale);
                            painter.update_shared_snapshot(&snapshot);
                            if painter.image().is_some() {
                                window
                                    .leaf_session_keys
                                    .insert(pane_id, snapshot.session_key.clone());
                                window.last_leaf_viewport_sync.remove(&pane_id);
                                seeded_slot = Some(terminal_slot(painter));
                            }
                        }
                    }
                }
                if let Some(slot) = seeded_slot {
                    let _ = view.update(cx, |this, cx| {
                        this.set_terminal_slot_leaf(pane_id, slot, cx);
                    });
                }
            }
            if request_empty_close {
                let worker = worker_of(shared);
                worker.send(HostCommand::RequestCloseWindow { window_id });
            }
            if request_window_close_from_flag {
                let worker = worker_of(shared);
                worker.send(HostCommand::RequestCloseWindow { window_id });
            }
            sync_tool_windows_from_projection(window_id, &projection, cx, shared);
        }
        HostEvent::Snapshot {
            window_id,
            snapshot,
        } => {
            let existing_view = shared
                .borrow()
                .main_windows
                .get(&window_id)
                .map(|window| window.view.clone());
            let Some(view) = existing_view else {
                // The GPUI window build has not run yet: cache the snapshot so
                // `build_main_window` can seed its TerminalPainter.
                let mut state = shared.borrow_mut();
                if !state.forgotten.contains(&window_id) {
                    state
                        .cached_snapshots
                        .insert(window_id, snapshot.map(|boxed| Arc::new(*boxed)));
                }
                return;
            };
            let terminal_focused = view.read_with(&*cx, |this, _| {
                matches!(
                    this.state().workspace_content(),
                    WorkspaceContent::Terminal { .. }
                )
            });
            let mut changed_slot = None;
            let mut next_input = None;
            {
                let mut state = shared.borrow_mut();
                if state.forgotten.contains(&window_id) {
                    return;
                }
                if let Some(window) = state.main_windows.get_mut(&window_id) {
                    match snapshot {
                        Some(snapshot) => {
                            // Share the event's owned snapshot with the painter
                            // instead of cloning the whole cell grid.
                            let snapshot: Arc<WireTerminalSnapshot> = Arc::new(*snapshot);
                            if window.last_session_key.as_deref()
                                != Some(snapshot.session_key.as_str())
                            {
                                // A new session/appearance may need a fresh PTY
                                // size hint.
                                window.last_viewport_sync = None;
                                window.last_session_key = Some(snapshot.session_key.clone());
                            }
                            if window.painter.update_shared_snapshot(&snapshot) {
                                changed_slot = Some(terminal_slot(&window.painter));
                            }
                        }
                        None => {
                            window.last_viewport_sync = None;
                            window.last_session_key = None;
                            if window.painter.clear() {
                                changed_slot = Some(TerminalSlot::Empty);
                            }
                        }
                    }
                    if let Some(projection) = window.latest_projection.as_ref() {
                        next_input = Some((
                            window.input_state.clone(),
                            terminal_input_state(projection, &window.painter, terminal_focused),
                        ));
                    }
                }
            }
            if let Some(slot) = changed_slot {
                let _ = view.update(cx, |this, cx| this.set_terminal_slot(slot, cx));
            }
            if let Some((input_state, next)) = next_input {
                input_state.set(next);
            }
        }
        HostEvent::SecondarySnapshot {
            window_id,
            snapshot,
        } => {
            let existing_view = shared
                .borrow()
                .main_windows
                .get(&window_id)
                .map(|window| window.view.clone());
            let Some(view) = existing_view else {
                let mut state = shared.borrow_mut();
                if !state.forgotten.contains(&window_id) {
                    state
                        .cached_secondary_snapshots
                        .insert(window_id, snapshot.map(|boxed| Arc::new(*boxed)));
                }
                return;
            };
            let mut changed_slot = None;
            {
                let mut state = shared.borrow_mut();
                if state.forgotten.contains(&window_id) {
                    return;
                }
                if let Some(window) = state.main_windows.get_mut(&window_id) {
                    match snapshot {
                        Some(snapshot) => {
                            let snapshot: Arc<WireTerminalSnapshot> = Arc::new(*snapshot);
                            if window.secondary_painter.update_shared_snapshot(&snapshot) {
                                changed_slot = Some(terminal_slot(&window.secondary_painter));
                            }
                        }
                        None => {
                            if window.secondary_painter.clear() {
                                changed_slot = Some(TerminalSlot::Empty);
                            }
                        }
                    }
                }
            }
            if let Some(slot) = changed_slot {
                let _ = view.update(cx, |this, cx| this.set_terminal_slot_secondary(slot, cx));
            }
        }
        HostEvent::LeafSnapshot {
            window_id,
            pane_id,
            snapshot,
        } => {
            // Stage F (Q7): one split leaf's own real terminal frame. Each
            // pane id gets its own TerminalPainter + TerminalSlot; a `None`
            // clears that leaf back to the honest "waiting for terminal" state.
            // The focused leaf of the current projection is already carried by
            // the primary painter / terminal slot (`self.terminal`), so its
            // leaf event is skipped: no second raster, leaf painter or slot.
            let existing_view = shared
                .borrow()
                .main_windows
                .get(&window_id)
                .map(|window| window.view.clone());
            let Some(view) = existing_view else {
                let mut state = shared.borrow_mut();
                if state.forgotten.contains(&window_id) {
                    return;
                }
                // Before the window is built the primary snapshot seed
                // (`cached_snapshots`) carries the focused leaf; never seed a
                // duplicate leaf frame for it. The projection always arrives
                // before its leaf frames (same worker refresh order).
                if leaf_carried_by_primary(state.cached_projections.get(&window_id), pane_id) {
                    return;
                }
                state
                    .cached_leaf_snapshots
                    .entry(window_id)
                    .or_default()
                    .insert(pane_id, snapshot.map(|boxed| Arc::new(*boxed)));
                return;
            };
            let mut changed_slot: Option<TerminalSlot> = None;
            {
                let mut state = shared.borrow_mut();
                if state.forgotten.contains(&window_id) {
                    return;
                }
                match state.main_windows.get(&window_id) {
                    Some(window) => {
                        if leaf_carried_by_primary(window.latest_projection.as_ref(), pane_id) {
                            // Focused leaf: the view renders it from the primary
                            // slot. Its leaf painter pixels were cleared when
                            // focus arrived; an unchanged frame is re-seeded from
                            // the shared primary snapshot when focus moves off.
                            return;
                        }
                    }
                    None => return,
                }
                if let Some(window) = state.main_windows.get_mut(&window_id) {
                    match snapshot {
                        Some(snapshot) => {
                            let snapshot: Arc<WireTerminalSnapshot> = Arc::new(*snapshot);
                            // A different session under the same pane id may
                            // have its own PTY size; resync that leaf's grid.
                            let session_changed = window
                                .leaf_session_keys
                                .get(&pane_id)
                                .is_none_or(|known| known != &snapshot.session_key);
                            if session_changed {
                                window
                                    .leaf_session_keys
                                    .insert(pane_id, snapshot.session_key.clone());
                                window.last_leaf_viewport_sync.remove(&pane_id);
                            }
                            let painter = window.leaf_painters.entry(pane_id).or_default();
                            if painter.update_shared_snapshot(&snapshot) {
                                changed_slot = Some(terminal_slot(painter));
                            }
                        }
                        None => {
                            window.leaf_painters.remove(&pane_id);
                            window.last_leaf_viewport_sync.remove(&pane_id);
                            window.leaf_session_keys.remove(&pane_id);
                            changed_slot = Some(TerminalSlot::Empty);
                        }
                    }
                }
            }
            if let Some(slot) = changed_slot {
                let _ = view.update(cx, |this, cx| {
                    this.set_terminal_slot_leaf(pane_id, slot, cx);
                });
            }
        }
        HostEvent::WindowOpened { window_id } => {
            ensure_main_window_opened(window_id, cx, shared);
        }
        HostEvent::CloseWindowDecision {
            window_id,
            action,
            active_count,
            is_last: _,
        } => match action {
            CloseWindowAction::CloseNow => {
                let shared_for_close = shared.clone();
                cx.update(|app| close_main_window(app, window_id, &shared_for_close));
            }
            CloseWindowAction::ConfirmClose => {
                // The Host set its per-window pending flag: the projection drives
                // the overlay. Arm the X guard for the pending window.
                let mut state = shared.borrow_mut();
                if let Some(window) = state.main_windows.get_mut(&window_id) {
                    window.close_prompt_armed = true;
                }
            }
            CloseWindowAction::ConfirmQuit => {
                // Last window with active connections: Shell-local quit prompt
                // (the Host projects no pending flag for this decision).
                let view = shared
                    .borrow()
                    .main_windows
                    .get(&window_id)
                    .map(|window| window.view.clone());
                if let Some(view) = view {
                    let _ = view.update(cx, |this, cx| {
                        this.show_quit_close_prompt(active_count, cx);
                    });
                    // Stage E / E5: present the last-window quit confirmation in
                    // its own native `WindowClose` window (seeded from this
                    // main view's local prompt) instead of an in-window overlay.
                    let shared_for_open = shared.clone();
                    cx.update(|app| {
                        let worker = worker_of(&shared_for_open);
                        open_tool_window(
                            app,
                            ToolWindowKind::WindowClose,
                            &worker,
                            &shared_for_open,
                            Some(window_id),
                        );
                    });
                }
            }
        },
        HostEvent::CloseWindowNow { window_id } => {
            let shared_for_close = shared.clone();
            cx.update(|app| close_main_window(app, window_id, &shared_for_close));
        }
        HostEvent::PluginUiAsset {
            asset_id,
            revision,
            result,
        } => {
            // Broadcast: only the view whose current prompt expects this
            // `(asset_id, revision)` accepts it (`set_plugin_prompt_image`
            // ignores stale replies).
            let views: Vec<Entity<ShellView>> = {
                let state = shared.borrow();
                state
                    .main_windows
                    .values()
                    .map(|window| window.view.clone())
                    .chain(state.tool_windows.values().map(|slot| slot.view.clone()))
                    .collect()
            };
            for view in views {
                let asset_id = asset_id.clone();
                let result = result.clone();
                let _ = view.update(cx, |this, cx| {
                    this.set_plugin_prompt_image(&asset_id, revision, result, cx);
                });
            }
        }
        HostEvent::Clipboard(Some(text)) => {
            cx.update(|cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            });
        }
        HostEvent::Clipboard(None) => {}
        HostEvent::Error(message) => {
            eprintln!("host error: {message}");
            // `open_new_folder_editor` failed (e.g. the parent folder vanished):
            // no editor will appear, so return to the manager at once instead
            // of leaving a pending return that a later unrelated Folder
            // Editor close could consume.
            let failed_owner = {
                let mut state = shared.borrow_mut();
                folder_return_on_open_error(&mut state.pending_folder_manager_return, &message)
            };
            if let Some(owner) = failed_owner {
                let shared_for_open = shared.clone();
                cx.update(|app| {
                    let worker = worker_of(&shared_for_open);
                    open_tool_window(
                        app,
                        ToolWindowKind::SessionsManager,
                        &worker,
                        &shared_for_open,
                        Some(owner),
                    );
                });
            }
            let views: Vec<Entity<ShellView>> = {
                let state = shared.borrow();
                state
                    .main_windows
                    .values()
                    .map(|window| window.view.clone())
                    .chain(state.tool_windows.values().map(|slot| slot.view.clone()))
                    .collect()
            };
            for view in views {
                let message = message.clone();
                let _ = view.update(cx, |this, cx| {
                    let mut state = this.state().clone();
                    state.status.status_text = message;
                    this.set_state(state, cx);
                });
            }
        }
        HostEvent::Exited => {
            cx.update(|cx| cx.quit());
        }
    }
}

/// Poll every frame: sync the Host's interactive window with the OS-active one
/// (covers window switches before any key/click) and push terminal scale /
/// viewport metrics for each window's primary + secondary panes.
fn sync_interactive_window_focus(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let handles: Vec<(u64, AnyWindowHandle)> = shared
        .borrow()
        .main_windows
        .iter()
        .map(|(host_id, window)| (*host_id, window.handle))
        .collect();
    for (host_id, handle) in handles {
        let active = handle
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false);
        if active {
            let worker = worker_of(shared);
            focus_host_window(host_id, &worker, shared);
            break;
        }
    }
}

fn sync_window_terminals(cx: &mut gpui::AsyncApp, shared: &Shared) {
    let window_ids: Vec<u64> = shared.borrow().main_windows.keys().copied().collect();
    for window_id in window_ids {
        let (view, metrics, secondary_metrics, leaf_metrics, has_projection) = {
            let state = shared.borrow();
            let Some(window) = state.main_windows.get(&window_id) else {
                continue;
            };
            (
                window.view.clone(),
                window
                    .view
                    .read_with(&*cx, |this, _| this.terminal_viewport_metrics()),
                window
                    .view
                    .read_with(&*cx, |this, _| this.secondary_terminal_viewport_metrics()),
                // Stage F (Q7): every split leaf's own content rect (focused +
                // non-focused, banner height already excluded by the probe).
                window
                    .view
                    .read_with(&*cx, |this, _| this.leaf_viewport_metrics()),
                window.latest_projection.is_some(),
            )
        };
        let Some((width, height, scale)) = metrics else {
            continue;
        };

        // Primary pane: scale (repaint the cached frame when DPI changes),
        // viewport/PTY size sync (throttled) and the per-window PTY grid.
        let (primary_slot, secondary_slot, secondary_sync, leaf_slots, leaf_syncs) = {
            let mut state = shared.borrow_mut();
            // Never call `worker_of` while `state` is mutably borrowed.
            let worker = state
                .worker
                .clone()
                .expect("worker is installed before any window opens");
            let Some(window) = state.main_windows.get_mut(&window_id) else {
                continue;
            };
            let scale_changed = window.painter.set_scale(scale);
            let mut primary_slot = None;
            if scale_changed && window.painter.repaint() {
                primary_slot = Some(terminal_slot(&window.painter));
            }
            if has_projection
                && (window.last_viewport_sync.is_none()
                    || window.last_repaint_check.elapsed() >= VIEWPORT_SYNC_INTERVAL)
            {
                let (columns, rows) = window.painter.terminal_size(width, height);
                sync_window_viewport(
                    &worker,
                    window_id,
                    &mut window.last_viewport_sync,
                    columns,
                    rows,
                    scale,
                );
                window.last_repaint_check = Instant::now();
            }

            let mut secondary_slot = None;
            let mut secondary_sync = None;
            if let Some((sw, sh, sscale)) = secondary_metrics {
                let changed = window.secondary_painter.set_scale(sscale);
                if changed && window.secondary_painter.repaint() {
                    secondary_slot = Some(terminal_slot(&window.secondary_painter));
                }
                if has_projection {
                    let (columns, rows) = window.secondary_painter.terminal_size(sw, sh);
                    let key = (columns, rows, sscale);
                    if window.last_secondary_viewport_sync != Some(key) {
                        window.last_secondary_viewport_sync = Some(key);
                        secondary_sync = Some((columns, rows));
                    }
                }
            }

            // Stage F (Q7): every split leaf gets its own painter scale/repaint
            // and its own PTY grid sync (`sync_window_pane_terminal_size`), so
            // 3+ leaves are not stuck at a default grid or sharing one size.
            // The focused leaf is carried by the primary painter above (slot +
            // `sync_window_terminal_size`), so it is skipped here: it must not
            // create an un-appeared leaf painter whose default font metrics
            // would resize the focused PTY grid wrongly.
            let focused_leaf_pane = window
                .latest_projection
                .as_ref()
                .and_then(focused_split_pane);
            let mut leaf_slots: Vec<(i32, TerminalSlot)> = Vec::new();
            let mut leaf_syncs: Vec<(i32, u16, u16)> = Vec::new();
            for (pane_id, (leaf_w, leaf_h, leaf_scale)) in &leaf_metrics {
                let pane_id = *pane_id;
                if focused_leaf_pane == Some(pane_id) {
                    // The focused leaf still needs its own immediate PTY grid
                    // sync (`sync_window_pane_terminal_size`) even though its
                    // pixels come from the primary painter: otherwise resizing
                    // a split would wait for the primary path's 192ms tick.
                    // Use the primary painter's renderer metrics (do not
                    // create a default-font leaf painter that would report the
                    // wrong cell metrics).
                    if has_projection {
                        let (columns, rows) = window.painter.terminal_size(*leaf_w, *leaf_h);
                        let key = (columns, rows, *leaf_scale);
                        if window.last_leaf_viewport_sync.get(&pane_id) != Some(&key) {
                            window.last_leaf_viewport_sync.insert(pane_id, key);
                            leaf_syncs.push((pane_id, columns, rows));
                        }
                    }
                    continue;
                }
                let painter = window.leaf_painters.entry(pane_id).or_default();
                let changed = painter.set_scale(*leaf_scale);
                if changed && painter.repaint() {
                    leaf_slots.push((pane_id, terminal_slot(painter)));
                }
                if has_projection {
                    let (columns, rows) = painter.terminal_size(*leaf_w, *leaf_h);
                    let key = (columns, rows, *leaf_scale);
                    if window.last_leaf_viewport_sync.get(&pane_id) != Some(&key) {
                        window.last_leaf_viewport_sync.insert(pane_id, key);
                        leaf_syncs.push((pane_id, columns, rows));
                    }
                }
            }
            (
                primary_slot,
                secondary_slot,
                secondary_sync,
                leaf_slots,
                leaf_syncs,
            )
        };

        if let Some(slot) = primary_slot {
            let _ = view.update(cx, |this, cx| this.set_terminal_slot(slot, cx));
        }
        if let Some(slot) = secondary_slot {
            let _ = view.update(cx, |this, cx| this.set_terminal_slot_secondary(slot, cx));
        }
        for (pane_id, slot) in leaf_slots {
            let _ = view.update(cx, |this, cx| {
                this.set_terminal_slot_leaf(pane_id, slot, cx)
            });
        }
        if let Some((columns, rows)) = secondary_sync {
            let worker = worker_of(shared);
            send_ui_call(
                &worker,
                "sync_window_secondary_terminal_size",
                serde_json::json!([window_id, columns, rows]),
            );
        }
        if !leaf_syncs.is_empty() {
            let worker = worker_of(shared);
            for (pane_id, columns, rows) in leaf_syncs {
                send_ui_call(
                    &worker,
                    "sync_window_pane_terminal_size",
                    serde_json::json!([window_id, pane_id, columns, rows]),
                );
            }
        }
    }
}

async fn pump_host_events(events: Receiver<HostEvent>, cx: &mut gpui::AsyncApp, shared: Shared) {
    loop {
        let mut saw_event = false;
        loop {
            match events.try_recv() {
                Ok(event) => {
                    saw_event = true;
                    handle_host_event(event, cx, &shared);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    cx.update(|cx| cx.quit());
                    return;
                }
            }
        }
        // Stage D / S1: native tool-window lifecycle + ownership run before
        // focus/terminal sync and before the next render: finished tool
        // surfaces (Shell-local Find / Sessions Manager closes, Host-projected
        // dialog flags dropped) lose their native window, and every main window
        // learns which kinds are currently hosted natively.
        ensure_local_prompt_tool_windows(cx, &shared);
        sync_tool_windows_lifecycle(cx, &shared);
        // Sessions Manager New Folder return: decide from the owner's latest
        // projection whether a folder was created, then select/reveal it or
        // reopen the manager (after the manager's own close above freed the
        // single tool-window slot).
        advance_folder_manager_return(cx, &shared);
        sync_native_tool_ownership(cx, &shared);
        sync_interactive_window_focus(cx, &shared);
        sync_window_terminals(cx, &shared);
        if !saw_event {
            cx.background_executor().timer(EVENT_POLL_INTERVAL).await;
        }
    }
}

/// GPUI `WindowId` closed outside `close_main_window` (platform destroy, app
/// quit, native X on a tool window): drop the registry entry, tell the worker
/// to stop polling a vanished main window and quit when no main window remains.
fn handle_gpui_window_closed(
    gpui_id: WindowId,
    cx: &mut App,
    shared: &Shared,
    worker: &Rc<HostWorker>,
) {
    let mut removed_main = None;
    let mut removed_tool: Option<(ToolWindowKind, Option<u64>)> = None;
    {
        let mut state = shared.borrow_mut();
        if let Some(host_id) = state.gpui_to_host.remove(&gpui_id) {
            state.main_windows.remove(&host_id);
            state.cached_projections.remove(&host_id);
            state.cached_snapshots.remove(&host_id);
            state.cached_secondary_snapshots.remove(&host_id);
            state.cached_leaf_snapshots.remove(&host_id);
            state.forgotten.insert(host_id);
            if state.last_focused == Some(host_id) {
                state.last_focused = None;
            }
            if state
                .pending_folder_manager_return
                .as_ref()
                .is_some_and(|pending| pending.owner == host_id)
            {
                state.pending_folder_manager_return = None;
            }
            removed_main = Some(host_id);
        }
        if let Some(kind) = state.gpui_to_tool.remove(&gpui_id) {
            let owner = state.tool_windows.remove(&kind).and_then(|slot| slot.owner);
            removed_tool = Some((kind, owner));
        }
    }
    // Stage E / E5: a tool window closed natively (X) hands a Shell-local
    // prompt back to its owning main window: clear the owner's prompt and, for
    // the last-window quit confirmation, release its native-X guard so another
    // close click can prompt again.
    if let Some((kind, Some(owner_id))) = removed_tool {
        if matches!(
            kind,
            ToolWindowKind::About
                | ToolWindowKind::TextPrompt
                | ToolWindowKind::ConfirmPrompt
                | ToolWindowKind::SftpLocalPrompt
                | ToolWindowKind::WindowClose
        ) {
            let (view, pending) = {
                let state = shared.borrow();
                match state.main_windows.get(&owner_id) {
                    Some(main) => (
                        Some(main.view.clone()),
                        Some(main.close_request_pending.clone()),
                    ),
                    None => (None, None),
                }
            };
            if let Some(view) = view {
                let _ = view.update(cx, |this, cx| this.clear_local_prompt_for(kind, cx));
            }
            if kind == ToolWindowKind::WindowClose {
                if let Some(pending) = pending {
                    pending.set(false);
                }
            }
        }
    }
    if let Some(host_id) = removed_main {
        worker.send(HostCommand::ForgetWindow { window_id: host_id });
        let no_main_left = shared.borrow().main_windows.is_empty();
        if no_main_left {
            worker.shutdown();
            cx.quit();
        }
    }
}

fn run() {
    let config_dir = config_dir_from_args().unwrap_or_else(default_config_dir);
    let (worker, events) = host_worker::spawn(config_dir);
    let worker = Rc::new(worker);
    let shared: Shared = Rc::new(RefCell::new(SharedUi {
        worker: Some(worker.clone()),
        ..Default::default()
    }));

    application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            {
                let worker_for_quit = worker.clone();
                cx.on_action(move |_: &Quit, cx| {
                    worker_for_quit.quit_application();
                    cx.quit();
                });
            }
            {
                // Cleanup for windows GPUI removed without our explicit close
                // path (platform destroy / app quit / native X on a tool window).
                // A main window whose last window is gone releases the Host.
                let shared_for_closed = shared.clone();
                let worker_for_closed = worker.clone();
                cx.on_window_closed(move |cx, gpui_id| {
                    handle_gpui_window_closed(gpui_id, cx, &shared_for_closed, &worker_for_closed);
                })
                .detach();
            }
            open_main_window(cx, host_worker::WINDOW_ID, &shared);

            let shared_for_pump = shared.clone();
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                pump_host_events(events, cx, shared_for_pump).await;
            })
            .detach();

            cx.activate(true);
        });
}

fn main() {
    run();
}

// A minimal Quit action; global shortcuts are added as the view grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = yshell, no_json)]
struct Quit;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Regression for the close-tabs confirmation bool argument: the Host's
    /// `confirm_close_tabs_with` decodes `arg_bool`, so the wire argument must
    /// be a JSON boolean. The generic string bridge (and the `HostCall`
    /// placeholder in state.rs) would send `"false"` / `"true"`, which the
    /// Host rejects. Both bool values and the cancel call are covered.
    #[test]
    fn confirm_close_tabs_sends_a_json_bool_never_a_string() {
        let (method, args) =
            host_call_for_action(&ShellAction::ConfirmCloseTabs { dont_ask: false })
                .expect("confirm must map to a Host call");
        assert_eq!(method, "confirm_close_tabs_with");
        assert_eq!(args, json!([false]));
        assert!(matches!(
            args.as_array().and_then(|items| items.first()),
            Some(Value::Bool(false))
        ));

        let (method, args) =
            host_call_for_action(&ShellAction::ConfirmCloseTabs { dont_ask: true })
                .expect("confirm must map to a Host call");
        assert_eq!(method, "confirm_close_tabs_with");
        assert_eq!(args, json!([true]));
        assert!(matches!(
            args.as_array().and_then(|items| items.first()),
            Some(Value::Bool(true))
        ));
        assert!(
            !args.to_string().contains("\"true\""),
            "bool argument must not be a JSON string: {args}"
        );

        let (method, args) = host_call_for_action(&ShellAction::CancelCloseTabs)
            .expect("cancel must map to a Host call");
        assert_eq!(method, "cancel_close_tabs");
        assert_eq!(args, json!([]));
    }

    /// The view-local checkbox action has no Host call of its own; the bool
    /// travels in `ConfirmCloseTabs`.
    #[test]
    fn close_tabs_checkbox_has_no_host_call_of_its_own() {
        assert!(
            host_call_for_action(&ShellAction::SetCloseTabsDontAskAgain { value: true }).is_none()
        );
    }

    /// The P0 Quick Connect routing is preserved: the rewritten concrete
    /// target maps to `handle_quick_connect([target])`, while a bare Submit
    /// (which would need a forbidden entity read) is dropped defensively.
    #[test]
    fn quick_connect_submit_target_maps_to_handle_quick_connect() {
        let (method, args) = host_call_for_action(&ShellAction::QuickConnectSubmitTarget {
            target: "alice@edge:22".to_owned(),
        })
        .expect("concrete target maps");
        assert_eq!(method, "handle_quick_connect");
        assert_eq!(args, json!(["alice@edge:22"]));
        assert!(host_call_for_action(&ShellAction::QuickConnectSubmit).is_none());
    }

    /// Connection toolbar + Quick Connect form/Protocol calls + the settings
    /// toggle keep their exact Host method names and JSON argument shapes.
    #[test]
    fn toolbar_and_quick_connect_form_actions_map_to_host_ui_calls() {
        let cases: Vec<(ShellAction, &'static str, Value)> = vec![
            (
                ShellAction::OpenQuickConnect,
                "open_quick_connect",
                json!([]),
            ),
            (
                ShellAction::DisconnectActiveSession,
                "disconnect_active_session",
                json!([]),
            ),
            (
                ShellAction::ReconnectActiveSession,
                "reconnect_active_session",
                json!([]),
            ),
            (
                ShellAction::SaveActiveConnectionAsSession,
                "save_active_connection_as_session",
                json!([]),
            ),
            (
                ShellAction::SetActiveConnectionEncoding {
                    id: "gbk".to_owned(),
                },
                "set_active_connection_encoding",
                json!(["gbk"]),
            ),
            (
                ShellAction::QuickConnectProtocol {
                    protocol: "telnet".to_owned(),
                },
                "set_quick_connect_protocol",
                json!(["telnet"]),
            ),
            (
                ShellAction::QuickConnectField {
                    field_id: "host".to_owned(),
                    value: "edge-01".to_owned(),
                },
                "update_quick_connect_field",
                json!(["host", "edge-01"]),
            ),
            (
                ShellAction::RefreshQuickConnectSerialPorts,
                "refresh_quick_connect_serial_ports",
                json!([]),
            ),
            (
                ShellAction::QuickConnectFormSubmit,
                "submit_quick_connect_form",
                json!([]),
            ),
            (
                ShellAction::QuickConnectSaveSession,
                "save_quick_connect_as_session",
                json!([]),
            ),
            (
                ShellAction::CloseQuickConnect,
                "dismiss_quick_connect",
                json!([]),
            ),
        ];
        for (action, method, args) in cases {
            let (actual_method, actual_args) =
                host_call_for_action(&action).expect("action maps to a Host call");
            assert_eq!(actual_method, method, "{action:?}");
            assert_eq!(actual_args, args, "{action:?}");
        }
        // The view-local focus move never sends anything.
        assert!(host_call_for_action(&ShellAction::QuickConnectFocus {
            focus: view::QuickConnectFocus::Submit,
        })
        .is_none());

        // Settings → General "Show Quick Connect on new tabs" persists
        // immediately with a JSON boolean argument.
        let (method, args) = host_call_for_action(
            &view::settings_dialog::SettingsEdit::NewPageQuickConnect(true).to_action(),
        )
        .expect("settings toggle maps");
        assert_eq!(method, "set_new_page_quick_connect");
        assert_eq!(args, json!([true]));
        assert!(args[0].is_boolean());
        let (method, args) = host_call_for_action(
            &view::settings_dialog::SettingsEdit::NewPageQuickConnect(false).to_action(),
        )
        .expect("settings toggle maps");
        assert_eq!(method, "set_new_page_quick_connect");
        assert_eq!(args, json!([false]));
        assert!(args[0].is_boolean());
    }

    /// Ordinary string-argument actions still go through the generic
    /// `suggested_host_call` bridge with JSON strings.
    #[test]
    fn ordinary_actions_keep_the_string_argument_bridge() {
        let (method, args) = host_call_for_action(&ShellAction::CloseTab {
            tab_id: "tab-12345678".to_owned(),
        })
        .expect("close tab maps");
        assert_eq!(method, "request_close_tab");
        assert_eq!(args, json!(["tab-12345678"]));

        let (method, args) = host_call_for_action(&ShellAction::StartTunnel {
            id: "local-8080".to_owned(),
        })
        .expect("start tunnel maps");
        assert_eq!(method, "start_tunnel");
        assert_eq!(args, json!(["local-8080"]));

        assert!(host_call_for_action(&ShellAction::ToggleFocusMode).is_none());
    }

    /// SFTP external drag-in: `drop_on_remote(["external", index, [paths],
    /// false, false])`. The path list must be a JSON array of strings (never a
    /// flattened string), and the index / modifier bools must keep their JSON
    /// types because the Host decodes `arg_i32` / `arg_bool` positionally.
    #[test]
    fn host_arg_str_list_maps_to_a_json_string_array() {
        let action = ShellAction::HostUiCall {
            method: "drop_on_remote",
            args: vec![
                HostArg::Str("external".to_owned()),
                HostArg::Int(-1),
                HostArg::StrList(vec![
                    "C:\\work\\a.txt".to_owned(),
                    "D:\\data\\b.bin".to_owned(),
                ]),
                HostArg::Bool(false),
                HostArg::Bool(false),
            ],
        };
        let (method, args) = host_call_for_action(&action).expect("drop call maps");
        assert_eq!(method, "drop_on_remote");
        assert_eq!(
            args,
            json!([
                "external",
                -1,
                ["C:\\work\\a.txt", "D:\\data\\b.bin"],
                false,
                false
            ])
        );
        let paths = args[2].as_array().expect("paths are a JSON array");
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().all(Value::is_string));
        assert!(args[3].is_boolean());
        assert!(args[4].is_boolean());

        // An empty list still maps to an empty JSON array, not a missing arg.
        let empty = ShellAction::HostUiCall {
            method: "drop_on_remote",
            args: vec![HostArg::StrList(Vec::new())],
        };
        let (_, args) = host_call_for_action(&empty).expect("empty list maps");
        assert_eq!(args, json!([[]]));
    }

    /// B1 split ratio: the Host decodes `arg_i32` + `arg_f32`, so the ratio must
    /// be a JSON float (`permille / 1000.0`), never an integer or string.
    #[test]
    fn split_ratio_maps_to_int_id_and_float_ratio() {
        let (method, args) = host_call_for_action(&ShellAction::SetSplitRatio {
            split_id: 7,
            ratio_permille: 375,
        })
        .expect("split ratio maps");
        assert_eq!(method, "set_split_ratio");
        assert_eq!(args, json!([7, 0.375]));
        assert!(args[0].is_i64());
        assert!(args[1].is_f64());
    }

    /// Multi-window actions that need the dispatching window's Host id never
    /// fall through to the generic string bridge (which could not supply it).
    #[test]
    fn window_actions_are_not_generic_string_calls() {
        for action in [
            ShellAction::NewWindow,
            ShellAction::MoveTabToNewWindow {
                tab_id: "tab-1".to_owned(),
            },
            ShellAction::MoveTabToMainWindow {
                tab_id: "tab-1".to_owned(),
            },
            ShellAction::ConfirmCloseWindow { dont_ask: false },
            ShellAction::ConfirmCloseWindow { dont_ask: true },
            ShellAction::CancelCloseWindow,
            ShellAction::ConfirmQuitWindow,
            ShellAction::CancelQuitWindow,
            ShellAction::SetCloseWindowDontAsk { value: true },
            // Stage D / S1: tool-window entry points are handled per window
            // (`open_tool_window`) and never by the generic string bridge.
            ShellAction::OpenSettings,
            ShellAction::OpenFind,
            ShellAction::OpenSessionsManager,
            ShellAction::OpenShortcuts,
            ShellAction::OpenPluginsManager,
            ShellAction::CloseWindow,
        ] {
            assert!(
                host_call_for_action(&action).is_none(),
                "{action:?} must be handled per-window in handle_main_action"
            );
            assert_eq!(action.suggested_host_call(), None);
        }
    }

    /// Last-tab close notification from the Host projection: one
    /// `request_close_window` per `true` episode, no duplicate while the
    /// native-X guard is in flight, and re-armed after the Host clears the
    /// flag (Close All new page / cancel).
    #[test]
    fn requested_window_close_projection_fires_once_and_rearms() {
        assert_eq!(
            requested_window_close_step(false, false, false),
            (false, false)
        );
        assert_eq!(
            requested_window_close_step(true, false, false),
            (true, true)
        );
        // Repeated projections of the same episode do not re-send.
        assert_eq!(
            requested_window_close_step(true, true, false),
            (false, true)
        );
        // A native-X close request already in flight is not duplicated, but
        // the episode is marked seen so a later projection does not fire.
        assert_eq!(
            requested_window_close_step(true, false, true),
            (false, true)
        );
        // Host cleared the flag (Close All opened a new page / close prompt
        // cancelled): the next last-tab close can request again.
        assert_eq!(
            requested_window_close_step(false, true, false),
            (false, false)
        );
        assert_eq!(
            requested_window_close_step(false, true, true),
            (false, false)
        );
    }

    /// Stage D / S1: the close-window confirmation's `dont_ask` path keeps the
    /// bool (not a string) and the local checkbox does not fall through to the
    /// generic bridge.
    #[test]
    fn window_close_dont_ask_checkbox_is_local_and_confirm_stays_per_window() {
        assert!(
            host_call_for_action(&ShellAction::SetCloseWindowDontAsk { value: true }).is_none()
        );
        assert!(
            host_call_for_action(&ShellAction::SetCloseWindowDontAsk { value: false }).is_none()
        );
        assert!(
            host_call_for_action(&ShellAction::ConfirmCloseWindow { dont_ask: true }).is_none()
        );
        assert!(
            host_call_for_action(&ShellAction::ConfirmCloseWindow { dont_ask: false }).is_none()
        );
        assert_eq!(
            ShellAction::ConfirmCloseWindow { dont_ask: true }.suggested_host_call(),
            None
        );
    }

    // ---- Sessions Manager New Folder return --------------------------------

    fn view_row(kind: &str, depth: i32, label: &str, id: &str, selected: bool) -> SessionTreeRow {
        SessionTreeRow {
            kind: kind.to_owned(),
            depth,
            label: label.to_owned(),
            detail: String::new(),
            id: id.to_owned(),
            expanded: kind == "folder",
            selected,
            icon_name: String::new(),
            session_type: String::new(),
        }
    }

    fn wire_row(
        kind: &str,
        depth: i32,
        label: &str,
        id: &str,
        selected: bool,
    ) -> yshell_gpui_wire::projection::SessionTreeRow {
        yshell_gpui_wire::projection::SessionTreeRow {
            kind: kind.to_owned(),
            depth,
            label: label.to_owned(),
            id: id.to_owned(),
            expanded: kind == "folder",
            selected,
            ..Default::default()
        }
    }

    fn armed_pending(
        parent_id: Option<&str>,
        before: &[&str],
        now: Instant,
    ) -> Option<PendingFolderManagerReturn> {
        Some(PendingFolderManagerReturn {
            owner: 7,
            parent_id: parent_id.map(str::to_owned),
            before_folder_ids: before.iter().map(|id| (*id).to_owned()).collect(),
            phase: FolderReturnPhase::AwaitingEditor,
            phase_since: now,
            sent_at: now,
        })
    }

    fn open_pending(
        parent_id: Option<&str>,
        before: &[&str],
        now: Instant,
    ) -> Option<PendingFolderManagerReturn> {
        let mut pending = armed_pending(parent_id, before, now);
        if let Some(p) = pending.as_mut() {
            p.phase = FolderReturnPhase::EditorOpen;
            p.phase_since = now;
        }
        pending
    }

    /// Only a New Folder action emitted by the Sessions Manager tool window
    /// arms the return; main-menu New Folder (a different handler / kind) and
    /// every other manager action never do.
    #[test]
    fn manager_new_folder_return_arms_only_from_sessions_manager_new_folder() {
        let tree = vec![view_row(
            "folder",
            0,
            "Saved Sessions",
            "saved-sessions",
            false,
        )];
        let now = Instant::now();
        let root = arm_folder_manager_return(
            ToolWindowKind::SessionsManager,
            Some(7),
            &ShellAction::NewFolder,
            &tree,
            now,
        )
        .expect("manager toolbar / blank-area New Folder arms the return");
        assert_eq!(root.owner, 7);
        assert_eq!(root.parent_id, None);
        assert_eq!(
            root.before_folder_ids,
            BTreeSet::from(["saved-sessions".to_owned()])
        );
        assert_eq!(root.phase, FolderReturnPhase::AwaitingEditor);

        let nested = arm_folder_manager_return(
            ToolWindowKind::SessionsManager,
            Some(7),
            &ShellAction::NewFolderIn {
                parent_id: "saved-sessions".to_owned(),
                parent_name: "Saved Sessions".to_owned(),
            },
            &tree,
            now,
        )
        .expect("folder context New Folder Here arms the return");
        assert_eq!(nested.parent_id, Some("saved-sessions".to_owned()));

        // Main menu New Folder goes through handle_main_action (not this
        // helper); even if seen from a non-manager tool kind / without an
        // owner it must never arm.
        assert!(arm_folder_manager_return(
            ToolWindowKind::FolderEditor,
            Some(7),
            &ShellAction::NewFolder,
            &tree,
            now
        )
        .is_none());
        assert!(arm_folder_manager_return(
            ToolWindowKind::Settings,
            Some(7),
            &ShellAction::NewFolderIn {
                parent_id: "saved-sessions".to_owned(),
                parent_name: "Saved Sessions".to_owned(),
            },
            &tree,
            now
        )
        .is_none());
        assert!(arm_folder_manager_return(
            ToolWindowKind::SessionsManager,
            None,
            &ShellAction::NewFolder,
            &tree,
            now
        )
        .is_none());
        // Other Sessions Manager actions never arm a New Folder return.
        for action in [
            ShellAction::OpenSettings,
            ShellAction::NewSession,
            ShellAction::NewSessionHere {
                folder_id: "saved-sessions".to_owned(),
            },
            ShellAction::OpenSessionsManager,
        ] {
            assert!(arm_folder_manager_return(
                ToolWindowKind::SessionsManager,
                Some(7),
                &action,
                &tree,
                now
            )
            .is_none());
        }
    }

    /// Cancel / Esc / X (no created-folder status) reopens the manager with the
    /// search and selection untouched; a later unrelated Folder Editor close
    /// cannot fire the consumed return again.
    #[test]
    fn folder_return_reopens_manager_after_cancel_without_touching_search_or_selection() {
        let now = Instant::now();
        let mut pending = armed_pending(None, &["saved-sessions", "folder-prod"], now);

        let opened = ShellProjection {
            folder_editor_visible: true,
            folder_editor_is_new: true,
            ..Default::default()
        };
        assert!(advance_pending_folder_manager_return(
            &mut pending,
            Some(&opened),
            now + Duration::from_millis(50)
        )
        .is_empty());
        assert_eq!(
            pending.as_ref().map(|p| p.phase.clone()),
            Some(FolderReturnPhase::EditorOpen)
        );

        // Esc / X: status kind is not the created marker, search is still
        // active. Only the reopen happens: no clear / expand / select calls.
        let closed = ShellProjection {
            folder_editor_visible: false,
            folder_editor_is_new: false,
            session_search_text: "prod".to_owned(),
            session_tree_rows: vec![wire_row(
                "folder",
                0,
                "Saved Sessions",
                "saved-sessions",
                false,
            )],
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&closed),
            now + Duration::from_millis(100),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(pending.is_none());

        // Consumed: later unrelated Folder Editor projections are ignored.
        let later = advance_pending_folder_manager_return(
            &mut pending,
            Some(&closed),
            now + Duration::from_millis(200),
        );
        assert!(later.is_empty());
        assert!(pending.is_none());
    }

    /// A validation-error draft closed by cancel still has a non-created
    /// status kind: no selection or search clearing happens.
    #[test]
    fn folder_return_validation_error_cancel_only_reopens() {
        let now = Instant::now();
        let mut pending = open_pending(Some("saved-sessions"), &["saved-sessions"], now);
        let closed = ShellProjection {
            folder_editor_visible: false,
            folder_editor_status_kind_text: "folder-defaults-new-name-invalid".to_owned(),
            folder_editor_status_param_1_text: "reserved".to_owned(),
            session_search_text: "prod".to_owned(),
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&closed),
            now + Duration::from_millis(10),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(pending.is_none());
    }

    /// Created folder with an active search: first clear the search / expand
    /// all, then select the located folder under the expected parent, and only
    /// after the Host marks it selected reopen the manager — exactly once.
    #[test]
    fn folder_return_clears_search_expands_selects_created_folder_and_reopens_once() {
        let now = Instant::now();
        let mut pending = open_pending(Some("saved-sessions"), &["saved-sessions"], now);
        let saved = ShellProjection {
            folder_editor_visible: false,
            folder_editor_is_new: false,
            folder_editor_status_kind_text: "folder-defaults-created".to_owned(),
            folder_editor_status_param_1_text: "Fresh".to_owned(),
            session_search_text: "nomatch".to_owned(),
            session_tree_rows: vec![wire_row(
                "folder",
                0,
                "Saved Sessions",
                "saved-sessions",
                false,
            )],
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&saved),
            now + Duration::from_millis(10),
        );
        assert_eq!(
            effects,
            vec![
                FolderReturnEffect::ClearSessionSearch,
                FolderReturnEffect::ExpandAllFolders
            ]
        );
        assert!(matches!(
            pending.as_ref().map(|p| p.phase.clone()),
            Some(FolderReturnPhase::LocatingCreated { .. })
        ));

        let cleared = ShellProjection {
            folder_editor_visible: false,
            folder_editor_status_kind_text: "folder-defaults-created".to_owned(),
            folder_editor_status_param_1_text: "Fresh".to_owned(),
            session_search_text: String::new(),
            session_tree_rows: vec![
                wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
                wire_row("folder", 1, "Prod", "folder-prod", false),
                wire_row("folder", 1, "Fresh", "folder-fresh", false),
            ],
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&cleared),
            now + Duration::from_millis(20),
        );
        assert_eq!(
            effects,
            vec![FolderReturnEffect::SelectFolder("folder-fresh".to_owned())]
        );
        assert_eq!(
            pending.as_ref().map(|p| p.phase.clone()),
            Some(FolderReturnPhase::SelectingCreated {
                folder_id: "folder-fresh".to_owned()
            })
        );

        let selected = ShellProjection {
            session_tree_rows: vec![
                wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
                wire_row("folder", 1, "Prod", "folder-prod", false),
                wire_row("folder", 1, "Fresh", "folder-fresh", true),
            ],
            ..cleared.clone()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&selected),
            now + Duration::from_millis(30),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(pending.is_none());
        // Reopen exactly once: the consumed pending does nothing afterwards.
        assert!(advance_pending_folder_manager_return(
            &mut pending,
            Some(&selected),
            now + Duration::from_millis(40)
        )
        .is_empty());
        assert!(pending.is_none());
    }

    /// With an already unfiltered tree and the created row visible, the
    /// folder id is found by the `before` difference / name + parent and
    /// selected directly (no search-clear / expand round-trip). A root-level
    /// New Folder is matched at depth 0 and never under the built-in folder.
    #[test]
    fn folder_return_selects_created_root_folder_directly_when_tree_is_unfiltered() {
        let now = Instant::now();
        let mut pending = open_pending(None, &["saved-sessions"], now);
        let saved = ShellProjection {
            folder_editor_visible: false,
            folder_editor_status_kind_text: "folder-defaults-created".to_owned(),
            folder_editor_status_param_1_text: "Fresh".to_owned(),
            session_search_text: String::new(),
            session_tree_rows: vec![
                wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
                wire_row("folder", 0, "Fresh", "folder-fresh", false),
                wire_row("folder", 1, "Prod", "folder-prod", false),
            ],
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&saved),
            now + Duration::from_millis(1),
        );
        assert_eq!(
            effects,
            vec![FolderReturnEffect::SelectFolder("folder-fresh".to_owned())]
        );
        // The folder under saved-sessions is not mistaken for the root one.
        let mut wrong_parent = saved.clone();
        wrong_parent.session_tree_rows = vec![
            wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
            wire_row("folder", 1, "Fresh", "folder-fresh", false),
        ];
        assert!(locate_created_folder(
            &session_tree_of_projection(&wrong_parent),
            "Fresh",
            None,
            &BTreeSet::from(["saved-sessions".to_owned()])
        )
        .is_none());
    }

    /// A folder already selected in the closing projection (e.g. the Host
    /// selected it as part of save) needs no extra select call.
    #[test]
    fn folder_return_reopens_when_created_folder_is_already_selected() {
        let now = Instant::now();
        let mut pending = open_pending(None, &["saved-sessions"], now);
        let saved = ShellProjection {
            folder_editor_visible: false,
            folder_editor_status_kind_text: "folder-defaults-created".to_owned(),
            folder_editor_status_param_1_text: "Fresh".to_owned(),
            session_search_text: String::new(),
            session_tree_rows: vec![
                wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
                wire_row("folder", 0, "Fresh", "folder-fresh", true),
            ],
            ..Default::default()
        };
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&saved),
            now + Duration::from_millis(1),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(pending.is_none());
    }

    /// If the new-folder editor never appears (e.g. `open_new_folder_editor`
    /// failed) an already-open edit-mode Folder Editor (`is_new == false`) is
    /// never taken for ours; after the open timeout the pending is dropped and
    /// the manager reopened once, so a later unrelated editor close cannot
    /// trigger the return.
    #[test]
    fn folder_return_never_takes_an_unrelated_editor_and_times_out_once() {
        let now = Instant::now();
        let mut pending = armed_pending(None, &["saved-sessions"], now);
        let unrelated_edit = ShellProjection {
            folder_editor_visible: true,
            folder_editor_is_new: false,
            folder_editor_name_text: "Prod".to_owned(),
            ..Default::default()
        };
        assert!(advance_pending_folder_manager_return(
            &mut pending,
            Some(&unrelated_edit),
            now + Duration::from_secs(1)
        )
        .is_empty());
        assert_eq!(
            pending.as_ref().map(|p| p.phase.clone()),
            Some(FolderReturnPhase::AwaitingEditor)
        );
        let effects = advance_pending_folder_manager_return(
            &mut pending,
            Some(&unrelated_edit),
            now + FOLDER_RETURN_EDITOR_OPEN_TIMEOUT + Duration::from_millis(1),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(pending.is_none());

        // A later unrelated Folder Editor close (even one whose status still
        // looks like a creation) cannot reopen the manager now.
        let unrelated_closed = ShellProjection {
            folder_editor_visible: false,
            folder_editor_status_kind_text: "folder-defaults-created".to_owned(),
            folder_editor_status_param_1_text: "Fresh".to_owned(),
            session_tree_rows: vec![wire_row("folder", 0, "Fresh", "folder-other", false)],
            ..Default::default()
        };
        let later = advance_pending_folder_manager_return(
            &mut pending,
            Some(&unrelated_closed),
            now + Duration::from_secs(20),
        );
        assert!(later.is_empty());
        assert!(pending.is_none());
    }

    /// A created folder whose row never becomes locatable (search never
    /// clears / selection never echoes) still reopens the manager exactly once
    /// on timeout; the pending is consumed.
    #[test]
    fn folder_return_locating_and_selecting_timeouts_reopen_manager_once() {
        let now = Instant::now();
        let mut locating = Some(PendingFolderManagerReturn {
            owner: 7,
            parent_id: Some("saved-sessions".to_owned()),
            before_folder_ids: BTreeSet::from(["saved-sessions".to_owned()]),
            phase: FolderReturnPhase::LocatingCreated {
                created_name: "Fresh".to_owned(),
            },
            phase_since: now,
            sent_at: now,
        });
        let never_cleared = ShellProjection {
            folder_editor_visible: false,
            session_search_text: "still-filtered".to_owned(),
            ..Default::default()
        };
        assert!(advance_pending_folder_manager_return(
            &mut locating,
            Some(&never_cleared),
            now + Duration::from_secs(1)
        )
        .is_empty());
        let effects = advance_pending_folder_manager_return(
            &mut locating,
            Some(&never_cleared),
            now + FOLDER_RETURN_FINISH_TIMEOUT + Duration::from_millis(1),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(locating.is_none());

        let mut selecting = Some(PendingFolderManagerReturn {
            owner: 7,
            parent_id: None,
            before_folder_ids: BTreeSet::from(["saved-sessions".to_owned()]),
            phase: FolderReturnPhase::SelectingCreated {
                folder_id: "folder-fresh".to_owned(),
            },
            phase_since: now,
            sent_at: now,
        });
        let not_selected = ShellProjection {
            folder_editor_visible: false,
            session_search_text: String::new(),
            session_tree_rows: vec![
                wire_row("folder", 0, "Saved Sessions", "saved-sessions", false),
                wire_row("folder", 0, "Fresh", "folder-fresh", false),
            ],
            ..Default::default()
        };
        assert!(advance_pending_folder_manager_return(
            &mut selecting,
            Some(&not_selected),
            now + Duration::from_secs(1)
        )
        .is_empty());
        let effects = advance_pending_folder_manager_return(
            &mut selecting,
            Some(&not_selected),
            now + FOLDER_RETURN_FINISH_TIMEOUT + Duration::from_millis(1),
        );
        assert_eq!(effects, vec![FolderReturnEffect::ReopenManager]);
        assert!(selecting.is_none());
        assert!(advance_pending_folder_manager_return(
            &mut selecting,
            Some(&not_selected),
            now + Duration::from_secs(30)
        )
        .is_empty());
    }

    /// A rejected `open_new_folder_editor` clears the waiting return at once
    /// (the caller reopens the manager), while unrelated errors and errors in
    /// later phases never touch it.
    #[test]
    fn folder_return_open_error_clears_only_while_waiting_for_the_editor() {
        let now = Instant::now();
        let mut pending = armed_pending(None, &["saved-sessions"], now);
        // Unrelated Host error: pending stays armed.
        assert_eq!(
            folder_return_on_open_error(&mut pending, "save_new_folder_editor: disk full"),
            None
        );
        assert!(pending.is_some());
        assert_eq!(
            folder_return_on_open_error(&mut pending, "host tick: disconnected"),
            None
        );
        assert!(pending.is_some());
        // The open call itself failed: clear and hand the owner back for the
        // manager reopen.
        assert_eq!(
            folder_return_on_open_error(
                &mut pending,
                "open_new_folder_editor: saved-session folder `gone` was not found"
            ),
            Some(7)
        );
        assert!(pending.is_none());
        // Already consumed: a repeated error does nothing.
        assert_eq!(
            folder_return_on_open_error(&mut pending, "open_new_folder_editor: gone"),
            None
        );

        // Once the editor is actually open, an open-call error is stale and
        // must not discard the return waiting for the editor to close.
        let mut opened = open_pending(None, &["saved-sessions"], now);
        assert_eq!(
            folder_return_on_open_error(&mut opened, "open_new_folder_editor: stale"),
            None
        );
        assert!(matches!(
            opened.as_ref().map(|p| p.phase.clone()),
            Some(FolderReturnPhase::EditorOpen)
        ));
    }

    fn split_projection(focused_pane: i32, leaves: &[(i32, bool)]) -> ShellProjection {
        ShellProjection {
            workspace_split: yshell_gpui_wire::WorkspaceSplitProjection {
                active: true,
                focused_pane,
                pane_count: i32::try_from(leaves.len()).unwrap_or(i32::MAX),
                leaves: leaves
                    .iter()
                    .map(|&(pane_id, focused)| yshell_gpui_wire::WorkspacePaneLeaf {
                        pane_id,
                        focused,
                        mode_text: "terminal".to_owned(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// The focused-leaf rule must mirror the view (`SplitWorkspaceState::
    /// focused_leaf`: per-leaf `focused` flag first, then `focused_pane`), and
    /// only inside a rendered multi-leaf split.
    #[test]
    fn focused_split_pane_mirrors_the_view_rule() {
        let flagged = split_projection(1, &[(1, false), (2, true)]);
        assert_eq!(focused_split_pane(&flagged), Some(2));

        let by_pane_id = split_projection(4, &[(3, false), (4, false), (5, false)]);
        assert_eq!(focused_split_pane(&by_pane_id), Some(4));

        let no_matching_leaf = split_projection(9, &[(3, false), (4, false)]);
        assert_eq!(focused_split_pane(&no_matching_leaf), None);

        let mut inactive = by_pane_id.clone();
        inactive.workspace_split.active = false;
        assert_eq!(focused_split_pane(&inactive), None);

        let single_leaf = split_projection(3, &[(3, true)]);
        assert_eq!(focused_split_pane(&single_leaf), None);

        assert_eq!(focused_split_pane(&ShellProjection::default()), None);
    }

    /// Leaf events for the focused leaf are carried by the primary painter /
    /// terminal slot and must be skipped; every other leaf is still handled.
    #[test]
    fn leaf_carried_by_primary_only_for_the_focused_split_leaf() {
        let projection = split_projection(4, &[(3, false), (4, false)]);
        assert!(leaf_carried_by_primary(Some(&projection), 4));
        assert!(!leaf_carried_by_primary(Some(&projection), 3));
        assert!(!leaf_carried_by_primary(Some(&projection), 99));
        assert!(!leaf_carried_by_primary(None, 4));
        // An inactive / single-leaf projection never carries a leaf in the
        // primary slot, so leaf events stay handled.
        let mut inactive = projection.clone();
        inactive.workspace_split.active = false;
        assert!(!leaf_carried_by_primary(Some(&inactive), 4));
        let single = split_projection(4, &[(4, true)]);
        assert!(!leaf_carried_by_primary(Some(&single), 4));
    }

    /// A New Tab leaf backed by a live local shell must stay eligible for
    /// per-pane rendering and focus-transition re-seeding; a sessionless New
    /// Tab / SFTP leaf must not.
    #[test]
    fn split_leaf_is_live_terminal_accepts_local_shell_new_tab_leaves() {
        let mut projection = split_projection(4, &[(3, false), (4, false)]);
        projection.workspace_split.leaves[0].mode_text = "new".to_owned();
        assert!(!split_leaf_is_live_terminal(&projection, 3));

        projection.workspace_split.leaves[0].terminal_frame_id = 7;
        assert!(split_leaf_is_live_terminal(&projection, 3));

        projection.workspace_split.leaves[0].mode_text = "sftp".to_owned();
        assert!(!split_leaf_is_live_terminal(&projection, 3));
        projection.workspace_split.leaves[0].empty = true;
        projection.workspace_split.leaves[0].mode_text = "new".to_owned();
        assert!(!split_leaf_is_live_terminal(&projection, 3));
    }
}

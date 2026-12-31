//! Pure menu models for the GPUI main shell (v2).
//!
//! The Slint `main_window.slint` menu/context-menu models are the behavioural
//! reference. These builders translate them into plain Rust data for the GPUI
//! view: which items are shown, whether they are enabled/checked, and which
//! [`ShellAction`] (and therefore which Host UI call) they emit. No GPUI type
//! appears here, so the rules are unit-tested without a window.
//!
//! Items that depend on a Slint dialog/manager window which has not been
//! migrated yet stay visible but disabled with a short hint. That is deliberate:
//! the menu structure matches the product while the unimplemented action is not
//! silently faked or wired to a Host call that cannot complete.

use std::borrow::Cow;

use super::i18n;
use super::split_workspace::move_to_pane_label;
use super::state::{ConnectionToolbarAction, DockPanel, HostArg, ShellAction, ShellState, TabMode};
use yshell_encoding::{Encoding, EncodingGroup};

/// Top-level titlebar menu groups (Slint order: File, Edit, Session, View,
/// Tools, Help).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopMenu {
    File,
    Edit,
    Session,
    View,
    Tools,
    Help,
}

impl TopMenu {
    pub const ALL: [TopMenu; 6] = [
        TopMenu::File,
        TopMenu::Edit,
        TopMenu::Session,
        TopMenu::View,
        TopMenu::Tools,
        TopMenu::Help,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            TopMenu::File => "File",
            TopMenu::Edit => "Edit",
            TopMenu::Session => "Session",
            TopMenu::View => "View",
            TopMenu::Tools => "Tools",
            TopMenu::Help => "Help",
        }
    }
}

/// One row in a popup menu. `separator == true` rows are drawn as a hairline
/// and ignore all other fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// Row label. Static English labels go through the i18n catalog when
    /// rendered; dynamic labels (built with [`MenuItem::dynamic`]) are already
    /// localized and shown verbatim.
    pub label: Cow<'static, str>,
    /// Optional shortcut label derived from the keymap table (never a hand
    /// written literal; see `MenuItem::shortcut_for`).
    pub shortcut: Option<String>,
    pub enabled: bool,
    /// Check state for toggles; `None` for ordinary command items.
    pub checked: Option<bool>,
    /// Optional embedded icon name shown in the shared leading slot. Checkable
    /// rows keep their check mark instead, so a row never sets both.
    pub icon: Option<&'static str>,
    /// Host/local action emitted when the enabled item is clicked.
    pub action: Option<ShellAction>,
    /// Short reason shown for a disabled item (and as a tooltip for all items).
    pub hint: &'static str,
    pub separator: bool,
}

impl MenuItem {
    fn new(
        label: &'static str,
        enabled: bool,
        action: Option<ShellAction>,
        hint: &'static str,
    ) -> Self {
        Self {
            label: Cow::Borrowed(label),
            shortcut: None,
            enabled,
            checked: None,
            icon: None,
            action,
            hint,
            separator: false,
        }
    }

    fn check(label: &'static str, checked: bool, action: ShellAction, hint: &'static str) -> Self {
        Self {
            label: Cow::Borrowed(label),
            shortcut: None,
            enabled: true,
            checked: Some(checked),
            icon: None,
            action: Some(action),
            hint,
            separator: false,
        }
    }

    fn disabled(label: &'static str, hint: &'static str) -> Self {
        Self::new(label, false, None, hint)
    }

    /// Row with a dynamic, already-localized label (e.g. the "Move to Pane"
    /// rows carrying the real pane number and active tab title).
    fn dynamic(label: String, action: ShellAction, hint: &'static str) -> Self {
        Self {
            label: Cow::Owned(label),
            shortcut: None,
            enabled: true,
            checked: None,
            icon: None,
            action: Some(action),
            hint,
            separator: false,
        }
    }

    /// Localized label for rendering and accessibility. Static English labels
    /// go through the active i18n catalog; dynamic labels are already
    /// localized by their builder.
    #[must_use]
    pub fn localized_label(&self) -> &str {
        match &self.label {
            Cow::Borrowed(static_label) => i18n::t(static_label),
            Cow::Owned(dynamic) => dynamic.as_str(),
        }
    }

    /// Attach the current label for `command_id` from the resolved keymap.
    /// A command with no active binding (unset/cleared) shows no shortcut.
    fn shortcut_for(mut self, state: &ShellState, command_id: &str) -> Self {
        self.shortcut = state.keymap.primary_label(command_id);
        self
    }

    /// Attach a known embedded icon to the shared leading slot. Must be a name
    /// registered in `assets::ICONS`; `None` keeps an empty placeholder.
    fn icon(mut self, icon: &'static str) -> Self {
        debug_assert!(
            crate::assets::icon_names().any(|name| name == icon),
            "unknown menu icon `{icon}`; add it to assets::ICONS"
        );
        self.icon = Some(icon);
        self
    }

    fn separator() -> Self {
        Self {
            label: Cow::Borrowed(""),
            shortcut: None,
            enabled: false,
            checked: None,
            icon: None,
            action: None,
            hint: "",
            separator: true,
        }
    }
}

/// N9 Sync Input menu rows shared by the Session top menu and the terminal
/// context menu. Every row is gated by the real Host `terminal_sync_*` flags
/// and emits the real Host calls (`start_input_sync_mode` with `toggle` /
/// `pause` / `resume`, or `stop_input_sync_command`); nothing is optimistically
/// toggled. The leading separator belongs to the group.
fn sync_input_menu_items(state: &ShellState) -> Vec<MenuItem> {
    let sync = &state.sync_input;
    let member = sync.terminal_visible_enabled;
    let toggle_enabled = sync.terminal_all_enabled;
    let pause_enabled = sync.can_pause();
    let resume_enabled = sync.can_resume();
    let stop_enabled = sync.terminal_stop_enabled;
    vec![
        MenuItem::separator(),
        MenuItem {
            label: Cow::Borrowed(if member {
                "Sync Input for This Session (On)"
            } else {
                "Sync Input for This Session"
            }),
            shortcut: None,
            enabled: toggle_enabled,
            checked: Some(member),
            icon: None,
            action: toggle_enabled.then(super::sync_input::toggle_focused_member_action),
            hint: super::sync_input::focused_member_hint(toggle_enabled),
            separator: false,
        },
        MenuItem {
            label: Cow::Borrowed("Pause Sync Input"),
            shortcut: None,
            enabled: pause_enabled,
            checked: None,
            icon: Some("pause"),
            action: pause_enabled.then(|| super::sync_input::start_mode_action("pause")),
            hint: if pause_enabled {
                "Pause broadcasting while keeping the sync group."
            } else if sync.is_paused() {
                "Input sync is paused; use Resume Sync Input."
            } else {
                "Input sync is not running."
            },
            separator: false,
        },
        MenuItem {
            label: Cow::Borrowed("Resume Sync Input"),
            shortcut: None,
            enabled: resume_enabled,
            checked: None,
            icon: Some("play"),
            action: resume_enabled.then(|| super::sync_input::start_mode_action("resume")),
            hint: if resume_enabled {
                "Resume broadcasting to the sync group."
            } else {
                "Input sync is not paused."
            },
            separator: false,
        },
        MenuItem {
            label: Cow::Borrowed("Stop Sync Input"),
            shortcut: None,
            enabled: stop_enabled,
            checked: None,
            icon: Some("close"),
            action: stop_enabled.then(super::sync_input::stop_action),
            hint: if stop_enabled {
                "Stop input sync and clear the sync group."
            } else {
                "Input sync is not active."
            },
            separator: false,
        },
    ]
}

/// Host call for "Split Right" / "Split Down": `split_workspace([direction])`
/// (`right` = left/right split, `down` = up/down split). The Host splits the
/// focused leaf (or opens a sibling session first when only one tab exists)
/// and owns the resulting layout; the view never patches split state locally.
fn split_workspace_action(direction: &'static str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "split_workspace",
        args: vec![HostArg::Str(direction.to_owned())],
    }
}

/// Host call for "Close Current Pane": `close_split_pane([pane_id])` for a
/// concrete leaf, or `close_split_pane([])` to let the Host close its focused
/// pane. The Host compacts the split tree and reports the new layout in the
/// next projection.
fn close_split_pane_action(pane_id: Option<i32>) -> ShellAction {
    ShellAction::HostUiCall {
        method: "close_split_pane",
        args: pane_id
            .and_then(|id| i64::try_from(id).ok())
            .map(|id| vec![HostArg::Int(id)])
            .unwrap_or_default(),
    }
}

/// Why "Split Right"/"Split Down" is disabled (Host `tab_menu_split_enabled`
/// is false or the layout is at the Host leaf limit).
fn split_disabled_hint(state: &ShellState) -> &'static str {
    if state.active_tab().is_none() {
        "Open a terminal session before splitting."
    } else if state.split.leaves.len() >= super::split_workspace::SPLIT_MAX_LEAVES {
        "The workspace already has the maximum number of panes."
    } else {
        "Open a terminal session before splitting, or close a pane (at the runtime limit)."
    }
}

/// Why "Close Current Pane" is disabled.
fn close_pane_disabled_hint(state: &ShellState) -> &'static str {
    if state.split.is_split() {
        "The workspace has only one pane."
    } else {
        "Split the workspace first."
    }
}

/// Hint for the checkable View > Quick Commands entry. Localized locally (the
/// shared catalog does not carry this new Stage D string yet) and passed
/// through `i18n::t` unchanged in both languages.
fn quick_commands_panel_hint() -> &'static str {
    if super::i18n::is_english() {
        "Show or hide the Quick Commands panel."
    } else {
        "显示或隐藏“快捷命令”面板。"
    }
}

/// Build the popup entries for a top-level menu group.
///
/// Real, migrated actions are enabled according to the Host projection or
/// local view state; entries that need an unmigrated dialog stay disabled with
/// a specific hint instead of pretending to work.
#[must_use]
pub fn build_top_menu(menu: TopMenu, state: &ShellState) -> Vec<MenuItem> {
    let flags = &state.flags;
    match menu {
        TopMenu::File => vec![
            MenuItem::new(
                "New Session...",
                true,
                Some(ShellAction::NewSession),
                "Create a new saved session.",
            )
            .shortcut_for(state, "session.new")
            .icon("plus"),
            MenuItem::new(
                "Sessions...",
                true,
                Some(ShellAction::OpenSessionsManager),
                "Open the Sessions Manager.",
            )
            .icon("session-server"),
            // Task-48 / D47: opens a real native OS GPUI window with the Host's
            // own allocated window id (no fake second-window indicator).
            MenuItem::new(
                "New Window",
                true,
                Some(ShellAction::NewWindow),
                "Open a new gTerm window.",
            )
            .shortcut_for(state, "window.new")
            .icon("plus"),
            // Stage E / E6: real local terminal tab through the Host's local
            // PTY pipeline (`open_local_terminal`); no Shell-side fake PTY.
            MenuItem::new(
                "New Local Terminal",
                true,
                Some(ShellAction::NewLocalTerminal),
                "Open a local shell tab in this window.",
            )
            .shortcut_for(state, "terminal.new_local")
            .icon("terminal"),
            MenuItem::new(
                "Save Active Session",
                flags.has_active_session,
                Some(ShellAction::SaveActiveSession),
                if flags.has_active_session {
                    "Save the active session to the saved-session tree."
                } else {
                    "Open a session before saving it."
                },
            )
            .shortcut_for(state, "session.save")
            .icon("file"),
            MenuItem::separator(),
            MenuItem::new(
                "Settings...",
                true,
                Some(ShellAction::OpenSettings),
                "Open Settings.",
            )
            .shortcut_for(state, "settings.open")
            .icon("settings"),
            MenuItem::new("Quit", true, Some(ShellAction::Quit), "Quit gTerm.")
                .shortcut_for(state, "app.quit")
                .icon("power"),
        ],
        TopMenu::Edit => vec![
            MenuItem::new(
                "Copy",
                flags.terminal_has_selection,
                Some(ShellAction::CopyTerminalSelection),
                if flags.terminal_has_selection {
                    "Copy the active terminal selection."
                } else {
                    "Select text in the terminal first."
                },
            )
            .shortcut_for(state, "terminal.copy")
            .icon("copy"),
            MenuItem::new(
                "Paste",
                flags.has_active_session,
                Some(ShellAction::PasteClipboard),
                if flags.has_active_session {
                    "Paste the system clipboard into the terminal."
                } else {
                    "Open a session first."
                },
            )
            .shortcut_for(state, "terminal.paste")
            .icon("paste"),
            MenuItem::new(
                "Paste as Bracketed",
                flags.has_active_session && flags.active_session_connected,
                Some(ShellAction::PasteBracketed),
                if flags.has_active_session {
                    if flags.active_session_connected {
                        "Wrap the pasted text in CSI 200~/201~."
                    } else {
                        "Connect the session first."
                    }
                } else {
                    "Open a session first."
                },
            )
            .shortcut_for(state, "terminal.paste_bracketed"),
            MenuItem::new(
                "Select All",
                flags.has_active_session,
                Some(ShellAction::SelectAllTerminal),
                "Select all text in the active terminal.",
            )
            .shortcut_for(state, "terminal.select_all"),
            MenuItem::new(
                "Clear Terminal",
                flags.has_active_session,
                Some(ShellAction::ClearTerminal),
                "Clear the visible terminal screen.",
            )
            .shortcut_for(state, "terminal.clear_screen")
            .icon("clear"),
            MenuItem::new(
                "Clear Scrollback",
                flags.terminal_has_scrollback,
                Some(ShellAction::ClearScrollback),
                if flags.terminal_has_scrollback {
                    "Discard the active terminal's scrollback."
                } else {
                    "Scrollback is empty."
                },
            )
            .shortcut_for(state, "terminal.clear_scrollback")
            .icon("trash"),
            MenuItem::separator(),
            MenuItem::new(
                "Find...",
                true,
                Some(ShellAction::OpenFind),
                "Find text in the active terminal.",
            )
            .shortcut_for(state, "find.open")
            .icon("search"),
        ],
        TopMenu::Session => {
            let active_tab_id = state.active_tab().map(|tab| tab.id.clone());
            vec![
                MenuItem::new(
                    "Sessions Manager...",
                    true,
                    Some(ShellAction::OpenSessionsManager),
                    "Open the Sessions Manager.",
                )
                .shortcut_for(state, "sessions_manager.open")
                .icon("session-server"),
                MenuItem::new(
                    "Connect",
                    flags.has_saved_selection,
                    Some(ShellAction::OpenSelectedSavedSession),
                    if flags.has_saved_selection {
                        "Connect the selected saved session."
                    } else {
                        "Select a saved session first."
                    },
                )
                .icon("connect"),
                MenuItem::new(
                    "Disconnect",
                    state.connection_toolbar.disconnect_enabled,
                    Some(ShellAction::DisconnectActiveSession),
                    if state.connection_toolbar.disconnect_enabled {
                        "Disconnect the active session."
                    } else {
                        ConnectionToolbarAction::Disconnect.disabled_reason(state)
                    },
                )
                .shortcut_for(state, "session.disconnect")
                .icon("close"),
                MenuItem::new(
                    "Reconnect",
                    state.connection_toolbar.reconnect_enabled,
                    Some(ShellAction::ReconnectActiveSession),
                    if state.connection_toolbar.reconnect_enabled {
                        "Reconnect the active session."
                    } else {
                        ConnectionToolbarAction::Reconnect.disabled_reason(state)
                    },
                )
                .shortcut_for(state, "session.reconnect")
                .icon("refresh"),
                MenuItem::separator(),
                MenuItem::new(
                    "Duplicate Tab",
                    active_tab_id.is_some() && flags.has_active_session,
                    active_tab_id
                        .clone()
                        .map(|tab_id| ShellAction::DuplicateActiveTab { tab_id }),
                    "Duplicate the active session into a new tab.",
                )
                .shortcut_for(state, "tab.duplicate")
                .icon("copy"),
                MenuItem::new(
                    "Edit Session...",
                    flags.has_saved_selection,
                    Some(ShellAction::EditSelectedSavedSession),
                    if flags.has_saved_selection {
                        "Edit the selected saved session."
                    } else {
                        "Select a saved session first."
                    },
                )
                .shortcut_for(state, "saved.edit")
                .icon("edit"),
                MenuItem::separator(),
                MenuItem::check(
                    "Tunnels",
                    state.panel_active(DockPanel::Tunnels),
                    ShellAction::TogglePanel(DockPanel::Tunnels),
                    "Show or hide the Tunnels panel.",
                )
                .shortcut_for(state, "panel.tunnels.toggle"),
            ]
            .into_iter()
            .chain(sync_input_menu_items(state))
            .collect()
        }
        TopMenu::View => vec![
            MenuItem::check(
                "Sessions",
                state.panel_active(DockPanel::Sessions),
                ShellAction::TogglePanel(DockPanel::Sessions),
                "Show or hide the Sessions panel.",
            )
            .shortcut_for(state, "panel.sessions.toggle"),
            MenuItem::check(
                "Tunnels",
                state.panel_active(DockPanel::Tunnels),
                ShellAction::TogglePanel(DockPanel::Tunnels),
                "Show or hide the Tunnels panel.",
            )
            .shortcut_for(state, "panel.tunnels.toggle"),
            // D40: both are real dock panels (bottom-left SFTP / bottom-right
            // Transfers). Their check state follows the Host-reported active
            // state, and the wired Ctrl+Shift+S chord toggles the SFTP dock
            // (derived from the keymap's `panel.sftp.toggle` App binding).
            MenuItem::check(
                "File Transfer (SFTP)",
                state.panel_active(DockPanel::Sftp),
                ShellAction::TogglePanel(DockPanel::Sftp),
                "Show or hide the SFTP file transfer panel.",
            )
            .shortcut_for(state, "panel.sftp.toggle"),
            MenuItem::check(
                "Transfers",
                state.panel_active(DockPanel::Transfers),
                ShellAction::TogglePanel(DockPanel::Transfers),
                "Transfer queue with pause/resume/retry.",
            )
            .shortcut_for(state, "panel.transfers.toggle"),
            // Stage D / S6: Quick Commands was reachable only from the dock
            // stripe / panel menu; this checkable View entry routes through the
            // same Host `toggle_panel_visible(["quick_commands"])` call and
            // reflects the Host-projected panel visibility.
            MenuItem::check(
                "Quick Commands",
                state.panel_active(DockPanel::QuickCommands),
                ShellAction::TogglePanel(DockPanel::QuickCommands),
                quick_commands_panel_hint(),
            )
            .shortcut_for(state, "panel.quick_commands.toggle"),
            MenuItem::separator(),
            {
                // Real split entries: enablement comes from the Host
                // `tab_menu_split_enabled` gate (`!active_tab.is_empty() &&
                // (!split.active || can_split)`); actions call the Host and
                // the layout follows the next projection.
                let split_enabled = state.split.can_split_for_menu(flags.tab_menu_split_enabled);
                let hint = if split_enabled {
                    "Split the focused pane to the right."
                } else {
                    split_disabled_hint(state)
                };
                MenuItem::new(
                    "Split Right",
                    split_enabled,
                    split_enabled.then(|| split_workspace_action("right")),
                    hint,
                )
                .shortcut_for(state, "view.split_right")
            },
            {
                let split_enabled = state.split.can_split_for_menu(flags.tab_menu_split_enabled);
                let hint = if split_enabled {
                    "Split the focused pane downward."
                } else {
                    split_disabled_hint(state)
                };
                MenuItem::new(
                    "Split Down",
                    split_enabled,
                    split_enabled.then(|| split_workspace_action("down")),
                    hint,
                )
                .shortcut_for(state, "view.split_down")
            },
            {
                let close_enabled = state
                    .split
                    .can_close_pane_for_menu(flags.tab_menu_close_pane_enabled);
                let hint = if close_enabled {
                    "Close the focused pane; its tabs close with it."
                } else {
                    close_pane_disabled_hint(state)
                };
                MenuItem::new(
                    "Close Current Pane",
                    close_enabled,
                    close_enabled.then(|| close_split_pane_action(state.split.focused_pane_id())),
                    hint,
                )
                .shortcut_for(state, "view.close_pane")
                .icon("close")
            },
            MenuItem::separator(),
            MenuItem::new(
                "Full Screen",
                true,
                Some(ShellAction::ToggleFullScreen),
                "Toggle the window's full-screen state.",
            )
            .shortcut_for(state, "view.toggle_fullscreen"),
            MenuItem::check(
                "Focus Mode",
                state.focus_mode,
                ShellAction::ToggleFocusMode,
                "Hide tool docks while keeping the workspace and status bar.",
            )
            .shortcut_for(state, "view.focus_mode"),
        ],
        TopMenu::Tools => vec![
            MenuItem::new(
                "Known Hosts...",
                true,
                Some(super::host_keys_dialog::open_known_hosts_manager_action()),
                "Manage saved host keys, grouped by host:port.",
            )
            .shortcut_for(state, "tools.known_hosts.open")
            .icon("shield"),
            MenuItem::new(
                "Private Keys...",
                true,
                Some(super::private_keys_dialog::open_private_keys_manager_action()),
                "Generate, import, export, deploy, remove or test keys; set passphrases.",
            )
            .shortcut_for(state, "tools.private_keys.open")
            .icon("shield"),
            MenuItem::new(
                "Proxies...",
                true,
                Some(super::proxies_dialog::open_proxies_manager_action()),
                "Manage proxy profiles: create, edit, duplicate, test and remove.",
            )
            .shortcut_for(state, "tools.proxies.open")
            .icon("session-proxy"),
            MenuItem::new(
                "Terminal Styles...",
                true,
                Some(super::theme_manager_dialog::theme_manager_open_action()),
                "Manage terminal styles: preview, set default, clone, edit and delete.",
            )
            .shortcut_for(state, "tools.terminal_styles.open")
            .icon("edit"),
            MenuItem::new(
                "Logging...",
                true,
                Some(ShellAction::OpenLogging),
                "Open the session logging dialog.",
            )
            .shortcut_for(state, "tools.logging.open")
            .icon("file"),
            MenuItem::new(
                "Plugin Manager...",
                true,
                Some(ShellAction::OpenPluginsManager),
                "Install, scan, configure and remove plugins.",
            )
            .icon("connect"),
            MenuItem::new(
                "Keyboard Shortcuts...",
                true,
                Some(ShellAction::OpenShortcuts),
                "View and change keyboard shortcuts.",
            )
            .shortcut_for(state, "tools.shortcuts.open")
            .icon("info"),
        ],
        TopMenu::Help => vec![MenuItem::new(
            "About gTerm",
            true,
            Some(ShellAction::About),
            "About gTerm.",
        )
        .shortcut_for(state, "help.about.open")
        .icon("info")],
    }
}

/// Build the context menu for a right-clicked tab. Enablement is computed from
/// the same view state the Host uses for `tab_menu_*` (single pane): tabs
/// before/after this one, connected state, and tab mode.
///
/// The view additionally sends `prepare_tab_context_menu([tab_id])` when the
/// menu opens so the Host's sticky `tab_menu_tab_id` points at this tab before
/// any close/reconnect action runs.
#[must_use]
pub fn build_tab_context_menu(tab_id: &str, state: &ShellState) -> Vec<MenuItem> {
    let Some(index) = state.tabs.iter().position(|tab| tab.id == tab_id) else {
        return Vec::new();
    };
    let tab = &state.tabs[index];
    let count = state.tabs.len();
    let it = tab_id.to_owned();
    let mut items = vec![
        MenuItem::new(
            "Close",
            true,
            Some(ShellAction::CloseTab { tab_id: it.clone() }),
            "Close this tab.",
        )
        .shortcut_for(state, "tab.close")
        .icon("close"),
        MenuItem::new(
            "Close Others",
            count > 1,
            Some(ShellAction::CloseOtherTabs { tab_id: it.clone() }),
            if count > 1 {
                "Close every other tab in this pane."
            } else {
                "Only one tab is open."
            },
        ),
        MenuItem::new(
            "Close Tabs to the Left",
            index > 0,
            Some(ShellAction::CloseLeftTabs { tab_id: it.clone() }),
            if index > 0 {
                "Close all tabs to the left of this tab."
            } else {
                "There are no tabs to the left."
            },
        ),
        MenuItem::new(
            "Close Tabs to the Right",
            index + 1 < count,
            Some(ShellAction::CloseRightTabs { tab_id: it.clone() }),
            if index + 1 < count {
                "Close all tabs to the right of this tab."
            } else {
                "There are no tabs to the right."
            },
        ),
        MenuItem::new(
            "Close All",
            count > 0,
            Some(ShellAction::CloseAllTabs),
            "Close every tab in this pane (a new tab reopens when empty).",
        ),
    ];
    let has_disconnected = state
        .tabs
        .iter()
        .any(|t| t.mode == TabMode::Terminal && !t.connected);
    items.push(MenuItem::new(
        "Close Disconnected Tabs",
        has_disconnected,
        Some(ShellAction::CloseDisconnectedTabs),
        if has_disconnected {
            "Close disconnected or failed terminal tabs."
        } else {
            "No disconnected or failed tabs to close."
        },
    ));
    items.push(MenuItem::separator());
    if tab.mode != TabMode::New {
        items.push(
            MenuItem::new(
                "Reconnect",
                state.flags.tab_menu_reconnect_enabled,
                Some(ShellAction::ReconnectTab { tab_id: it.clone() }),
                if state.flags.tab_menu_reconnect_enabled {
                    "Reconnect this tab's session."
                } else {
                    ConnectionToolbarAction::Reconnect.disabled_reason(state)
                },
            )
            .icon("refresh"),
        );
        items.push(
            MenuItem::new(
                "Disconnect",
                state.flags.tab_menu_disconnect_enabled,
                Some(ShellAction::DisconnectTab { tab_id: it.clone() }),
                if state.flags.tab_menu_disconnect_enabled {
                    "Disconnect this tab's session."
                } else {
                    ConnectionToolbarAction::Disconnect.disabled_reason(state)
                },
            )
            .icon("close"),
        );
    }
    items.push(
        MenuItem::new(
            "Duplicate Tab",
            true,
            Some(ShellAction::DuplicateActiveTab { tab_id: it.clone() }),
            "Duplicate this tab into a new tab.",
        )
        .shortcut_for(state, "tab.duplicate")
        .icon("copy"),
    );
    items.push(
        MenuItem::new(
            "Rename...",
            true,
            Some(ShellAction::RenameTabPrompt {
                id: it.clone(),
                // Same display label as the tab strip: a default `New Tab` title
                // is prefilled in the active language; custom names and the
                // empty-title id fallback are unchanged.
                name: i18n::tab_display_label(&tab.title, &it, tab.mode == TabMode::New),
            }),
            "Rename this tab.",
        )
        .icon("edit"),
    );
    items.push(MenuItem::separator());
    // Real split entries (WP4): the same Host gates the Slint tab menu uses.
    // `tab_menu_split_enabled` / `tab_menu_close_pane_enabled` are projected by
    // the Host for the prepared tab; nothing is optimistically changed here.
    {
        let split_enabled = state
            .split
            .can_split_for_menu(state.flags.tab_menu_split_enabled);
        let hint = if split_enabled {
            "Split the focused pane to the right."
        } else {
            split_disabled_hint(state)
        };
        items.push(MenuItem::new(
            "Split Right",
            split_enabled,
            split_enabled.then(|| split_workspace_action("right")),
            hint,
        ));
    }
    {
        let split_enabled = state
            .split
            .can_split_for_menu(state.flags.tab_menu_split_enabled);
        let hint = if split_enabled {
            "Split the focused pane downward."
        } else {
            split_disabled_hint(state)
        };
        items.push(MenuItem::new(
            "Split Down",
            split_enabled,
            split_enabled.then(|| split_workspace_action("down")),
            hint,
        ));
    }
    {
        let close_enabled = state
            .split
            .can_close_pane_for_menu(state.flags.tab_menu_close_pane_enabled);
        let hint = if close_enabled {
            "Close the pane that owns this tab; its tabs close with it."
        } else {
            close_pane_disabled_hint(state)
        };
        items.push(
            MenuItem::new(
                "Close Current Pane",
                close_enabled,
                close_enabled
                    .then(|| close_split_pane_action(state.split.close_pane_for_tab(tab_id))),
                hint,
            )
            .icon("close"),
        );
    }
    // "Move to Pane N" rows: one per other leaf in the current split, carrying
    // the Host pane id (not the display ordinal) to `move_tab_to_pane`. The
    // label is dynamic: the real pane number (layout ordinal + 1) and the
    // target pane's active tab title from the Host projection, never a static
    // "Move to Pane N" list.
    let move_targets = state.split.move_to_pane_targets(tab_id);
    if !move_targets.is_empty() {
        items.push(MenuItem::separator());
        for target in move_targets {
            let title = state
                .split
                .leaf(target.pane_id)
                .map(|leaf| leaf.title_text.as_str())
                .unwrap_or("");
            let label = move_to_pane_label(target.ordinal, title);
            items.push(MenuItem::dynamic(
                label,
                ShellAction::HostUiCall {
                    method: "move_tab_to_pane",
                    args: vec![
                        HostArg::Str(it.clone()),
                        HostArg::Int(i64::from(target.pane_id)),
                    ],
                },
                "Move this tab into another split pane.",
            ));
        }
    }
    // Terminal-only entry (Slint `hidden: tab_menu_mode_text != "terminal"`).
    // GPUI's `TabMode` folds SFTP tabs into `Terminal`, so the Host-prepared
    // `tab_menu_mode_text` disambiguates them; an empty value (prepare reply
    // not yet projected) keeps the row visible for local terminal tabs.
    let tab_is_terminal = tab.mode == TabMode::Terminal
        && !matches!(state.flags.tab_menu_mode_text.as_str(), "sftp" | "new");
    if tab_is_terminal {
        let sync_enabled = state.flags.tab_menu_receive_key_input_enabled;
        items.push(MenuItem::separator());
        items.push(MenuItem {
            label: Cow::Borrowed("Sync Input for This Tab"),
            shortcut: None,
            enabled: sync_enabled,
            checked: Some(state.flags.tab_menu_receives_key_input_checked),
            icon: None,
            action: sync_enabled.then(|| super::sync_input::toggle_tab_action(&it)),
            hint: super::sync_input::tab_sync_hint(
                sync_enabled,
                &state.flags.tab_menu_receive_key_input_reason_text,
            ),
            separator: false,
        });
    }
    // Real multi-window entries: enablement comes from the Host-computed
    // `tab_menu_move_*` flags for the prepared tab (never fabricated locally).
    {
        let enabled = state.flags.tab_menu_move_to_new_window_enabled;
        items.push(MenuItem::new(
            "Move to New Window",
            enabled,
            enabled.then(|| ShellAction::MoveTabToNewWindow { tab_id: it.clone() }),
            if enabled {
                "Move this tab into a new native window."
            } else {
                "Open a tab context menu first."
            },
        ));
    }
    {
        let enabled = state.flags.tab_menu_move_to_main_window_enabled;
        items.push(MenuItem::new(
            "Move to Main Window",
            enabled,
            enabled.then(|| ShellAction::MoveTabToMainWindow { tab_id: it.clone() }),
            if enabled {
                "Move this tab into the main window."
            } else {
                "This tab is already in the main window."
            },
        ));
    }
    items
}

/// Build the terminal context menu.
#[must_use]
pub fn build_terminal_context_menu(state: &ShellState) -> Vec<MenuItem> {
    let flags = &state.flags;
    let mut items = vec![
        MenuItem::new(
            "Copy",
            flags.terminal_has_selection,
            Some(ShellAction::CopyTerminalSelection),
            if flags.terminal_has_selection {
                "Copy the selected terminal text."
            } else {
                "Select text in the terminal first."
            },
        )
        .shortcut_for(state, "terminal.copy")
        .icon("copy"),
        MenuItem::new(
            "Paste",
            flags.has_active_session,
            Some(ShellAction::PasteClipboard),
            if flags.has_active_session {
                "Paste the system clipboard."
            } else {
                "Open a session first."
            },
        )
        .shortcut_for(state, "terminal.paste")
        .icon("paste"),
        MenuItem::new(
            "Copy Current Line",
            flags.has_active_session,
            Some(ShellAction::HostUiCall {
                method: "copy_active_terminal_current_line",
                args: Vec::new(),
            }),
            if flags.has_active_session {
                "Copy the active terminal line to the clipboard."
            } else {
                "Open a session first."
            },
        )
        .icon("copy"),
        MenuItem::new(
            "Copy Screen",
            flags.has_active_session,
            Some(ShellAction::HostUiCall {
                method: "copy_active_terminal_visible_text",
                args: Vec::new(),
            }),
            if flags.has_active_session {
                "Copy the visible terminal screen to the clipboard."
            } else {
                "Open a session first."
            },
        )
        .icon("copy"),
        MenuItem::new(
            "Paste as Bracketed",
            flags.has_active_session && flags.active_session_connected,
            Some(ShellAction::PasteBracketed),
            if flags.has_active_session && flags.active_session_connected {
                "Wrap the pasted text in CSI 200~/201~."
            } else {
                "Connect the terminal first."
            },
        )
        .shortcut_for(state, "terminal.paste_bracketed")
        .icon("paste"),
        MenuItem::separator(),
        MenuItem::new(
            "Select All",
            flags.has_active_session,
            Some(ShellAction::SelectAllTerminal),
            "Select all terminal text.",
        )
        .shortcut_for(state, "terminal.select_all"),
        MenuItem::new(
            "Select Screen",
            flags.has_active_session,
            Some(ShellAction::HostUiCall {
                method: "select_screen_active_terminal",
                args: Vec::new(),
            }),
            if flags.has_active_session {
                "Select the visible terminal screen."
            } else {
                "Open a session first."
            },
        ),
        MenuItem::new(
            "Clear Terminal",
            flags.has_active_session,
            Some(ShellAction::ClearTerminal),
            "Clear the visible terminal screen.",
        )
        .shortcut_for(state, "terminal.clear_screen")
        .icon("clear"),
        MenuItem::new(
            "Clear Scrollback",
            flags.terminal_has_scrollback,
            Some(ShellAction::ClearScrollback),
            if flags.terminal_has_scrollback {
                "Discard the terminal scrollback."
            } else {
                "Scrollback is empty."
            },
        )
        .shortcut_for(state, "terminal.clear_scrollback")
        .icon("trash"),
        MenuItem::separator(),
        MenuItem::new(
            "Find...",
            true,
            Some(ShellAction::OpenFind),
            "Find text in the active terminal.",
        )
        .shortcut_for(state, "find.open")
        .icon("search"),
        MenuItem::new(
            "Start Logging",
            flags.terminal_logging_start_enabled,
            Some(ShellAction::HostUiCall {
                method: "terminal_logging_start",
                args: Vec::new(),
            }),
            if flags.terminal_logging_start_enabled {
                "Start logging the active terminal session."
            } else {
                "Open a session before starting logging."
            },
        )
        .icon("file"),
        MenuItem::new(
            "Stop Logging",
            flags.terminal_logging_stop_enabled,
            Some(ShellAction::HostUiCall {
                method: "terminal_logging_stop",
                args: Vec::new(),
            }),
            if flags.terminal_logging_stop_enabled {
                "Stop logging the active terminal session."
            } else {
                "The active session is not being logged."
            },
        ),
    ];
    // N9 Sync Input (group model) rows sit directly after logging and before
    // Transfer Files (Slint order); enabled/checked state is Host-projected.
    items.extend(sync_input_menu_items(state));
    items.push({
        // D40: SFTP is a dock panel, so the terminal context entry toggles
        // it (Slint: enabled = active_tab_can_switch_to_sftp || sftp
        // visible, checked = sftp visible, shortcut Ctrl+Shift+S).
        let sftp_active = state.panel_active(DockPanel::Sftp);
        let can_open = flags.active_tab_can_switch_to_sftp || sftp_active;
        MenuItem {
            label: Cow::Borrowed("Transfer Files"),
            shortcut: state.keymap.primary_label("panel.sftp.toggle"),
            enabled: can_open,
            checked: Some(sftp_active),
            icon: None,
            action: can_open.then_some(ShellAction::TogglePanel(DockPanel::Sftp)),
            hint: if can_open {
                "Show or hide the SFTP file transfer panel."
            } else {
                "Connect an SSH terminal before transferring files."
            },
            separator: false,
        }
    });
    items
}

/// Terminal context menu with an optional detected URL under the right-click
/// pointer. When `Some(url)` is a non-empty http(s) URL the menu starts with an
/// "Open Link" row followed by a separator, then the normal terminal rows. The
/// link row is Shell-local: `ShellAction::OpenTerminalLink` calls GPUI's
/// `App::open_url` (system browser); no Host call. `None` (or blank) yields the
/// exact historical menu from [`build_terminal_context_menu`].
#[must_use]
pub fn build_terminal_context_menu_with_link(
    state: &ShellState,
    terminal_link: Option<&str>,
) -> Vec<MenuItem> {
    let mut items = build_terminal_context_menu(state);
    if let Some(url) = terminal_link.map(str::trim).filter(|url| !url.is_empty()) {
        items.insert(
            0,
            MenuItem::new(
                "Open Link",
                true,
                Some(ShellAction::OpenTerminalLink {
                    url: url.to_owned(),
                }),
                "Open this link in the system browser.",
            )
            .shortcut_for(state, "link.open")
            .icon("link"),
        );
        items.insert(1, MenuItem::separator());
    }
    items
}

/// Target of a Saved Sessions tree context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionMenuTarget {
    Root,
    Folder { id: String, name: String },
    Session { id: String, name: String },
}

/// Context menu for the Saved Sessions header/blank area, a folder row, or a
/// saved-session row. Actions that need a Session Editor remain disabled with
/// a specific hint; folder/session rename/delete/duplicate/new-folder-here use
/// the real Host UI calls.
#[must_use]
pub fn build_sessions_context_menu(
    target: &SessionMenuTarget,
    state: &ShellState,
) -> Vec<MenuItem> {
    match target {
        SessionMenuTarget::Root => vec![
            MenuItem::new(
                "New Folder...",
                true,
                Some(ShellAction::NewFolder),
                "Create a folder under Saved Sessions.",
            )
            .icon("folder"),
            MenuItem::new(
                "New Session...",
                true,
                Some(ShellAction::NewSession),
                "Create a new saved session.",
            )
            .icon("plus"),
            MenuItem::separator(),
            MenuItem::new(
                "Refresh",
                true,
                Some(ShellAction::RefreshSavedSessions),
                "Refresh saved sessions from disk.",
            )
            .icon("refresh"),
            MenuItem::new(
                "Expand All",
                true,
                Some(ShellAction::ExpandAllSavedFolders),
                "Expand every saved-session folder.",
            )
            .icon("chevron-down"),
            MenuItem::new(
                "Collapse All",
                true,
                Some(ShellAction::CollapseAllSavedFolders),
                "Collapse every saved-session folder.",
            )
            .icon("chevron-right"),
        ],
        SessionMenuTarget::Folder { id, name } => {
            // The built-in Saved Sessions root is the tree's own root: the Host
            // rejects renaming / deleting it, so the menu offers those rows
            // disabled with the honest reason instead of a dead prompt.
            let is_root = id == "saved-sessions";
            vec![
                MenuItem::new(
                    "New Session Here...",
                    true,
                    Some(ShellAction::NewSessionHere {
                        folder_id: id.clone(),
                    }),
                    "Create a new saved session inside this folder.",
                )
                .icon("plus"),
                MenuItem::new(
                    "New Folder Here...",
                    true,
                    Some(ShellAction::NewFolderIn {
                        parent_id: id.clone(),
                        parent_name: name.clone(),
                    }),
                    "Create a folder inside this folder.",
                )
                .icon("folder"),
                MenuItem::separator(),
                if is_root {
                    MenuItem::disabled("Rename...", "Built-in root folder cannot be renamed.")
                        .icon("edit")
                } else {
                    MenuItem::new(
                        "Rename...",
                        true,
                        Some(ShellAction::RenameFolderPrompt {
                            id: id.clone(),
                            name: name.clone(),
                        }),
                        "Rename this folder.",
                    )
                    .icon("edit")
                },
                if is_root {
                    MenuItem::disabled("Delete...", "Built-in root folder cannot be deleted.")
                        .icon("trash")
                } else {
                    MenuItem::new(
                        "Delete...",
                        true,
                        Some(ShellAction::DeleteFolderPrompt {
                            id: id.clone(),
                            name: name.clone(),
                        }),
                        "Delete this folder and its contents.",
                    )
                    .icon("trash")
                },
                // N5 Folder Editor: per-folder Appearance / Terminal / Logging
                // defaults. Only real folder rows carry it (the built-in root
                // target is not a stored folder the Host can edit). The Host owns
                // the modal (`folder_editor_visible`); the action is its
                // `open_folder_editor([folder_id])` UI call.
                MenuItem::new(
                    "Edit Folder Defaults…",
                    true,
                    Some(ShellAction::EditFolderDefaults {
                        folder_id: id.clone(),
                    }),
                    "",
                )
                .icon("edit"),
                MenuItem::separator(),
                MenuItem::new(
                    "Expand All",
                    true,
                    Some(ShellAction::ExpandAllSavedFolders),
                    "Expand every saved-session folder.",
                )
                .icon("chevron-down"),
                MenuItem::new(
                    "Collapse All",
                    true,
                    Some(ShellAction::CollapseAllSavedFolders),
                    "Collapse every saved-session folder.",
                )
                .icon("chevron-right"),
            ]
        }
        SessionMenuTarget::Session { id, name } => vec![
            MenuItem::new(
                "Connect",
                true,
                Some(ShellAction::OpenSavedSession { id: id.clone() }),
                "Connect this saved session.",
            )
            .icon("connect"),
            MenuItem::new(
                "Open in New Tab",
                true,
                Some(ShellAction::OpenSavedInNewTab { id: id.clone() }),
                "Open this saved session in a new tab.",
            )
            .icon("terminal"),
            MenuItem::separator(),
            MenuItem::new(
                "Rename...",
                true,
                Some(ShellAction::RenameSessionPrompt {
                    id: id.clone(),
                    name: name.clone(),
                }),
                "Rename this saved session.",
            )
            .icon("edit"),
            MenuItem::new(
                "Duplicate",
                true,
                Some(ShellAction::DuplicateSavedSession { id: id.clone() }),
                "Duplicate this saved session.",
            )
            .icon("copy"),
            MenuItem::new(
                "Update from Active Session",
                state.flags.has_active_session,
                Some(ShellAction::UpdateSavedFromActive { id: id.clone() }),
                if state.flags.has_active_session {
                    "Overwrite this saved session with the active runtime session."
                } else {
                    "Open a session before updating a saved session."
                },
            )
            .icon("sync"),
            MenuItem::new(
                "Delete...",
                true,
                Some(ShellAction::DeleteSessionPrompt {
                    id: id.clone(),
                    name: name.clone(),
                }),
                "Delete this saved session.",
            )
            .icon("trash"),
            MenuItem::separator(),
            MenuItem::new(
                "Edit...",
                true,
                Some(ShellAction::EditSavedSession { id: id.clone() }),
                "Edit this saved session.",
            )
            .icon("edit"),
        ],
    }
}

/// Build the D40 panel context menu for a right-clicked tool-stripe icon or
/// dock panel header.
///
/// Every row is a real Host `panel_action([panel_id, action])` intent; the Host
/// owns the six-slot layout (`active_slots` / `panel_slots`), persists it to
/// `ui.layout` and answers with a fresh projection. Nothing is applied
/// optimistically here: the view follows the Host `stripe_buttons` and
/// visibility flags on the next projection.
///
/// `state` chooses only rows the projection answers reliably:
/// * `Hide` is disabled while the Host reports the panel inactive (Host
///   `hide_panel` is a no-op then).
/// * `Collapse`/`Expand` share the Host `collapse-toggle` action. In the
///   six-slot model a toggle hides an active panel and shows an inactive one
///   (`PanelLayoutModel::collapsed` is always `false`), so the label follows
///   the Host-reported active state instead of inventing a separate
///   "collapsed" flag.
#[must_use]
pub fn build_panel_context_menu(panel: DockPanel, state: &ShellState) -> Vec<MenuItem> {
    let active = state.panel_active(panel);
    let (toggle_label, toggle_hint) = if active {
        ("Collapse", "Collapse this panel.")
    } else {
        ("Expand", "Expand this panel.")
    };
    vec![
        panel_menu_item(
            panel,
            "Move to Left",
            "move-left",
            "Move this panel to the left dock.",
            "chevron-left",
        ),
        panel_menu_item(
            panel,
            "Move to Right",
            "move-right",
            "Move this panel to the right dock.",
            "chevron-right",
        ),
        panel_menu_item(
            panel,
            "Move to Bottom",
            "move-bottom",
            "Move this panel to the bottom dock.",
            "chevron-down",
        ),
        MenuItem::separator(),
        panel_menu_item(
            panel,
            "Move to Left Top",
            "move-left-top",
            "Move this panel to the left top slot.",
            "chevron-left",
        ),
        panel_menu_item(
            panel,
            "Move to Left Bottom",
            "move-left-bottom",
            "Move this panel to the left bottom slot.",
            "chevron-left",
        ),
        panel_menu_item(
            panel,
            "Move to Bottom Left",
            "move-bottom-left",
            "Move this panel to the bottom left slot.",
            "chevron-down",
        ),
        panel_menu_item(
            panel,
            "Move to Right Top",
            "move-right-top",
            "Move this panel to the right top slot.",
            "chevron-right",
        ),
        panel_menu_item(
            panel,
            "Move to Right Bottom",
            "move-right-bottom",
            "Move this panel to the right bottom slot.",
            "chevron-right",
        ),
        panel_menu_item(
            panel,
            "Move to Bottom Right",
            "move-bottom-right",
            "Move this panel to the bottom right slot.",
            "chevron-down",
        ),
        MenuItem::separator(),
        panel_menu_item(
            panel,
            toggle_label,
            "collapse-toggle",
            toggle_hint,
            if active { "minus" } else { "plus" },
        ),
        MenuItem::new(
            "Hide",
            active,
            Some(panel_action_call(panel, "hide")),
            if active {
                "Hide this panel."
            } else {
                "This panel is already hidden."
            },
        )
        .icon("close"),
    ]
}

/// One host intent for the D40 panel menu:
/// `panel_action([panel_id, action])` with `panel.host_id()` on the wire.
fn panel_action_call(panel: DockPanel, action: &'static str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "panel_action",
        args: vec![
            HostArg::Str(panel.host_id().to_owned()),
            HostArg::Str(action.to_owned()),
        ],
    }
}

fn panel_menu_item(
    panel: DockPanel,
    label: &'static str,
    action: &'static str,
    hint: &'static str,
    icon: &'static str,
) -> MenuItem {
    MenuItem::new(label, true, Some(panel_action_call(panel, action)), hint).icon(icon)
}

/// Connection toolbar > Character Encoding dropdown.
///
/// Lists the shared `yshell_encoding::Encoding::ALL` catalog in its grouped
/// order (`EncodingGroup::ALL`): one disabled group header + one checkable row
/// per encoding, separated by hairline rows between groups. The checked row is
/// the Host-projected `connection_toolbar_encoding_id`; selecting a row emits
/// `set_active_connection_encoding([id])` with the stable encoding id.
#[must_use]
pub fn build_encoding_menu(state: &ShellState) -> Vec<MenuItem> {
    let selected = state.connection_toolbar.encoding_id.as_str();
    let mut items = Vec::new();
    for &group in EncodingGroup::ALL {
        let encodings: Vec<Encoding> = Encoding::ALL
            .iter()
            .copied()
            .filter(|encoding| encoding.group() == group)
            .collect();
        if encodings.is_empty() {
            continue;
        }
        if !items.is_empty() {
            items.push(MenuItem::separator());
        }
        // Header row: exposed as a disabled menu item (never selectable, no
        // action) so the group name is visible and announced.
        items.push(MenuItem::disabled(group.label(), ""));
        for encoding in encodings {
            let id = encoding.id();
            items.push(MenuItem {
                label: Cow::Borrowed(encoding.label()),
                shortcut: None,
                enabled: true,
                checked: Some(id == selected),
                icon: None,
                action: Some(ShellAction::SetActiveConnectionEncoding { id: id.to_owned() }),
                hint: "Change the character encoding of the active connection.",
                separator: false,
            });
        }
    }
    items
}

/// Quick Connect form dropdown for a `choice` field with many options (e.g.
/// the encoding selector). Rows mirror the Host-projected `options` verbatim;
/// the checked row follows `field.value`. Selecting emits
/// `update_quick_connect_field([field_id, option_id])` (Host authoritative).
#[must_use]
pub fn quick_connect_option_label(field_id: &str, option_id: &str, fallback: &str) -> String {
    if field_id == "port" && (option_id.trim().is_empty() || fallback.trim().is_empty()) {
        return i18n::t("No serial port selected").to_owned();
    }
    if field_id == "encoding" {
        return Encoding::from_id(option_id)
            .map(|encoding| encoding.label().to_owned())
            .unwrap_or_else(|| fallback.to_owned());
    }
    let key = match option_id {
        "auto" => "Auto",
        "force_local" => "Always",
        "disabled" => "Never",
        "off" => "Off",
        "on" => "On",
        "none" => "None",
        "odd" => "Odd",
        "even" => "Even",
        "mark" => "Mark",
        "space" => "Space",
        _ => return fallback.to_owned(),
    };
    i18n::t(key).to_owned()
}

#[must_use]
pub fn build_quick_connect_choice_menu(field_id: &str, state: &ShellState) -> Vec<MenuItem> {
    let Some(field) = state.quick_connect.field(field_id) else {
        return Vec::new();
    };
    field
        .options
        .iter()
        .map(|option| MenuItem {
            label: Cow::Owned(quick_connect_option_label(
                field_id,
                &option.id,
                &option.label,
            )),
            shortcut: None,
            enabled: true,
            checked: Some(option.id == field.value),
            icon: None,
            action: Some(ShellAction::QuickConnectField {
                field_id: field_id.to_owned(),
                value: option.id.clone(),
            }),
            hint: "Select an option.",
            separator: false,
        })
        .collect()
}

/// Next/previous tab selection for Ctrl+Tab / Ctrl+Shift+Tab.
///
/// `delta` is `+1` (forward) or `-1` (backward); the order is the Host's
/// projected `tabs` order and wraps at both ends. With fewer than two tabs
/// there is nothing to cycle, so the chord is not claimed (returns `None`) and
/// keeps its previous fall-through behaviour.
pub(crate) fn cycle_tab_action(state: &ShellState, delta: isize) -> Option<ShellAction> {
    if state.tabs.len() < 2 {
        return None;
    }
    let current = state
        .active_tab
        .as_deref()
        .and_then(|id| state.tabs.iter().position(|tab| tab.id == id));
    let next = match current {
        Some(index) => (index as isize + delta).rem_euclid(state.tabs.len() as isize) as usize,
        None if delta >= 0 => 0,
        None => state.tabs.len() - 1,
    };
    let tab = state.tabs.get(next)?;
    Some(ShellAction::SelectTab {
        tab_id: tab.id.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{DockSlot, PanelSlot, TabItem};

    /// Shorthand for the Host call a panel menu row must emit.
    fn panel_action(panel: DockPanel, action: &str) -> ShellAction {
        ShellAction::HostUiCall {
            method: "panel_action",
            args: vec![
                HostArg::Str(panel.host_id().to_owned()),
                HostArg::Str(action.to_owned()),
            ],
        }
    }

    fn state_with_tabs() -> ShellState {
        let mut state = ShellState::default();
        state.tabs = vec![
            TabItem::new("tab-a", "alpha", TabMode::Terminal),
            TabItem::new("tab-b", "beta", TabMode::New),
            TabItem::new("tab-c", "gamma", TabMode::Terminal),
        ];
        state.tabs[0].connected = true;
        state.active_tab = Some("tab-a".to_owned());
        state
    }

    fn actions(items: &[MenuItem]) -> Vec<Option<ShellAction>> {
        items.iter().map(|item| item.action.clone()).collect()
    }

    #[test]
    fn top_menus_have_the_six_groups_in_order() {
        let titles: Vec<_> = TopMenu::ALL.iter().map(|menu| menu.title()).collect();
        assert_eq!(titles, ["File", "Edit", "Session", "View", "Tools", "Help"]);
    }

    #[test]
    fn edit_menu_enablement_follows_host_flags() {
        let mut state = ShellState::default();
        let items = build_top_menu(TopMenu::Edit, &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(!find("Copy").enabled);
        assert!(!find("Paste").enabled);
        assert!(find("Paste as Bracketed").enabled == false);
        assert!(!find("Clear Scrollback").enabled);

        state.flags.has_active_session = true;
        state.flags.terminal_has_selection = true;
        state.flags.active_session_connected = true;
        state.flags.terminal_has_scrollback = true;
        let items = build_top_menu(TopMenu::Edit, &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Copy").enabled);
        assert!(find("Paste").enabled);
        assert!(find("Paste as Bracketed").enabled);
        assert!(find("Select All").enabled);
        assert!(find("Clear Terminal").enabled);
        assert!(find("Clear Scrollback").enabled);
        assert_eq!(
            find("Copy").action,
            Some(ShellAction::CopyTerminalSelection)
        );
        assert_eq!(
            find("Paste as Bracketed").action,
            Some(ShellAction::PasteBracketed)
        );
    }

    #[test]
    fn session_and_view_menus_reflect_host_and_dock_state() {
        let mut state = state_with_tabs();
        state.flags.has_active_session = true;
        state.flags.active_session_connected = true;
        state.flags.has_saved_selection = true;
        // Session menu uses the same Host toolbar authority as the connection
        // toolbar (not the older active_session_connected flag).
        state.connection_toolbar.disconnect_enabled = true;
        state.connection_toolbar.reconnect_enabled = false;
        let items = build_top_menu(TopMenu::Session, &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Connect").enabled);
        assert!(find("Disconnect").enabled);
        assert!(!find("Reconnect").enabled);
        // A local shell can still have an active old `connected` flag, but the
        // Host toolbar flags keep Disconnect disabled and Reconnect enabled.
        state.flags.active_session_connected = true;
        state.connection_toolbar.disconnect_enabled = false;
        state.connection_toolbar.reconnect_enabled = true;
        let reconnected = build_top_menu(TopMenu::Session, &state);
        let reconnected_find =
            |label: &str| reconnected.iter().find(|item| item.label == label).unwrap();
        assert!(!reconnected_find("Disconnect").enabled);
        assert!(reconnected_find("Reconnect").enabled);
        let dup = find("Duplicate Tab");
        assert!(dup.enabled);
        assert_eq!(
            dup.action,
            Some(ShellAction::DuplicateActiveTab {
                tab_id: "tab-a".to_owned()
            })
        );
        let tunnels = find("Tunnels");
        assert_eq!(tunnels.checked, Some(true));
        assert_eq!(
            tunnels.action,
            Some(ShellAction::TogglePanel(DockPanel::Tunnels))
        );

        let view = build_top_menu(TopMenu::View, &state);
        let find = |label: &str| view.iter().find(|item| item.label == label).unwrap();
        assert_eq!(find("Sessions").checked, Some(true));
        assert_eq!(
            find("Sessions").action,
            Some(ShellAction::TogglePanel(DockPanel::Sessions))
        );
        assert!(find("Full Screen").enabled);
        assert_eq!(
            find("Full Screen").action,
            Some(ShellAction::ToggleFullScreen)
        );
        assert_eq!(find("Focus Mode").checked, Some(false));
        // D40: SFTP and Transfers are real dock panels behind checkable View
        // entries, not "not migrated yet" placeholders. Ctrl+Shift+S is the
        // wired SFTP toggle shortcut.
        let sftp = find("File Transfer (SFTP)");
        assert!(sftp.enabled);
        assert_eq!(sftp.checked, Some(state.panel_active(DockPanel::Sftp)));
        assert_eq!(sftp.action, Some(ShellAction::TogglePanel(DockPanel::Sftp)));
        assert_eq!(sftp.shortcut.as_deref(), Some("Ctrl+Alt+F"));
        let transfers = find("Transfers");
        assert!(transfers.enabled);
        assert_eq!(
            transfers.checked,
            Some(state.panel_active(DockPanel::Transfers))
        );
        assert_eq!(
            transfers.action,
            Some(ShellAction::TogglePanel(DockPanel::Transfers))
        );
        assert_eq!(transfers.shortcut, None);
        // Both hints are user-facing Chinese text (local copy for SFTP, shared
        // catalog for the transfer queue), never the old disabled messages.
        assert_ne!(
            sftp.hint,
            "The SFTP dock panel is not migrated to GPUI yet."
        );
        assert_eq!(
            crate::view::i18n::t(transfers.hint),
            "传输队列，支持暂停/继续/重试。"
        );

        // No focused session -> no fabricated Duplicate Tab action.
        let empty = ShellState::default();
        let items = build_top_menu(TopMenu::Session, &empty);
        let dup = items
            .iter()
            .find(|item| item.label == "Duplicate Tab")
            .unwrap();
        assert!(!dup.enabled);
        assert!(dup.action.is_none());
    }

    #[test]
    fn unimplemented_dialogs_are_disabled_not_faked() {
        let tools = build_top_menu(TopMenu::Tools, &ShellState::default());
        let logging = tools
            .iter()
            .find(|item| item.label == "Logging...")
            .unwrap();
        assert!(logging.enabled);
        assert_eq!(logging.action, Some(ShellAction::OpenLogging));
        // Phase 13: Known Hosts is migrated to the GPUI modal and emits the
        // real Host `open_host_keys_manager` call; the remaining manager
        // entries stay disabled with honest hints.
        let known_hosts = tools
            .iter()
            .find(|item| item.label == "Known Hosts...")
            .unwrap();
        assert!(known_hosts.enabled);
        assert_eq!(
            known_hosts.action,
            Some(ShellAction::HostUiCall {
                method: "open_host_keys_manager",
                args: Vec::new(),
            })
        );
        assert!(!known_hosts.hint.is_empty());
        // Phase 14: Proxies is migrated to the GPUI modal and emits the real
        // Host `open_proxies_manager` call; Terminal Styles likewise emits the
        // real Host `open_theme_manager` call. Phase 15: Private Keys is
        // migrated too and emits the real Host `open_private_keys_manager`
        // call. Every Tools entry is now enabled with an honest hint.
        let proxies = tools
            .iter()
            .find(|item| item.label == "Proxies...")
            .unwrap();
        assert!(proxies.enabled);
        assert_eq!(
            proxies.action,
            Some(ShellAction::HostUiCall {
                method: "open_proxies_manager",
                args: Vec::new(),
            })
        );
        assert!(!proxies.hint.is_empty());
        let terminal_styles = tools
            .iter()
            .find(|item| item.label == "Terminal Styles...")
            .unwrap();
        assert!(terminal_styles.enabled);
        assert_eq!(
            terminal_styles.action,
            Some(ShellAction::HostUiCall {
                method: "open_theme_manager",
                args: Vec::new(),
            })
        );
        assert!(!terminal_styles.hint.is_empty());
        assert_eq!(
            terminal_styles.localized_label(),
            "终端样式...",
            "Tools menu label stays catalog-backed"
        );
        assert_eq!(
            proxies.localized_label(),
            "代理...",
            "Tools menu label stays catalog-backed"
        );
        let private_keys = tools
            .iter()
            .find(|item| item.label == "Private Keys...")
            .unwrap();
        assert!(private_keys.enabled);
        assert_eq!(
            private_keys.action,
            Some(ShellAction::HostUiCall {
                method: "open_private_keys_manager",
                args: Vec::new(),
            })
        );
        assert!(!private_keys.hint.is_empty());
        assert!(
            tools.iter().all(|item| item.enabled),
            "every Tools entry is migrated and enabled"
        );
        assert_eq!(
            private_keys.localized_label(),
            "私钥…",
            "Tools menu label stays catalog-backed"
        );
        let file = build_top_menu(TopMenu::File, &ShellState::default());
        let find = |label: &str| file.iter().find(|item| item.label == label).unwrap();
        assert!(find("New Session...").enabled);
        assert_eq!(find("New Session...").action, Some(ShellAction::NewSession));
        // Stage A: the Sessions Manager is a real in-shell GPUI modal.
        assert!(find("Sessions...").enabled);
        assert_eq!(
            find("Sessions...").action,
            Some(ShellAction::OpenSessionsManager)
        );
        assert!(find("Settings...").enabled);
        assert_eq!(find("Settings...").action, Some(ShellAction::OpenSettings));
        // Quick Connect is no longer a File menu entry; New Connection in the
        // connection toolbar is the single entry point.
        assert!(file.iter().all(|item| item.label != "Quick Connect"));
        assert!(file
            .iter()
            .all(|item| item.action != Some(ShellAction::OpenQuickConnect)));
        assert_eq!(find("Quit").action, Some(ShellAction::Quit));
    }

    #[test]
    fn tab_context_enablement_follows_tab_positions_and_connection_state() {
        let mut state = state_with_tabs();
        state.flags.tab_menu_disconnect_enabled = true;
        let items = build_tab_context_menu("tab-a", &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Close").enabled);
        assert!(find("Close Others").enabled);
        assert!(!find("Close Tabs to the Left").enabled);
        assert!(find("Close Tabs to the Right").enabled);
        assert!(find("Close Disconnected Tabs").enabled); // tab-c is not connected
        assert!(find("Reconnect").enabled == false); // alpha is connected
        assert!(find("Disconnect").enabled);
        assert!(find("Duplicate Tab").enabled);
        assert_eq!(
            find("Close Others").action,
            Some(ShellAction::CloseOtherTabs {
                tab_id: "tab-a".to_owned()
            })
        );
        assert_eq!(
            find("Duplicate Tab").action,
            Some(ShellAction::DuplicateActiveTab {
                tab_id: "tab-a".to_owned()
            })
        );
        // Phase 10: Rename... is enabled and opens the local rename prompt
        // seeded with the tab's displayed title.
        let rename = find("Rename...");
        assert!(rename.enabled);
        assert_eq!(
            rename.action,
            Some(ShellAction::RenameTabPrompt {
                id: "tab-a".to_owned(),
                name: "alpha".to_owned(),
            })
        );
        assert_eq!(rename.hint, "Rename this tab.");
        assert_eq!(rename.localized_label(), "重命名…");
        assert!(!find("Split Right").enabled);

        // Middle tab: both left and right enabled; New Tab hides reconnect/disconnect.
        let items = build_tab_context_menu("tab-b", &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Close Tabs to the Left").enabled);
        assert!(find("Close Tabs to the Right").enabled);
        assert!(items.iter().all(|item| item.label != "Reconnect"));
        assert!(items.iter().all(|item| item.label != "Disconnect"));

        // Rightmost tab: only left enabled.
        state.flags.tab_menu_disconnect_enabled = false;
        state.flags.tab_menu_reconnect_enabled = true;
        let items = build_tab_context_menu("tab-c", &state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Close Tabs to the Left").enabled);
        assert!(!find("Close Tabs to the Right").enabled);
        // gamma is a disconnected terminal tab -> Host tab-menu flags enable
        // Reconnect and disable Disconnect.
        assert!(find("Reconnect").enabled);
        assert!(!find("Disconnect").enabled);
    }

    #[test]
    fn unknown_tab_and_unknown_mode_have_no_menu_actions() {
        let state = state_with_tabs();
        assert!(build_tab_context_menu("missing", &state).is_empty());
    }

    #[test]
    fn terminal_context_menu_uses_host_flags() {
        let mut state = ShellState::default();
        let items = build_terminal_context_menu(&state);
        assert!(items
            .iter()
            .all(|item| item.separator || !item.enabled || item.label == "Find..."));

        state.flags.has_active_session = true;
        state.flags.active_session_connected = true;
        state.flags.terminal_has_selection = true;
        state.flags.terminal_has_scrollback = true;
        let items = build_terminal_context_menu(&state);
        let find = |label: &str| items.iter().find(|item| item.label == label).unwrap();
        assert!(find("Copy").enabled);
        assert!(find("Paste").enabled);
        assert!(find("Paste as Bracketed").enabled);
        assert!(find("Select All").enabled);
        assert!(find("Clear Terminal").enabled);
        assert!(find("Clear Scrollback").enabled);
        assert!(find("Find...").enabled);
        assert_eq!(find("Find...").action, Some(ShellAction::OpenFind));
        assert!(find("Copy Current Line").enabled);
        assert_eq!(
            find("Copy Current Line").action,
            Some(ShellAction::HostUiCall {
                method: "copy_active_terminal_current_line",
                args: Vec::new(),
            })
        );
        assert!(find("Copy Screen").enabled);
        assert_eq!(
            find("Copy Screen").action,
            Some(ShellAction::HostUiCall {
                method: "copy_active_terminal_visible_text",
                args: Vec::new(),
            })
        );
        assert!(find("Select Screen").enabled);
        assert_eq!(
            find("Select Screen").action,
            Some(ShellAction::HostUiCall {
                method: "select_screen_active_terminal",
                args: Vec::new(),
            })
        );
        assert_eq!(
            actions(&items).contains(&Some(ShellAction::SelectAllTerminal)),
            true
        );

        // D40: "Transfer Files" toggles the SFTP dock panel. It stays disabled
        // (with a Chinese reason and no action) until the Host reports that
        // the active tab can switch to SFTP, or the SFTP panel is already open.
        let tf = items
            .iter()
            .find(|item| item.label == "Transfer Files")
            .unwrap();
        assert!(!tf.enabled);
        assert!(tf.action.is_none());
        assert_eq!(tf.checked, Some(false));
        assert_eq!(tf.shortcut.as_deref(), Some("Ctrl+Alt+F"));
        assert_eq!(
            tf.hint,
            "Connect an SSH terminal before transferring files."
        );
        assert!(
            crate::view::i18n::t(tf.hint).contains("请先连接 SSH 终端"),
            "zh-CN hint still comes from the catalog: {}",
            crate::view::i18n::t(tf.hint)
        );

        state.flags.active_tab_can_switch_to_sftp = true;
        let items = build_terminal_context_menu(&state);
        let tf = items
            .iter()
            .find(|item| item.label == "Transfer Files")
            .unwrap();
        assert!(tf.enabled);
        assert_eq!(tf.checked, Some(false));
        assert_eq!(tf.action, Some(ShellAction::TogglePanel(DockPanel::Sftp)));
        assert_eq!(tf.hint, "Show or hide the SFTP file transfer panel.");
        assert_eq!(
            crate::view::i18n::t(tf.hint),
            "显示或隐藏 SFTP 文件传输面板。"
        );

        // With SFTP visible the entry stays enabled even if the Host flag is
        // off, and the check mark follows the active panel state.
        state.flags.active_tab_can_switch_to_sftp = false;
        state.docks.sftp = true;
        let items = build_terminal_context_menu(&state);
        let tf = items
            .iter()
            .find(|item| item.label == "Transfer Files")
            .unwrap();
        assert!(tf.enabled);
        assert_eq!(tf.checked, Some(true));
        assert_eq!(tf.action, Some(ShellAction::TogglePanel(DockPanel::Sftp)));
    }

    #[test]
    fn saved_sessions_context_menus_map_real_folder_and_session_actions() {
        let mut state = state_with_tabs();
        let root = build_sessions_context_menu(&SessionMenuTarget::Root, &state);
        let find = |label: &str| root.iter().find(|item| item.label == label).unwrap();
        assert_eq!(find("New Folder...").action, Some(ShellAction::NewFolder));
        assert_eq!(
            find("Refresh").action,
            Some(ShellAction::RefreshSavedSessions)
        );
        assert_eq!(
            find("Expand All").action,
            Some(ShellAction::ExpandAllSavedFolders)
        );
        assert!(find("New Session...").enabled);
        assert_eq!(find("New Session...").action, Some(ShellAction::NewSession));

        let folder = build_sessions_context_menu(
            &SessionMenuTarget::Folder {
                id: "folder-a".to_owned(),
                name: "Work".to_owned(),
            },
            &state,
        );
        let find = |label: &str| folder.iter().find(|item| item.label == label).unwrap();
        assert_eq!(
            find("New Folder Here...").action,
            Some(ShellAction::NewFolderIn {
                parent_id: "folder-a".to_owned(),
                parent_name: "Work".to_owned(),
            })
        );
        assert_eq!(
            find("Rename...").action,
            Some(ShellAction::RenameFolderPrompt {
                id: "folder-a".to_owned(),
                name: "Work".to_owned(),
            })
        );
        assert_eq!(
            find("Delete...").action,
            Some(ShellAction::DeleteFolderPrompt {
                id: "folder-a".to_owned(),
                name: "Work".to_owned(),
            })
        );
        assert!(find("New Session Here...").enabled);
        assert_eq!(
            find("New Session Here...").action,
            Some(ShellAction::NewSessionHere {
                folder_id: "folder-a".to_owned(),
            })
        );

        let session = build_sessions_context_menu(
            &SessionMenuTarget::Session {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            },
            &state,
        );
        let find = |label: &str| session.iter().find(|item| item.label == label).unwrap();
        assert_eq!(
            find("Connect").action,
            Some(ShellAction::OpenSavedSession {
                id: "saved-1".to_owned(),
            })
        );
        assert_eq!(
            find("Open in New Tab").action,
            Some(ShellAction::OpenSavedInNewTab {
                id: "saved-1".to_owned(),
            })
        );
        assert_eq!(
            find("Rename...").action,
            Some(ShellAction::RenameSessionPrompt {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            })
        );
        assert_eq!(
            find("Duplicate").action,
            Some(ShellAction::DuplicateSavedSession {
                id: "saved-1".to_owned(),
            })
        );
        assert!(!find("Update from Active Session").enabled);
        assert_eq!(
            find("Delete...").action,
            Some(ShellAction::DeleteSessionPrompt {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            })
        );
        assert!(find("Edit...").enabled);
        assert_eq!(
            find("Edit...").action,
            Some(ShellAction::EditSavedSession {
                id: "saved-1".to_owned(),
            })
        );
        state.flags.has_active_session = true;
        let session = build_sessions_context_menu(
            &SessionMenuTarget::Session {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            },
            &state,
        );
        let update = session
            .iter()
            .find(|item| item.label == "Update from Active Session")
            .unwrap();
        assert!(update.enabled);
        assert_eq!(
            update.action,
            Some(ShellAction::UpdateSavedFromActive {
                id: "saved-1".to_owned(),
            })
        );
    }

    #[test]
    fn tab_context_rename_seeds_the_prompt_with_the_displayed_title() {
        let state = state_with_tabs();
        let items = build_tab_context_menu("tab-c", &state);
        let rename = items.iter().find(|item| item.label == "Rename...").unwrap();
        assert!(rename.enabled);
        assert_eq!(
            rename.action,
            Some(ShellAction::RenameTabPrompt {
                id: "tab-c".to_owned(),
                name: "gamma".to_owned(),
            })
        );

        // A tab whose Host title is empty is shown as its id in the tab strip;
        // the prompt starts from that same displayed label.
        let mut state = state_with_tabs();
        state.tabs[0].title.clear();
        let items = build_tab_context_menu("tab-a", &state);
        let rename = items.iter().find(|item| item.label == "Rename...").unwrap();
        assert!(rename.enabled);
        assert_eq!(
            rename.action,
            Some(ShellAction::RenameTabPrompt {
                id: "tab-a".to_owned(),
                name: "tab-a".to_owned(),
            })
        );
        // The prompt action is view-local until submitted: no Host call of
        // its own and no optimistic title patch (state owns that check).
        assert!(rename
            .action
            .as_ref()
            .unwrap()
            .suggested_host_call()
            .is_none());
    }

    #[test]
    fn panel_context_menu_covers_every_identity_with_host_panel_actions() {
        let state = ShellState::default();
        let moves: [(&str, &str); 9] = [
            ("Move to Left", "move-left"),
            ("Move to Right", "move-right"),
            ("Move to Bottom", "move-bottom"),
            ("Move to Left Top", "move-left-top"),
            ("Move to Left Bottom", "move-left-bottom"),
            ("Move to Bottom Left", "move-bottom-left"),
            ("Move to Right Top", "move-right-top"),
            ("Move to Right Bottom", "move-right-bottom"),
            ("Move to Bottom Right", "move-bottom-right"),
        ];
        for panel in DockPanel::ALL {
            // Every panel identity builds the complete menu without panicking.
            let items = build_panel_context_menu(panel, &state);
            let rows: Vec<&MenuItem> = items.iter().filter(|item| !item.separator).collect();
            // Default state: visible panels are active so the shared Host
            // collapse-toggle reads "Collapse"; hidden ones read "Expand".
            let toggle_label = if matches!(
                panel,
                DockPanel::Sessions | DockPanel::Tunnels | DockPanel::QuickCommands
            ) {
                "Collapse"
            } else {
                "Expand"
            };
            let mut expected: Vec<(&str, &str)> = moves.to_vec();
            expected.push((toggle_label, "collapse-toggle"));
            expected.push(("Hide", "hide"));
            assert_eq!(
                rows.iter()
                    .map(|item| item.label.as_ref())
                    .collect::<Vec<_>>(),
                expected.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
                "panel menu rows for {panel:?}"
            );
            // Two separators: side moves | six explicit slots | toggle/hide.
            assert_eq!(items.iter().filter(|item| item.separator).count(), 2);
            for item in rows {
                assert!(!item.hint.is_empty());
                assert_ne!(
                    item.localized_label(),
                    item.label,
                    "label `{}` must have a zh-CN translation",
                    item.label
                );
                assert_ne!(
                    crate::view::i18n::t(item.hint),
                    item.hint,
                    "hint `{}` must have a zh-CN translation",
                    item.label
                );
                let host_action = expected
                    .iter()
                    .find(|(label, _)| *label == item.label)
                    .map(|(_, action)| *action)
                    .unwrap();
                let action = item.action.clone().expect("panel menu row action");
                assert_eq!(
                    action,
                    panel_action(panel, host_action),
                    "Host panel_action for {} / {panel:?}",
                    item.label
                );
                // Only Hide is state-disabled (inactive panel); the move and
                // toggle rows are always actionable Host intents.
                let expected_enabled = !(item.label == "Hide"
                    && matches!(
                        panel,
                        DockPanel::Sftp | DockPanel::Transfers | DockPanel::Plugins
                    ));
                assert_eq!(
                    item.enabled, expected_enabled,
                    "{} enabled state for {panel:?}",
                    item.label
                );
            }
        }
        // The Host wire ids the `panel_action` dispatch accepts.
        assert_eq!(
            DockPanel::ALL.map(DockPanel::host_id),
            [
                "sessions",
                "sftp",
                "transfers",
                "tunnels",
                "quick_commands",
                "plugins"
            ]
        );
    }

    #[test]
    fn panel_context_menu_follows_host_active_state_for_toggle_and_hide() {
        let rows = |panel: DockPanel, state: &ShellState| -> Vec<MenuItem> {
            build_panel_context_menu(panel, state)
        };
        let tail = |panel: DockPanel, state: &ShellState| -> Vec<MenuItem> {
            let items = rows(panel, state);
            let start = items.len().saturating_sub(2);
            items[start..].to_vec()
        };

        // Default state (no Host stripe data): visible panels are active, the
        // hidden SFTP/Transfers are not.
        let state = ShellState::default();
        let tunnels = tail(DockPanel::Tunnels, &state);
        assert_eq!(tunnels[0].label, "Collapse");
        assert!(tunnels[0].enabled);
        assert_eq!(
            tunnels[0].action,
            Some(panel_action(DockPanel::Tunnels, "collapse-toggle"))
        );
        assert_eq!(tunnels[0].hint, "Collapse this panel.");
        assert_eq!(tunnels[1].label, "Hide");
        assert!(tunnels[1].enabled);
        assert_eq!(
            tunnels[1].action,
            Some(panel_action(DockPanel::Tunnels, "hide"))
        );

        let sftp = tail(DockPanel::Sftp, &state);
        // Inactive panel: the shared Host toggle shows it, and Hide (a Host
        // no-op for an inactive panel) stays visible but disabled with a reason.
        assert_eq!(sftp[0].label, "Expand");
        assert!(sftp[0].enabled);
        assert_eq!(
            sftp[0].action,
            Some(panel_action(DockPanel::Sftp, "collapse-toggle"))
        );
        assert_eq!(sftp[0].hint, "Expand this panel.");
        assert_eq!(sftp[1].label, "Hide");
        assert!(!sftp[1].enabled);
        assert_eq!(sftp[1].action, Some(panel_action(DockPanel::Sftp, "hide")));
        assert_eq!(sftp[1].hint, "This panel is already hidden.");
        assert_eq!(crate::view::i18n::t(sftp[0].hint), "展开此面板。");
        assert_eq!(crate::view::i18n::t(sftp[1].hint), "此面板已隐藏。");

        // Host-reported six-slot layout: `stripe_buttons[].active` decides.
        let mut host = ShellState::default();
        host.docks.sessions = false;
        host.docks.tunnels = false;
        host.panel_slots = vec![
            PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::RightTop,
                active: false,
            },
            PanelSlot {
                panel: DockPanel::Tunnels,
                slot: DockSlot::RightTop,
                active: true,
            },
        ];
        let sessions = tail(DockPanel::Sessions, &host);
        assert_eq!(sessions[0].label, "Expand");
        assert!(!sessions[1].enabled);
        let tunnels = tail(DockPanel::Tunnels, &host);
        assert_eq!(tunnels[0].label, "Collapse");
        assert!(tunnels[1].enabled);
    }

    #[test]
    fn top_menu_checks_follow_host_active_state_after_a_panel_move() {
        // Tunnels moved to LeftTop and active, Sessions (still anchored at
        // LeftTop) inactive: the View/Session checkmarks follow Host active,
        // not a fixed "right dock" assumption.
        let mut state = ShellState::default();
        state.docks.sessions = false;
        state.docks.tunnels = true;
        state.panel_slots = vec![
            PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::LeftTop,
                active: false,
            },
            PanelSlot {
                panel: DockPanel::Tunnels,
                slot: DockSlot::LeftTop,
                active: true,
            },
        ];
        let view = build_top_menu(TopMenu::View, &state);
        let find = |label: &str| view.iter().find(|item| item.label == label).unwrap();
        assert_eq!(find("Sessions").checked, Some(false));
        assert_eq!(find("Tunnels").checked, Some(true));
        let session = build_top_menu(TopMenu::Session, &state);
        let tunnels = session.iter().find(|item| item.label == "Tunnels").unwrap();
        assert_eq!(tunnels.checked, Some(true));
    }

    /// Phase 12: folder rows carry an enabled Folder Defaults entry that
    /// dispatches `open_folder_editor([folder_id])`. Existing folder items
    /// stay intact; root / session targets do not offer it (there is no
    /// stored folder to edit), and the item stays local until the Host
    /// projection reports `folder_editor_visible`.
    #[test]
    fn folder_context_menu_offers_edit_folder_defaults_host_call() {
        let mut state = state_with_tabs();
        let target = SessionMenuTarget::Folder {
            id: "folder-prod".to_owned(),
            name: "Production".to_owned(),
        };
        let items = build_sessions_context_menu(&target, &state);
        let defaults = items
            .iter()
            .find(|item| item.label == "Edit Folder Defaults…")
            .expect("folder menu offers Edit Folder Defaults…");
        assert!(defaults.enabled);
        assert_eq!(defaults.checked, None);
        assert!(defaults.shortcut.is_none());
        let action = defaults.action.clone().expect("folder defaults action");
        assert_eq!(
            action,
            ShellAction::EditFolderDefaults {
                folder_id: "folder-prod".to_owned(),
            }
        );
        // The bridge maps the action to the Host's exact UI call.
        let host = action
            .suggested_host_call()
            .expect("open_folder_editor host call");
        assert_eq!(host.method, "open_folder_editor");
        assert_eq!(host.args, ["folder-prod"]);
        // Nothing is opened or patched optimistically in the shell state.
        assert!(!state.apply_local(&action));
        assert!(!state.folder_editor.visible);
        // The label is localized through the shared catalog.
        assert_eq!(defaults.localized_label(), "编辑文件夹默认值…");

        // Existing folder items stay present and keep their actions.
        for label in [
            "New Session Here...",
            "New Folder Here...",
            "Rename...",
            "Delete...",
            "Expand All",
            "Collapse All",
        ] {
            assert!(
                items.iter().any(|item| item.label == label),
                "existing folder item `{label}` must stay in the menu"
            );
        }
        for label in [
            "New Session Here...",
            "New Folder Here...",
            "Rename...",
            "Delete...",
        ] {
            let item = items.iter().find(|item| item.label == label).unwrap();
            assert!(item.enabled, "existing folder item `{label}` stays enabled");
            assert!(item.action.is_some());
        }

        // Only folder rows get the entry (no stored folder behind root or a
        // session row).
        let root = build_sessions_context_menu(&SessionMenuTarget::Root, &state);
        assert!(root
            .iter()
            .all(|item| item.label != "Edit Folder Defaults…"));
        let session = build_sessions_context_menu(
            &SessionMenuTarget::Session {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            },
            &state,
        );
        assert!(session
            .iter()
            .all(|item| item.label != "Edit Folder Defaults…"));
    }

    /// N9 Sync Input: both the Session top menu and the terminal context menu
    /// expose the same group rows, enabled/checked strictly from the Host
    /// `terminal_sync_*` flags and wired to the real Host methods.
    #[test]
    fn sync_input_rows_follow_host_flags_in_session_and_terminal_menus() {
        use crate::view::SyncInputView;

        let call = |action: &ShellAction| match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        };
        let find = |items: &[MenuItem], label: &str| {
            items
                .iter()
                .find(|item| item.label == label)
                .unwrap_or_else(|| panic!("missing `{label}`"))
                .clone()
        };

        // Idle: no group, no connected terminal. All four rows are visible,
        // disabled, carry no action and explain the reason.
        let idle = ShellState::default();
        let session = build_top_menu(TopMenu::Session, &idle);
        let toggle = find(&session, "Sync Input for This Session");
        assert!(!toggle.enabled && toggle.action.is_none());
        assert_eq!(toggle.checked, Some(false));
        assert_eq!(toggle.hint, "Connect an SSH terminal session first.");
        assert_eq!(
            super::super::i18n::t(toggle.hint),
            "请先连接一个 SSH 终端会话。"
        );
        for label in ["Pause Sync Input", "Resume Sync Input", "Stop Sync Input"] {
            let item = find(&session, label);
            assert!(!item.enabled, "{label} disabled with no group");
            assert!(item.action.is_none());
        }
        assert_eq!(
            find(&session, "Pause Sync Input").hint,
            "Input sync is not running."
        );
        assert_eq!(
            find(&session, "Resume Sync Input").hint,
            "Input sync is not paused."
        );
        assert_eq!(
            find(&session, "Stop Sync Input").hint,
            "Input sync is not active."
        );

        // Group active, focused terminal is NOT a member yet: labelled without
        // `(On)`, unchecked, toggle enabled; Pause + Stop enabled.
        let mut state = ShellState::default();
        state.sync_input = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            target_count: 1,
            terminal_all_enabled: true,
            terminal_visible_enabled: false,
            terminal_stop_enabled: true,
            ..SyncInputView::default()
        };
        for items in [
            build_top_menu(TopMenu::Session, &state),
            build_terminal_context_menu(&state),
        ] {
            let toggle = find(&items, "Sync Input for This Session");
            assert!(toggle.enabled);
            assert_eq!(toggle.checked, Some(false));
            assert_eq!(
                toggle.action.as_ref().map(call),
                Some(("start_input_sync_mode", vec![HostArg::Str("toggle".into())]))
            );
            assert_eq!(
                toggle.hint,
                "Any member's input is copied to the other sessions in the sync group."
            );
            let pause = find(&items, "Pause Sync Input");
            assert!(pause.enabled);
            assert_eq!(
                pause.action.as_ref().map(call),
                Some(("start_input_sync_mode", vec![HostArg::Str("pause".into())]))
            );
            assert_eq!(
                pause.hint,
                "Pause broadcasting while keeping the sync group."
            );
            let resume = find(&items, "Resume Sync Input");
            assert!(!resume.enabled && resume.action.is_none());
            let stop = find(&items, "Stop Sync Input");
            assert!(stop.enabled);
            assert_eq!(
                stop.action.as_ref().map(call),
                Some(("stop_input_sync_command", Vec::new()))
            );
            assert_eq!(stop.hint, "Stop input sync and clear the sync group.");
        }

        // Focused terminal IS a member: `(On)` label + check mark.
        state.sync_input.terminal_visible_enabled = true;
        let terminal = build_terminal_context_menu(&state);
        let toggle = find(&terminal, "Sync Input for This Session (On)");
        assert!(toggle.enabled);
        assert_eq!(toggle.checked, Some(true));
        assert_eq!(
            toggle.action.as_ref().map(call),
            Some(("start_input_sync_mode", vec![HostArg::Str("toggle".into())]))
        );
        // Sync rows sit after logging and before Transfer Files (Slint order).
        let index = |label: &str| {
            terminal
                .iter()
                .position(|item| item.label == label)
                .unwrap()
        };
        assert!(index("Stop Logging") < index("Sync Input for This Session (On)"));
        assert!(index("Stop Sync Input") < index("Transfer Files"));

        // Paused: Pause disabled with explanation, Resume is the real Host
        // `resume` call, Stop keeps working (Host clears paused + group).
        state.sync_input.mode_text = "paused".to_owned();
        let terminal = build_terminal_context_menu(&state);
        let pause = find(&terminal, "Pause Sync Input");
        assert!(!pause.enabled && pause.action.is_none());
        assert_eq!(pause.hint, "Input sync is paused; use Resume Sync Input.");
        assert_eq!(
            super::super::i18n::t(pause.hint),
            "输入同步已暂停；请使用“恢复输入同步”。"
        );
        let resume = find(&terminal, "Resume Sync Input");
        assert!(resume.enabled);
        assert_eq!(
            resume.action.as_ref().map(call),
            Some(("start_input_sync_mode", vec![HostArg::Str("resume".into())]))
        );
        assert_eq!(resume.hint, "Resume broadcasting to the sync group.");
        let stop = find(&terminal, "Stop Sync Input");
        assert!(stop.enabled);
        assert_eq!(
            stop.action.as_ref().map(call),
            Some(("stop_input_sync_command", Vec::new()))
        );

        // No sync menu row invents a local/optimistic apply.
        for items in [
            build_top_menu(TopMenu::Session, &state),
            build_terminal_context_menu(&state),
        ] {
            for label in [
                "Sync Input for This Session (On)",
                "Pause Sync Input",
                "Resume Sync Input",
                "Stop Sync Input",
            ] {
                let item = find(&items, label);
                assert!(!state.apply_local(&item.action.unwrap_or(ShellAction::About)));
            }
        }
    }

    #[test]
    fn tab_context_sync_row_follows_host_flags_checked_and_reason() {
        use crate::view::SyncInputView;

        let call = |action: &ShellAction| match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        };
        let mut state = state_with_tabs();
        state.sync_input = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            target_count: 1,
            terminal_all_enabled: true,
            terminal_visible_enabled: false,
            terminal_stop_enabled: true,
            ..SyncInputView::default()
        };
        state.tabs[0].connected = true;
        state.tabs[0].sync_role_text = "sync".to_owned();
        state.flags.tab_menu_receive_key_input_enabled = true;
        state.flags.tab_menu_receives_key_input_checked = false;
        state.flags.tab_menu_receive_key_input_reason_text = String::new();

        let items = build_tab_context_menu("tab-a", &state);
        let sync = items
            .iter()
            .find(|item| item.label == "Sync Input for This Tab")
            .expect("terminal tab has the sync row");
        assert!(sync.enabled);
        assert_eq!(sync.checked, Some(false));
        assert_eq!(
            sync.action.as_ref().map(call),
            Some((
                "toggle_tab_receives_key_input",
                vec![HostArg::Str("tab-a".to_owned())]
            ))
        );
        assert_eq!(
            sync.hint,
            "Any member's input is copied to the other sessions in the sync group."
        );
        // The row's explicit tab id targets this tab, not merely the focused one.
        let other = build_tab_context_menu("tab-c", &state);
        let other_sync = other
            .iter()
            .find(|item| item.label == "Sync Input for This Tab")
            .expect("second terminal tab has the sync row");
        assert_eq!(
            other_sync.action.as_ref().map(call),
            Some((
                "toggle_tab_receives_key_input",
                vec![HostArg::Str("tab-c".to_owned())]
            ))
        );

        // Checked member state + the disabled reason from the Host flags.
        state.flags.tab_menu_receives_key_input_checked = true;
        let items = build_tab_context_menu("tab-a", &state);
        let sync = items
            .iter()
            .find(|item| item.label == "Sync Input for This Tab")
            .unwrap();
        assert_eq!(sync.checked, Some(true));

        state.flags.tab_menu_receive_key_input_enabled = false;
        state.flags.tab_menu_receives_key_input_checked = false;
        for (reason, hint) in [
            (
                "not-connected",
                "Connect this tab before it can join input sync.",
            ),
            (
                "local-terminal",
                "Local terminals do not take part in input sync.",
            ),
            ("no-session", "This tab has no terminal session."),
            ("future-reason", "This tab cannot join input sync."),
        ] {
            state.flags.tab_menu_receive_key_input_reason_text = reason.to_owned();
            let items = build_tab_context_menu("tab-a", &state);
            let sync = items
                .iter()
                .find(|item| item.label == "Sync Input for This Tab")
                .unwrap();
            assert!(!sync.enabled, "{reason}: disabled");
            assert!(sync.action.is_none(), "{reason}: no Host call");
            assert_eq!(sync.hint, hint, "{reason}: reason key");
            assert_ne!(
                super::super::i18n::t(sync.hint),
                sync.hint,
                "{reason}: reason is localized in the popup"
            );
        }

        // New-tab rows do not show the terminal-only sync entry (Slint hidden
        // rule); the tab strip badge follows `sync_role_text` only.
        let items = build_tab_context_menu("tab-b", &state);
        assert!(items
            .iter()
            .all(|item| item.label != "Sync Input for This Tab"));
        // The Host-prepared mode disambiguates wire SFTP tabs (folded into
        // `TabMode::Terminal`) and stale New-tab flags: only `terminal` shows
        // the row, mirroring Slint's `tab_menu_mode_text != "terminal"` hidden
        // rule. An empty value (prepare reply not yet projected) keeps it
        // visible for local terminal tabs.
        state.flags.tab_menu_mode_text = "sftp".to_owned();
        assert!(build_tab_context_menu("tab-a", &state)
            .iter()
            .all(|item| item.label != "Sync Input for This Tab"));
        state.flags.tab_menu_mode_text = "new".to_owned();
        assert!(build_tab_context_menu("tab-a", &state)
            .iter()
            .all(|item| item.label != "Sync Input for This Tab"));
        state.flags.tab_menu_mode_text = "terminal".to_owned();
        assert!(build_tab_context_menu("tab-a", &state)
            .iter()
            .any(|item| item.label == "Sync Input for This Tab"));
        assert_eq!(state.tabs[0].sync_role_text, "sync");
        assert_eq!(state.tabs[1].sync_role_text, "");
        assert_eq!(state.tabs[2].sync_role_text, "");
    }

    /// Session menu keeps the Sessions Manager. Connect All is removed from the
    /// Session menu, every session-tree context menu and the Sessions Manager
    /// itself (D66: no one-click batch connect, no disabled placeholder).
    #[test]
    fn sessions_manager_menu_remains_and_connect_all_entries_are_removed() {
        use crate::view::SessionTreeRow;

        let row = |kind: &str, id: &str, selected: bool| SessionTreeRow {
            kind: kind.to_owned(),
            depth: if kind == "folder" { 0 } else { 1 },
            label: id.to_owned(),
            detail: String::new(),
            id: id.to_owned(),
            expanded: kind == "folder",
            selected,
            icon_name: String::new(),
            session_type: if kind == "session" {
                "ssh".to_owned()
            } else {
                String::new()
            },
        };

        // Empty tree, folders only and visible saved sessions: Sessions Manager
        // stays reachable and no Connect All row exists in any state.
        let mut folders_only = ShellState::default();
        folders_only.session_tree = vec![row("folder", "saved-sessions", false)];
        let mut state = ShellState::default();
        state.session_tree = vec![
            row("folder", "saved-sessions", false),
            row("session", "saved-one", true),
        ];
        state.flags.has_saved_selection = true;
        for tree_state in [&ShellState::default(), &folders_only, &state] {
            let items = build_top_menu(TopMenu::Session, tree_state);
            let manager = items
                .iter()
                .find(|item| item.label == "Sessions Manager...")
                .expect("Sessions Manager entry present");
            assert!(manager.enabled);
            assert_eq!(manager.action, Some(ShellAction::OpenSessionsManager));
            assert!(!manager.hint.is_empty());
            assert!(items.iter().all(|item| item.label != "Connect All"));
            assert!(items.iter().all(|item| {
                !matches!(
                    &item.action,
                    Some(ShellAction::HostUiCall { method, .. })
                        if *method == "connect_all_saved_sessions"
                            || *method == "connect_saved_folder_sessions"
                )
            }));
        }

        // Session-tree context menus: no batch connect on root, folder or session.
        for target in [
            SessionMenuTarget::Root,
            SessionMenuTarget::Folder {
                id: "folder-prod".to_owned(),
                name: "Prod".to_owned(),
            },
            SessionMenuTarget::Session {
                id: "saved-one".to_owned(),
                name: "One".to_owned(),
            },
        ] {
            let items = build_sessions_context_menu(&target, &state);
            assert!(items.iter().all(|item| item.label != "Connect All"));
            assert!(items.iter().all(|item| {
                !matches!(
                    &item.action,
                    Some(ShellAction::HostUiCall { method, .. })
                        if *method == "connect_saved_folder_sessions"
                            || *method == "connect_all_saved_sessions"
                )
            }));
        }
    }
    #[test]
    fn ctrl_tab_cycles_through_the_projected_tab_order_and_wraps() {
        let state = state_with_tabs();
        let next = |delta: isize, state: &ShellState| cycle_tab_action(state, delta);
        // Forward: alpha (active) -> beta; Shift backward: alpha -> gamma.
        assert_eq!(
            next(1, &state),
            Some(ShellAction::SelectTab {
                tab_id: "tab-b".to_owned()
            })
        );
        assert_eq!(
            next(-1, &state),
            Some(ShellAction::SelectTab {
                tab_id: "tab-c".to_owned()
            })
        );
        // Wrap around at both ends: gamma -> alpha forward, alpha -> gamma back.
        let mut last = state.clone();
        last.active_tab = Some("tab-c".to_owned());
        assert_eq!(
            next(1, &last),
            Some(ShellAction::SelectTab {
                tab_id: "tab-a".to_owned()
            })
        );
        // No active tab: forward starts at the first tab, backward at the last.
        let mut none = state.clone();
        none.active_tab = None;
        assert_eq!(
            next(1, &none),
            Some(ShellAction::SelectTab {
                tab_id: "tab-a".to_owned()
            })
        );
        assert_eq!(
            next(-1, &none),
            Some(ShellAction::SelectTab {
                tab_id: "tab-c".to_owned()
            })
        );
        let mut single = state_with_tabs();
        single.tabs.truncate(1);
        single.active_tab = Some("tab-a".to_owned());
        assert_eq!(next(1, &single), None);
        // No tab-related actions were invented: cycling only selects.
        assert!(matches!(
            next(1, &state),
            Some(ShellAction::SelectTab { .. })
        ));
    }

    #[test]
    fn menu_shortcuts_are_derived_from_keymap_and_overrides() {
        use crate::view::shortcuts::{KeyChord, ResolvedKeymap};
        use std::collections::BTreeMap;

        let shortcut = |items: &[MenuItem], label: &str| {
            items
                .iter()
                .find(|item| item.label == label)
                .and_then(|item| item.shortcut.clone())
        };
        let mut state = state_with_tabs();
        let file = build_top_menu(TopMenu::File, &state);
        assert_eq!(shortcut(&file, "New Session...").as_deref(), Some("Alt+N"));
        assert_eq!(
            shortcut(&file, "New Local Terminal").as_deref(),
            Some("Ctrl+Alt+T")
        );
        assert_eq!(
            shortcut(&file, "Save Active Session").as_deref(),
            Some("Ctrl+Shift+S"),
            "the App-scope label wins over the non-terminal Ctrl+S alias"
        );
        assert_eq!(shortcut(&file, "Settings...").as_deref(), Some("Ctrl+,"));
        assert_eq!(shortcut(&file, "Quit").as_deref(), Some("Ctrl+Q"));

        let edit = build_top_menu(TopMenu::Edit, &state);
        assert_eq!(shortcut(&edit, "Copy").as_deref(), Some("Ctrl+Insert"));
        assert_eq!(shortcut(&edit, "Paste").as_deref(), Some("Shift+Insert"));
        assert_eq!(shortcut(&edit, "Find...").as_deref(), Some("Ctrl+Shift+F"));
        let term = build_terminal_context_menu(&state);
        assert_eq!(
            shortcut(&term, "Copy").as_deref(),
            Some("Ctrl+Insert"),
            "terminal context menu derives from the Terminal-scope binding"
        );
        let view = build_top_menu(TopMenu::View, &state);
        assert_eq!(
            shortcut(&view, "File Transfer (SFTP)").as_deref(),
            Some("Ctrl+Alt+F")
        );
        assert_eq!(shortcut(&view, "Full Screen").as_deref(), Some("Alt+Enter"));
        let tools = build_top_menu(TopMenu::Tools, &state);
        assert_eq!(shortcut(&tools, "Keyboard Shortcuts..."), None);
        let shortcuts_row = tools
            .iter()
            .find(|item| item.label == "Keyboard Shortcuts...")
            .expect("Tools has the Keyboard Shortcuts entry");
        assert!(shortcuts_row.enabled);
        assert_eq!(shortcuts_row.action, Some(ShellAction::OpenShortcuts));

        // Custom chord + explicit clear come from the resolved keymap. A
        // cleared command shows no shortcut at all (no stale literal).
        let mut overrides = BTreeMap::new();
        overrides.insert("find.open@app".to_owned(), "ctrl-alt-f".to_owned());
        overrides.insert("find.open@window".to_owned(), String::new());
        overrides.insert("session.reconnect@app".to_owned(), String::new());
        state.keymap = ResolvedKeymap::from_overrides(&overrides);
        let edit = build_top_menu(TopMenu::Edit, &state);
        assert_eq!(shortcut(&edit, "Find...").as_deref(), Some("Ctrl+Alt+F"));
        let session = build_top_menu(TopMenu::Session, &state);
        assert_eq!(shortcut(&session, "Reconnect"), None);
        // The cleared Find command no longer owns Ctrl+F in the Window scope.
        assert!(state
            .keymap
            .lookup(
                crate::view::shortcuts::ShortcutScope::Window,
                &KeyChord::parse("ctrl-f").unwrap()
            )
            .is_none());
        // A user-assigned command without a default now appears in its menu.
        let mut assigned = BTreeMap::new();
        assigned.insert(
            "view.focus_mode@app".to_owned(),
            "ctrl-alt-shift-m".to_owned(),
        );
        state.keymap = ResolvedKeymap::from_overrides(&assigned);
        let view = build_top_menu(TopMenu::View, &state);
        assert_eq!(
            shortcut(&view, "Focus Mode").as_deref(),
            Some("Ctrl+Shift+Alt+M")
        );
    }

    /// Build a `ShellState` with a real Host-shaped two-pane split: tab-a in
    /// pane 0 (focused), tab-b in pane 1. `state.tabs` stays the window-wide
    /// Host tab list; `state.split` is mapped from the same projection the
    /// binary would receive.
    fn state_with_split(host_split_enabled: bool) -> ShellState {
        let projection = yshell_gpui_wire::ShellProjection::from_value(serde_json::json!({
            "tabs": [
                {"id": "tab-a", "title": "alpha", "mode_text": "terminal", "connected": true, "active": true},
                {"id": "tab-b", "title": "beta", "mode_text": "terminal", "connected": true, "active": false},
                {"id": "tab-c", "title": "gamma", "mode_text": "terminal", "connected": false, "active": false}
            ],
            "active_tab_id": "tab-a",
            "workspace_split": {
                "active": true,
                "orientation_text": "horizontal",
                "ratio": 0.5,
                "focused_pane": 0,
                "pane_count": 2,
                "can_split": true,
                "can_close_pane": true,
                "leaves": [
                    {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.497, "h": 1.0, "focused": true,
                     "tab_id": "tab-a", "title_text": "alpha", "mode_text": "terminal",
                     "tabs": [
                         {"id": "tab-a", "title": "alpha", "mode_text": "terminal", "connected": true, "active": true},
                         {"id": "tab-c", "title": "gamma", "mode_text": "terminal", "connected": false, "active": false}
                     ]},
                    {"pane_id": 1, "x": 0.497, "y": 0.0, "w": 0.503, "h": 1.0, "focused": false,
                     "tab_id": "tab-b", "title_text": "beta", "mode_text": "terminal",
                     "tabs": [
                         {"id": "tab-b", "title": "beta", "mode_text": "terminal", "connected": true, "active": true}
                     ]}
                ],
                "splitters": [
                    {"split_id": 5, "vertical": true, "x": 0.497, "y": 0.0, "w": 0.006, "h": 1.0,
                     "parent_x": 0.0, "parent_y": 0.0, "parent_w": 1.0, "parent_h": 1.0, "ratio": 0.5}
                ]
            }
        }))
        .expect("split projection decodes");
        let mut state = ShellState::default();
        state.set_tabs(
            projection
                .tabs
                .iter()
                .map(|tab| {
                    let mut item = TabItem::new(
                        tab.id.clone(),
                        tab.title.clone(),
                        TabMode::from_wire(&tab.mode_text),
                    );
                    item.connected = tab.connected;
                    item
                })
                .collect(),
            Some("tab-a".to_owned()),
        );
        state.split = crate::view::SplitWorkspaceState::from_projection(&projection);
        state.flags.tab_menu_mode_text = "terminal".to_owned();
        state.flags.tab_menu_split_enabled = host_split_enabled;
        state.flags.tab_menu_close_pane_enabled = host_split_enabled;
        state
    }

    #[test]
    fn view_menu_split_entries_follow_host_gates_and_emit_host_calls() {
        // Default state: no active tab / Host gates off -> all three disabled
        // with honest hints and no actions.
        let state = ShellState::default();
        let items = build_top_menu(TopMenu::View, &state);
        let find = |items: &[MenuItem], label: &str| {
            items
                .iter()
                .find(|item| item.label == label)
                .cloned()
                .unwrap_or_else(|| panic!("missing View item {label}"))
        };
        let right = find(&items, "Split Right");
        assert!(!right.enabled);
        assert_eq!(right.action, None);
        assert_eq!(right.hint, "Open a terminal session before splitting.");
        let down = find(&items, "Split Down");
        assert!(!down.enabled);
        assert_eq!(down.action, None);
        let close = find(&items, "Close Current Pane");
        assert!(!close.enabled);
        assert_eq!(close.action, None);
        assert_eq!(close.hint, "Split the workspace first.");

        // Host gate on, no split yet: Split Right/Down enabled and map to
        // `split_workspace([right|down])`; Close Current Pane stays disabled.
        let no_split = state_with_tabs();
        let mut unsplit = no_split.clone();
        unsplit.flags.tab_menu_split_enabled = true;
        unsplit.flags.tab_menu_close_pane_enabled = true;
        let items = build_top_menu(TopMenu::View, &unsplit);
        let right = find(&items, "Split Right");
        assert!(right.enabled);
        assert_eq!(
            right.action,
            Some(ShellAction::HostUiCall {
                method: "split_workspace",
                args: vec![HostArg::Str("right".to_owned())],
            })
        );
        assert_eq!(right.hint, "Split the focused pane to the right.");
        let down = find(&items, "Split Down");
        assert!(down.enabled);
        assert_eq!(
            down.action,
            Some(ShellAction::HostUiCall {
                method: "split_workspace",
                args: vec![HostArg::Str("down".to_owned())],
            })
        );
        let close = find(&items, "Close Current Pane");
        assert!(!close.enabled);
        assert_eq!(close.action, None);

        // Host gates off even with a split state -> everything disabled.
        let split_off = state_with_split(false);
        assert!(split_off.split.is_split());
        let items = build_top_menu(TopMenu::View, &split_off);
        assert!(!find(&items, "Split Right").enabled);
        assert!(!find(&items, "Split Down").enabled);
        assert!(!find(&items, "Close Current Pane").enabled);

        // Real split: Close Current Pane enabled and targets the focused pane
        // by its Host pane id; Split Right/Down remain available (can_split).
        let split = state_with_split(true);
        let items = build_top_menu(TopMenu::View, &split);
        let right = find(&items, "Split Right");
        assert!(right.enabled);
        assert_eq!(
            right.action,
            Some(ShellAction::HostUiCall {
                method: "split_workspace",
                args: vec![HostArg::Str("right".to_owned())],
            })
        );
        let close = find(&items, "Close Current Pane");
        assert!(close.enabled);
        assert_eq!(
            close.action,
            Some(ShellAction::HostUiCall {
                method: "close_split_pane",
                args: vec![HostArg::Int(0)],
            })
        );
        assert_eq!(
            close.hint,
            "Close the focused pane; its tabs close with it."
        );

        // Host `can_split=false` disables only the split rows; close stays on.
        let mut full = split.clone();
        full.split.can_split = false;
        let items = build_top_menu(TopMenu::View, &full);
        assert!(!find(&items, "Split Right").enabled);
        assert!(!find(&items, "Split Down").enabled);
        assert!(find(&items, "Close Current Pane").enabled);
    }

    #[test]
    fn tab_context_split_move_to_pane_and_close_pane_follow_host_state() {
        // Dynamic "Move to Pane" labels are localized when the menu is built;
        // pin the catalog to en-US for the English label assertions and check
        // the zh-CN label explicitly below.
        crate::view::i18n::set_active_language(crate::view::language::Language::EnUs);
        let state = state_with_split(true);

        // Right-click tab-a (pane 0, focused): Split Right/Down enabled; Close
        // Current Pane closes pane 0; the only move target is pane 1.
        let items = build_tab_context_menu("tab-a", &state);
        let find = |items: &[MenuItem], label: &str| {
            items.iter().find(|item| item.label == label).cloned()
        };
        let right = find(&items, "Split Right").expect("Split Right row");
        assert!(right.enabled);
        assert_eq!(
            right.action,
            Some(ShellAction::HostUiCall {
                method: "split_workspace",
                args: vec![HostArg::Str("right".to_owned())],
            })
        );
        let down = find(&items, "Split Down").expect("Split Down row");
        assert!(down.enabled);
        assert_eq!(
            down.action,
            Some(ShellAction::HostUiCall {
                method: "split_workspace",
                args: vec![HostArg::Str("down".to_owned())],
            })
        );
        let close = find(&items, "Close Current Pane").expect("Close Current Pane row");
        assert!(close.enabled);
        assert_eq!(
            close.action,
            Some(ShellAction::HostUiCall {
                method: "close_split_pane",
                args: vec![HostArg::Int(0)],
            })
        );
        // The label is dynamic: real pane number + that pane's active tab title.
        let move_to_2 = find(&items, "Move to Pane 2 — beta").expect("Move to Pane 2 row");
        assert!(move_to_2.enabled);
        assert_eq!(
            move_to_2.action,
            Some(ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                args: vec![HostArg::Str("tab-a".to_owned()), HostArg::Int(1)],
            })
        );
        assert_eq!(move_to_2.hint, "Move this tab into another split pane.");
        // tab-a already lives in pane 0: no self-move row.
        assert!(find(&items, "Move to Pane 1 — alpha").is_none());

        // Right-click tab-b (pane 1): the close target is pane 1; moving goes
        // to pane 0 (`Move to Pane 1`).
        let items = build_tab_context_menu("tab-b", &state);
        let close = find(&items, "Close Current Pane").expect("Close Current Pane row");
        assert_eq!(
            close.action,
            Some(ShellAction::HostUiCall {
                method: "close_split_pane",
                args: vec![HostArg::Int(1)],
            })
        );
        let move_to_1 = find(&items, "Move to Pane 1 — alpha").expect("Move to Pane 1 row");
        assert_eq!(
            move_to_1.action,
            Some(ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                args: vec![HostArg::Str("tab-b".to_owned()), HostArg::Int(0)],
            })
        );
        assert!(find(&items, "Move to Pane 2 — beta").is_none());
        assert_eq!(
            close.hint,
            "Close the pane that owns this tab; its tabs close with it."
        );

        // tab-c lives in pane 0's tab strip but is not the active tab: it can
        // move to pane 1 and `Close Current Pane` still closes its owner.
        let items = build_tab_context_menu("tab-c", &state);
        let move_to_2 = find(&items, "Move to Pane 2 — beta").expect("Move to Pane 2 row");
        assert_eq!(
            move_to_2.action,
            Some(ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                args: vec![HostArg::Str("tab-c".to_owned()), HostArg::Int(1)],
            })
        );
        assert!(find(&items, "Move to Pane 1 — alpha").is_none());

        // No split in the projection: move rows disappear, Close is disabled,
        // Split stays available through the Host gate.
        let mut unsplit = state_with_split(true);
        unsplit.split = crate::view::SplitWorkspaceState::default();
        let items = build_tab_context_menu("tab-a", &unsplit);
        assert!(find(&items, "Split Right").unwrap().enabled);
        let close = find(&items, "Close Current Pane").unwrap();
        assert!(!close.enabled);
        assert_eq!(close.action, None);
        assert!(find(&items, "Move to Pane 1 — alpha").is_none());
        assert!(find(&items, "Move to Pane 2 — beta").is_none());

        // Host tab-menu gates off: even a real split offers no split/close rows.
        let gated_off = state_with_split(false);
        let items = build_tab_context_menu("tab-a", &gated_off);
        for label in ["Split Right", "Split Down", "Close Current Pane"] {
            let item = find(&items, label).unwrap();
            assert!(!item.enabled, "{label} must follow the Host gate");
            assert_eq!(item.action, None);
        }
        // Move rows are driven by the split layout itself.
        assert!(find(&items, "Move to Pane 2 — beta").unwrap().enabled);

        // zh-CN: the same dynamic row is localized with the real pane number
        // and title; the Host call (args) is unchanged.
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
        let items = build_tab_context_menu("tab-a", &state);
        let move_to_2 = find(&items, "移至窗格 2：beta").expect("zh Move to Pane row");
        assert_eq!(
            move_to_2.action,
            Some(ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                args: vec![HostArg::Str("tab-a".to_owned()), HostArg::Int(1)],
            })
        );
        crate::view::i18n::set_active_language(crate::view::language::Language::EnUs);
    }

    #[test]
    fn split_host_calls_are_not_double_mapped_through_suggested_host_call() {
        // `HostUiCall` carries explicit JSON args (the binary sends them
        // directly); `SetSplitRatio` is special-cased by the binary for its
        // float ratio argument, so `suggested_host_call` stays empty for both.
        let call = ShellAction::HostUiCall {
            method: "split_workspace",
            args: vec![HostArg::Str("right".to_owned())],
        };
        assert!(call.suggested_host_call().is_none());
        assert!(ShellAction::SetSplitRatio {
            split_id: 5,
            ratio_permille: 450,
        }
        .suggested_host_call()
        .is_none());
        // Split actions keep the Host's argument shapes: strings for the
        // direction/tab id, i64 for the pane id, no float/string mix-up.
        assert!(matches!(
            ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                args: vec![HostArg::Str("tab-a".to_owned()), HostArg::Int(1)],
            },
            ShellAction::HostUiCall {
                method: "move_tab_to_pane",
                ..
            }
        ));
        assert_eq!(crate::view::split_workspace::permille_to_ratio(450), 0.45);
    }

    #[test]
    fn view_menu_exposes_quick_commands_toggle_backed_by_the_host_panel_call() {
        let mut state = state_with_tabs();
        state.docks.quick_commands = true;
        let items = build_top_menu(TopMenu::View, &state);
        let quick = items
            .iter()
            .find(|item| item.label == "Quick Commands")
            .expect("View > Quick Commands entry");
        assert!(quick.enabled);
        assert_eq!(quick.checked, Some(true));
        assert_eq!(
            quick.action,
            Some(ShellAction::TogglePanel(DockPanel::QuickCommands))
        );
        // Same Host intent the docking stripe / panel menu send; no new
        // protocol method and no optimistic view-local toggle.
        let call = quick
            .action
            .as_ref()
            .and_then(ShellAction::suggested_host_call)
            .expect("toggle_panel_visible call");
        assert_eq!(call.method, "toggle_panel_visible");
        assert_eq!(call.args, vec!["quick_commands".to_owned()]);
        assert_eq!(quick.shortcut, None);
        // Local hint is localized in zh-CN; under zh-CN `i18n::t` passes the
        // already-localized string through unchanged.
        assert_eq!(
            super::quick_commands_panel_hint(),
            "显示或隐藏“快捷命令”面板。"
        );
        assert_eq!(
            crate::view::i18n::t(quick.hint),
            "显示或隐藏“快捷命令”面板。"
        );

        // Check state follows the Host-projected dock visibility, while the
        // action stays enabled so a hidden panel can be shown again.
        state.docks.quick_commands = false;
        let items = build_top_menu(TopMenu::View, &state);
        let quick = items
            .iter()
            .find(|item| item.label == "Quick Commands")
            .expect("View > Quick Commands entry");
        assert!(quick.enabled);
        assert_eq!(quick.checked, Some(false));
        assert_eq!(
            quick.action,
            Some(ShellAction::TogglePanel(DockPanel::QuickCommands))
        );
    }

    #[test]
    fn terminal_context_menu_prepends_open_link_only_for_a_detected_url() {
        let state = ShellState::default();
        // Without a URL under the pointer the menu is byte-identical to the
        // historical terminal context menu (no dead "Open Link" row).
        assert_eq!(
            build_terminal_context_menu_with_link(&state, None),
            build_terminal_context_menu(&state)
        );
        assert_eq!(
            build_terminal_context_menu_with_link(&state, Some("   ")),
            build_terminal_context_menu(&state)
        );

        let items =
            build_terminal_context_menu_with_link(&state, Some(" https://example.test/a?x=1 "));
        assert_eq!(items[0].label, "Open Link");
        assert!(items[0].enabled);
        assert!(!items[0].separator);
        // Keyboard open shortcut hint (wired in `ShellView::on_key_down`:
        // Ctrl/Cmd+Shift+O opens the hovered / right-clicked / only visible link).
        assert_eq!(items[0].shortcut.as_deref(), Some("Ctrl+Shift+O"));
        assert_eq!(
            items[0].action,
            Some(ShellAction::OpenTerminalLink {
                url: "https://example.test/a?x=1".to_owned()
            })
        );
        // Local-only action: no Host call, no optimistic state mutation.
        let action = items[0].action.clone().expect("link action");
        assert!(action.suggested_host_call().is_none());
        assert!(!state.clone().apply_local(&action));
        // The separator separates the link row from the untouched normal rows.
        assert!(items[1].separator);
        let normal = build_terminal_context_menu(&state);
        assert_eq!(items[2..], normal[..]);
        assert_eq!(items[2].label, normal[0].label);
    }

    #[test]
    fn default_new_tab_menu_title_localizes_in_rename_prefill_and_move_rows() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        // Host default `New Tab` (mode new): the tab menu prefills the rename
        // prompt with the localized display label; a custom name stays raw.
        let mut state = ShellState::default();
        state.set_tabs(
            vec![
                TabItem::new("tab-n", "New Tab", TabMode::New),
                TabItem::new("tab-c", "Release notes", TabMode::New),
            ],
            Some("tab-n".to_owned()),
        );
        let items = build_tab_context_menu("tab-n", &state);
        let rename = items
            .iter()
            .find(|item| item.label == "Rename...")
            .expect("Rename row");
        assert_eq!(
            rename.action,
            Some(ShellAction::RenameTabPrompt {
                id: "tab-n".to_owned(),
                name: "新标签".to_owned(),
            })
        );
        let items = build_tab_context_menu("tab-c", &state);
        let rename = items
            .iter()
            .find(|item| item.label == "Rename...")
            .expect("Rename row");
        assert_eq!(
            rename.action,
            Some(ShellAction::RenameTabPrompt {
                id: "tab-c".to_owned(),
                name: "Release notes".to_owned(),
            })
        );

        // Split target pane showing a default New Tab: the dynamic move row
        // names it in Chinese (real pane number + localized target title).
        let mut split_state = state_with_split(true);
        if let Some(leaf) = split_state
            .split
            .leaves
            .iter_mut()
            .find(|leaf| leaf.pane_id == 1)
        {
            leaf.title_text = "New Tab".to_owned();
            leaf.mode_text = "new".to_owned();
            leaf.tabs.clear();
        }
        let items = build_tab_context_menu("tab-a", &split_state);
        assert!(
            items.iter().any(|item| item.label == "移至窗格 2：新标签"),
            "expected localized default-target move row, got: {:?}",
            items
                .iter()
                .map(|item| item.label.as_ref())
                .collect::<Vec<_>>()
        );
        i18n::set_active_language(Language::EnUs);
        let items = build_tab_context_menu("tab-a", &split_state);
        assert!(items
            .iter()
            .any(|item| item.label == "Move to Pane 2 — New Tab"));
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn encoding_menu_lists_grouped_catalog_and_checks_host_selection() {
        let mut state = ShellState::default();
        state.connection_toolbar.encoding_id = "gbk".to_owned();
        let items = build_encoding_menu(&state);
        assert!(!items.is_empty());
        // Group header rows are disabled and carry no action; every encoding
        // appears exactly once as a checkable row.
        let first = &items[0];
        assert!(!first.enabled);
        assert!(first.action.is_none());
        let encoding_rows: Vec<&MenuItem> =
            items.iter().filter(|item| item.checked.is_some()).collect();
        assert_eq!(encoding_rows.len(), Encoding::ALL.len());
        for encoding in Encoding::ALL {
            assert!(
                encoding_rows
                    .iter()
                    .any(|row| row.label == encoding.label()),
                "missing encoding row {encoding:?}"
            );
        }
        // Exactly the Host-projected encoding is checked, and selecting it
        // sends `set_active_connection_encoding([id])` with the stable id.
        let checked: Vec<&&MenuItem> = encoding_rows
            .iter()
            .filter(|row| row.checked == Some(true))
            .collect();
        assert_eq!(checked.len(), 1);
        let gbk = Encoding::from_id("gbk").expect("gbk in catalog");
        assert_eq!(checked[0].label, gbk.label());
        let call = checked[0]
            .action
            .clone()
            .expect("encoding row action")
            .suggested_host_call()
            .expect("host call");
        assert_eq!(
            (call.method, call.args),
            ("set_active_connection_encoding", vec![gbk.id().to_owned()])
        );
        // Groups are separated by hairline rows.
        assert!(items.iter().any(|item| item.separator));
        for group in EncodingGroup::ALL {
            if Encoding::ALL
                .iter()
                .any(|encoding| encoding.group() == *group)
            {
                assert!(
                    items.iter().any(|item| !item.separator
                        && !item.enabled
                        && item.label == group.label()),
                    "missing group header {group:?}"
                );
            }
        }
        // A different selection moves the check mark without changing ids.
        state.connection_toolbar.encoding_id = "utf-8".to_owned();
        let items = build_encoding_menu(&state);
        let checked: Vec<&MenuItem> = items
            .iter()
            .filter(|item| item.checked == Some(true))
            .collect();
        assert_eq!(checked.len(), 1);
        assert_eq!(
            checked[0].action,
            Some(ShellAction::SetActiveConnectionEncoding {
                id: "utf-8".to_owned(),
            })
        );
    }

    #[test]
    fn quick_connect_choice_menu_mirrors_field_options_and_value() {
        let mut state = ShellState::default();
        state.quick_connect.fields = vec![crate::view::state::QuickConnectField {
            id: "encoding".to_owned(),
            label: "Encoding".to_owned(),
            value: "gbk".to_owned(),
            kind: "choice".to_owned(),
            placeholder: String::new(),
            options: vec![
                crate::view::state::QuickConnectOption {
                    id: "utf-8".to_owned(),
                    label: "UTF-8".to_owned(),
                },
                crate::view::state::QuickConnectOption {
                    id: "gbk".to_owned(),
                    label: "GBK".to_owned(),
                },
            ],
        }];
        let items = build_quick_connect_choice_menu("encoding", &state);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].checked, Some(false));
        assert_eq!(items[1].checked, Some(true));
        assert_eq!(items[1].label, "GBK");
        assert_eq!(
            items[0].action,
            Some(ShellAction::QuickConnectField {
                field_id: "encoding".to_owned(),
                value: "utf-8".to_owned(),
            })
        );
        let call = items[1]
            .action
            .clone()
            .unwrap()
            .suggested_host_call()
            .unwrap();
        assert_eq!(
            (call.method, call.args),
            (
                "update_quick_connect_field",
                vec!["encoding".to_owned(), "gbk".to_owned()]
            )
        );
        assert!(build_quick_connect_choice_menu("missing", &state).is_empty());
    }

    #[test]
    fn empty_serial_port_option_has_a_readable_label() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(quick_connect_option_label("port", "", ""), "未选择串口");
        assert_eq!(quick_connect_option_label("port", "COM3", "COM3"), "COM3");
        // The readable placeholder is not applied to a normal SSH/Telnet text
        // port field's option labels (there are none) or unknown fields.
        assert_eq!(quick_connect_option_label("encoding", "", ""), "");
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn menu_icons_are_registered_and_checkable_rows_keep_the_check_slot() {
        let mut state = state_with_tabs();
        state.flags.has_saved_selection = true;
        state.flags.has_active_session = true;
        state.flags.active_session_connected = true;
        state.flags.terminal_has_selection = true;
        state.flags.terminal_has_scrollback = true;
        state.flags.terminal_logging_start_enabled = true;
        state.flags.active_tab_can_switch_to_sftp = true;

        let mut menus = Vec::new();
        for menu in TopMenu::ALL {
            menus.push(build_top_menu(menu, &state));
        }
        menus.push(build_tab_context_menu("tab-a", &state));
        menus.push(build_terminal_context_menu(&state));
        menus.push(build_terminal_context_menu_with_link(
            &state,
            Some("https://example.com"),
        ));
        menus.push(build_sessions_context_menu(
            &SessionMenuTarget::Root,
            &state,
        ));
        menus.push(build_sessions_context_menu(
            &SessionMenuTarget::Folder {
                id: "folder-1".to_owned(),
                name: "Work".to_owned(),
            },
            &state,
        ));
        menus.push(build_sessions_context_menu(
            &SessionMenuTarget::Session {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
            },
            &state,
        ));
        for panel in DockPanel::ALL {
            menus.push(build_panel_context_menu(panel, &state));
        }
        menus.push(build_encoding_menu(&state));

        let known: Vec<&str> = crate::assets::icon_names().collect();
        let mut icon_count = 0;
        for items in &menus {
            for item in items.iter().filter(|item| !item.separator) {
                if let Some(icon) = item.icon {
                    assert!(
                        known.contains(&icon),
                        "menu row `{}` uses unregistered icon `{icon}`",
                        item.label
                    );
                    assert!(
                        item.checked.is_none(),
                        "checkable row `{}` must keep its check slot, not an icon",
                        item.label
                    );
                    icon_count += 1;
                }
            }
        }
        assert!(icon_count > 0);

        let file = build_top_menu(TopMenu::File, &state);
        let file_icon = |label: &str| {
            file.iter()
                .find(|item| item.label == label)
                .and_then(|item| item.icon)
        };
        assert_eq!(file_icon("New Session..."), Some("plus"));
        assert_eq!(file_icon("Settings..."), Some("settings"));
        assert_eq!(file_icon("Quit"), Some("power"));

        let view = build_top_menu(TopMenu::View, &state);
        for label in [
            "Sessions",
            "Tunnels",
            "File Transfer (SFTP)",
            "Transfers",
            "Quick Commands",
        ] {
            let row = view
                .iter()
                .find(|item| item.label == label)
                .unwrap_or_else(|| panic!("missing View row `{label}`"));
            assert!(row.checked.is_some(), "View row `{label}` stays checkable");
            assert_eq!(
                row.icon, None,
                "View row `{label}` keeps the check slot free for ✓"
            );
        }
    }
}

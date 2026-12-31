//! GPUI view layer: pure state/theme models and the `ShellView` entity.
//!
//! Keep this module free of Host sockets: `ShellView` only renders the
//! projection-derived [`ShellState`] and emits [`ShellAction`] intents.

pub mod accessibility;
pub mod auth_dialogs;
pub mod context_menu_anchor;
pub mod dataflow;
pub mod dialog_style;
pub mod dock_resize;
pub mod find_dialog;
pub mod folder_editor;
pub mod host_keys_dialog;
pub mod i18n;
pub mod icons;
pub mod ime_preedit;
pub mod language;
pub mod logging_dialog;
pub mod mcp_control;
pub mod menu;
pub mod motion;
pub mod panel_drag;
pub mod plugin_ui;
pub mod private_keys_dialog;
pub mod proxies_dialog;
pub mod quick_commands;
pub mod serial_advanced;
pub mod session_editor;
pub mod session_tree;
pub mod sessions_manager;
pub mod settings_dialog;
pub mod settings_style;
pub mod sftp_panel;
pub mod shell;
pub mod shortcuts;
pub mod shortcuts_window;
pub mod split_workspace;
pub mod state;
pub mod sync_input;
pub mod text_context_menu;
pub mod text_edit;
pub mod theme;
pub mod theme_manager_dialog;
pub mod tool_window;
pub mod transfers_panel;
pub mod window_manager;

pub use auth_dialogs::AuthView;
pub use find_dialog::FindView;
pub use folder_editor::FolderEditorView;
pub use host_keys_dialog::KnownHostsView;
pub use logging_dialog::LoggingView;
pub use private_keys_dialog::PrivateKeysView;
pub use proxies_dialog::ProxiesView;
pub use quick_commands::QuickCommandsView;
pub use session_editor::SessionEditorView;
pub use sessions_manager::SessionsManagerView;
pub use settings_dialog::SettingsView;
pub use sftp_panel::SftpView;
pub use shell::{ShellView, TerminalSlot};
pub use split_workspace::SplitWorkspaceState;
pub use state::*;
pub use sync_input::SyncInputView;
#[cfg(test)]
pub use sync_input::SyncLeafRow;
pub use theme_manager_dialog::ThemeManagerView;
pub use transfers_panel::TransfersView;

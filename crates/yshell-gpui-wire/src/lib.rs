//! Wire models shared by the GPUI Shell spike host bridge and GPUI shell.
//!
//! Two modules:
//! - [`terminal`]: a typed, serde-compatible mirror of the Host Shell IPC
//!   `WireTerminalSnapshot` payload (cells, colors, selection, appearance,
//!   palette, font).
//! - [`projection`]: a deliberately small read-only slice of `AppProjection`
//!   for the first GPUI main shell (tabs, active tab, quick-connect state,
//!   workspace split presence/leaves, dock visibility and panel geometry,
//!   saved-session tree rows, Tunnels dock rows/summary, app theme mode/accent,
//!   status text). Unknown fields are ignored and missing fields fall back to
//!   defaults.
//!
//! The crate intentionally has no dependency on `yshell-app`, `yshell-terminal`,
//! Slint, GPUI or an async runtime: serde and serde_json only.

pub mod projection;
pub mod terminal;

/// Re-export of the plugin wire contract: the plugin slice embedded in
/// [`projection::ShellProjection`] uses these types.
pub use yshell_plugin_wire;

pub use projection::{
    AppThemeView, AuthKeyOption, AuthPromptQuestion, DockVisibility, EditorEncodingOptionData,
    EditorInheritSourceData, EditorLoginStepRowData, EditorSessionTypeOptionData,
    EditorSshAlgorithmOptionData, EditorSshAlgorithmRowData, EditorTunnelRowData, FileCrumbData,
    FileRowData, LayoutProjection, LocalRowData, PanelFrame, ProxyProfileOptionData,
    QuickConnectFieldData, QuickConnectOptionData, QuickConnectRow, QuickConnectView,
    SavedSessionStatusRow, SessionTreeRow, SftpCrumbData, SftpRowData, ShellProjection,
    ShellReadModel, SplitView, StatusView, StripeButton, TabProjection, TerminalFindAcrossRow,
    TransferRowData, TriStateFieldData, TunnelRow, TunnelsView, WorkspacePaneLeaf,
    WorkspaceSplitProjection, WorkspaceSplitter, APP_WINDOW_TITLE, TERMINAL_TITLE_FALLBACK,
    TUNNELS_SUMMARY_KIND_NONE, TUNNELS_SUMMARY_KIND_NO_ACTIVE, TUNNELS_SUMMARY_KIND_ROWS,
};
pub use terminal::{
    FontSelection, PrimaryFont, SelectionRange, SemanticColor, TerminalAppearance, TerminalCell,
    TerminalColor, TerminalPalette, TerminalSnapshot,
};

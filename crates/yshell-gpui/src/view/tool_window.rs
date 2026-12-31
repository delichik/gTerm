//! Independent native OS tool windows (Stage B / B2 + Stage D / S1, D47).
//!
//! D47: every window keeps its **native OS titlebar**. There is no self-drawn
//! caption, no custom drag strip and no in-window window controls. An
//! independent tool window is a real top-level GPUI/OS window whose root
//! `ShellView` runs in *tool mode* and renders exactly one Host-backed tool
//! surface instead of the main shell chrome (no menu bar, docks, tab strip or
//! terminal):
//!
//! * **Settings** — File > Settings... and Ctrl+, open this independent native
//!   window (one instance: a second invocation focuses the existing window).
//!   It reuses the same [`ShellView::settings_dialog_overlay`] view, local
//!   Settings state and Host UI calls as before: Esc / scrim / Close send
//!   `close_settings_appearance`; Save sends `save_settings_all` and the window
//!   closes when the Host projection reports the saved outcome; the native X
//!   sends `close_settings_appearance` and closes.
//! * **Host-projected dialogs** — Logging, Known Hosts, Proxies, Terminal
//!   Styles, Private Keys, Session Editor, Folder Editor and the Auth prompts.
//!   Their visibility is owned by the Host projection; the binary opens one
//!   native window per kind as soon as a projection reports the dialog visible
//!   (`ToolWindowKind::projected_visible`), and removes it when the projection
//!   reports it hidden again (`ToolWindowKind::should_close`). Each window
//!   reuses the existing overlay render/key/state module unchanged; Esc, the
//!   overlay Close buttons and the native X emit the same Host close/cancel
//!   methods the in-shell dialog used, and the window only disappears when the
//!   authoritative projection says so. That keeps pending guards, save
//!   outcomes and the Session Editor dirty-discard sub-dialog intact.
//! * **Shell-local dialogs** — Find and Sessions Manager. Their open flag is
//!   Shell-local, so the binary's action handler opens their native window
//!   instead of the in-shell overlay; Esc / Close clear the local flag and the
//!   binary drops the window on the next pump tick. The native X closes the
//!   window directly (no Host call exists).
//! * **Auth prompts** — the Host-driven password / host-key / master-password /
//!   multi-method prompts open an independent native window while their
//!   projection flag is set. Esc / Close emits the same cancel method as the
//!   in-shell card (`ToolWindowKind::x_close_method` resolves the active modal
//!   with the same priority as `auth_dialogs::active_auth_modal`).
//!
//! While a tool kind is hosted in a native window, the main windows treat its
//! overlay as **not owned** (`ShellView::owns_tool_overlay`): it is neither
//! painted, keyed, nor counted as a text-input blocker there, so the main
//! window stays usable and the overlay never appears twice. The set of hosted
//! kinds is pushed to every main window by the binary on each pump tick.
//!
//! Tools that remain in-shell (not converted in Stage D / S1): Quick Connect,
//! About, the local text/confirm prompts, close-tabs confirmation, window-close
//! confirmation, Quick Commands add/edit/delete dialogs and the SFTP
//! conflict/chmod/properties dialogs (their docks stay in the main window).
//!
//! The binary owns the OS window lifecycle (`main.rs::open_tool_window`); the
//! worker stays window-id based and only carries the shared Host projection.

use std::collections::BTreeSet;

use gpui::{div, prelude::*, Context, Div, Focusable, Stateful, Window};

use super::i18n;
use super::shell::{LocalPromptSeed, ShellView};
use super::state::ShellState;
use super::theme::Theme;

/// A tool surface that can be hosted in its own native OS window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolWindowKind {
    /// File > Settings... / Ctrl+, — independent Settings window.
    Settings,
    /// Tools > Logging... (`open_logging_dialog` / `logging_visible`).
    Logging,
    /// Edit > Find... / Ctrl+F — Shell-local Find dialog.
    Find,
    /// File > Sessions... / Session > Sessions Manager... — Shell-local.
    SessionsManager,
    /// Tools > Known Hosts... (`open_host_keys_manager`).
    KnownHosts,
    /// Tools > Proxies... (`open_proxies_manager`).
    Proxies,
    /// Tools > Terminal Styles... (`open_theme_manager`).
    ThemeManager,
    /// Tools > Private Keys... (`open_private_keys_manager`).
    PrivateKeys,
    /// File > New Session... / Edit Session (`editor_modal_visible`).
    SessionEditor,
    /// Folder context > Edit Folder Defaults... (`folder_editor_visible`).
    FolderEditor,
    /// Password / host-key / master-password / multi-method auth prompts.
    Auth,
    /// Help > About gTerm — Shell-local about card.
    About,
    /// New Folder / Rename Folder / Rename Session / Rename Tab text prompt.
    /// Shell-local (the draft + submit intent belong to the originating main
    /// window; the native window is seeded from it and hands the prompt back
    /// when it closes).
    TextPrompt,
    /// Delete Folder / Delete Saved Session destructive confirmation.
    /// Shell-local, same handoff as [`ToolWindowKind::TextPrompt`].
    ConfirmPrompt,
    /// Per-window close confirmation (Host-pending `confirm_close` or the
    /// last-window `confirm_quit` prompt) of the main window that owns it.
    WindowClose,
    /// Host-projected close-tabs confirmation (`close_tabs_confirm_visible`).
    CloseTabsConfirm,
    /// Host-projected SFTP conflict / chmod / remote-properties sub-dialog.
    /// The SFTP dock itself stays a dock panel in the main window.
    SftpDialog,
    /// Host-projected Quick Commands dialog cards (command editor, command
    /// delete confirmation, group editor, group delete confirmation and the
    /// move-to-group picker). The Quick Commands dock itself stays a dock
    /// panel in the main window; its modal cards are hosted here.
    QuickCommands,
    /// Tools > Keyboard Shortcuts... — Shell-local native modeless window
    /// (overview, search, record, clear, conflict replacement, reset).
    Shortcuts,
    /// SFTP dock's view-local new-folder / rename prompt and destructive
    /// delete confirmation (`sftp_panel.local_dialog`; seeded from the owner
    /// main view and handed back when it finishes).
    SftpLocalPrompt,
    /// Tools > Plugin Manager... — Shell-local native plugin management window
    /// (install folder, rescan, enable/disable, retry, uninstall, settings,
    /// panes).
    Plugins,
}

impl ToolWindowKind {
    /// Every tool surface hosted in its own native OS window.
    pub const ALL: [ToolWindowKind; 21] = [
        ToolWindowKind::Settings,
        ToolWindowKind::Logging,
        ToolWindowKind::Find,
        ToolWindowKind::SessionsManager,
        ToolWindowKind::KnownHosts,
        ToolWindowKind::Proxies,
        ToolWindowKind::ThemeManager,
        ToolWindowKind::PrivateKeys,
        ToolWindowKind::SessionEditor,
        ToolWindowKind::FolderEditor,
        ToolWindowKind::Auth,
        ToolWindowKind::About,
        ToolWindowKind::TextPrompt,
        ToolWindowKind::ConfirmPrompt,
        ToolWindowKind::WindowClose,
        ToolWindowKind::CloseTabsConfirm,
        ToolWindowKind::SftpDialog,
        ToolWindowKind::QuickCommands,
        ToolWindowKind::Shortcuts,
        ToolWindowKind::SftpLocalPrompt,
        ToolWindowKind::Plugins,
    ];

    /// Native OS titlebar caption of the tool window.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            ToolWindowKind::Settings => "gTerm - Settings",
            ToolWindowKind::Logging => "gTerm - Logging",
            ToolWindowKind::Find => "gTerm - Find",
            ToolWindowKind::SessionsManager => "gTerm - Sessions Manager",
            ToolWindowKind::KnownHosts => "gTerm - Known Hosts",
            ToolWindowKind::Proxies => "gTerm - Proxies",
            ToolWindowKind::ThemeManager => "gTerm - Terminal Styles",
            ToolWindowKind::PrivateKeys => "gTerm - Private Keys",
            ToolWindowKind::SessionEditor => "gTerm - Session Editor",
            ToolWindowKind::FolderEditor => "gTerm - Folder Editor",
            ToolWindowKind::Auth => "gTerm - Authentication",
            ToolWindowKind::About => "gTerm - About",
            ToolWindowKind::TextPrompt => "gTerm - Name Prompt",
            ToolWindowKind::ConfirmPrompt => "gTerm - Confirm Delete",
            ToolWindowKind::WindowClose => "gTerm - Confirm Close",
            ToolWindowKind::CloseTabsConfirm => "gTerm - Close Tabs",
            ToolWindowKind::SftpDialog => "gTerm - SFTP",
            ToolWindowKind::QuickCommands => "gTerm - Quick Commands",
            ToolWindowKind::Shortcuts => "gTerm - Keyboard Shortcuts",
            ToolWindowKind::SftpLocalPrompt => "gTerm - SFTP Prompt",
            ToolWindowKind::Plugins => "gTerm - Plugin Manager",
        }
    }

    /// Native titlebar caption in the active UI language. `title()` stays the
    /// stable English product caption (window identity + tests); the OS
    /// titlebar uses this at window creation so zh-CN does not show
    /// "gTerm - Settings" while the rest of the UI is Chinese.
    #[must_use]
    pub fn localized_title(self) -> String {
        i18n::t(self.title()).to_owned()
    }

    /// Preferred content size of the native window in logical pixels.
    ///
    /// Every tool surface renders full-bleed (the native titlebar is the only
    /// titlebar), so the size is the content size itself instead of a larger
    /// frame around an in-shell card. The modeless compact tools (Find /
    /// Sessions Manager / Quick Commands) are locked to this size as well
    /// (`is_fixed_size`). Find's across-tabs height is resolved per projection
    /// in [`Self::content_size`]; the value here is its compact form height.
    ///
    /// 2026-12-25: sizes re-fitted to the actual full-bleed content. The
    /// earlier 980–1040 × 720–760 table was sized like the old floating card
    /// windows and, on a 125–150 % DPI laptop (logical work area ~1280×680),
    /// got clamped to "almost the whole work area". Every manager now opens at
    /// its designed in-shell card size (or slightly above it); the compact
    /// prompts are sized to their content instead of the old card+scrim frame.
    #[must_use]
    pub fn window_size(self) -> (f32, f32) {
        match self {
            // 188 px nav + a comfortable content column (the in-shell card is
            // 760×600); all seven sections scroll inside. Kept ≤ 620 px tall
            // so it is not clamped to "almost full work area" on a 150 % DPI
            // 1920×1080 laptop (logical work area 1280×680, margin 24).
            ToolWindowKind::Settings => (900.0, 620.0),
            // In-shell card width is 600 px; the body (start form / stop view)
            // scrolls, the footer stays pinned.
            ToolWindowKind::Logging => (680.0, 540.0),
            // Compact Find form: the in-shell card width (560 px) with the
            // native window's own padding, no scrim around it.
            ToolWindowKind::Find => (
                super::find_dialog::FIND_CARD_WIDTH,
                super::find_dialog::FIND_WINDOW_HEIGHT,
            ),
            // Full-bleed Sessions Manager: exactly the former card size.
            ToolWindowKind::SessionsManager => (
                super::sessions_manager::MANAGER_CARD_WIDTH,
                super::sessions_manager::MANAGER_CARD_HEIGHT,
            ),
            // In-shell card 880×640: 368 px list + details column.
            ToolWindowKind::KnownHosts => (900.0, 620.0),
            // In-shell card 960×640: 320 px list + details column.
            ToolWindowKind::Proxies => (960.0, 620.0),
            // In-shell card 960×680: style list + live preview (both scroll).
            ToolWindowKind::ThemeManager => (960.0, 620.0),
            // In-shell manager constants (PRIVATE_KEYS_MANAGER_*): 960×680;
            // the list / detail columns scroll, so 620 px is enough.
            ToolWindowKind::PrivateKeys => (960.0, 620.0),
            // In-shell card 720×640; the form body scrolls, footer pinned.
            ToolWindowKind::SessionEditor => (760.0, 620.0),
            // In-shell card 760×640; the defaults form scrolls, footer pinned.
            ToolWindowKind::FolderEditor => (780.0, 620.0),
            // Stage E / E6 (task-86): content-fitted compact Auth window —
            // the prompt renders full-bleed here (no scrim/card around it).
            // Fallback only: [`Self::content_size`] picks the per-prompt size.
            ToolWindowKind::Auth => (520.0, 340.0),
            // Subtitle + version + Close button (48 px padding + 2 gaps).
            ToolWindowKind::About => (420.0, 220.0),
            // Subtitle + single-line input + Cancel/Submit row.
            ToolWindowKind::TextPrompt => (420.0, 180.0),
            // Message (up to 3 wrapped lines) + Cancel/Delete row.
            ToolWindowKind::ConfirmPrompt => (440.0, 190.0),
            // Fallback (quit prompt with Host bullets); the per-window close
            // confirmation is much shorter and resolved in `content_size`.
            ToolWindowKind::WindowClose => (520.0, 400.0),
            // Warning line + optional tab list + note + Cancel/Close row.
            ToolWindowKind::CloseTabsConfirm => (480.0, 340.0),
            // Fallback only: [`Self::content_size`] picks conflict / chmod /
            // properties sizes from the visible SFTP sub-dialog. The fallback
            // matches the tallest (conflict) page now that these dialogs carry
            // the shared 22 px page header and 56 px footer.
            ToolWindowKind::SftpDialog => (520.0, 440.0),
            // Compact Quick Commands card window: the dock body (toolbar +
            // inline card + list) fits without the former 760×720 empty area.
            ToolWindowKind::QuickCommands => (480.0, 560.0),
            ToolWindowKind::Shortcuts => (
                super::shortcuts_window::SHORTCUTS_WINDOW_WIDTH,
                super::shortcuts_window::SHORTCUTS_WINDOW_HEIGHT,
            ),
            // New-folder / rename prompt or delete confirmation with a bounded
            // path list (tallest) share this window kind. 380 px keeps the
            // shared 22 px page header, delete warning and 56 px footer visible
            // without scrolling when the path list is at its cap.
            ToolWindowKind::SftpLocalPrompt => (520.0, 380.0),
            // Plugin manager: full plugin list plus panes / settings inside a
            // fixed modal tool window.
            ToolWindowKind::Plugins => (900.0, 620.0),
        }
    }

    /// Minimum native window size (logical pixels). The modeless compact tools
    /// are fixed-size (`is_fixed_size`), so their minimum is the compact window
    /// size itself; modal dialogs keep a separate minimum below their preferred
    /// size.
    #[must_use]
    pub fn min_size(self) -> (f32, f32) {
        if self.is_fixed_size() {
            return self.window_size();
        }
        match self {
            ToolWindowKind::Settings => (720.0, 520.0),
            ToolWindowKind::Logging => (600.0, 420.0),
            ToolWindowKind::KnownHosts => (760.0, 520.0),
            ToolWindowKind::Proxies => (820.0, 520.0),
            ToolWindowKind::ThemeManager => (820.0, 520.0),
            ToolWindowKind::PrivateKeys => (820.0, 520.0),
            ToolWindowKind::SessionEditor => (640.0, 520.0),
            ToolWindowKind::FolderEditor => (660.0, 520.0),
            ToolWindowKind::Auth => (420.0, 240.0),
            ToolWindowKind::About => (380.0, 200.0),
            ToolWindowKind::TextPrompt => (360.0, 160.0),
            ToolWindowKind::ConfirmPrompt => (360.0, 170.0),
            ToolWindowKind::WindowClose => (420.0, 220.0),
            ToolWindowKind::CloseTabsConfirm => (400.0, 280.0),
            ToolWindowKind::SftpDialog => (440.0, 300.0),
            ToolWindowKind::SftpLocalPrompt => (420.0, 300.0),
            ToolWindowKind::Plugins => (760.0, 520.0),
            // Fixed-size modeless kinds return above; listed for exhaustiveness.
            ToolWindowKind::Find
            | ToolWindowKind::SessionsManager
            | ToolWindowKind::QuickCommands
            | ToolWindowKind::Shortcuts => self.window_size(),
        }
    }

    /// Host UI call that opens this tool before its native window is built.
    /// Only Settings needs one: its visibility is Shell-local. Every other kind
    /// is Host-projected, so its window is opened by the binary when the
    /// projection reports the dialog visible — making the call again would
    /// reset the Host draft.
    #[must_use]
    pub fn open_method(self) -> Option<&'static str> {
        match self {
            ToolWindowKind::Settings => Some("open_settings_appearance"),
            _ => None,
        }
    }

    /// Task-86: content-fitted native window size for the surface the
    /// projection currently shows. Auth varies per prompt: the password /
    /// master-unlock prompts are compact, the host-key prompt grows for its
    /// details list and the multi-method prompt keeps the tallest budget (its
    /// body scrolls when short on space). Find varies between the compact form
    /// and the taller across-tabs result list (`terminal_search_across`); all
    /// other kinds use their static `window_size`. The native titlebar is added
    /// on top by the OS; the value is the logical size requested from GPUI
    /// (outer window size incl. frame).
    #[must_use]
    pub fn content_size(self, state: &ShellState) -> (f32, f32) {
        if self == ToolWindowKind::Find {
            return (
                super::find_dialog::FIND_CARD_WIDTH,
                if state.find.across_visible() {
                    super::find_dialog::FIND_WINDOW_HEIGHT_ACROSS
                } else {
                    super::find_dialog::FIND_WINDOW_HEIGHT
                },
            );
        }
        if self == ToolWindowKind::WindowClose {
            // Per-window close confirmation: one sentence + the "Don't ask
            // again" checkbox + Cancel/Close row — compact. The last-window
            // quit prompt carries the Host's consequence bullets + note and
            // keeps the taller budget.
            return if state.flags.close_window_confirm_visible {
                (480.0, 220.0)
            } else {
                self.window_size()
            };
        }
        if self == ToolWindowKind::SftpDialog {
            // One native window serves three Host sub-dialogs; each gets the
            // height its own content needs (all three bodies scroll, footers
            // stay pinned).
            if state.sftp.conflict.visible {
                return (520.0, 440.0);
            }
            if state.sftp.chmod.visible {
                return (480.0, 330.0);
            }
            if state.sftp.properties.visible {
                return (480.0, 340.0);
            }
            return self.window_size();
        }
        if self != ToolWindowKind::Auth {
            return self.window_size();
        }
        let auth = &state.auth;
        let master_kind = auth.master_dialog_kind_text.trim().to_ascii_lowercase();
        if auth.master_dialog_visible {
            match master_kind.as_str() {
                // New + Confirm fields + lead + hint + buttons.
                "set" => return (520.0, 340.0),
                // Current + New + Confirm fields + lead + hint + buttons.
                "change" => return (520.0, 380.0),
                // Current field + warning banner + buttons.
                "remove" => return (500.0, 260.0),
                // Warning banner + buttons only (no fields).
                "reset" => return (500.0, 260.0),
                _ => {}
            }
        }
        if auth.master_unlock_visible {
            // Lead sentence + masked field + optional error banner +
            // Forgot/Quit/Unlock row.
            (500.0, 260.0)
        } else if auth.host_key_prompt_visible {
            // A changed host key adds the MITM warning banner + expected-key
            // rows; the first-trust height clipped the footer buttons
            // (BUG-G-1). First-trust: lead + prompt + 3 detail rows + footer.
            if auth
                .host_key_prompt_mode_text
                .trim()
                .eq_ignore_ascii_case("changed")
            {
                (580.0, 480.0)
            } else {
                (580.0, 400.0)
            }
        } else if auth.password_prompt_visible {
            // Host sentence + password field + hint + Cancel/Connect row.
            (500.0, 260.0)
        } else if auth.auth_prompt_visible {
            // Multi-method prompt: method chooser + the selected method's
            // section (the body scrolls for long keyboard-interactive lists).
            (600.0, 480.0)
        } else {
            (500.0, 260.0)
        }
    }

    /// Whether this kind's surface is visible purely from the Host projection
    /// (and may therefore be auto-opened/auto-closed by the binary). Settings,
    /// Find, Sessions Manager, About and the local prompt kinds are
    /// Shell-local and return `false`.
    #[must_use]
    pub fn projected_visible(self, state: &ShellState) -> bool {
        match self {
            ToolWindowKind::Settings
            | ToolWindowKind::Find
            | ToolWindowKind::SessionsManager
            | ToolWindowKind::Shortcuts
            | ToolWindowKind::Plugins
            | ToolWindowKind::About
            | ToolWindowKind::TextPrompt
            | ToolWindowKind::ConfirmPrompt
            | ToolWindowKind::SftpLocalPrompt => false,
            ToolWindowKind::Logging => state.logging.visible,
            ToolWindowKind::KnownHosts => state.known_hosts.visible,
            ToolWindowKind::Proxies => state.proxies.visible,
            ToolWindowKind::ThemeManager => state.theme_manager.visible,
            ToolWindowKind::PrivateKeys => state.private_keys.private_keys_modal_visible,
            ToolWindowKind::SessionEditor => state.editor.visible,
            ToolWindowKind::FolderEditor => state.folder_editor.visible,
            ToolWindowKind::Auth => state.auth.any_visible(),
            // Host-pending per-window close confirmation; the Shell-local
            // last-window quit prompt of the same tool kind is opened by the
            // binary's pump instead (see `local_prompt_tool_kinds`).
            ToolWindowKind::WindowClose => state.flags.close_window_confirm_visible,
            ToolWindowKind::CloseTabsConfirm => state.close_tabs_confirm.visible,
            ToolWindowKind::SftpDialog => state.sftp.subdialog_visible(),
            ToolWindowKind::QuickCommands => state.quick_commands.modal_visible(),
        }
    }

    /// The Host UI call that discards/reverts this tool's local state when its
    /// window closes (Esc/Close in the view, or the native X). `None` for the
    /// Shell-local tools (Find / Sessions Manager have no Host close call) and
    /// for Auth, whose cancel method depends on the active prompt (use
    /// [`Self::x_close_method`] / [`auth_cancel_method`]).
    #[must_use]
    pub fn close_method(self) -> Option<&'static str> {
        match self {
            ToolWindowKind::Settings => Some("close_settings_appearance"),
            ToolWindowKind::Logging => Some("close_logging_dialog"),
            ToolWindowKind::Find
            | ToolWindowKind::SessionsManager
            | ToolWindowKind::Shortcuts
            | ToolWindowKind::Plugins
            | ToolWindowKind::Auth
            | ToolWindowKind::About
            | ToolWindowKind::TextPrompt
            | ToolWindowKind::ConfirmPrompt
            | ToolWindowKind::WindowClose
            | ToolWindowKind::CloseTabsConfirm
            | ToolWindowKind::SftpDialog
            | ToolWindowKind::QuickCommands
            | ToolWindowKind::SftpLocalPrompt => None,
            ToolWindowKind::KnownHosts => Some("close_host_keys_manager"),
            ToolWindowKind::Proxies => Some("close_proxies_manager"),
            ToolWindowKind::ThemeManager => Some("close_theme_manager"),
            ToolWindowKind::PrivateKeys => Some("close_private_keys_manager"),
            // Mirrors Esc in the editor: the Host decides whether the dirty
            // discard sub-dialog appears before the editor is actually closed.
            ToolWindowKind::SessionEditor => Some("request_close_session_editor_modal"),
            ToolWindowKind::FolderEditor => Some("close_folder_editor"),
        }
    }

    /// Host call for the native OS X button. Identical to [`Self::close_method`]
    /// except for Auth, where the currently projected prompt decides whether
    /// `cancel_password_prompt`, `cancel_host_key_prompt`,
    /// `dismiss_master_password_unlock`, `cancel_auth_prompt` or
    /// `close_master_password_dialog` is sent.
    #[must_use]
    pub fn x_close_method(self, state: &ShellState) -> Option<&'static str> {
        match self {
            ToolWindowKind::Auth => auth_cancel_method(state),
            // The native X on the close-tabs confirmation cancels it, exactly
            // like Esc / Cancel (`cancel_close_tabs`); the Host then drops the
            // projected pending flag and the binary removes the window.
            ToolWindowKind::CloseTabsConfirm => Some("cancel_close_tabs"),
            // SFTP sub-dialogs: cancel the sub-dialog that is currently shown.
            ToolWindowKind::SftpDialog => sftp_dialog_cancel_method(state),
            // Quick Commands modal cards: cancel the card that is currently
            // shown (same priority as `handle_quick_commands_key`).
            ToolWindowKind::QuickCommands => quick_commands_cancel_method(state),
            // The window-close confirmation's native X is handled by the
            // binary (it needs the owning main window id for the Host
            // `cancel_close_window` command / the local quit guard).
            ToolWindowKind::WindowClose => None,
            other => other.close_method(),
        }
    }

    /// Whether a close request tears the native window down immediately. The
    /// Shell-local tools need no Host round trip, and Settings' close call is
    /// immediate. Host-driven dialogs wait for the authoritative projection to
    /// drop their visible flag, which preserves pending guards / save outcomes
    /// / the Session Editor dirty-discard sub-dialog.
    #[must_use]
    pub fn closes_immediately(self) -> bool {
        matches!(
            self,
            ToolWindowKind::Settings
                | ToolWindowKind::Find
                | ToolWindowKind::SessionsManager
                | ToolWindowKind::Shortcuts
                | ToolWindowKind::Plugins
                | ToolWindowKind::About
                | ToolWindowKind::TextPrompt
                | ToolWindowKind::ConfirmPrompt
                | ToolWindowKind::SftpLocalPrompt
        )
    }

    /// Whether closing the native X / Close button may wait for the projection.
    #[must_use]
    pub fn waits_for_projection_on_close(self) -> bool {
        !self.closes_immediately()
    }

    /// Window options: native titlebar only (D47); no custom decoration.
    #[must_use]
    pub fn native_titlebar(self) -> gpui::TitlebarOptions {
        gpui::TitlebarOptions {
            title: Some(self.localized_title().into()),
            ..Default::default()
        }
    }

    /// Stage E / E6 (task-86): whether this native window is a **modal dialog**
    /// that blocks its owning main window while open.
    ///
    /// Classification follows the legacy Slint `dialog_windows.rs`:
    /// * modeless — **Find**, **Sessions Manager** (`sync_find` /
    ///   `sync_session_manager` never call `apply_modal!`) and the
    ///   **Quick Commands** dock-derived editor/confirm/picker (in Slint those
    ///   were inline dock cards, so the main dock/terminal stays usable).
    /// * modal — every `apply_modal!` aux dialog: Auth prompts, Settings,
    ///   Logging, Known Hosts, Proxies, Terminal Styles, Private Keys, Session
    ///   / Folder Editors, About, local text/confirm prompts, close-tabs and
    ///   window-close confirmations, SFTP Host dialogs and SFTP local prompts.
    #[must_use]
    pub fn is_modal(self) -> bool {
        !matches!(
            self,
            ToolWindowKind::Find
                | ToolWindowKind::SessionsManager
                | ToolWindowKind::QuickCommands
                | ToolWindowKind::Shortcuts
        )
    }

    /// Whether this native window is locked to its compact content size: no
    /// resize frame and no minimize / maximize buttons.
    ///
    /// The modeless tools (Find / Sessions Manager / Quick Commands) keep
    /// `WindowKind::Normal` so the owning main window stays usable, but their
    /// frame is fixed like a modal dialog — only the native titlebar with its
    /// close button remains. Modal dialogs are fixed through [`Self::is_modal`]
    /// (see `main.rs::open_tool_window`).
    #[must_use]
    pub fn is_fixed_size(self) -> bool {
        !self.is_modal()
    }

    /// Whether this tool's dialog is still open in tool mode (the binary
    /// removes the native window once it returns `false`).
    #[must_use]
    pub fn should_close(self, view: &ShellView) -> bool {
        match self {
            ToolWindowKind::Settings => !view.settings_dialog.open,
            ToolWindowKind::Logging => !view.state().logging.visible,
            ToolWindowKind::Find => !view.find_dialog_visible(),
            ToolWindowKind::SessionsManager => !view.sessions_manager_visible(),
            ToolWindowKind::KnownHosts => !view.known_hosts_visible(),
            ToolWindowKind::Proxies => !view.proxies_visible(),
            ToolWindowKind::ThemeManager => !view.theme_manager_visible(),
            ToolWindowKind::PrivateKeys => !view.private_keys_visible(),
            ToolWindowKind::SessionEditor => !view.session_editor_visible(),
            ToolWindowKind::FolderEditor => !view.folder_editor_visible(),
            ToolWindowKind::Auth => !view.auth_dialogs_visible(),
            ToolWindowKind::About => !view.about_dialog_open(),
            ToolWindowKind::TextPrompt => !view.text_prompt_open(),
            ToolWindowKind::ConfirmPrompt => !view.confirm_prompt_open(),
            ToolWindowKind::WindowClose => !view.window_close_prompt_open(),
            ToolWindowKind::CloseTabsConfirm => !view.close_tabs_confirm_active(),
            ToolWindowKind::SftpDialog => !view.sftp_dialog_active(),
            ToolWindowKind::QuickCommands => !view.quick_commands_modal_active(),
            ToolWindowKind::Shortcuts => !view.shortcuts_dialog_visible(),
            ToolWindowKind::SftpLocalPrompt => !view.sftp_local_prompt_open(),
            ToolWindowKind::Plugins => !view.plugin_ui.open,
        }
    }
}

/// Host cancel method for the SFTP sub-dialog the projection currently shows.
/// Priority mirrors `handle_sftp_subdialog_key` / `sftp_subdialog_overlay`:
/// conflict > chmod > remote properties. `None` when none is visible.
#[must_use]
pub fn sftp_dialog_cancel_method(state: &ShellState) -> Option<&'static str> {
    if state.sftp.conflict.visible {
        Some("cancel_sftp_conflict")
    } else if state.sftp.chmod.visible {
        Some("cancel_sftp_chmod_dialog")
    } else if state.sftp.properties.visible {
        Some("close_sftp_properties")
    } else {
        None
    }
}

/// Host cancel method for the Quick Commands modal card the projection
/// currently shows. Priority mirrors `handle_quick_commands_key`:
/// command delete confirm > group delete confirm > move picker > group editor
/// > command editor. `None` when no Quick Commands dialog is visible.
#[must_use]
pub fn quick_commands_cancel_method(state: &ShellState) -> Option<&'static str> {
    let qc = &state.quick_commands;
    if qc.delete_visible && !qc.editor_visible {
        Some("quick_command_cancel_delete")
    } else if qc.group_delete_visible && !qc.editor_visible {
        Some("quick_command_group_cancel_delete")
    } else if qc.move_visible && !qc.editor_visible && !qc.group_editor_visible {
        Some("quick_command_move_cancel")
    } else if qc.group_editor_visible && !qc.editor_visible {
        Some("quick_command_group_editor_cancel")
    } else if qc.editor_visible {
        Some("quick_command_editor_cancel")
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Stage E / E5: DPI-aware / multi-monitor tool-window placement
// ---------------------------------------------------------------------------

/// Logical-pixel screen rectangle used by the placement math below. All GPUI
/// window bounds, display bounds and `visible_bounds()` values are already in
/// per-window logical pixels, so "mixed DPI" means the logical work area of a
/// 150 % monitor is smaller than its physical pixel count (e.g. 1920x1080 at
/// 150 % is a 1280x720 logical display); clamping the preferred logical size to
/// the logical visible rectangle therefore keeps the window fully on-screen at
/// any scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl PlacementRect {
    /// Construct a logical-pixel rectangle.
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Center point of the rectangle.
    #[must_use]
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Whether a logical point lies inside the rectangle (inclusive edges).
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

/// Place a tool window of preferred logical size `desired` (minimum `min`) on
/// the logical visible work area `visible`, anchored at `anchor_center` (the
/// owning main window's center) when given.
///
/// * The size is clamped to the display's logical visible work area minus
///   `margin` on every edge, so a window never overflows a monitor — including
///   small / high-DPI monitors where the preferred size in logical pixels is
///   larger than the work area. The minimum size is itself clamped to the
///   available area (a window may never be forced off-screen).
/// * The window is centered on the anchor (so it opens on the monitor the user
///   is actually working on, not always the primary one) and its origin is
///   clamped inside the visible rectangle.
/// * With no anchor it is centered on the visible work area.
#[must_use]
pub fn place_window_rect(
    desired: (f32, f32),
    min: (f32, f32),
    visible: PlacementRect,
    anchor_center: Option<(f32, f32)>,
    margin: f32,
) -> PlacementRect {
    let margin_x = margin.max(0.0).min(visible.width / 2.0);
    let margin_y = margin.max(0.0).min(visible.height / 2.0);
    let avail_w = (visible.width - 2.0 * margin_x).max(1.0);
    let avail_h = (visible.height - 2.0 * margin_y).max(1.0);
    // Effective minimum = the kind's minimum, but never larger than what the
    // display can actually show. Then bump the preferred size up to that
    // minimum and clamp everything to the available area.
    let eff_min_w = min.0.max(1.0).min(avail_w);
    let eff_min_h = min.1.max(1.0).min(avail_h);
    let width = desired.0.max(eff_min_w).min(avail_w);
    let height = desired.1.max(eff_min_h).min(avail_h);
    let (anchor_x, anchor_y) = anchor_center.unwrap_or_else(|| visible.center());
    let anchor_x = anchor_x.clamp(visible.x, visible.x + visible.width);
    let anchor_y = anchor_y.clamp(visible.y, visible.y + visible.height);
    // Keep the same edge margin on every side: the window size was clamped to
    // the work area minus `margin`, so an origin range of at least zero width
    // always exists between `visible + margin` and `visible + size - margin - size`.
    let min_x = visible.x + margin_x;
    let max_x = (visible.x + visible.width - margin_x - width).max(min_x);
    let min_y = visible.y + margin_y;
    let max_y = (visible.y + visible.height - margin_y - height).max(min_y);
    let x = (anchor_x - width / 2.0).clamp(min_x, max_x);
    let y = (anchor_y - height / 2.0).clamp(min_y, max_y);
    PlacementRect::new(x, y, width, height)
}

/// Logical placement for a tool window of `kind`: clamps the preferred size to
/// the given display's visible work area and anchors it at the owner center.
#[must_use]
pub fn place_tool_window(
    kind: ToolWindowKind,
    visible: PlacementRect,
    anchor_center: Option<(f32, f32)>,
    margin: f32,
) -> PlacementRect {
    place_window_rect(
        kind.window_size(),
        kind.min_size(),
        visible,
        anchor_center,
        margin,
    )
}

/// Tool-window margin kept free on every edge of the visible work area (logical
/// pixels).
pub const TOOL_WINDOW_MARGIN: f32 = 24.0;

/// Logical-pixel slack tolerated when comparing a tool window's real client
/// size with its content-fitted size (rounding / non-client measurement).
pub const TOOL_WINDOW_SIZE_TOLERANCE: f32 = 8.0;

/// Whether a tool window's actual client size must be pulled back to its
/// content-fitted `desired` size.
///
/// * `maximized` (zoomed) tool windows are always corrected — dialogs are
///   fixed-size and must never cover the screen.
/// * A window **larger** than `desired` by more than `tolerance` in either
///   dimension is corrected: this is what a cross-DPI first show
///   (`WM_DPICHANGED` adopting the system-suggested rect, which scales an
///   already target-sized window by `newDpi / oldDpi`) or a stray zoom looks
///   like.
/// * A window **smaller** than `desired` is left alone: that is the
///   deliberate clamp to a small / high-DPI work area done by
///   [`place_window_rect`], and resizing up would overflow the monitor.
#[must_use]
pub fn tool_window_size_needs_correction(
    actual: (f32, f32),
    desired: (f32, f32),
    maximized: bool,
    tolerance: f32,
) -> bool {
    if maximized {
        return true;
    }
    if !(actual.0.is_finite() && actual.1.is_finite()) {
        return false;
    }
    let tolerance = tolerance.max(0.0);
    actual.0 > desired.0 + tolerance || actual.1 > desired.1 + tolerance
}

/// Host cancel/close method for the auth prompt the projection currently
/// shows. Mirrors the priority of the view's `active_auth_modal`:
/// master-password sub-dialog (recognized kinds only) > master unlock > host
/// key > password prompt > multi-method auth prompt. `None` when nothing is
/// visible (or the master dialog carries an unrecognized kind).
#[must_use]
pub fn auth_cancel_method(state: &ShellState) -> Option<&'static str> {
    let auth = &state.auth;
    let master_kind = auth.master_dialog_kind_text.trim().to_ascii_lowercase();
    if auth.master_dialog_visible
        && matches!(master_kind.as_str(), "set" | "change" | "remove" | "reset")
    {
        return Some("close_master_password_dialog");
    }
    if auth.master_unlock_visible {
        return Some("dismiss_master_password_unlock");
    }
    if auth.host_key_prompt_visible {
        return Some("cancel_host_key_prompt");
    }
    if auth.password_prompt_visible {
        return Some("cancel_password_prompt");
    }
    if auth.auth_prompt_visible {
        return Some("cancel_auth_prompt");
    }
    None
}

/// View-local (non-projection) modal/prompt flags for the Ctrl+Q guard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LocalPromptFlags {
    pub quit_prompt: bool,
    pub panel_gesture: bool,
    pub settings_open: bool,
    pub find_open: bool,
    pub sessions_manager_open: bool,
    pub text_prompt: bool,
    pub confirm_prompt: bool,
    pub about: bool,
    pub popup: bool,
}

/// Pure Ctrl+Q guard predicate.
///
/// GPUI dispatches key bindings **before** `on_key_down` listeners, so the
/// modal branches' `cx.stop_propagation()` is too late for the app-level
/// `ctrl-q` -> `Quit` binding. The binary installs a per-window
/// `intercept_keystrokes` guard that swallows plain Ctrl+Q when the window's
/// view reports `ctrl_q_blocked()`; this predicate is the testable core.
///
/// It mirrors the `on_key_down` precedence: a modal/prompt owns the keyboard
/// in the window that presents it. A main window does **not** count a Host
/// modal that is currently hosted in its own native tool window
/// (`native_tool_windows`), so Ctrl+Q in the main window stays normal while a
/// tool window is open; focus inside a tool window (which is itself a dialog
/// surface, `tool_kind.is_some()`) swallows it. Quick Connect and the
/// SFTP/Transfers dock keyboard ownership are deliberately absent: they let
/// Ctrl+Q fall through to the Quit binding.
#[must_use]
pub(crate) fn modal_blocks_ctrl_q(
    state: &ShellState,
    tool_kind: Option<ToolWindowKind>,
    native_tool_windows: &BTreeSet<ToolWindowKind>,
    local: &LocalPromptFlags,
) -> bool {
    if tool_kind.is_some() {
        // The whole native tool window is a dialog surface; Ctrl+Q never quits
        // the app from inside one (Esc / Close / the native X close it).
        return true;
    }
    let owns = |kind: ToolWindowKind| !native_tool_windows.contains(&kind);
    (owns(ToolWindowKind::WindowClose) && local.quit_prompt)
        || (owns(ToolWindowKind::WindowClose) && state.flags.close_window_confirm_visible)
        || local.panel_gesture
        || (owns(ToolWindowKind::Settings) && local.settings_open)
        || (owns(ToolWindowKind::Logging) && state.logging.visible)
        || (owns(ToolWindowKind::Find) && local.find_open)
        || (owns(ToolWindowKind::SessionsManager) && local.sessions_manager_open)
        || (owns(ToolWindowKind::KnownHosts) && state.known_hosts.visible)
        || (owns(ToolWindowKind::Proxies) && state.proxies.visible)
        || (owns(ToolWindowKind::ThemeManager) && state.theme_manager.visible)
        || (owns(ToolWindowKind::PrivateKeys) && state.private_keys.private_keys_modal_visible)
        || (owns(ToolWindowKind::SessionEditor) && state.editor.visible)
        || (owns(ToolWindowKind::FolderEditor) && state.folder_editor.visible)
        || (owns(ToolWindowKind::Auth) && state.auth.any_visible())
        || (owns(ToolWindowKind::SftpDialog) && state.sftp.subdialog_visible())
        || (owns(ToolWindowKind::CloseTabsConfirm) && state.close_tabs_confirm.visible)
        || (owns(ToolWindowKind::TextPrompt) && local.text_prompt)
        || (owns(ToolWindowKind::ConfirmPrompt) && local.confirm_prompt)
        || (owns(ToolWindowKind::About) && local.about)
        || (owns(ToolWindowKind::QuickCommands) && state.quick_commands.modal_visible())
        // Still in-shell modal surfaces (not converted to tool windows):
        || local.popup
}

impl ShellView {
    /// Build the root view of an independent native tool window: a normal
    /// `ShellView` in tool mode seeded with the latest Host-projected state.
    pub fn with_tool(cx: &mut Context<Self>, kind: ToolWindowKind, state: ShellState) -> Self {
        let mut this = ShellView::with_state(cx, state);
        this.tool_kind = Some(kind);
        match kind {
            ToolWindowKind::Settings => {
                // The overlay is the whole content of this window; opening the
                // native window opens the dialog in its normal in-shell state.
                this.settings_dialog.open = true;
            }
            ToolWindowKind::Find => {
                this.find_dialog.open_seeded(&this.state.find);
                this.ime.set_accepts_text(false);
            }
            ToolWindowKind::SessionsManager => {
                let host_query = this.state.flags.session_search_text.clone();
                let tree = this.state.session_tree.clone();
                this.sessions_manager.open_seeded(&host_query, &tree);
                this.ime.set_accepts_text(false);
            }
            ToolWindowKind::Shortcuts => {
                this.shortcuts_dialog.open();
                this.ime.set_accepts_text(false);
            }
            ToolWindowKind::Plugins => {
                this.plugin_ui.open = true;
                this.ime.set_accepts_text(false);
            }
            // Host-driven tools are already "open" in the projection seed;
            // `build_tool_window` runs `set_state` once the entity exists so
            // their local buffers sync exactly like the in-shell first frame.
            ToolWindowKind::Logging
            | ToolWindowKind::KnownHosts
            | ToolWindowKind::Proxies
            | ToolWindowKind::ThemeManager
            | ToolWindowKind::PrivateKeys
            | ToolWindowKind::SessionEditor
            | ToolWindowKind::FolderEditor
            | ToolWindowKind::Auth
            | ToolWindowKind::CloseTabsConfirm
            | ToolWindowKind::SftpDialog
            | ToolWindowKind::QuickCommands => {}
            // Shell-local prompt cards: seeded from the owning main window's
            // local state by `adopt_local_prompt_from` right after the entity
            // is built (the main window is the single owner of the draft and
            // submit intent, so a projection refresh can never clear it).
            ToolWindowKind::About => {
                this.about_visible = true;
            }
            ToolWindowKind::TextPrompt
            | ToolWindowKind::ConfirmPrompt
            | ToolWindowKind::WindowClose
            | ToolWindowKind::SftpLocalPrompt => {}
        }
        this
    }

    /// `Some(kind)` when this entity renders an independent tool window.
    #[must_use]
    pub fn tool_kind(&self) -> Option<ToolWindowKind> {
        self.tool_kind
    }

    /// Whether the tool surface has finished and the binary should remove its
    /// native OS window (e.g. Settings closed itself after a saved Save, or
    /// the Host projection dropped a dialog's visible flag).
    #[must_use]
    pub fn tool_should_close(&self) -> bool {
        self.tool_kind.is_some_and(|kind| kind.should_close(self))
    }

    /// Replace the set of tool kinds currently hosted in independent native
    /// windows (pushed by the binary's pump). A main window uses it to suppress
    /// the in-shell overlay/key path of a hosted tool; a tool window ignores it
    /// for its own surface. Notifies only on a real change.
    pub(crate) fn set_native_tool_windows(
        &mut self,
        kinds: BTreeSet<ToolWindowKind>,
        cx: &mut Context<Self>,
    ) {
        if self.native_tool_windows != kinds {
            self.native_tool_windows = kinds;
            cx.notify();
        }
    }

    /// Does this view own the in-window surface for `kind`? A tool window owns
    /// only its own kind; a main window owns every kind that is not currently
    /// hosted in an independent native tool window.
    #[must_use]
    pub(crate) fn owns_tool_overlay(&self, kind: ToolWindowKind) -> bool {
        match self.tool_kind {
            Some(own) => own == kind,
            None => !self.native_tool_windows.contains(&kind),
        }
    }

    /// Whether this view is currently presenting `kind`'s overlay in its own
    /// window: ownership + the raw (Shell-local or Host-projected) visibility.
    /// This is the single gate the shell's render, key routing and text-input
    /// ownership use instead of raw `*_visible()` so a native-hosted overlay is
    /// never duplicated or keyed in the main window.
    #[must_use]
    pub(crate) fn surface_active(&self, kind: ToolWindowKind) -> bool {
        if !self.owns_tool_overlay(kind) {
            return false;
        }
        match kind {
            ToolWindowKind::Settings => self.settings_dialog.open,
            ToolWindowKind::Logging => self.logging_dialog_visible(),
            ToolWindowKind::Find => self.find_dialog_visible(),
            ToolWindowKind::SessionsManager => self.sessions_manager_visible(),
            ToolWindowKind::KnownHosts => self.known_hosts_visible(),
            ToolWindowKind::Proxies => self.proxies_visible(),
            ToolWindowKind::ThemeManager => self.theme_manager_visible(),
            ToolWindowKind::PrivateKeys => self.private_keys_visible(),
            ToolWindowKind::SessionEditor => self.session_editor_visible(),
            ToolWindowKind::FolderEditor => self.folder_editor_visible(),
            ToolWindowKind::Auth => self.auth_dialogs_visible(),
            ToolWindowKind::About => self.about_active(),
            ToolWindowKind::TextPrompt => self.text_prompt_active(),
            ToolWindowKind::ConfirmPrompt => self.confirm_prompt_active(),
            ToolWindowKind::WindowClose => self.window_close_prompt_visible(),
            ToolWindowKind::CloseTabsConfirm => self.close_tabs_confirm_active(),
            ToolWindowKind::SftpDialog => self.sftp_dialog_active(),
            ToolWindowKind::QuickCommands => self.quick_commands_modal_active(),
            ToolWindowKind::Shortcuts => self.shortcuts_dialog_visible(),
            ToolWindowKind::SftpLocalPrompt => self.sftp_local_prompt_active(),
            ToolWindowKind::Plugins => self.plugin_ui.open,
        }
    }

    /// Tool-mode render: `root` is the full-size native-window surface built by
    /// `ShellView::render`; this appends the one tool overlay it hosts.
    pub(crate) fn render_tool(
        &mut self,
        root: Stateful<Div>,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(kind) = self.tool_kind else {
            return root;
        };
        // Stage E / E5 (tool-window IME): register this view as the OS window's
        // platform text-input handler for the upcoming frame. `Window::handle_input`
        // is only valid in the paint phase, so it is installed from a full-size
        // canvas paint callback (the same pattern the main window's terminal
        // canvas uses). Committed text (WM_CHAR / WM_IME_CHAR / IME
        // GCS_RESULTSTR / platform paste) then reaches
        // `ShellView::replace_text_in_range`, which routes it to the active
        // tool's own text handler instead of dropping it.
        let entity_for_input = cx.entity();
        let focus_for_input = self.focus_handle(cx);
        let root = root.child(
            gpui::canvas(
                |_bounds, _window, _cx| {},
                move |bounds, _size, window, cx| {
                    window.handle_input(
                        &focus_for_input,
                        gpui::ElementInputHandler::new(bounds, entity_for_input.clone()),
                        cx,
                    );
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        // Stage F / task-4: inline IME preedit for this tool window's focused
        // text field. The paint scope routes the shared `line_with_caret`
        // helper through the preedit-aware renderer while the overlay is
        // built; the field buffer / Host-projected value stay untouched. The
        // caret probe records the focused caret's bounds for the candidate
        // window and is reset each frame so it never points at an old field.
        *self.ime_caret_probe.borrow_mut() = None;
        let tool_preedit = if self.tool_owns_text_input(window) {
            self.ime_preedit.clone()
        } else {
            super::ime_preedit::ImePreedit::new()
        };
        let paint_scope =
            super::ime_preedit::paint_scope(tool_preedit, self.ime_caret_probe.clone());
        let overlay_viewport = window.viewport_size();
        let overlay = match kind {
            ToolWindowKind::Settings => self.settings_dialog_overlay(
                theme,
                (
                    overlay_viewport.width.as_f32(),
                    overlay_viewport.height.as_f32(),
                ),
                cx,
            ),
            ToolWindowKind::Logging => self.logging_dialog_overlay(theme, cx),
            ToolWindowKind::Find => self.find_dialog_overlay(theme, cx),
            ToolWindowKind::SessionsManager => self.sessions_manager_overlay(theme, cx),
            ToolWindowKind::KnownHosts => self.known_hosts_overlay(theme, cx),
            ToolWindowKind::Proxies => self.proxies_overlay(theme, cx),
            ToolWindowKind::ThemeManager => self.theme_manager_overlay(theme, cx),
            ToolWindowKind::PrivateKeys => self.private_keys_overlay(theme, cx),
            ToolWindowKind::SessionEditor => self.session_editor_overlay(theme, cx),
            ToolWindowKind::FolderEditor => self.folder_editor_overlay(theme, cx),
            ToolWindowKind::Auth => self.auth_dialog_overlay(theme, cx),
            ToolWindowKind::About => Some(Self::about_overlay(theme, &self.state, cx, true)),
            ToolWindowKind::TextPrompt => self.text_prompt_overlay(theme, cx),
            ToolWindowKind::ConfirmPrompt => self.confirm_prompt_overlay(theme, cx),
            ToolWindowKind::WindowClose => self.window_close_confirm_overlay(theme, cx),
            ToolWindowKind::CloseTabsConfirm => Some(Self::close_tabs_confirm_overlay(
                theme,
                &self.state,
                cx,
                true,
                self.close_tabs_focus,
            )),
            ToolWindowKind::SftpDialog => self.sftp_subdialog_overlay(theme, cx),
            ToolWindowKind::QuickCommands => Some(
                div()
                    .id("quick-commands-tool-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .p_3()
                    .child(self.quick_commands_body(theme, None, cx)),
            ),
            ToolWindowKind::Shortcuts => self.shortcuts_dialog_overlay(theme, cx),
            ToolWindowKind::SftpLocalPrompt => self.sftp_subdialog_overlay(theme, cx),
            ToolWindowKind::Plugins => self.plugin_manager_overlay(theme, cx),
        };
        // The overlay element tree is fully built by now; the scope is only
        // needed while dialogs call `line_with_caret`.
        drop(paint_scope);
        if let Some(overlay) = overlay {
            if kind == ToolWindowKind::Settings {
                // Settings keeps its own inner card enter animation (motion-21:
                // settings_dialog.rs wraps the card with the shared helper);
                // wrapping the whole Settings surface again would double-animate.
                root.child(overlay)
            } else {
                // Stage E / E6 (task-86): every other native tool window opens
                // with the shared 160 ms ease-out fade + 8 px rise; with the
                // Host `reduce_motion` preference the element is returned
                // untouched (no animation frames at all).
                let reduce_motion = self.state.settings.reduce_motion;
                root.child(super::motion::enter(
                    overlay,
                    ("tool-window-open", kind as usize as u64),
                    reduce_motion,
                    super::motion::EnterKind::Dialog,
                ))
            }
        } else {
            // Just closed (Save succeeded / close dispatched / local flag
            // cleared): keep a neutral surface until the binary removes the
            // native window on the next projection or pump tick.
            root.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(i18n::t(kind.title())),
            )
        }
    }

    // ---- Stage E / E5: ownership-aware gates for the converted prompts ----
    //
    // Each prompt keeps its existing local/projection state in the view, but
    // only the window that currently owns its surface paints it and routes keys
    // to it. A main window treats a prompt hosted in its own native window as
    // not owned (so the main shell stays usable and the prompt never appears
    // twice); the tool window owns only its own kind.

    /// Help > About card owned by this view.
    #[must_use]
    pub(crate) fn about_active(&self) -> bool {
        self.about_visible && self.owns_tool_overlay(ToolWindowKind::About)
    }

    /// Local new-folder / rename text prompt owned by this view.
    #[must_use]
    pub(crate) fn text_prompt_active(&self) -> bool {
        self.text_prompt.is_some() && self.owns_tool_overlay(ToolWindowKind::TextPrompt)
    }

    /// Local delete-folder / delete-session confirmation owned by this view.
    #[must_use]
    pub(crate) fn confirm_prompt_active(&self) -> bool {
        self.confirm_prompt.is_some() && self.owns_tool_overlay(ToolWindowKind::ConfirmPrompt)
    }

    /// Close-tabs confirmation owned by this view.
    #[must_use]
    pub(crate) fn close_tabs_confirm_active(&self) -> bool {
        self.state.close_tabs_confirm.visible
            && self.owns_tool_overlay(ToolWindowKind::CloseTabsConfirm)
    }

    /// Per-window close / last-window quit confirmation owned by this view.
    #[must_use]
    pub(crate) fn window_close_prompt_visible(&self) -> bool {
        (self.window_close_quit_prompt.is_some() || self.state.flags.close_window_confirm_visible)
            && self.owns_tool_overlay(ToolWindowKind::WindowClose)
    }

    /// SFTP conflict / chmod / properties sub-dialog owned by this view.
    #[must_use]
    pub(crate) fn sftp_dialog_active(&self) -> bool {
        self.state.sftp.subdialog_visible() && self.owns_tool_overlay(ToolWindowKind::SftpDialog)
    }

    /// Quick Commands modal cards (command editor / deletes / group editor /
    /// move picker) owned by this view.
    #[must_use]
    pub(crate) fn quick_commands_modal_active(&self) -> bool {
        self.state.quick_commands.modal_visible()
            && self.owns_tool_overlay(ToolWindowKind::QuickCommands)
    }

    /// SFTP view-local new-folder / rename / delete prompt owned by this view.
    #[must_use]
    pub(crate) fn sftp_local_prompt_active(&self) -> bool {
        self.sftp_panel.local_dialog_visible()
            && self.owns_tool_overlay(ToolWindowKind::SftpLocalPrompt)
    }

    /// Raw SFTP view-local prompt visibility for `should_close` / pump.
    #[must_use]
    pub(crate) fn sftp_local_prompt_open(&self) -> bool {
        self.sftp_panel.local_dialog_visible()
    }

    /// Whether this view should route keydowns / paint *some* SFTP sub-dialog.
    /// The Host-projected conflict/chmod/properties dialogs are owned through
    /// [`ToolWindowKind::SftpDialog`]; the view-local new-folder / rename /
    /// delete prompts through [`ToolWindowKind::SftpLocalPrompt`] (seeded from
    /// the main view's `sftp_panel.local_dialog`).
    #[must_use]
    pub(crate) fn sftp_keyboard_active(&self) -> bool {
        match self.tool_kind {
            Some(own) => {
                (own == ToolWindowKind::SftpDialog && self.state.sftp.subdialog_visible())
                    || (own == ToolWindowKind::SftpLocalPrompt
                        && self.sftp_panel.local_dialog_visible())
            }
            None => self.sftp_dialog_active() || self.sftp_local_prompt_active(),
        }
    }

    /// Raw (ownership-independent) visibility accessors used by the binary's
    /// tool-window lifecycle (`ToolWindowKind::should_close`) and by the pump
    /// that opens native windows for Shell-local prompts.
    #[must_use]
    pub(crate) fn about_dialog_open(&self) -> bool {
        self.about_visible
    }

    /// Raw local text prompt visibility.
    #[must_use]
    pub(crate) fn text_prompt_open(&self) -> bool {
        self.text_prompt.is_some()
    }

    /// Raw local destructive confirmation visibility.
    #[must_use]
    pub(crate) fn confirm_prompt_open(&self) -> bool {
        self.confirm_prompt.is_some()
    }

    /// Raw window-close / quit prompt visibility (Host pending flag or the
    /// Shell-local quit prompt).
    #[must_use]
    pub(crate) fn window_close_prompt_open(&self) -> bool {
        self.window_close_quit_prompt.is_some() || self.state.flags.close_window_confirm_visible
    }

    /// Shell-local prompt kinds a main view currently wants hosted in their own
    /// native window. Used by the binary's pump (`ensure_local_prompt_tool_windows`);
    /// the Host-projected WindowClose prompt is opened from the projection path.
    #[must_use]
    pub(crate) fn local_prompt_tool_kinds(&self) -> Vec<ToolWindowKind> {
        let mut kinds = Vec::new();
        if self.about_visible {
            kinds.push(ToolWindowKind::About);
        }
        if self.text_prompt.is_some() {
            kinds.push(ToolWindowKind::TextPrompt);
        }
        if self.confirm_prompt.is_some() {
            kinds.push(ToolWindowKind::ConfirmPrompt);
        }
        if self.window_close_quit_prompt.is_some() && !self.state.flags.close_window_confirm_visible
        {
            kinds.push(ToolWindowKind::WindowClose);
        }
        if self.sftp_panel.local_dialog_visible() {
            kinds.push(ToolWindowKind::SftpLocalPrompt);
        }
        kinds
    }

    /// Snapshot the Shell-local prompt state of this (owning main) view for a
    /// freshly opened native prompt window. Reflection of pure local fields;
    /// never used to overwrite a live main view's prompts after seeding.
    #[must_use]
    pub(crate) fn local_prompt_seed(&self) -> LocalPromptSeed {
        LocalPromptSeed {
            about_visible: self.about_visible,
            text_prompt: self.text_prompt.clone(),
            confirm_prompt: self.confirm_prompt.clone(),
            window_close_quit_prompt: self.window_close_quit_prompt,
            window_close_dont_ask: self.window_close_dont_ask,
            sftp_local_dialog: Some(self.sftp_panel.local_dialog.clone()),
        }
    }

    /// Apply the owning main view's Shell-local prompt snapshot to a freshly
    /// built native prompt window. Only the local draft/prompt fields are
    /// copied; the Host projection state was already seeded from the owner.
    pub(crate) fn apply_local_prompt_seed(&mut self, seed: LocalPromptSeed) {
        self.about_visible = seed.about_visible;
        self.text_prompt = seed.text_prompt;
        self.confirm_prompt = seed.confirm_prompt;
        self.window_close_quit_prompt = seed.window_close_quit_prompt;
        self.window_close_dont_ask = seed.window_close_dont_ask;
        self.sftp_panel.local_dialog = seed
            .sftp_local_dialog
            .unwrap_or(super::sftp_panel::SftpLocalDialog::None);
    }

    /// Clear the originating main view's Shell-local prompt once its native
    /// prompt window has finished (submitted, cancelled, Esc or native X), so
    /// the main window neither re-opens the window nor keeps a stale overlay.
    pub(crate) fn clear_local_prompt_for(&mut self, kind: ToolWindowKind, cx: &mut Context<Self>) {
        match kind {
            ToolWindowKind::About => self.about_visible = false,
            ToolWindowKind::TextPrompt => self.text_prompt = None,
            ToolWindowKind::ConfirmPrompt => self.confirm_prompt = None,
            ToolWindowKind::WindowClose => self.window_close_quit_prompt = None,
            ToolWindowKind::SftpLocalPrompt => self.sftp_panel.close_local_dialog(),
            _ => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::state::{CloseTabsConfirmState, ShellState};

    fn hosted(kinds: &[ToolWindowKind]) -> BTreeSet<ToolWindowKind> {
        kinds.iter().copied().collect()
    }

    #[test]
    fn tool_window_kinds_are_converted_and_have_distinct_native_metadata() {
        assert_eq!(ToolWindowKind::ALL.len(), 21);
        let mut titles: Vec<&str> = ToolWindowKind::ALL
            .iter()
            .map(|kind| kind.title())
            .collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(
            titles.len(),
            ToolWindowKind::ALL.len(),
            "titles must be distinct"
        );
        let defaults = gpui::TitlebarOptions::default();
        for kind in ToolWindowKind::ALL {
            let titlebar = kind.native_titlebar();
            assert_eq!(
                titlebar.title.as_deref(),
                Some(kind.localized_title().as_str())
            );
            // Native titlebar: the default (non-custom) TitlebarOptions fields
            // are used, so no self-drawn caption/drag strip is requested.
            assert_eq!(titlebar.appears_transparent, defaults.appears_transparent);
            assert_eq!(
                titlebar.traffic_light_position,
                defaults.traffic_light_position
            );
            let (width, height) = kind.window_size();
            let (min_width, min_height) = kind.min_size();
            assert!(width > 0.0 && height > 0.0, "{kind:?}");
            assert!(
                min_width <= width && min_height <= height,
                "{kind:?}: min size exceeds the preferred size"
            );
        }
        assert_eq!(ToolWindowKind::Settings.title(), "gTerm - Settings");
        assert_eq!(ToolWindowKind::PrivateKeys.title(), "gTerm - Private Keys");
        assert_eq!(
            ToolWindowKind::ThemeManager.title(),
            "gTerm - Terminal Styles"
        );
        assert_eq!(ToolWindowKind::Auth.title(), "gTerm - Authentication");
        assert_eq!(ToolWindowKind::About.title(), "gTerm - About");
        assert_eq!(ToolWindowKind::TextPrompt.title(), "gTerm - Name Prompt");
        assert_eq!(
            ToolWindowKind::ConfirmPrompt.title(),
            "gTerm - Confirm Delete"
        );
        assert_eq!(ToolWindowKind::WindowClose.title(), "gTerm - Confirm Close");
        assert_eq!(
            ToolWindowKind::CloseTabsConfirm.title(),
            "gTerm - Close Tabs"
        );
        assert_eq!(ToolWindowKind::SftpDialog.title(), "gTerm - SFTP");
        assert_eq!(
            ToolWindowKind::QuickCommands.title(),
            "gTerm - Quick Commands"
        );
        assert_eq!(
            ToolWindowKind::Shortcuts.title(),
            "gTerm - Keyboard Shortcuts"
        );
        assert_eq!(
            ToolWindowKind::SftpLocalPrompt.title(),
            "gTerm - SFTP Prompt"
        );
        assert_eq!(ToolWindowKind::Plugins.title(), "gTerm - Plugin Manager");
    }

    #[test]
    fn close_methods_match_the_host_ui_call_table() {
        // Host `dialog_dispatch.rs` / `runtime_dispatch.rs` method names.
        let expected = [
            (ToolWindowKind::Settings, Some("close_settings_appearance")),
            (ToolWindowKind::Logging, Some("close_logging_dialog")),
            (ToolWindowKind::Find, None),
            (ToolWindowKind::SessionsManager, None),
            (ToolWindowKind::KnownHosts, Some("close_host_keys_manager")),
            (ToolWindowKind::Proxies, Some("close_proxies_manager")),
            (ToolWindowKind::ThemeManager, Some("close_theme_manager")),
            (
                ToolWindowKind::PrivateKeys,
                Some("close_private_keys_manager"),
            ),
            (
                ToolWindowKind::SessionEditor,
                Some("request_close_session_editor_modal"),
            ),
            (ToolWindowKind::FolderEditor, Some("close_folder_editor")),
            (ToolWindowKind::Auth, None),
            (ToolWindowKind::About, None),
            (ToolWindowKind::TextPrompt, None),
            (ToolWindowKind::ConfirmPrompt, None),
            (ToolWindowKind::WindowClose, None),
            (ToolWindowKind::CloseTabsConfirm, None),
            (ToolWindowKind::SftpDialog, None),
            (ToolWindowKind::QuickCommands, None),
            (ToolWindowKind::Shortcuts, None),
            (ToolWindowKind::SftpLocalPrompt, None),
            (ToolWindowKind::Plugins, None),
        ];
        assert_eq!(expected.len(), ToolWindowKind::ALL.len());
        for (kind, method) in expected {
            assert_eq!(kind.close_method(), method, "{kind:?}");
            assert_eq!(
                kind.open_method().is_some(),
                kind == ToolWindowKind::Settings
            );
        }
        assert_eq!(
            ToolWindowKind::Settings.open_method(),
            Some("open_settings_appearance")
        );
        // Local tools and Settings can close their native window right away;
        // Host-driven dialogs wait for the projection to confirm.
        for kind in ToolWindowKind::ALL {
            assert_eq!(
                kind.waits_for_projection_on_close(),
                !kind.closes_immediately(),
                "{kind:?}"
            );
            match kind {
                ToolWindowKind::Settings
                | ToolWindowKind::Find
                | ToolWindowKind::SessionsManager
                | ToolWindowKind::Shortcuts
                | ToolWindowKind::Plugins
                | ToolWindowKind::About
                | ToolWindowKind::TextPrompt
                | ToolWindowKind::ConfirmPrompt
                | ToolWindowKind::SftpLocalPrompt => assert!(kind.closes_immediately()),
                _ => assert!(!kind.closes_immediately()),
            }
        }
    }

    #[test]
    fn projection_visibility_is_host_owned_for_the_eight_projected_kinds_only() {
        let mut state = ShellState::default();
        for kind in [
            ToolWindowKind::Settings,
            ToolWindowKind::Find,
            ToolWindowKind::SessionsManager,
            ToolWindowKind::Shortcuts,
            ToolWindowKind::Plugins,
            ToolWindowKind::About,
            ToolWindowKind::TextPrompt,
            ToolWindowKind::ConfirmPrompt,
            ToolWindowKind::SftpLocalPrompt,
        ] {
            assert!(!kind.projected_visible(&state), "{kind:?} is Shell-local");
        }
        for kind in ToolWindowKind::ALL {
            if matches!(
                kind,
                ToolWindowKind::Settings
                    | ToolWindowKind::Find
                    | ToolWindowKind::SessionsManager
                    | ToolWindowKind::Shortcuts
                    | ToolWindowKind::Plugins
                    | ToolWindowKind::About
                    | ToolWindowKind::TextPrompt
                    | ToolWindowKind::ConfirmPrompt
                    | ToolWindowKind::SftpLocalPrompt
            ) {
                continue;
            }
            assert!(
                !kind.projected_visible(&state),
                "{kind:?} hidden by default"
            );
        }
        state.logging.visible = true;
        assert!(ToolWindowKind::Logging.projected_visible(&state));
        state.known_hosts.visible = true;
        assert!(ToolWindowKind::KnownHosts.projected_visible(&state));
        state.proxies.visible = true;
        assert!(ToolWindowKind::Proxies.projected_visible(&state));
        state.theme_manager.visible = true;
        assert!(ToolWindowKind::ThemeManager.projected_visible(&state));
        state.private_keys.private_keys_modal_visible = true;
        assert!(ToolWindowKind::PrivateKeys.projected_visible(&state));
        state.editor.visible = true;
        assert!(ToolWindowKind::SessionEditor.projected_visible(&state));
        state.folder_editor.visible = true;
        assert!(ToolWindowKind::FolderEditor.projected_visible(&state));
        state.auth.password_prompt_visible = true;
        assert!(ToolWindowKind::Auth.projected_visible(&state));
        state.close_tabs_confirm = CloseTabsConfirmState {
            visible: true,
            ..CloseTabsConfirmState::default()
        };
        assert!(ToolWindowKind::CloseTabsConfirm.projected_visible(&state));
        state.sftp.properties.visible = true;
        assert!(ToolWindowKind::SftpDialog.projected_visible(&state));
        assert!(!ToolWindowKind::WindowClose.projected_visible(&state));
        state.flags.close_window_confirm_visible = true;
        assert!(ToolWindowKind::WindowClose.projected_visible(&state));
        // Quick Commands modal cards are Host-projected (any of the five
        // modal flags); the SFTP view-local prompt stays Shell-local.
        let mut state = ShellState::default();
        assert!(!ToolWindowKind::QuickCommands.projected_visible(&state));
        assert!(!ToolWindowKind::SftpLocalPrompt.projected_visible(&state));
        state.quick_commands.editor_visible = true;
        assert!(ToolWindowKind::QuickCommands.projected_visible(&state));
        state.quick_commands.editor_visible = false;
        state.quick_commands.group_delete_visible = true;
        assert!(ToolWindowKind::QuickCommands.projected_visible(&state));
    }

    #[test]
    fn auth_close_method_follows_the_active_prompt_priority() {
        let mut state = ShellState::default();
        assert_eq!(auth_cancel_method(&state), None);
        state.auth.password_prompt_visible = true;
        assert_eq!(auth_cancel_method(&state), Some("cancel_password_prompt"));
        state.auth.host_key_prompt_visible = true;
        assert_eq!(auth_cancel_method(&state), Some("cancel_host_key_prompt"));
        state.auth.master_unlock_visible = true;
        assert_eq!(
            auth_cancel_method(&state),
            Some("dismiss_master_password_unlock")
        );
        state.auth.master_dialog_visible = true;
        state.auth.master_dialog_kind_text = "  ".to_owned();
        // Unrecognized master kind is ignored (falls through to master unlock).
        assert_eq!(
            auth_cancel_method(&state),
            Some("dismiss_master_password_unlock")
        );
        for kind in ["set", "change", "remove", "Reset"] {
            state.auth.master_dialog_kind_text = kind.to_owned();
            assert_eq!(
                auth_cancel_method(&state),
                Some("close_master_password_dialog"),
                "{kind}"
            );
        }
        state.auth = crate::view::AuthView::default();
        state.auth.auth_prompt_visible = true;
        assert_eq!(auth_cancel_method(&state), Some("cancel_auth_prompt"));
        assert_eq!(
            ToolWindowKind::Auth.x_close_method(&state),
            Some("cancel_auth_prompt")
        );
        assert_eq!(ToolWindowKind::Auth.close_method(), None);
    }

    #[test]
    fn auth_host_key_changed_content_fits_warning_and_footer_buttons() {
        // BUG-G-1: changed-key prompts add the MITM warning + expected-key
        // rows; the first-trust height clipped the footer buttons.
        let mut state = ShellState::default();
        state.auth.host_key_prompt_visible = true;
        state.auth.host_key_prompt_mode_text = "first-trust".to_owned();
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (580.0, 400.0));
        state.auth.host_key_prompt_mode_text = "changed".to_owned();
        let (width, height) = ToolWindowKind::Auth.content_size(&state);
        assert_eq!(width, 580.0);
        assert!(
            height >= 440.0,
            "changed-key footer needs the taller budget"
        );
        assert_eq!(height, 480.0);
        // Other Auth prompts keep their own content-fit sizes.
        state.auth = crate::view::AuthView::default();
        state.auth.password_prompt_visible = true;
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (500.0, 260.0));
        // Master sub-dialogs: the field count decides the height.
        state.auth = crate::view::AuthView::default();
        state.auth.master_dialog_visible = true;
        state.auth.master_dialog_kind_text = "set".to_owned();
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (520.0, 340.0));
        state.auth.master_dialog_kind_text = "change".to_owned();
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (520.0, 380.0));
        state.auth.master_dialog_kind_text = "remove".to_owned();
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (500.0, 260.0));
        state.auth.master_dialog_kind_text = "reset".to_owned();
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (500.0, 260.0));
        state.auth = crate::view::AuthView::default();
        state.auth.master_unlock_visible = true;
        assert_eq!(ToolWindowKind::Auth.content_size(&state), (500.0, 260.0));
    }

    #[test]
    fn sftp_subdialogs_and_window_close_use_per_content_sizes() {
        let mut state = ShellState::default();
        // SftpDialog fallback (no sub-dialog visible) is the conflict budget.
        assert_eq!(
            ToolWindowKind::SftpDialog.content_size(&state),
            ToolWindowKind::SftpDialog.window_size()
        );
        state.sftp.properties.visible = true;
        assert_eq!(
            ToolWindowKind::SftpDialog.content_size(&state),
            (480.0, 340.0)
        );
        state.sftp.chmod.visible = true;
        assert_eq!(
            ToolWindowKind::SftpDialog.content_size(&state),
            (480.0, 330.0)
        );
        state.sftp.conflict.visible = true;
        assert_eq!(
            ToolWindowKind::SftpDialog.content_size(&state),
            (520.0, 440.0)
        );
        // Every dynamic SFTP size is at least the kind's minimum.
        let (min_w, min_h) = ToolWindowKind::SftpDialog.min_size();
        for size in [(480.0, 340.0), (480.0, 330.0), (520.0, 440.0)] {
            assert!(size.0 >= min_w && size.1 >= min_h);
        }

        // Per-window close confirmation is compact; the last-window quit
        // prompt (Host bullets) keeps the taller budget.
        let mut state = ShellState::default();
        assert_eq!(
            ToolWindowKind::WindowClose.content_size(&state),
            (520.0, 400.0)
        );
        state.flags.close_window_confirm_visible = true;
        assert_eq!(
            ToolWindowKind::WindowClose.content_size(&state),
            (480.0, 220.0)
        );
        let (min_w, min_h) = ToolWindowKind::WindowClose.min_size();
        assert!(480.0 >= min_w && 220.0 >= min_h);
        // Every dynamic Auth prompt is at least the Auth minimum.
        let (min_w, min_h) = ToolWindowKind::Auth.min_size();
        for size in [
            (520.0, 340.0),
            (520.0, 380.0),
            (500.0, 260.0),
            (580.0, 480.0),
            (580.0, 400.0),
            (600.0, 480.0),
        ] {
            assert!(size.0 >= min_w && size.1 >= min_h, "{size:?}");
        }
    }

    #[test]
    fn ctrl_q_is_blocked_only_while_the_focused_window_owns_a_modal_or_prompt() {
        let state = ShellState::default();
        let local = LocalPromptFlags::default();
        let none = hosted(&[]);
        // Normal terminal / QC-dismissed shell: Ctrl+Q keeps quitting.
        assert!(!modal_blocks_ctrl_q(&state, None, &none, &local));

        // Each Host-projected dialog owns the keyboard while it is in-shell.
        let mut with_auth = state.clone();
        with_auth.auth.password_prompt_visible = true;
        assert!(modal_blocks_ctrl_q(&with_auth, None, &none, &local));
        let mut with_keys = state.clone();
        with_keys.known_hosts.visible = true;
        assert!(modal_blocks_ctrl_q(&with_keys, None, &none, &local));
        let mut with_proxies = state.clone();
        with_proxies.proxies.visible = true;
        assert!(modal_blocks_ctrl_q(&with_proxies, None, &none, &local));
        let mut with_theme = state.clone();
        with_theme.theme_manager.visible = true;
        assert!(modal_blocks_ctrl_q(&with_theme, None, &none, &local));
        let mut with_keys_mgr = state.clone();
        with_keys_mgr.private_keys.private_keys_modal_visible = true;
        assert!(modal_blocks_ctrl_q(&with_keys_mgr, None, &none, &local));
        let mut with_editor = state.clone();
        with_editor.editor.visible = true;
        assert!(modal_blocks_ctrl_q(&with_editor, None, &none, &local));
        let mut with_folder = state.clone();
        with_folder.folder_editor.visible = true;
        assert!(modal_blocks_ctrl_q(&with_folder, None, &none, &local));
        let mut with_logging = state.clone();
        with_logging.logging.visible = true;
        assert!(modal_blocks_ctrl_q(&with_logging, None, &none, &local));

        // In-shell modals that stay in the main window.
        let mut with_close_tabs = state.clone();
        with_close_tabs.close_tabs_confirm = CloseTabsConfirmState {
            visible: true,
            ..CloseTabsConfirmState::default()
        };
        assert!(modal_blocks_ctrl_q(&with_close_tabs, None, &none, &local));
        let mut with_window_close = state.clone();
        with_window_close.flags.close_window_confirm_visible = true;
        assert!(modal_blocks_ctrl_q(&with_window_close, None, &none, &local));
        let mut with_sftp = state.clone();
        with_sftp.sftp.properties.visible = true;
        assert!(modal_blocks_ctrl_q(&with_sftp, None, &none, &local));
        let mut with_qc_modal = state.clone();
        with_qc_modal.quick_commands.delete_visible = true;
        assert!(modal_blocks_ctrl_q(&with_qc_modal, None, &none, &local));

        // View-local prompts / popups.
        for flag in [
            LocalPromptFlags {
                quit_prompt: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                panel_gesture: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                settings_open: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                find_open: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                sessions_manager_open: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                text_prompt: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                confirm_prompt: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                about: true,
                ..LocalPromptFlags::default()
            },
            LocalPromptFlags {
                popup: true,
                ..LocalPromptFlags::default()
            },
        ] {
            assert!(modal_blocks_ctrl_q(&state, None, &none, &flag), "{flag:?}");
        }

        // Focus inside a native tool window: the window is itself a dialog.
        assert!(modal_blocks_ctrl_q(
            &with_auth,
            Some(ToolWindowKind::Auth),
            &none,
            &LocalPromptFlags::default()
        ));
        // Main window while that dialog is hosted natively: main stays usable.
        assert!(!modal_blocks_ctrl_q(
            &with_auth,
            None,
            &hosted(&[ToolWindowKind::Auth]),
            &local
        ));
        assert!(!modal_blocks_ctrl_q(
            &with_keys,
            None,
            &hosted(&[ToolWindowKind::KnownHosts]),
            &local
        ));
        assert!(!modal_blocks_ctrl_q(
            &with_editor,
            None,
            &hosted(&[ToolWindowKind::SessionEditor]),
            &local
        ));
        // ... but a still-in-shell surface (SFTP sub-dialog) keeps blocking.
        assert!(modal_blocks_ctrl_q(
            &with_sftp,
            None,
            &hosted(&[ToolWindowKind::KnownHosts]),
            &local
        ));
        // Quick Connect and dock keyboard ownership are intentionally not part
        // of this predicate (they let Ctrl+Q reach the Quit binding).
        let mut quick_connect = state.clone();
        quick_connect.quick_connect.visible = true;
        assert!(!modal_blocks_ctrl_q(
            &quick_connect,
            None,
            &none,
            &LocalPromptFlags::default()
        ));
    }

    #[test]
    fn tool_ownership_switches_between_native_window_and_main_shell() {
        // Mirrors `ShellView::owns_tool_overlay`: main windows only own kinds
        // that are not currently hosted; a tool window owns just its own kind.
        let hosted = hosted(&[ToolWindowKind::KnownHosts, ToolWindowKind::Find]);
        let main_owns = |kind: ToolWindowKind| {
            let tool_kind: Option<ToolWindowKind> = None;
            match tool_kind {
                Some(own) => own == kind,
                None => !hosted.contains(&kind),
            }
        };
        assert!(!main_owns(ToolWindowKind::KnownHosts));
        assert!(!main_owns(ToolWindowKind::Find));
        assert!(main_owns(ToolWindowKind::Proxies));
        let namespace_tool = |own: ToolWindowKind, kind: ToolWindowKind| own == kind;
        assert!(namespace_tool(
            ToolWindowKind::KnownHosts,
            ToolWindowKind::KnownHosts
        ));
        assert!(!namespace_tool(
            ToolWindowKind::KnownHosts,
            ToolWindowKind::Proxies
        ));
    }

    #[test]
    fn sftp_subdialog_cancel_method_follows_conflict_chmod_properties_priority() {
        let mut state = ShellState::default();
        assert_eq!(sftp_dialog_cancel_method(&state), None);
        assert_eq!(ToolWindowKind::SftpDialog.x_close_method(&state), None);
        state.sftp.properties.visible = true;
        assert_eq!(
            sftp_dialog_cancel_method(&state),
            Some("close_sftp_properties")
        );
        state.sftp.chmod.visible = true;
        assert_eq!(
            sftp_dialog_cancel_method(&state),
            Some("cancel_sftp_chmod_dialog")
        );
        state.sftp.conflict.visible = true;
        assert_eq!(
            sftp_dialog_cancel_method(&state),
            Some("cancel_sftp_conflict")
        );
        assert_eq!(
            ToolWindowKind::SftpDialog.x_close_method(&state),
            Some("cancel_sftp_conflict")
        );
        // Close-tabs confirmation cancels on native X exactly like Esc/Cancel.
        assert_eq!(
            ToolWindowKind::CloseTabsConfirm.x_close_method(&state),
            Some("cancel_close_tabs")
        );
        // WindowClose needs the owning main window id; handled by the binary.
        assert_eq!(ToolWindowKind::WindowClose.x_close_method(&state), None);
    }

    #[test]
    fn quick_commands_cancel_method_follows_the_visible_card_priority() {
        let mut state = ShellState::default();
        assert_eq!(quick_commands_cancel_method(&state), None);
        assert_eq!(ToolWindowKind::QuickCommands.x_close_method(&state), None);
        state.quick_commands.editor_visible = true;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_editor_cancel")
        );
        state.quick_commands.group_editor_visible = true;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_editor_cancel"),
            "command editor wins while it is visible"
        );
        state.quick_commands.editor_visible = false;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_group_editor_cancel")
        );
        state.quick_commands.move_visible = true;
        // While the group editor is still visible the move picker yields to it
        // (the key handler only treats the picker as active without the group
        // editor visible).
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_group_editor_cancel")
        );
        state.quick_commands.group_editor_visible = false;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_move_cancel")
        );
        state.quick_commands.group_delete_visible = true;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_group_cancel_delete")
        );
        state.quick_commands.delete_visible = true;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_cancel_delete")
        );
        // With the command editor visible, the delete confirmation is not the
        // active card (the key handler requires `!editor_visible`), so the
        // command editor's cancel is what Esc / the native X sends.
        state.quick_commands.editor_visible = true;
        assert_eq!(
            quick_commands_cancel_method(&state),
            Some("quick_command_editor_cancel")
        );
        assert_eq!(
            ToolWindowKind::QuickCommands.x_close_method(&state),
            Some("quick_command_editor_cancel")
        );
    }

    #[test]
    fn ctrl_q_stays_normal_in_main_when_prompt_kinds_are_hosted_natively() {
        let mut state = state_with_pending_close();
        state.close_tabs_confirm = CloseTabsConfirmState {
            visible: true,
            ..CloseTabsConfirmState::default()
        };
        state.sftp.properties.visible = true;
        state.quick_commands.editor_visible = true;
        let local = LocalPromptFlags {
            quit_prompt: true,
            text_prompt: true,
            confirm_prompt: true,
            about: true,
            ..LocalPromptFlags::default()
        };
        // Owner main while the prompts live in their own native windows: the
        // main shell (terminal) keeps Ctrl+Q -> Quit.
        let all_hosted = hosted(&[
            ToolWindowKind::WindowClose,
            ToolWindowKind::CloseTabsConfirm,
            ToolWindowKind::SftpDialog,
            ToolWindowKind::TextPrompt,
            ToolWindowKind::ConfirmPrompt,
            ToolWindowKind::About,
            ToolWindowKind::QuickCommands,
            ToolWindowKind::SftpLocalPrompt,
        ]);
        assert!(!modal_blocks_ctrl_q(&state, None, &all_hosted, &local));
        // Without hosting, the same prompts block as before.
        assert!(modal_blocks_ctrl_q(&state, None, &hosted(&[]), &local));
        assert!(modal_blocks_ctrl_q(
            &state,
            None,
            &hosted(&[]),
            &LocalPromptFlags::default()
        ));
        // Inside each native prompt window Ctrl+Q is always swallowed.
        for kind in [
            ToolWindowKind::WindowClose,
            ToolWindowKind::CloseTabsConfirm,
            ToolWindowKind::SftpDialog,
            ToolWindowKind::TextPrompt,
            ToolWindowKind::ConfirmPrompt,
            ToolWindowKind::About,
            ToolWindowKind::QuickCommands,
            ToolWindowKind::SftpLocalPrompt,
        ] {
            assert!(modal_blocks_ctrl_q(&state, Some(kind), &all_hosted, &local));
        }
    }

    fn state_with_pending_close() -> ShellState {
        let mut state = ShellState::default();
        state.flags.close_window_confirm_visible = true;
        state
    }

    #[test]
    fn placement_centres_on_the_owners_display_and_clamps_to_the_visible_work_area() {
        // Primary 1920x1080@100% logical work area (taskbar 40 px), and a
        // secondary 2560x1440@150% work area: logical origin x = 1920, logical
        // size 1707x920 (1440/1.5 - taskbar).
        let primary = PlacementRect::new(0.0, 0.0, 1920.0, 1040.0);
        let secondary = PlacementRect::new(1920.0, 0.0, 1707.0, 920.0);
        // Opening from a main window centred on the primary display: the
        // tool window is centred on that main window (same as the old
        // primary-centred behaviour on a single display).
        let on_primary = place_tool_window(
            ToolWindowKind::KnownHosts,
            primary,
            Some((960.0, 520.0)),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!(on_primary.width, 900.0);
        assert_eq!(on_primary.height, 620.0);
        assert_eq!(on_primary.x, 960.0 - 450.0);
        assert_eq!(on_primary.y, 520.0 - 310.0);
        // Opening while the user works on the secondary (mixed-DPI) monitor:
        // the window follows the anchor to that monitor instead of always
        // landing on the primary.
        let anchor_secondary = (1920.0 + 1707.0 / 2.0, 920.0 / 2.0);
        let on_secondary = place_tool_window(
            ToolWindowKind::KnownHosts,
            secondary,
            Some(anchor_secondary),
            TOOL_WINDOW_MARGIN,
        );
        assert!(on_secondary.x >= secondary.x);
        assert!(on_secondary.x + on_secondary.width <= secondary.x + secondary.width);
        assert!(on_secondary.y >= secondary.y);
        assert!(on_secondary.y + on_secondary.height <= secondary.y + secondary.height);
        assert_eq!(on_secondary.width, 900.0);
        assert_eq!(
            on_secondary.x + on_secondary.width / 2.0,
            anchor_secondary.0
        );
        // A large preferred logical size on a small / high-DPI work area is
        // clamped to the visible rectangle minus the margin — it never
        // overflows the monitor or is forced below its minimum off-screen.
        let small = PlacementRect::new(0.0, 0.0, 800.0, 500.0);
        let clamped = place_tool_window(
            ToolWindowKind::Proxies,
            small,
            Some((5000.0, 5000.0)),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!(clamped.width, 800.0 - 2.0 * TOOL_WINDOW_MARGIN);
        assert_eq!(clamped.height, 500.0 - 2.0 * TOOL_WINDOW_MARGIN);
        assert_eq!(clamped.x, TOOL_WINDOW_MARGIN);
        assert_eq!(clamped.y, TOOL_WINDOW_MARGIN);
        assert!(clamped.contains(clamped.x, clamped.y));
        // An anchor outside the chosen display is clamped to its edge and the
        // origin still stays inside the visible rectangle.
        let off = place_tool_window(
            ToolWindowKind::Auth,
            secondary,
            Some((-100.0, -100.0)),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!(off.x, secondary.x + TOOL_WINDOW_MARGIN);
        assert_eq!(off.y, secondary.y + TOOL_WINDOW_MARGIN);
        // Negative monitor origins (a display left of / above primary) work.
        let left = PlacementRect::new(-1280.0, -200.0, 1280.0, 720.0);
        let on_left = place_tool_window(
            ToolWindowKind::Find,
            left,
            Some((-640.0, 160.0)),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!(on_left.width, 560.0);
        assert_eq!(on_left.height, 280.0);
        assert_eq!(on_left.x, -640.0 - 280.0);
        let expected_y: f32 = (160.0_f32 - 140.0).clamp(-200.0, -200.0 + 720.0 - 280.0);
        assert_eq!(on_left.y, expected_y);
        // No anchor: centred on the visible work area.
        let centred = place_tool_window(ToolWindowKind::About, primary, None, TOOL_WINDOW_MARGIN);
        assert_eq!(centred.x + centred.width / 2.0, primary.width / 2.0);
        assert_eq!(centred.y + centred.height / 2.0, primary.height / 2.0);
    }

    #[test]
    fn placement_follows_the_owner_main_window_and_never_inherits_its_size() {
        let work = PlacementRect::new(0.0, 0.0, 1920.0, 1040.0);
        // Main window restored at (100, 80, 1000×640) on the work area.
        let anchor_a = (100.0 + 500.0, 80.0 + 320.0);
        let a = place_tool_window(
            ToolWindowKind::KnownHosts,
            work,
            Some(anchor_a),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!((a.width, a.height), (900.0, 620.0));
        assert_eq!(a.x + a.width / 2.0, anchor_a.0);
        assert_eq!(a.y + a.height / 2.0, anchor_a.1);
        // The user moves the main window to the lower-right corner: the next
        // dialog follows the new centre (origin clamped inside the work area
        // with the standard edge margin).
        let anchor_b = (1700.0, 950.0);
        let b = place_tool_window(
            ToolWindowKind::KnownHosts,
            work,
            Some(anchor_b),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!((b.width, b.height), (900.0, 620.0));
        assert_eq!(b.x, 1920.0 - TOOL_WINDOW_MARGIN - 900.0);
        assert_eq!(b.y, 1040.0 - TOOL_WINDOW_MARGIN - 620.0);
        assert!(b.x > a.x && b.y > a.y);
        // Maximized main window: its centre is the work-area centre. The
        // dialog keeps its own content size and never inherits the maximized
        // bounds of the owner.
        let m = place_tool_window(
            ToolWindowKind::KnownHosts,
            work,
            Some(work.center()),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!((m.width, m.height), (900.0, 620.0));
        assert!(m.width < work.width && m.height < work.height);
        // A 150 % DPI 1920×1080 laptop: logical work area 1280×680. Every
        // static size fits inside the margin (no dialog is clamped up to
        // "almost the whole work area").
        let laptop = PlacementRect::new(0.0, 0.0, 1280.0, 680.0);
        for kind in ToolWindowKind::ALL {
            let rect = place_tool_window(kind, laptop, Some(laptop.center()), TOOL_WINDOW_MARGIN);
            assert!(
                rect.width <= 1280.0 - 2.0 * TOOL_WINDOW_MARGIN,
                "{kind:?}: {}",
                rect.width
            );
            assert!(
                rect.height <= 680.0 - 2.0 * TOOL_WINDOW_MARGIN,
                "{kind:?}: {}",
                rect.height
            );
        }
        // Secondary monitor left of the primary (negative logical origin):
        // an owner anchored on it places the dialog fully inside it.
        let left = PlacementRect::new(-1536.0, 0.0, 1536.0, 816.0);
        let on_left = place_tool_window(
            ToolWindowKind::Proxies,
            left,
            Some((-768.0, 400.0)),
            TOOL_WINDOW_MARGIN,
        );
        assert_eq!((on_left.width, on_left.height), (960.0, 620.0));
        assert!(on_left.x >= left.x && on_left.x + on_left.width <= left.x + left.width);
        assert_eq!(on_left.x + on_left.width / 2.0, -768.0);
    }

    #[test]
    fn modeless_tools_are_fixed_compact_and_find_grows_only_for_across_tabs() {
        // `is_modal` stays the single source of truth for the modeless trio.
        let modeless: Vec<ToolWindowKind> = ToolWindowKind::ALL
            .iter()
            .copied()
            .filter(|kind| !kind.is_modal())
            .collect();
        assert_eq!(
            modeless,
            vec![
                ToolWindowKind::Find,
                ToolWindowKind::SessionsManager,
                ToolWindowKind::QuickCommands,
                ToolWindowKind::Shortcuts,
            ]
        );
        for kind in ToolWindowKind::ALL {
            assert_eq!(kind.is_fixed_size(), !kind.is_modal(), "{kind:?}");
            if kind.is_fixed_size() {
                // Fixed-size compact tools use their compact window size as
                // the placement minimum (the across-tabs Find height is only
                // larger, never smaller).
                assert_eq!(kind.min_size(), kind.window_size(), "{kind:?}");
            }
        }
        // Compact sizes replace the former oversized frames around a card.
        assert_eq!(ToolWindowKind::Find.window_size(), (560.0, 280.0));
        assert_eq!(
            ToolWindowKind::SessionsManager.window_size(),
            (880.0, 620.0)
        );
        assert_eq!(ToolWindowKind::QuickCommands.window_size(), (480.0, 560.0));

        // Find is content-fitted to the across-tabs list only while the Host
        // projection reports `terminal_search_across` on.
        let mut state = ShellState::default();
        assert_eq!(ToolWindowKind::Find.content_size(&state), (560.0, 280.0));
        state.find.across = true;
        assert_eq!(ToolWindowKind::Find.content_size(&state), (560.0, 500.0));
        // The modeless manager / quick-commands windows stay at their static
        // compact size regardless of projection state.
        state.sessions_manager.saved_session_count = 1;
        state.quick_commands.editor_visible = true;
        assert_eq!(
            ToolWindowKind::SessionsManager.content_size(&state),
            ToolWindowKind::SessionsManager.window_size()
        );
        assert_eq!(
            ToolWindowKind::QuickCommands.content_size(&state),
            ToolWindowKind::QuickCommands.window_size()
        );
    }

    #[test]
    fn size_guard_corrects_oversized_or_zoomed_windows_but_keeps_work_area_clamps() {
        let desired = (900.0, 620.0);
        // Exact / rounding / smaller-than-desired (work-area clamp) are fine.
        assert!(!tool_window_size_needs_correction(
            desired,
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        assert!(!tool_window_size_needs_correction(
            (900.0 + 4.0, 620.0 + 4.0),
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        assert!(!tool_window_size_needs_correction(
            (752.0, 452.0),
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        // Larger than desired: a cross-DPI first show that adopted the
        // system-suggested rect (e.g. 900×620 → 1350×930 at 150 % vs 100 %).
        assert!(tool_window_size_needs_correction(
            (1350.0, 930.0),
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        assert!(tool_window_size_needs_correction(
            (900.0, 620.0 + 24.0),
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        // Zoomed / maximized is always corrected, even at the desired size.
        assert!(tool_window_size_needs_correction(
            desired,
            desired,
            true,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
        // Non-finite platform values never trigger a resize loop.
        assert!(!tool_window_size_needs_correction(
            (f32::NAN, 100.0),
            desired,
            false,
            TOOL_WINDOW_SIZE_TOLERANCE
        ));
    }

    #[test]
    fn native_tool_window_titles_follow_the_active_language() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            ToolWindowKind::Settings.localized_title(),
            "gTerm - Settings"
        );
        assert_eq!(
            ToolWindowKind::Settings.localized_title(),
            ToolWindowKind::Settings.title()
        );
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(ToolWindowKind::Settings.localized_title(), "gTerm - 设置");
        assert_eq!(
            ToolWindowKind::QuickCommands.localized_title(),
            "gTerm - 快捷命令"
        );
        for kind in ToolWindowKind::ALL {
            let title = kind.localized_title();
            assert!(title.starts_with("gTerm - "), "{kind:?}: {title}");
            // SFTP is a product name and reads the same in both languages.
            if kind.title() != "gTerm - SFTP" {
                assert_ne!(title, kind.title(), "{kind:?} must localize in zh-CN");
            }
            assert_eq!(
                kind.native_titlebar().title.as_deref(),
                Some(title.as_str()),
                "{kind:?}"
            );
        }
        i18n::set_active_language(Language::ZhCn);
    }
}

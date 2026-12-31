//! UI language preference resolution and Host status localization for the
//! GPUI shell (Stage B / B5).
//!
//! Authority: the Host persists the preference (`system` / `zh-CN` / `en-US`)
//! and projects it as `settings_language_text`. The Shell keeps no language
//! preference of its own: every Host projection re-applies the projected
//! preference through [`apply_host_preference`], which resolves the effective
//! catalog language and updates the process-local `i18n` lookup. Selecting a
//! language in Settings only emits `set_ui_language([value])`; the UI changes
//! when the authoritative projection comes back.
//!
//! `system` resolves against the Windows user locale
//! (`GetUserDefaultLocaleName`, e.g. `zh-Hans-CN`): a `zh*` locale selects
//! `zh-CN`, any other readable locale selects `en-US`. When the locale cannot
//! be read (including non-Windows builds) the fallback is `zh-CN`, the existing
//! primary language.
//!
//! Host status bar sentences: the Host projects a stable `status_kind` plus
//! `status_param_1` / `status_param_2` for covered sentences and the English
//! `status_text` fallback. [`localize_status`] renders the covered kinds in the
//! active language; everything else (unknown kinds, un-parameterised raw
//! errors/details) stays the verbatim English `status_text`.

use crate::view::i18n;

/// Effective catalog language for the GPUI view layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// Existing primary language (`zh-CN` catalog).
    #[default]
    ZhCn,
    /// English (`en-US`): catalog msgids are the English source strings.
    EnUs,
}

impl Language {
    /// BCP-47 tag of the resolved catalog language.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Language::ZhCn => "zh-CN",
            Language::EnUs => "en-US",
        }
    }
}

/// Host preference value for "follow the system locale".
pub const LANGUAGE_PREFERENCE_SYSTEM: &str = "system";
/// Host preference value for Simplified Chinese.
pub const LANGUAGE_PREFERENCE_ZH_CN: &str = "zh-CN";
/// Host preference value for English (United States).
pub const LANGUAGE_PREFERENCE_EN_US: &str = "en-US";

/// Segmented-control option index -> Host `system` / `zh-CN` / `en-US` value.
pub const SYSTEM_OPTION_INDEX: i32 = 0;
/// Index of the `简体中文 (zh-CN)` option.
pub const ZH_CN_OPTION_INDEX: i32 = 1;
/// Index of the `English (en-US)` option.
pub const EN_US_OPTION_INDEX: i32 = 2;

/// Options of the Settings → General language segmented control, in display
/// order: `(label, option index)`. `System default` is localized through
/// `i18n::t`; the two language names stay in their own script.
pub const LANGUAGE_OPTIONS: &[(&str, i32)] = &[
    ("System default", SYSTEM_OPTION_INDEX),
    ("简体中文 (zh-CN)", ZH_CN_OPTION_INDEX),
    ("English (en-US)", EN_US_OPTION_INDEX),
];

/// Option index of a Host-projected preference value. Unknown/empty values
/// fall back to the "system" row, matching the Host normalizer.
#[must_use]
pub fn preference_index(preference: &str) -> i32 {
    match preference.trim() {
        "zh-CN" => ZH_CN_OPTION_INDEX,
        "en-US" => EN_US_OPTION_INDEX,
        _ => SYSTEM_OPTION_INDEX,
    }
}

/// Host `set_ui_language` argument for an option index. Out-of-range indexes
/// map to `system` (the Host normalizer would also do this).
#[must_use]
pub fn preference_value(index: i32) -> &'static str {
    match index {
        ZH_CN_OPTION_INDEX => LANGUAGE_PREFERENCE_ZH_CN,
        EN_US_OPTION_INDEX => LANGUAGE_PREFERENCE_EN_US,
        _ => LANGUAGE_PREFERENCE_SYSTEM,
    }
}

/// Resolve a Host-projected preference to the effective catalog language.
///
/// * `zh-CN` -> [`Language::ZhCn`]
/// * `en-US` -> [`Language::EnUs`]
/// * `system`, empty or any other value -> resolve against `user_locale`
///   (the `system` path); the Host normalizer guarantees only the three known
///   values in practice.
/// * `user_locale == None` / unreadable -> fallback `zh-CN`.
#[must_use]
pub fn resolve_language(preference: &str, user_locale: Option<&str>) -> Language {
    match preference.trim() {
        "zh-CN" => Language::ZhCn,
        "en-US" => Language::EnUs,
        _ => resolve_system_language(user_locale),
    }
}

/// Resolve the `system` preference from a Windows user locale tag (e.g.
/// `zh-Hans-CN`, `en-US`). A `zh*` primary language selects `zh-CN`, any other
/// readable locale selects `en-US`, and an unavailable/empty locale falls back
/// to `zh-CN`.
#[must_use]
pub fn resolve_system_language(user_locale: Option<&str>) -> Language {
    match user_locale.map(str::trim) {
        Some(locale) if !locale.is_empty() => {
            let primary = locale
                .split(['-', '_'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if primary == "zh" {
                Language::ZhCn
            } else {
                Language::EnUs
            }
        }
        _ => Language::ZhCn,
    }
}

/// Read the Windows user locale tag (`GetUserDefaultLocaleName`, e.g.
/// `zh-Hans-CN`). Returns `None` when the locale is unavailable; callers then
/// apply the documented `zh-CN` fallback. Non-Windows builds return `None`.
#[allow(unsafe_code)] // documented Win32 FFI below; workspace lint is deny
#[must_use]
pub fn system_locale_tag() -> Option<String> {
    #[cfg(windows)]
    {
        // kernel32!GetUserDefaultLocaleName is available since Windows Vista and
        // is already loaded in every process. Declared directly so the GPUI
        // crate's pinned `windows-sys` feature set stays untouched.
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultLocaleName(locale_name: *mut u16, locale_name_length: i32) -> i32;
        }
        // LOCALE_NAME_MAX_LENGTH = 85.
        let mut buffer = [0u16; 85];
        // SAFETY: `buffer` is a writable stack array of at least
        // `LOCALE_NAME_MAX_LENGTH` UTF-16 code units; the API writes at most
        // that many including the trailing NUL and returns the count written.
        let written = unsafe {
            GetUserDefaultLocaleName(
                buffer.as_mut_ptr(),
                i32::try_from(buffer.len()).unwrap_or(85),
            )
        };
        if written <= 1 {
            return None;
        }
        let len = usize::try_from(written - 1).ok()?.min(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..len]))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Resolve the Host-projected preference against the OS locale and install it
/// as the active `i18n` catalog language. Called on every Host projection
/// applied to the view (`ShellView::set_state`) so a language switch takes
/// effect as soon as the Host echoes it back.
#[must_use]
pub fn apply_host_preference(preference: &str) -> Language {
    let locale = if preference.trim() == "zh-CN" || preference.trim() == "en-US" {
        None
    } else {
        system_locale_tag()
    };
    let language = resolve_language(preference, locale.as_deref());
    i18n::set_active_language(language);
    language
}

/// Host `status_kind` -> English template for the primary status bar kinds
/// covered by GPUI. The Chinese rendering comes from the shared `i18n` catalog
/// (each English template is a catalog msgid), so zh-CN stays identical to the
/// catalog wording. Any kind not listed here keeps the Host's raw English
/// `status_text` (`localize_status` fallback).
pub static STATUS_TEMPLATES: &[(&str, &str)] = &[
    // Startup / settings.
    (
        "startup-ready",
        "Runtime initialized. Config: {0}. Saved sessions discovered: {1}.",
    ),
    (
        "startup-recovered",
        "Recovered configuration from backup. Saved sessions: {0}. Backup: {1}",
    ),
    (
        "settings-close-confirm-enabled",
        "Session close confirmation is enabled.",
    ),
    (
        "settings-close-confirm-disabled",
        "Session close confirmation is disabled.",
    ),
    (
        "settings-quit-confirm-enabled",
        "Quit confirmation is enabled.",
    ),
    (
        "settings-quit-confirm-disabled",
        "Quit confirmation is disabled.",
    ),
    (
        "settings-debug-logging-enabled",
        "Debug logging enabled. Writing to {0}.",
    ),
    ("settings-debug-logging-disabled", "Debug logging disabled."),
    (
        "settings-terminal-saved",
        "Saved terminal settings: scrollback={0} lines, cap={1} cells.",
    ),
    (
        "settings-mcp-enabled",
        "MCP enabled. Starting local endpoint…",
    ),
    (
        "settings-mcp-disabled",
        "MCP is off. AI hosts cannot connect until you enable it.",
    ),
    (
        "settings-mcp-auto-approve-enabled",
        "MCP control requests will be approved automatically.",
    ),
    (
        "settings-mcp-auto-approve-disabled",
        "MCP control requests will ask for confirmation.",
    ),
    // Connection / auth lifecycle.
    ("session-connected", "Connected to {0}."),
    ("session-connecting", "Connecting to {0} ..."),
    (
        "session-pending-confirmation",
        "Waiting for confirmation to continue the connection to {0}.",
    ),
    ("session-connect-failed", "Could not connect to {0}."),
    (
        "session-worker-exited",
        "Session worker for `{0}` exited; reconnect the tab.",
    ),
    ("copied-connection-error", "Copied the connection error."),
    ("session-password-required", "Password required for {0}."),
    (
        "session-password-failed",
        "Could not connect to {0} with the supplied password.",
    ),
    ("session-reconnected", "Reconnected to {0}."),
    (
        "session-reopened",
        "Reopened the session for {0}, but the shell is not live.",
    ),
    (
        "session-reconnect-failed",
        "Could not reconnect the session.",
    ),
    (
        "session-hostkey-required",
        "Host key confirmation is required before reconnecting.",
    ),
    (
        "session-hostkey-confirmed-password",
        "Host key confirmed for {0}. Enter the password to continue.",
    ),
    (
        "session-hostkey-required-password",
        "Host key confirmation is required for {0} before the password prompt.",
    ),
    (
        "session-auth-required",
        "Authentication requires input before reconnecting.",
    ),
    ("session-disconnected", "Disconnected the runtime session."),
    ("session-connect-cancelled", "Connection cancelled."),
    (
        "session-connect-cancelled-target",
        "Cancelled the connection to {0}.",
    ),
    (
        "session-local-reconnect-unavailable",
        "Local terminal sessions cannot be reconnected. Open a new local tab with `+`.",
    ),
    (
        "session-local-disconnect-unavailable",
        "Local shell tabs have no remote connection to disconnect.",
    ),
    (
        "session-reconnect-unavailable",
        "There is no previous connection to reconnect.",
    ),
    (
        "session-reconnect-target-missing",
        "The saved session `{0}` no longer exists; cannot reconnect.",
    ),
    (
        "editor-prefilled",
        "Review the connection details before saving.",
    ),
    (
        "serial-parity-unsupported",
        "Serial parity {0} is not supported; choose None, Odd, or Even.",
    ),
    (
        "editor-serial-parity-unsupported",
        "Serial parity `{0}` is not supported; choose none, odd, or even.",
    ),
    (
        "session-save-manual-unavailable",
        "Only manually created connections can be saved here.",
    ),
    (
        "session-save-provider-unavailable",
        "Plugin-provided sessions cannot be saved as connection profiles.",
    ),
    (
        "connection-encoding-unavailable",
        "Character encoding can only be changed on a connected SSH, Telnet, or serial terminal.",
    ),
    (
        "connection-encoding-changed",
        "Character encoding set to {0}.",
    ),
    (
        "settings-new-page-quick-connect-enabled",
        "New pages will show Quick Connect.",
    ),
    (
        "settings-new-page-quick-connect-disabled",
        "New pages will open directly in the local shell.",
    ),
    ("quick-connect-serial-ports", "Found {0} serial port(s)."),
    (
        "quick-connect-serial-ports-failed",
        "Could not list serial ports: {0}",
    ),
    (
        "session-draft-created",
        "Created a runtime-backed session draft.",
    ),
    (
        "session-hostkey-canceled",
        "Canceled host key confirmation. Nothing was saved or connected.",
    ),
    (
        "session-password-canceled",
        "Canceled the password prompt. The connection was not started.",
    ),
    (
        "session-hostkey-trusted-once",
        "Trusted the presented host key for {0} for this session only. Reconnecting.",
    ),
    (
        "session-hostkey-replaced",
        "Replaced the stored host key for {0} in `{1}` and reconnecting.",
    ),
    (
        "session-hostkey-saved",
        "Saved the presented host key for {0} to `{1}` and reconnecting.",
    ),
    // Serial advanced strip operations.
    ("serial-hex-toggled", "HEX display enabled."),
    ("serial-hex-cleared", "Cleared the serial HEX log."),
    ("serial-hex-newline-updated", "HEX send newline set to {0}."),
    (
        "serial-hex-newline-invalid",
        "Unknown HEX send newline `{0}` (expected cr, lf or crlf).",
    ),
    ("serial-hex-sent", "Sent {0} hex byte(s)."),
    ("serial-break-sent", "Sent BREAK to the serial device."),
    ("serial-dtr-updated", "DTR enabled."),
    ("serial-rts-updated", "RTS enabled."),
    (
        "serial-operation-unavailable",
        "{0} requires a connected serial session.",
    ),
    // Known error envelopes. The parameter (raw Host detail) stays verbatim.
    ("auth-prompt-error", "Authentication failed: {0}"),
    (
        "local-terminal-start-failed",
        "Could not start the local shell `{0}`: {1}",
    ),
    (
        "local-terminal-attach-failed",
        "Could not open the local terminal: {0}",
    ),
    ("quick-connect-error", "Quick Connect error: {0}"),
    // MCP control.
    ("mcp-consent-awaiting", "Waiting for approval…"),
    (
        "mcp-control-granted",
        "AI control is active. Exit from the badge at the top of the terminal.",
    ),
    ("mcp-control-denied", "AI control request was denied."),
    (
        "mcp-control-exited",
        "AI control ended. The agent must request control again.",
    ),
    // Terminal size / logging.
    ("terminal-resized", "Resized runtime terminal to {0}."),
    ("logging-started", "Logging terminal output to `{0}` ({1})."),
    ("logging-stopped", "Stopped {1} logging. Log file: `{0}`."),
    // ------------------------------------------------------------------
    // Stage D / S3: broader curated primary status coverage. Each English
    // template is verbatim the Host's raw `status_text` wording (so en-US
    // matches the Host fallback); the zh-CN copy comes from the shared i18n
    // catalog. Raw error details in parameters/boundaries stay verbatim.
    // ------------------------------------------------------------------
    // Tabs, panes and splits.
    ("tab-new", "Opened a new tab."),
    ("tab-activated", "Activated tab `{0}`."),
    ("tab-activated-new", "Activated tab `{0}`."),
    ("tab-renamed", "Renamed tab to `{0}`."),
    ("tab-duplicated", "Duplicated session as `{0}`."),
    ("tab-moved-pane", "Moved tab to pane {0}."),
    (
        "tab-close-confirm",
        "Confirm closing tab `{0}`: the session is still active.",
    ),
    ("tab-close-canceled", "Canceled the tab close confirmation."),
    (
        "tab-duplicate-auth-needed",
        "Authenticate the new session to finish duplicating.",
    ),
    ("tabs-close-none", "No tabs matched the close request."),
    (
        "tabs-close-confirm",
        "Confirm closing {0} tab(s): {1} still active connection(s).",
    ),
    ("pane-focused", "Focused pane {0}."),
    ("pane-closed", "Closed pane {0}."),
    ("split-workspace", "Split workspace {0}."),
    ("split-pane", "Split pane {0} {1}."),
    (
        "split-auth-drag-needed",
        "Authenticate the new session, then drag the tab to split.",
    ),
    (
        "split-auth-menu-needed",
        "Authenticate the new session, then choose Split again.",
    ),
    // Input sync.
    ("input-sync-paused", "Input sync paused; the group is kept."),
    ("input-sync-resumed", "Input sync resumed."),
    (
        "input-sync-stopped",
        "Stopped input sync for {0} session(s).",
    ),
    ("input-sync-member-on", "`{0}` joined input sync."),
    ("input-sync-member-off", "`{0}` left input sync."),
    // Transfers (SFTP queue).
    ("transfer-paused", "Paused transfer `{0}`."),
    ("transfer-resumed", "Resumed transfer `{0}`."),
    ("transfer-cancelled", "Cancelled transfer `{0}`."),
    ("transfer-removed", "Removed transfer `{0}` from the queue."),
    (
        "transfer-requeued",
        "Re-queued transfer `{0}` for another attempt.",
    ),
    (
        "transfer-not-paused",
        "Transfer `{0}` is not paused, so it was not resumed.",
    ),
    (
        "transfer-not-pausable",
        "Transfer `{0}` is not queued or running, so it was not paused.",
    ),
    (
        "transfer-not-failed",
        "Only failed transfers can be retried; `{0}` is {1}.",
    ),
    (
        "transfer-already-terminal",
        "Transfer `{0}` is already {1}, so it was not cancelled.",
    ),
    (
        "transfer-retries-exhausted",
        "Transfer `{0}` already used its {1} retries.",
    ),
    (
        "transfers-nothing-to-pause",
        "No queued or running transfers to pause.",
    ),
    (
        "transfers-nothing-to-resume",
        "No paused transfers to resume.",
    ),
    (
        "transfers-none-completed",
        "No completed transfers to clear.",
    ),
    ("transfers-paused-all", "Paused {0} transfer(s)."),
    ("transfers-resumed-all", "Resumed {0} transfer(s)."),
    ("transfers-cleared", "Cleared {0} completed transfer(s)."),
    // Terminal clipboard / selection / scrollback.
    (
        "terminal-copied-visible",
        "Copied {0} characters from the visible terminal view into the app clipboard.",
    ),
    (
        "terminal-copied-visible-empty",
        "Copied visible terminal view, but it was empty.",
    ),
    (
        "terminal-copied-line",
        "Copied {0} characters from the current line.",
    ),
    (
        "terminal-copied-selection",
        "Copied {0} characters from the terminal selection.",
    ),
    (
        "terminal-selected-screen",
        "Selected {0} characters from the visible screen.",
    ),
    (
        "terminal-selected-all",
        "Selected {0} characters from the terminal.",
    ),
    (
        "terminal-scrolled-back",
        "Terminal scrolled back {0} line(s) into scrollback.",
    ),
    ("terminal-cleared", "Cleared the visible terminal view."),
    (
        "terminal-scrollback-cleared",
        "Cleared terminal scrollback. Live screen kept.",
    ),
    ("terminal-scrollback-empty", "Scrollback is already empty."),
    (
        "terminal-line-empty",
        "Copied the current line, but it was empty.",
    ),
    ("terminal-select-none", "No active terminal to select."),
    ("terminal-screen-empty", "Visible screen is empty."),
    ("terminal-scroll-none", "No active terminal to scroll."),
    (
        "terminal-scrolled-bottom",
        "Terminal scrolled to the live bottom.",
    ),
    (
        "terminal-scroll-top",
        "Terminal is already at the top of the scrollback buffer.",
    ),
    ("terminal-copy-none", "No terminal selection to copy."),
    (
        "terminal-clipboard-empty",
        "Terminal clipboard is empty, so nothing was pasted.",
    ),
    (
        "clipboard-empty-paste",
        "Clipboard is empty, so nothing was pasted.",
    ),
    (
        "terminal-paste-blocked-multiline",
        "Multi-line paste is blocked in Settings → Terminal.",
    ),
    // Settings.
    (
        "settings-saved",
        "Saved settings (app theme={0}, accent={1}).",
    ),
    // ---- Stage E: full Host status-kind coverage (ported from
    // `ui/text_formats.slint` + the new tunnel statuses) ------------------
    (
        "appearance-fallback-font-picker-unavailable",
        "No display server was found; type the fallback font file path instead.",
    ),
    (
        "appearance-font-picker-unavailable",
        "No display server was found; type the font file path instead.",
    ),
    (
        "auth-key-selection-required",
        "Select a managed private key or browse for a key file.",
    ),
    (
        "auth-keyboard-round-pending",
        "Submit the keyboard-interactive round first.",
    ),
    (
        "auth-managed-key-error",
        "Cannot prepare the managed key: {0}",
    ),
    ("auth-password-empty", "Password must not be empty."),
    (
        "auth-prompt-canceled",
        "Canceled the authentication prompt. The connection was not started.",
    ),
    (
        "auth-remember-password-failed",
        "Could not remember the password: {0}",
    ),
    (
        "auth-target-gone",
        "The connection target is gone; open the session again.",
    ),
    ("clipboard-copied-local", "Copied {0} local entry."),
    ("clipboard-copied-remote", "Copied {0} remote entry."),
    ("clipboard-copy-error", "File clipboard copy failed: {0}"),
    ("clipboard-cut-local", "Cut {0} local entry."),
    ("clipboard-cut-remote", "Cut {0} remote entry."),
    (
        "clipboard-download-error",
        "File clipboard download failed: {0}",
    ),
    ("clipboard-empty", "The file clipboard is empty."),
    (
        "clipboard-remote-entries-missing",
        "The copied remote entries are no longer listed.",
    ),
    (
        "clipboard-select-local-copy",
        "Select local entries before copying.",
    ),
    (
        "clipboard-upload-error",
        "File clipboard upload failed: {0}",
    ),
    ("editor-auth-test-failed", "Auth test failed: {0}"),
    (
        "editor-auth-test-hint",
        "Run Auth Test to validate the current editor fields without saving.",
    ),
    ("editor-closed", "Closed Session Editor."),
    ("editor-continued", "Continued editing the session."),
    (
        "editor-discard-confirm",
        "Discard unsaved session editor changes?",
    ),
    ("editor-folder-target", "Editor target folder: {0}"),
    (
        "editor-key-selected",
        "Selected managed key `{0}` for this session.",
    ),
    (
        "editor-plugin-key-selected",
        "Selected plugin key `{0}` for this session.",
    ),
    (
        "editor-loaded",
        "Loaded saved session `{0}` into the editor.",
    ),
    ("editor-login-script-failed", "Login script stopped: {0}"),
    ("editor-login-script-finished", "Login script finished."),
    (
        "editor-login-script-started",
        "Running the login script for this session.",
    ),
    ("editor-login-step-added", "Added a login script {0} step."),
    ("editor-login-step-deleted", "Deleted a login script step."),
    (
        "editor-login-step-duplicated",
        "Duplicated a login script step.",
    ),
    (
        "editor-login-step-updated",
        "Updated the login script {0} step.",
    ),
    (
        "editor-login-steps-moved",
        "Reordered the login script steps.",
    ),
    (
        "editor-proxy-selected",
        "Selected managed proxy `{0}` for this session.",
    ),
    ("editor-saved", "Saved session editor changes into `{0}`."),
    (
        "editor-started",
        "Session editor cleared. Fill in the fields to create a saved session.",
    ),
    ("editor-submit-failed", "Could not save: {0}"),
    ("editor-tunnel-added", "Added {0} tunnel {1}."),
    (
        "editor-tunnel-duplicated",
        "Duplicated a tunnel configuration.",
    ),
    ("editor-tunnel-removed", "Deleted a tunnel configuration."),
    ("editor-tunnel-updated", "Updated tunnel {0}."),
    (
        "editor-tunnels-cleared",
        "Cleared all editor tunnel forwards.",
    ),
    (
        "folder-defaults-editing",
        "Editing defaults for `{0}`. Changes apply to terminals opened afterwards.",
    ),
    ("folder-defaults-invalid-field", "{0}: {1}"),
    (
        "folder-defaults-logging-format-invalid",
        "Format: format must be `raw` or `sanitized`.",
    ),
    (
        "folder-defaults-logging-toggle-invalid",
        "Session logging: `{0}` is not `on` or `off`.",
    ),
    ("folder-defaults-not-number", "{0} must be a whole number."),
    (
        "folder-defaults-opened",
        "Opened folder defaults for `{0}`.",
    ),
    ("folder-defaults-out-of-range", "{0} must be between {1}."),
    (
        "folder-defaults-reset",
        "Cleared every override for this folder; Save persists the reset.",
    ),
    ("folder-defaults-saved", "Saved folder defaults for `{0}`."),
    (
        "folder-defaults-saved-detail",
        "Saved folder defaults for `{0}`. New terminals use them; open ones keep their theme.",
    ),
    (
        "folder-defaults-unknown-scheme",
        "Unknown color scheme id `{0}`.",
    ),
    (
        "host-key-clipboard-unavailable",
        "Could not access the system clipboard; select the details manually.",
    ),
    (
        "host-key-details-copied",
        "Copied the host key details ({0} chars) to the clipboard.",
    ),
    ("host-key-removed", "Removed the saved host key for {0}."),
    ("host-key-selected", "Selected host key {0} ({1})."),
    ("host-keys-add-empty", "Paste a host key entry first."),
    ("host-keys-add-failed", "Could not add the entry: {0}"),
    (
        "host-keys-add-opened",
        "Paste a `host:port` entry with an OpenSSH public key or a SHA256 fingerprint.",
    ),
    (
        "host-keys-add-persist-failed",
        "Could not save the host key: {0}",
    ),
    ("host-keys-added", "Added the saved host key for {0}."),
    ("host-keys-cleared", "Cleared all saved host keys."),
    ("host-keys-closed", "Closed host keys manager."),
    (
        "host-keys-edit-opened",
        "Editing the saved host key for {0}.",
    ),
    ("host-keys-edited", "Updated the saved host key for {0}."),
    ("host-keys-export-failed", "Export failed: {0}"),
    (
        "host-keys-export-path-empty",
        "Choose a destination file first.",
    ),
    ("host-keys-exported", "Exported host keys to `{0}`."),
    ("host-keys-import-failed", "Import failed: {0}"),
    (
        "host-keys-import-opened",
        "Choose a `known_hosts` file to import.",
    ),
    (
        "host-keys-import-path-empty",
        "Choose a `known_hosts` file to import.",
    ),
    (
        "host-keys-import-persist-failed",
        "Import failed to persist: {0}",
    ),
    (
        "host-keys-import-read-failed",
        "Import failed to read `{0}`: {1}",
    ),
    (
        "host-keys-imported-with-skips",
        "Imported {0} host key; skipped lines: {1}",
    ),
    (
        "host-keys-opened",
        "Host keys manager opened with {0} persisted host key group.",
    ),
    (
        "input-sync-ai-opt-out",
        "AI input turned off input sync for `{0}`.",
    ),
    ("local-copied-path", "Copied `{0}`."),
    ("local-copied-paths", "Copied local path(s)."),
    (
        "local-delete-failed",
        "Deleted {0} local entries, but some failed: {1}",
    ),
    (
        "local-delete-requires-selection",
        "Select local entries before deleting them.",
    ),
    ("local-deleted", "Deleted {0} local entries."),
    ("local-dir-error", "Could not load the local directory: {0}"),
    (
        "local-dir-loaded",
        "Loaded local directory `{0}` ({1} items).",
    ),
    (
        "local-file-selected",
        "Selected local file `{0}`. Drag it to the remote pane or use Upload.",
    ),
    ("local-hidden-hidden", "Local hidden files are now hidden."),
    ("local-hidden-shown", "Local hidden files are now shown."),
    ("local-open-error", "Could not open the local path: {0}"),
    ("local-root", "Already at the local filesystem root."),
    ("local-unknown-sort", "Unknown local sort column `{0}`."),
    (
        "logging-format-raw",
        "Global logging format set to raw transcript. Save logging settings to persist.",
    ),
    (
        "logging-format-sanitized",
        "Global logging format set to sanitized text. Save logging settings to persist.",
    ),
    (
        "logging-no-session",
        "Open a session before starting terminal logging.",
    ),
    ("logging-notice", "Logging notice: {0}"),
    ("logging-saved", "Saved global logging policy: {0}."),
    (
        "logging-toggle",
        "Global logging is now {0}. Save logging settings to persist this policy.",
    ),
    ("panel-layout-error", "Panel layout error: {0}"),
    (
        "private-key-clipboard-unavailable",
        "Could not access the system clipboard; select the key text manually.",
    ),
    ("private-key-copy-failed", "Copy failed: {0}"),
    (
        "private-key-deploy-exit-failed",
        "Deploy command failed on {0} with exit status {1}.",
    ),
    ("private-key-deploy-failed", "Deploy failed: {0}"),
    (
        "private-key-deploy-no-targets",
        "No live SSH session is available to deploy to. Open an SSH session first.",
    ),
    ("private-key-deploy-ready", "Ready to deploy to {0}."),
    (
        "private-key-deploy-requires-session",
        "Deploy requires an active session to the target host.",
    ),
    (
        "private-key-deploy-requires-ssh",
        "Deploy requires an SSH session; the active tab is a local terminal.",
    ),
    (
        "private-key-deploy-session-gone",
        "The active session is gone.",
    ),
    ("private-key-deploy-target", "Deploy target set to {0}."),
    (
        "private-key-deploy-target-failed",
        "Deploy failed on {0}: {1}",
    ),
    (
        "private-key-deployed",
        "Deployed `{0}` to {1} (idempotent append, exit status 0).",
    ),
    ("private-key-dialog-failed", "Dialog failed: {0}"),
    ("private-key-export-failed", "Export failed: {0}"),
    (
        "private-key-export-path-empty",
        "Choose a destination file first.",
    ),
    (
        "private-key-export-requires-selection",
        "Select a managed key to export its public key.",
    ),
    ("private-key-exported", "Exported the public key to `{0}`."),
    ("private-key-file-saved", "Saved to `{0}`."),
    ("private-key-generate-failed", "Key generation failed: {0}"),
    (
        "private-key-generate-opened",
        "Generate a new managed key: choose the algorithm, then confirm the passphrase.",
    ),
    (
        "private-key-generate-passphrase-mismatch",
        "The passphrase confirmation does not match.",
    ),
    ("private-key-generated", "Generated `{0}` ({1})."),
    ("private-key-import-failed", "Import failed: {0}"),
    (
        "private-key-import-opened",
        "Import an OpenSSH private key from a file or paste its text.",
    ),
    (
        "private-key-import-path-empty",
        "Enter or browse a private key file path first.",
    ),
    (
        "private-key-import-read-failed",
        "Failed to read `{0}`: {1}",
    ),
    (
        "private-key-import-text-empty",
        "Paste an OpenSSH private key first.",
    ),
    ("private-key-imported", "Imported `{0}` ({1})."),
    (
        "private-key-passphrase-forget-failed",
        "Cannot forget passphrase: {0}",
    ),
    (
        "private-key-passphrase-forgotten",
        "Forgot the saved passphrase for `{0}`.",
    ),
    (
        "private-key-passphrase-save-failed",
        "Cannot save passphrase: {0}",
    ),
    (
        "private-key-passphrase-saved",
        "Passphrase saved for `{0}` (validated against the stored key).",
    ),
    (
        "private-key-public-copied",
        "Copied the derived public key ({0} chars) to the clipboard.",
    ),
    (
        "private-key-remove-confirm",
        "Confirm removal of `{0}` in the Danger Zone.",
    ),
    ("private-key-remove-failed", "Remove failed: {0}"),
    ("private-key-removed", "Removed managed key `{0}`."),
    ("private-key-rename-failed", "Rename failed: {0}"),
    ("private-key-renamed", "Renamed managed key to `{0}`."),
    ("private-key-selected", "Selected managed key `{0}`."),
    ("private-key-test-failed", "Key test failed: {0}"),
    ("private-key-test-passed", "Key test passed for `{0}`."),
    (
        "private-key-test-requires-selection",
        "Select a managed key first.",
    ),
    ("private-keys-closed", "Closed private keys manager."),
    (
        "private-keys-opened",
        "Private keys manager opened with {0} managed key.",
    ),
    (
        "proxies-clear-from-sessions-failed",
        "Cannot update saved sessions: {0}",
    ),
    (
        "proxies-cleared-from-sessions",
        "Cleared proxy `{0}` from {1} saved session; they now use No Proxy.",
    ),
    ("proxies-closed", "Closed proxy manager."),
    ("proxies-delete-failed", "Delete failed: {0}"),
    ("proxies-deleted", "Deleted proxy profile `{0}`."),
    ("proxies-duplicate-failed", "Duplicate failed: {0}"),
    (
        "proxies-duplicate-plugin-managed",
        "This proxy profile is managed by its plugin and cannot be duplicated here.",
    ),
    (
        "proxies-duplicate-password-missing",
        "Duplicate saved without its password: {0}",
    ),
    (
        "proxies-duplicate-requires-selection",
        "Select a proxy profile to duplicate.",
    ),
    ("proxies-duplicated", "Duplicated proxy profile as `{0}`."),
    (
        "proxies-edit-plugin-managed",
        "This proxy profile is managed by its plugin and cannot be edited here.",
    ),
    (
        "proxies-edit-requires-selection",
        "Select a proxy profile to edit.",
    ),
    ("proxies-editing", "Editing proxy profile `{0}`."),
    (
        "proxies-editor-discarded",
        "Discarded proxy editor changes.",
    ),
    ("proxies-new-draft", "New proxy profile draft."),
    (
        "proxies-no-references",
        "No saved session references `{0}` anymore.",
    ),
    (
        "proxies-opened",
        "Proxy manager opened with {0} managed profile.",
    ),
    (
        "proxies-remove-blocked",
        "Cannot delete `{0}`: used by saved sessions {1}. Set them to No Proxy first.",
    ),
    (
        "proxies-remove-confirm",
        "Confirm deleting proxy profile `{0}`.",
    ),
    (
        "proxies-remove-requires-selection",
        "Select a proxy profile to delete.",
    ),
    ("proxies-save-failed", "Cannot save proxy profile: {0}"),
    (
        "proxies-saved-changes",
        "Saved proxy profile changes; all referencing sessions use them.",
    ),
    ("proxies-saved-new", "Saved the new proxy profile."),
    ("proxies-selected", "Selected proxy profile `{0}`."),
    (
        "proxies-test-config-failed",
        "Test failed before connecting: {0}",
    ),
    ("proxies-test-failed", "Test failed: {0}"),
    (
        "proxies-test-in-progress",
        "A proxy test is already running.",
    ),
    ("proxies-test-passed", "Test passed: {0} answered from {1}."),
    (
        "proxies-test-requires-selection",
        "Select a proxy profile to test.",
    ),
    (
        "proxies-test-spawn-failed",
        "Test could not start its worker thread: {0}",
    ),
    (
        "proxies-test-worker-unavailable",
        "Test is unavailable: the proxy-test worker was not started.",
    ),
    ("proxies-testing", "Testing {0} at {1}…"),
    ("quick-command-deleted", "Deleted quick command `{0}`."),
    (
        "quick-command-duplicated",
        "Duplicated quick command as `{0}`.",
    ),
    ("quick-command-missing", "Quick command not found."),
    (
        "quick-command-no-active-terminal",
        "Open a connected terminal before running quick command `{0}`.",
    ),
    (
        "quick-command-persist-failed",
        "Could not save quick command `{0}`: {1}",
    ),
    ("quick-command-reordered", "Moved quick command `{0}`."),
    (
        "quick-command-run-failed",
        "Failed to run quick command `{0}`: {1}",
    ),
    ("quick-command-sent", "Ran quick command `{0}`."),
    (
        "quick-command-terminal-not-connected",
        "Connect the terminal before running quick command `{0}`.",
    ),
    (
        "quick-connect-activated",
        "Activated the Quick Connect page.",
    ),
    ("quick-connect-closed", "Closed the Quick Connect layer."),
    ("quick-connect-copied", "Copied `{0}` to the clipboard."),
    (
        "quick-connect-history",
        "{0} recorded target(s); keep up to {1}.",
    ),
    (
        "quick-connect-history-cleared",
        "Cleared {0} Quick Connect history entry.",
    ),
    ("quick-connect-opened", "Opened the Quick Connect page."),
    (
        "quick-connect-persist-failed",
        "Failed to persist Quick Connect state: {0}",
    ),
    (
        "session-connect-timeout",
        "The connection attempt to {0} timed out.",
    ),
    (
        "session-deleted",
        "Deleted saved session `{0}` and persisted the updated config.",
    ),
    (
        "session-duplicated",
        "Duplicated saved session `{1}` as `{0}`.",
    ),
    (
        "session-folder-collapsed",
        "Collapsed saved-session folder `{0}`.",
    ),
    (
        "session-folder-created",
        "Created folder `{0}` under `{1}` and selected it for the editor.",
    ),
    (
        "session-folder-created-root",
        "Created folder `{0}` in the session tree root and persisted the updated config.",
    ),
    (
        "session-folder-expanded",
        "Expanded saved-session folder `{0}`.",
    ),
    (
        "session-folder-selected",
        "Selected saved-session folder `{0}`.",
    ),
    (
        "session-live-shell-closed",
        "The active live shell closed while the terminal was refreshing.",
    ),
    ("session-moved", "Moved saved session `{0}` to `{1}`."),
    (
        "session-new-in-folder",
        "New session will be saved into the selected folder.",
    ),
    ("session-renamed", "Renamed saved session `{0}`."),
    (
        "session-saved",
        "Saved active runtime session as `{0}`. Config now has {1} saved session(s).",
    ),
    ("session-search-cleared", "Session search cleared."),
    (
        "session-search-filtering",
        "Filtering saved sessions for `{0}`.",
    ),
    ("session-selected", "Selected saved session: {0}"),
    (
        "session-selection-cleared",
        "Cleared the saved-session selection.",
    ),
    (
        "session-sftp-transport-closed",
        "The SFTP connection was closed. {0}",
    ),
    (
        "session-shell-not-live",
        "Connected to {0}, but the shell is not live. Reconnect or check the worker log.",
    ),
    (
        "session-tree-node-missing",
        "Saved-session tree node `{0}` was not found.",
    ),
    (
        "session-updated",
        "Updated saved session `{0}` from the active runtime session.",
    ),
    (
        "sessions-reloaded",
        "Reloaded saved sessions from config.toml. Saved sessions discovered: {0}.",
    ),
    (
        "settings-sftp-invalid-parallel-transfers",
        "The number of parallel SFTP transfers must be between 1 and 16.",
    ),
    (
        "settings-sftp-saved",
        "SFTP transfers now run {0} at a time.",
    ),
    (
        "sftp-breadcrumb-missing",
        "That SFTP breadcrumb is no longer available.",
    ),
    (
        "sftp-chmod-applied",
        "Applied chmod {0} to `{1}` through SFTP.",
    ),
    (
        "sftp-chmod-failed",
        "Changed permissions on {0} remote entries, but some failed: {1}",
    ),
    (
        "sftp-chmod-requires-selection",
        "Select an SFTP entry before changing permissions.",
    ),
    (
        "sftp-conflict-canceled",
        "Kept {0} conflicting path skipped.",
    ),
    (
        "sftp-conflict-rerun",
        "Re-running the transfer with `{0}` for {1} conflicting path.",
    ),
    ("sftp-copied-path", "Copied `{0}`."),
    ("sftp-copied-paths", "Copied {0} path."),
    (
        "sftp-delete-failed",
        "Deleted {0} remote entries, but some failed: {1}",
    ),
    (
        "sftp-delete-requires-selection",
        "Select an SFTP entry before deleting it.",
    ),
    ("sftp-deleted", "Deleted `{0}` through SFTP."),
    ("sftp-deleted-batch", "Deleted {0} remote entries."),
    ("sftp-download-error", "SFTP download error: {0}"),
    (
        "sftp-download-path-empty",
        "Local download path must not be empty.",
    ),
    (
        "sftp-download-queued",
        "Queued {0} download job into `{1}`.",
    ),
    (
        "sftp-download-requires-selection",
        "Select an SFTP entry before downloading it.",
    ),
    (
        "sftp-downloaded",
        "Downloaded `{0}` to `{1}` through the live SFTP backend.",
    ),
    (
        "sftp-drag-no-local-paths",
        "The drag payload has no local paths.",
    ),
    (
        "sftp-dropped-no-local-paths",
        "The dropped transfer has no local file paths.",
    ),
    (
        "sftp-folder-name-empty",
        "New SFTP folder name must not be empty.",
    ),
    ("sftp-hidden-hidden", "SFTP hidden files are now hidden."),
    ("sftp-hidden-shown", "SFTP hidden files are now shown."),
    (
        "sftp-mkdir-created",
        "Created remote directory `{0}` through SFTP.",
    ),
    (
        "sftp-move-cleanup-failed",
        "Uploaded, but removing {0} of {1} local sources failed.",
    ),
    (
        "sftp-move-cleanup-moved",
        "Moved {0} local entry to the remote pane.",
    ),
    (
        "sftp-move-cleanup-remote-failed",
        "Uploaded, but the remote source cleanup failed: {0}",
    ),
    ("sftp-name-empty", "New SFTP name must not be empty."),
    (
        "sftp-no-pending-conflict",
        "There is no pending conflict to resolve.",
    ),
    ("sftp-not-ready", "SFTP is not ready. Cannot continue {0}."),
    (
        "sftp-open-requires-selection",
        "Select an SFTP entry before opening it.",
    ),
    (
        "sftp-properties-requires-selection",
        "Select an SFTP entry before opening its properties.",
    ),
    (
        "sftp-remote-chmod-queued",
        "Queued chmod {0} for {1} remote entry.",
    ),
    (
        "sftp-remote-copy-queued",
        "Queued {0} remote copy job into `{1}`.",
    ),
    (
        "sftp-remote-delete-queued",
        "Queued a delete of {0} remote entry.",
    ),
    (
        "sftp-remote-edit-cancel-missing",
        "No active remote edit session to cancel. Start remote edit first.",
    ),
    (
        "sftp-remote-edit-canceled",
        "Canceled remote edit for `{0}` and removed temp file `{1}`.",
    ),
    (
        "sftp-remote-edit-canceled-error",
        "Canceled remote edit for `{0}`, but the temp file could not be removed: {1}",
    ),
    (
        "sftp-remote-edit-canceled-gone",
        "Canceled remote edit for `{0}`. Temp file was already gone.",
    ),
    (
        "sftp-remote-edit-download-error",
        "SFTP remote edit download error: {0}",
    ),
    ("sftp-remote-edit-loading", "Loading `{0}` for editing…"),
    (
        "sftp-remote-edit-ready",
        "Remote edit ready for `{0}`. Edit local temp file `{1}` and then save remote edit.",
    ),
    (
        "sftp-remote-edit-requires-file",
        "Select an SFTP file before starting remote edit.",
    ),
    (
        "sftp-remote-edit-save-missing",
        "No active remote edit session to save. Start remote edit first.",
    ),
    (
        "sftp-remote-edit-saved",
        "Saved remote edit `{0}` from local temp file `{1}`.",
    ),
    (
        "sftp-remote-edit-upload-error",
        "SFTP remote edit upload error: {0}",
    ),
    (
        "sftp-remote-move-queued",
        "Queued a move of {0} entry into `{1}`.",
    ),
    (
        "sftp-rename-requires-selection",
        "Select an SFTP entry before renaming it.",
    ),
    ("sftp-renamed", "Renamed `{0}` to `{1}` through SFTP."),
    (
        "sftp-select-local-move",
        "Select local entries before moving.",
    ),
    (
        "sftp-select-local-upload",
        "Select local entries before uploading.",
    ),
    (
        "sftp-select-remote-chmod",
        "Select remote entries before changing permissions.",
    ),
    (
        "sftp-select-remote-copy",
        "Select remote entries before copying.",
    ),
    (
        "sftp-select-remote-delete",
        "Select remote entries before deleting.",
    ),
    (
        "sftp-select-remote-download",
        "Select remote entries before downloading.",
    ),
    ("sftp-sorted", "Sorted SFTP entries by {0}."),
    ("sftp-transfer-failed", "SFTP transfer failed: {0}"),
    (
        "sftp-tree-downloaded",
        "Downloaded tree `{0}` through SFTP.",
    ),
    ("sftp-tree-uploaded", "Uploaded tree `{0}` through SFTP."),
    (
        "sftp-unavailable-local",
        "SFTP is unavailable for local terminal sessions.",
    ),
    (
        "sftp-unknown-menu-action",
        "Unknown SFTP menu action `{0}`.",
    ),
    (
        "sftp-unknown-sort-column",
        "Unknown SFTP sort column `{0}`.",
    ),
    ("sftp-upload-error", "SFTP upload error: {0}"),
    (
        "sftp-upload-path-empty",
        "Local upload path must not be empty.",
    ),
    ("sftp-upload-queued", "Queued {0} upload job into `{1}`."),
    (
        "sftp-uploaded",
        "Uploaded `{0}` to `{1}` through the live SFTP backend.",
    ),
    (
        "tab-activated-loading-sftp",
        "Activated tab `{0}`. Loading SFTP listing…",
    ),
    ("tab-switched-sftp", "Switched tab `{0}` to SFTP."),
    ("tab-switched-terminal", "Switched tab `{0}` to Terminal."),
    (
        "terminal-appearance-saved",
        "Saved the global terminal appearance defaults.",
    ),
    (
        "terminal-poll-empty",
        "Polled the active terminal, but no new output was available.",
    ),
    (
        "terminal-search-empty",
        "No matches for `{0}` in the visible terminal.",
    ),
    (
        "terminal-search-found",
        "Found {1} match for `{0}` in the visible terminal.",
    ),
    ("terminal-search-invalid", "Search failed: {0}"),
    ("terminal-search-prompt", "Find in terminal"),
    (
        "transfer-retry-failed",
        "Could not retry transfer `{0}`: the transfer worker is unavailable.",
    ),
    (
        "transfer-retry-unavailable",
        "Transfer `{0}` has no retained job details, so it was not retried.",
    ),
    (
        "tunnel-add-load-failed",
        "Could not load the saved session for tunnel editing: {0}",
    ),
    ("tunnel-add-missing", "Saved session `{0}` was not found."),
    (
        "tunnel-add-no-selection",
        "Select a saved session before adding a tunnel.",
    ),
    (
        "tunnel-connect-first",
        "Connect the session before starting tunnel `{0}`.",
    ),
    (
        "tunnel-no-active-session",
        "No active session to start a tunnel on.",
    ),
    (
        "tunnel-not-provisioned",
        "Tunnel `{0}` is configured, but port forwarding is not available.",
    ),
    ("tunnel-unknown", "Unknown tunnel `{0}`."),
    ("tunnel-not-running", "Tunnel `{0}` is not running."),
    // Stage E tunnel start/stop statuses (runtime/tunnels.rs).
    ("tunnel-already-running", "Tunnel `{0}` is already running."),
    (
        "tunnel-unavailable",
        "No live SessionWorker connection for this session; SSH port forwarding is unavailable.",
    ),
    ("tunnel-started", "Started tunnel `{0}`."),
    ("tunnel-start-failed", "Could not start tunnel `{0}`: {1}"),
    ("tunnel-stopped", "Stopped tunnel `{0}`."),
    ("tunnel-stop-failed", "Could not stop tunnel `{0}`: {1}"),
    (
        "tunnel-starting",
        "Starting tunnel `{0}`; waiting for the forwarder to listen.",
    ),
    ("tunnel-stopping", "Stopping tunnel `{0}` ..."),
    // Stage F: remote forward refused by the SSH server (no fallback tried).
    (
        "tunnel-remote-forward-refused",
        "The SSH server refused the remote forward `{0}`: {1} No fallback forward was attempted.",
    ),
    // Stage E Quick Commands groups / local terminal (runtime/quick_commands.rs).
    ("quick-command-group-saved", "Saved group `{0}`."),
    (
        "quick-command-group-updated",
        "Renamed group `{1}` to `{0}`.",
    ),
    (
        "quick-command-group-deleted",
        "Deleted group `{0}`. {1} quick command(s) moved to Ungrouped.",
    ),
    ("quick-command-group-reordered", "Moved group `{0}`."),
    (
        "quick-command-group-missing",
        "Quick command group not found.",
    ),
    (
        "quick-command-group-persist-failed",
        "Could not save quick command groups: {1}",
    ),
    (
        "quick-command-moved-to-group",
        "Moved quick command `{0}` to group `{1}`.",
    ),
    (
        "quick-command-moved-to-ungrouped",
        "Moved quick command `{0}` to Ungrouped.",
    ),
    (
        "quick-command-already-in-group",
        "Quick command `{0}` is already in `{1}`.",
    ),
    ("quick-command-saved", "Saved quick command `{0}`."),
    ("quick-command-updated", "Updated quick command `{0}`."),
    // Host MCP listener lifecycle (windows.rs legacy Slint path; only the
    // bind port is projected as a parameter, so the zh copy avoids inventing
    // the host address; en-US keeps the Host sentence verbatim).
    (
        "mcp-listener-ready",
        "MCP HTTP/SSE server ready on port {0} (/mcp; SSE: /sse).",
    ),
    // Plugin management (Tools -> Plugin Manager).
    ("plugin-installing", "Installing plugin…"),
    ("plugin-installed", "Installed plugin `{0}`."),
    ("plugin-install-failed", "Could not install plugin: {0}"),
    ("plugin-refreshing", "Scanning installed plugins…"),
    ("plugin-refreshed", "Plugins rescanned: {0} installed."),
    ("plugin-refresh-failed", "Could not scan plugins: {0}"),
    ("plugin-uninstalled", "Uninstalled plugin `{0}`."),
];

/// Translate a raw Host status template parameter for kinds whose template
/// expects a human label rather than the wire token (`horizontal` /
/// `vertical`, transfer status ids, SFTP actions, overwrite policies, logging
/// state, tunnel kinds, theme field keys). English returns the raw token
/// unchanged so the rendered sentence stays identical to the Host's
/// `status_text`; zh-CN uses the shared catalog labels. Unknown values pass
/// through verbatim.
#[must_use]
fn localize_status_param(kind: &str, value: &str, slot: usize) -> String {
    if value.is_empty() || i18n::is_english() {
        return value.to_owned();
    }
    // `connection-encoding-changed`: the Host projects the encoding id
    // (`utf-8`, `gbk`, ...) as param 1; the sentence shows its human label.
    if kind == "connection-encoding-changed" && slot == 0 {
        return yshell_encoding::Encoding::from_id(value)
            .map(|encoding| encoding.label().to_owned())
            .unwrap_or_else(|| value.to_owned());
    }
    // Inline Quick Connect validation sentences are shared with the status bar
    // so the same Host detail gets the same Chinese wording in both places.
    if kind == "quick-connect-error" && slot == 0 {
        return super::shell::quick_connect_error_display(value);
    }
    let key: &'static str = match (kind, slot) {
        ("split-workspace", 0) | ("split-pane", 1) => match value {
            "horizontal" => "horizontally",
            "vertical" => "vertically",
            _ => return value.to_owned(),
        },
        ("transfer-not-failed", 1) | ("transfer-already-terminal", 1) => match value {
            "queued" => "queued",
            "running" => "running",
            "paused" => "paused",
            "completed" => "completed",
            "failed" => "failed",
            "cancelled" | "canceled" => "cancelled",
            _ => return value.to_owned(),
        },
        ("sftp-not-ready", 0) => match value {
            "upload" => "uploading through SFTP",
            "download" => "downloading through SFTP",
            "delete" => "deleting through SFTP",
            "rename" => "renaming paths through SFTP",
            "chmod" => "changing permissions through SFTP",
            "mkdir" => "creating directories through SFTP",
            "remote-edit" => "starting remote file edit",
            "remote-edit-save" => "saving remote file edit",
            _ => return value.to_owned(),
        },
        ("sftp-conflict-rerun", 0) => match value {
            "overwrite" => "overwrite",
            "rename" => "rename",
            "skip" => "skip",
            _ => "ask",
        },
        ("logging-toggle", 0) => match value {
            "on" => "enabled",
            _ => "disabled",
        },
        ("editor-tunnel-added", 0) => match value {
            "remote" => "remote",
            "dynamic" => "dynamic",
            _ => "local",
        },
        ("folder-defaults-invalid-field", 0)
        | ("folder-defaults-not-number", 0)
        | ("folder-defaults-out-of-range", 0) => match value {
            "appearance.color_scheme" => "Color scheme",
            "appearance.foreground" => "Foreground",
            "appearance.background" => "Background",
            "appearance.cursor" => "Cursor",
            "appearance.selection" => "Selection",
            "appearance.font_family" => "Font family",
            "appearance.font_size" => "Font size",
            "appearance.backup_font" => "Fallback font",
            "terminal.scrollback_lines" => "Scrollback lines",
            "terminal.scrollback_max_cells" => "Scrollback memory cap",
            "logging.enabled" => "Session logging",
            "logging.format" => "Format",
            "logging.directory" => "Directory",
            _ => return value.to_owned(),
        },
        _ => return value.to_owned(),
    };
    let localized = i18n::t(key);
    if localized == key {
        // Catalog key missing -> keep the raw Host token as the safe fallback.
        return value.to_owned();
    }
    localized.to_owned()
}

/// Original session name when the Host moved a saved session under a
/// sibling-unique name (for example, "Moved saved session `One` to `Prod` as
/// `One 2`."). The projected parameters carry only the resulting name
/// (`param_1`) and the target folder (`param_2`), so the original name is read
/// from the English fallback. Plain moves (no "as" clause) return `None`.
#[must_use]
fn moved_session_original_name(fallback: &str) -> Option<&str> {
    let rest = fallback.trim().strip_prefix("Moved saved session `")?;
    let (original, rest) = rest.split_once("` to `")?;
    let (_target, rest) = rest.split_once("` as `")?;
    rest.strip_suffix("`.").map(|_| original)
}

/// Find the start of the next joined `terminal-input-unmappable` entry. Unicode
/// characters in the omitted text are preserved; only a `"; "` followed by a
/// real entry prefix (a target label or a digit count) is a separator.
fn next_terminal_input_unmappable_entry(text: &str) -> Option<usize> {
    let mut search = 0usize;
    while let Some(relative) = text[search..].find("; ") {
        let index = search + relative;
        let next = &text[index + 2..];
        let starts_target = next.starts_with("sync target `");
        let starts_count = {
            let digits = next.chars().take_while(|ch| ch.is_ascii_digit()).count();
            digits > 0 && next[digits..].starts_with(" character(s) cannot be encoded")
        };
        if starts_target || starts_count {
            return Some(index);
        }
        search = index + 2;
        if search >= text.len() {
            break;
        }
    }
    None
}

/// Localize the fixed prefixes of a joined `terminal-input-unmappable` status
/// while keeping target titles, encoding labels and the omitted characters
/// verbatim. Unknown wording returns the original Host sentence unchanged.
fn localize_terminal_input_unmappable(fallback: &str) -> String {
    let source = fallback.trim();
    if source.is_empty() {
        return fallback.to_owned();
    }
    let mut localized_entries: Vec<String> = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let mut prefix = String::new();
        if let Some(after) = rest.strip_prefix("sync target `") {
            let Some((title, after)) = after.split_once("`: ") else {
                return fallback.to_owned();
            };
            prefix = i18n::t("sync target `{0}`: ").replace("{0}", title);
            rest = after;
        }
        let digits = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
        if digits == 0 {
            return fallback.to_owned();
        }
        let count = &rest[..digits];
        let Some(after_count) = rest[digits..].strip_prefix(" character(s) cannot be encoded")
        else {
            return fallback.to_owned();
        };
        // `form`: 0 = in <label> + were not sent, 1 = were not sent (no label),
        // 2 = in <label> + nothing was sent, 3 = nothing was sent (no label).
        let (form, label, after_form) = if let Some(after) = after_count.strip_prefix(" in ") {
            if let Some((label, after)) = after.split_once(" and were not sent: ") {
                (0u8, Some(label), after)
            } else if let Some((label, after)) = after.split_once(" and nothing was sent: ") {
                (2u8, Some(label), after)
            } else {
                return fallback.to_owned();
            }
        } else if let Some(after) = after_count.strip_prefix(" and were not sent: ") {
            (1u8, None, after)
        } else if let Some(after) = after_count.strip_prefix(" and nothing was sent: ") {
            (3u8, None, after)
        } else {
            return fallback.to_owned();
        };
        let boundary = next_terminal_input_unmappable_entry(after_form);
        let (omitted, next_rest) = match boundary {
            Some(index) => (&after_form[..index], &after_form[index + 2..]),
            None => (after_form, ""),
        };
        let translated = match (form, label) {
            (0, Some(label)) => {
                i18n::t("{0} character(s) cannot be encoded in {1} and were not sent: {2}")
                    .replace("{0}", count)
                    .replace("{1}", label)
                    .replace("{2}", omitted)
            }
            (1, _) => i18n::t("{0} character(s) cannot be encoded and were not sent: {1}")
                .replace("{0}", count)
                .replace("{1}", omitted),
            (2, Some(label)) => {
                i18n::t("{0} character(s) cannot be encoded in {1} and nothing was sent: {2}")
                    .replace("{0}", count)
                    .replace("{1}", label)
                    .replace("{2}", omitted)
            }
            (3, _) => i18n::t("{0} character(s) cannot be encoded and nothing was sent: {1}")
                .replace("{0}", count)
                .replace("{1}", omitted),
            _ => return fallback.to_owned(),
        };
        localized_entries.push(format!("{prefix}{translated}"));
        rest = next_rest;
    }
    localized_entries.join("；")
}

/// Status kinds that need more than a single template: optional suffixes
/// (`tab-closed`, `tabs-closed`, `host-keys-imported`, ...), plural sentences
/// composed from several catalog fragments (`tabs-closed-active`, ...) or
/// parameter-dependent wording (`sftp-ready`, `sftp-failed`, `logging-error`).
/// Ported from the Slint `status-message-*` handlers so zh-CN has the same
/// coverage as the fallback UI. Calls the catalog in the active language; the
/// en-US path is normally the Host `status_text` (see [`localize_status`]),
/// this only composes English when the Host supplied no fallback text.
#[must_use]
fn localize_status_special(
    kind: &str,
    param_1: &str,
    param_2: &str,
    fallback: &str,
) -> Option<String> {
    let fill = |template: &'static str, a: &str, b: &str| {
        i18n::t(template).replace("{0}", a).replace("{1}", b)
    };
    match kind {
        "sftp-ready" => {
            if param_2.trim().is_empty() {
                Some(fill(
                    "SFTP session ready for runtime session `{0}`.",
                    param_1,
                    "",
                ))
            } else {
                Some(fill(
                    "SFTP session ready. Loaded {1} SFTP entry from `{0}`.",
                    param_1,
                    param_2,
                ))
            }
        }
        "sftp-failed" => {
            if param_1.trim().is_empty() {
                Some(fill("SFTP session failed: {1}", "", param_2))
            } else {
                Some(fill(
                    "SFTP session failed for runtime session `{0}`: {1}",
                    param_1,
                    param_2,
                ))
            }
        }
        "logging-error" => {
            if param_1.trim().is_empty() {
                Some(fill("Terminal logging failed: {1}", "", param_2))
            } else {
                Some(fill(
                    "Terminal logging failed for `{0}`: {1}",
                    param_1,
                    param_2,
                ))
            }
        }
        "tab-closed" => {
            if param_2.trim().is_empty() {
                Some(fill("Closed tab `{0}`.", param_1, ""))
            } else {
                Some(fill(
                    "Closed tab `{0}`. Stopped logging; log file: `{1}`.",
                    param_1,
                    param_2,
                ))
            }
        }
        "tabs-closed" => {
            let base = i18n::t("Closed {0} tab.").replace("{0}", param_1);
            if param_2.trim().is_empty() {
                Some(base)
            } else {
                Some(format!(
                    "{base} {}",
                    i18n::t("Stopped logging; log file: `{0}`.").replace("{0}", param_2)
                ))
            }
        }
        "tabs-closed-active" => Some(format!(
            "{} {}",
            i18n::t("Closed {0} tab.").replace("{0}", param_1),
            i18n::t("{0} active connection was disconnected without confirmation.")
                .replace("{0}", param_2)
        )),
        "sftp-disconnected" => {
            if param_1.trim().is_empty() {
                Some(
                    i18n::t("SFTP session disconnected. Connect a runtime session first.")
                        .to_owned(),
                )
            } else {
                Some(fill(
                    "SFTP session disconnected for runtime session `{0}`.",
                    param_1,
                    "",
                ))
            }
        }
        "sftp-local-moved" | "sftp-local-copied" | "clipboard-pasted-local" => {
            let first = match kind {
                "sftp-local-moved" => "Moved {0} local entry.",
                "sftp-local-copied" => "Copied {0} local entry.",
                _ => "Pasted {0} local entry.",
            };
            let base = i18n::t(first).replace("{0}", param_1);
            if param_2.trim().is_empty() {
                Some(base)
            } else {
                Some(format!(
                    "{base} {}",
                    i18n::t("{0} failed.").replace("{0}", param_2)
                ))
            }
        }
        "editor-auth-test-loaded" => Some(
            i18n::t("Saved session loaded. Run Auth Test to check the current form before saving.")
                .to_owned(),
        ),
        "editor-auth-test-succeeded" => {
            if param_2.trim().is_empty() {
                Some(fill("Auth test succeeded for {0}.", param_1, ""))
            } else {
                Some(fill(
                    "Auth test succeeded for {0}. Startup: {1}",
                    param_1,
                    param_2,
                ))
            }
        }
        "host-keys-imported" => {
            if param_2.trim().is_empty() {
                Some(fill("Imported {0} host key.", param_1, ""))
            } else {
                Some(fill(
                    "Imported {0} host key; {1} line was skipped.",
                    param_1,
                    param_2,
                ))
            }
        }
        // Host error envelopes whose projected param is the full sentence (or
        // empty) parse the stable English prefix and translate the fixed
        // wording; the raw OS/detail tail stays verbatim.
        "quick-connect-serial-ports-failed" => {
            let source = if !fallback.trim().is_empty() {
                fallback.trim()
            } else {
                param_1.trim()
            };
            let detail = source
                .strip_prefix("Could not list serial ports: ")
                .unwrap_or(source);
            Some(i18n::t("Could not list serial ports: {0}").replace("{0}", detail))
        }
        "session-save-manual-unavailable" => {
            if fallback
                .trim()
                .starts_with("Saved sessions are edited in the Sessions editor.")
            {
                Some(i18n::t("Saved sessions are edited in the Sessions editor.").to_owned())
            } else if param_1
                .trim()
                .starts_with("Saved sessions are edited in the Sessions editor.")
            {
                Some(i18n::t("Saved sessions are edited in the Sessions editor.").to_owned())
            } else {
                Some(i18n::t("Only manually created connections can be saved here.").to_owned())
            }
        }
        "session-reconnect-target-invalid" => {
            let source = fallback.trim();
            if let Some(rest) =
                source.strip_prefix("invalid SSH algorithm allowlist for saved session `")
            {
                if let Some((id, detail)) = rest.split_once("`: ") {
                    return Some(
                        i18n::t("invalid SSH algorithm allowlist for saved session `{0}`: {1}")
                            .replace("{0}", id)
                            .replace("{1}", detail),
                    );
                }
            }
            if let Some(rest) = source.strip_prefix("Invalid serial settings for saved session `") {
                if let Some((id, detail)) = rest.split_once("`: ") {
                    return Some(
                        i18n::t("Invalid serial settings for saved session `{0}`: {1}")
                            .replace("{0}", id)
                            .replace("{1}", detail),
                    );
                }
            }
            if let Some(rest) = source.strip_prefix("Serial parity ") {
                if let Some((parity, rest)) =
                    rest.split_once(" is not supported for saved session `")
                {
                    if let Some(id) = rest.strip_suffix("`; choose None, Odd, or Even.") {
                        return Some(
                            i18n::t(
                                "Serial parity {0} is not supported for saved session `{1}`; choose None, Odd, or Even.",
                            )
                            .replace("{0}", parity)
                            .replace("{1}", id),
                        );
                    }
                }
            }
            None
        }
        "serial-hex-send-invalid" | "serial-hex-newline-invalid" | "serial-operation-failed" => {
            let detail = if !param_1.trim().is_empty() {
                param_1.trim()
            } else {
                fallback.trim()
            };
            Some(super::serial_advanced::serial_error_display(detail))
        }
        "serial-hex-toggled" => {
            if fallback.trim().starts_with("HEX display disabled.") {
                Some(i18n::t("HEX display disabled.").to_owned())
            } else if param_1.trim().starts_with("HEX display disabled.") {
                Some(i18n::t("HEX display disabled.").to_owned())
            } else {
                Some(i18n::t("HEX display enabled.").to_owned())
            }
        }
        "serial-hex-sent" => {
            let count = fallback
                .trim()
                .strip_prefix("Sent ")
                .and_then(|rest| rest.strip_suffix(" hex byte(s)."))
                .map(str::to_owned)
                .or_else(|| {
                    param_1
                        .trim()
                        .strip_prefix("Sent ")
                        .and_then(|rest| rest.strip_suffix(" hex byte(s)."))
                        .map(str::to_owned)
                });
            Some(match count {
                Some(count) => i18n::t("Sent {0} hex byte(s).").replace("{0}", &count),
                None => fallback.to_owned(),
            })
        }
        "serial-hex-newline-updated" => {
            let label = fallback
                .trim()
                .strip_prefix("HEX send newline set to ")
                .and_then(|rest| rest.strip_suffix('.'))
                .map(str::to_owned)
                .or_else(|| {
                    param_1
                        .trim()
                        .strip_prefix("HEX send newline set to ")
                        .and_then(|rest| rest.strip_suffix('.'))
                        .map(str::to_owned)
                });
            Some(match label {
                Some(label) => i18n::t("HEX send newline set to {0}.").replace("{0}", &label),
                None => fallback.to_owned(),
            })
        }
        "serial-dtr-updated" => {
            if fallback.trim().starts_with("DTR disabled.") {
                Some(i18n::t("DTR disabled.").to_owned())
            } else {
                Some(i18n::t("DTR enabled.").to_owned())
            }
        }
        "serial-rts-updated" => {
            if fallback.trim().starts_with("RTS disabled.") {
                Some(i18n::t("RTS disabled.").to_owned())
            } else {
                Some(i18n::t("RTS enabled.").to_owned())
            }
        }
        "serial-operation-unavailable" => {
            let source = if !fallback.trim().is_empty() {
                fallback.trim()
            } else {
                param_1.trim()
            };
            let operation = source
                .strip_suffix(" requires a connected serial session.")
                .unwrap_or(source);
            let operation = match operation {
                "DTR control" => i18n::t("DTR control"),
                "RTS control" => i18n::t("RTS control"),
                "Sending BREAK" => i18n::t("Sending BREAK"),
                "HEX display" => i18n::t("HEX display"),
                "HEX clear" => i18n::t("HEX clear"),
                "HEX send newline" => i18n::t("HEX send newline"),
                "HEX send" => i18n::t("HEX send"),
                other => other,
            };
            Some(i18n::t("{0} requires a connected serial session.").replace("{0}", operation))
        }
        "editor-prefilled" => {
            let title = param_1.trim();
            Some(if title.is_empty() {
                i18n::t("Review the connection details before saving.").to_owned()
            } else {
                i18n::t("Review the connection details for `{0}` before saving.")
                    .replace("{0}", title)
            })
        }
        "terminal-input-unmappable" => Some(localize_terminal_input_unmappable(fallback)),
        _ => None,
    }
}

/// Localized primary status bar sentence.
///
/// * `kind` is the Host-projected `status_kind`; when it matches a covered
///   template, the template is rendered in the active catalog language and
///   `{0}` / `{1}` are filled from `param_1` / `param_2` (after the covered
///   parameter-label mapping in [`localize_status_param`]).
/// * In en-US the Host's English `status_text` is already the exact sentence
///   for every kind (including optional suffixes and plurals), so it is kept
///   verbatim whenever present. When the Host supplies no fallback text, the
///   English template is composed from the kind and the projected parameters.
/// * Any other kind (including an empty kind) returns `fallback` verbatim: the
///   Host's English `status_text`, which may carry raw error details. Those stay
///   English in both languages (documented boundary).
#[must_use]
pub fn localize_status(kind: &str, param_1: &str, param_2: &str, fallback: &str) -> String {
    let english = i18n::is_english();
    if english && !fallback.trim().is_empty() {
        return fallback.to_owned();
    }
    let param_1 = localize_status_param(kind, param_1, 0);
    let param_2 = localize_status_param(kind, param_2, 1);
    if kind == "sftp-sorted" {
        let label = match param_1.as_str() {
            "size" => i18n::t("Size"),
            "modified" => i18n::t("Modified"),
            "permissions" => i18n::t("Permissions"),
            _ => i18n::t("Name"),
        };
        let arrow = if param_2 == "descending" {
            " ↓"
        } else {
            " ↑"
        };
        return i18n::t("Sorted SFTP entries by {0}.").replace("{0}", &format!("{label}{arrow}"));
    }
    if kind == "quick-command-persist-failed" {
        // One Host kind covers several persistence failures; pick the matching
        // template from the projected English sentence (unknown wording keeps
        // the generic save-failure template).
        let template: &'static str = if fallback.starts_with("Failed to duplicate quick command") {
            "Failed to duplicate quick command `{0}`: {1}"
        } else if fallback.starts_with("Failed to delete quick command") {
            "Failed to delete quick command `{0}`: {1}"
        } else if fallback.starts_with("Failed to reorder quick commands") {
            "Failed to reorder quick commands: {1}"
        } else if fallback.starts_with("Failed to move quick command") {
            "Failed to move quick command `{0}`: {1}"
        } else if fallback.starts_with("Failed to save quick commands") {
            "Failed to save quick commands: {1}"
        } else {
            "Could not save quick command `{0}`: {1}"
        };
        return i18n::t(template)
            .replace("{0}", &param_1)
            .replace("{1}", &param_2);
    }
    if kind == "session-moved" {
        // One Host kind covers two wordings: a plain move and a move that had
        // to rename the session on a sibling collision. `param_1` is the
        // resulting name and `param_2` the target folder; the original name
        // only appears in the English fallback, so recover it from there.
        // Plain moves fall through to the STATUS_TEMPLATES entry below.
        if let Some(original) = moved_session_original_name(fallback) {
            return i18n::t("Moved saved session `{0}` to `{1}` as `{2}`.")
                .replace("{0}", original)
                .replace("{1}", &param_2)
                .replace("{2}", &param_1);
        }
    }
    if kind == "mcp-listener-failed" {
        // The Host detail (bind/start error) is only present in the raw
        // sentence, so localize the known prefix and keep the detail verbatim.
        let detail = fallback
            .trim()
            .strip_prefix("MCP daemon failed to start: ")
            .unwrap_or("")
            .trim();
        return if detail.is_empty() {
            i18n::t("MCP daemon failed to start.").to_owned()
        } else {
            i18n::t("MCP daemon failed to start: {0}").replace("{0}", detail)
        };
    }
    if let Some(text) = localize_status_special(kind, &param_1, &param_2, fallback) {
        return text;
    }
    let Some((_, template)) = STATUS_TEMPLATES.iter().find(|(id, _)| *id == kind) else {
        return fallback.to_owned();
    };
    let localized = i18n::t(template);
    localized.replace("{0}", &param_1).replace("{1}", &param_2)
}

/// Status-bar summary for the focused terminal selection.
///
/// `characters` is the Host-reported Unicode character count of the selected
/// text (the same count as `terminal_selection_text().chars().count()`);
/// `lines` is the number of display rows covered by the selection (inclusive,
/// blank and soft-wrapped rows each count). Rendered in the active catalog
/// language: `已选择 {0} 个字符 · {1} 行` / `Selected {0} characters · {1} lines`.
#[must_use]
pub fn selection_summary_text(characters: usize, lines: usize) -> String {
    i18n::t("Selected {0} characters · {1} lines")
        .replace("{0}", &characters.to_string())
        .replace("{1}", &lines.to_string())
}

/// Number of primary status kinds covered by [`STATUS_TEMPLATES`].
#[must_use]
pub const fn covered_status_kind_count() -> usize {
    STATUS_TEMPLATES.len()
}

/// Localize a Host-projected Find dialog error (`terminal_search_error_text`).
///
/// The Host keeps the English error (`Invalid regex: <regex detail>`); the
/// view translates the known regex prefix and keeps the regex crate's raw
/// detail verbatim. Unknown errors and en-US pass through unchanged.
#[must_use]
pub fn localize_find_error(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    if trimmed == "Invalid regex" {
        return i18n::t("Invalid regex").to_owned();
    }
    if let Some(detail) = trimmed.strip_prefix("Invalid regex: ") {
        return i18n::t("Invalid regex: {0}").replace("{0}", detail.trim());
    }
    trimmed.to_owned()
}

/// Localize a Host-projected Logging dialog inline error
/// (`logging_dialog_file_name_error_text` / `logging_dialog_path_error_text`).
///
/// Known validation sentences and the log-open prefix are translated; the raw
/// OS/file detail after the prefix and unknown errors stay verbatim.
#[must_use]
pub fn localize_logging_dialog_error(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let exact: Option<&'static str> = match trimmed {
        "Enter a file name." => Some("Enter a file name."),
        "`.` and `..` are not valid file names." => Some("`.` and `..` are not valid file names."),
        "Choose a folder for the log file." => Some("Choose a folder for the log file."),
        "The session is no longer available. Close the dialog and try again." => {
            Some("The session is no longer available. Close the dialog and try again.")
        }
        _ => None,
    };
    if let Some(key) = exact {
        return i18n::t(key).to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("The file name cannot contain ") {
        if let Some(inner) = rest.strip_suffix('.') {
            return i18n::t("The file name cannot contain {0}.").replace("{0}", inner);
        }
    }
    for prefix in ["Could not open log file ", "could not open log file "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return i18n::t("Could not open log file {0}").replace("{0}", rest);
        }
    }
    trimmed.to_owned()
}

/// Localize a Host theme-field rejection sentence (`<field key>: <message>`),
/// e.g. `appearance.font_size: font size must be between 6 and 72`. These are
/// projected by the Settings → Appearance page and the Session Editor save
/// path. The field label and known validation messages are translated; unknown
/// fields/messages and en-US keep the Host text unchanged.
#[must_use]
pub fn localize_theme_field_error(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let Some((field, message)) = trimmed.split_once(": ") else {
        return trimmed.to_owned();
    };
    let field_label: &'static str = match field {
        "appearance.color_scheme" => "配色方案",
        "appearance.foreground" => "前景色",
        "appearance.background" => "背景色",
        "appearance.cursor" => "光标颜色",
        "appearance.selection" => "选区颜色",
        "appearance.font_family" => "字体",
        "appearance.font_size" => "字体大小",
        "appearance.backup_font" | "appearance.fallback_font" => "备用字体",
        "terminal.scrollback_lines" => "回滚缓冲行数",
        "terminal.scrollback_max_cells" => "回滚缓冲内存上限",
        "logging.enabled" => "会话日志",
        "logging.format" => "日志格式",
        "logging.directory" => "日志目录",
        _ => return trimmed.to_owned(),
    };
    let message = message.trim();
    let localized = if let Some(rest) = message.strip_prefix("font file `") {
        if let Some(path) = rest.strip_suffix("` must be a .ttf or .otf file") {
            i18n::t("font file `{0}` must be a .ttf or .otf file").replace("{0}", path)
        } else if let Some(path) = rest.strip_suffix(
            "` is inside a Windows Fonts directory; copy it to another folder and choose it there",
        ) {
            i18n::t(
                "font file `{0}` is inside a Windows Fonts directory; copy it to another folder and choose it there",
            )
            .replace("{0}", path)
        } else if let Some(path) = rest.strip_suffix("` is a directory, not a font file") {
            i18n::t("font file `{0}` is a directory, not a font file").replace("{0}", path)
        } else if let Some(path) = rest.strip_suffix("` was not found") {
            i18n::t("font file `{0}` was not found").replace("{0}", path)
        } else {
            message.to_owned()
        }
    } else if let Some(range) = message
        .strip_prefix("font size must be between ")
        .or_else(|| message.strip_prefix("value must be between "))
    {
        if let Some((min, max)) = range.split_once(" and ") {
            i18n::t("value must be between {0} and {1}")
                .replace("{0}", min.trim())
                .replace("{1}", max.trim())
        } else {
            message.to_owned()
        }
    } else if message == "font size must be a number" || message == "value must be a number" {
        i18n::t("value must be a number").to_owned()
    } else if message == "unknown color scheme id" {
        i18n::t("unknown color scheme id").to_owned()
    } else {
        message.to_owned()
    };
    if localized == message {
        return trimmed.to_owned();
    }
    format!("{field_label}：{localized}。")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zh<R>(body: impl FnOnce() -> R) -> R {
        i18n::set_active_language(Language::ZhCn);
        let result = body();
        i18n::set_active_language(Language::ZhCn);
        result
    }

    #[test]
    fn host_preference_values_map_to_option_indexes_and_back() {
        assert_eq!(preference_index("system"), 0);
        assert_eq!(preference_index("zh-CN"), 1);
        assert_eq!(preference_index("en-US"), 2);
        assert_eq!(preference_index(""), 0);
        assert_eq!(preference_index("fr-FR"), 0);
        assert_eq!(preference_value(0), "system");
        assert_eq!(preference_value(1), "zh-CN");
        assert_eq!(preference_value(2), "en-US");
        assert_eq!(preference_value(99), "system");
        assert_eq!(preference_value(-1), "system");
        // Round trip every offered option through the Host argument + index.
        for &(_, index) in LANGUAGE_OPTIONS {
            assert_eq!(preference_index(preference_value(index)), index);
        }
        assert_eq!(
            LANGUAGE_OPTIONS
                .iter()
                .map(|(label, index)| (*label, *index))
                .collect::<Vec<_>>(),
            vec![
                ("System default", 0),
                ("简体中文 (zh-CN)", 1),
                ("English (en-US)", 2)
            ]
        );
    }

    #[test]
    fn explicit_preferences_resolve_without_consulting_the_os_locale() {
        assert_eq!(resolve_language("zh-CN", Some("en-US")), Language::ZhCn);
        assert_eq!(resolve_language("en-US", Some("zh-CN")), Language::EnUs);
        assert_eq!(resolve_language("en-US", None), Language::EnUs);
        assert_eq!(resolve_language(" zh-CN ", Some("de-DE")), Language::ZhCn);
    }

    #[test]
    fn system_preference_follows_the_user_locale_with_zh_cn_fallback() {
        assert_eq!(resolve_system_language(Some("zh-CN")), Language::ZhCn);
        assert_eq!(resolve_system_language(Some("zh-Hans-CN")), Language::ZhCn);
        assert_eq!(resolve_system_language(Some("zh-TW")), Language::ZhCn);
        assert_eq!(resolve_system_language(Some("en-US")), Language::EnUs);
        assert_eq!(resolve_system_language(Some("en-GB")), Language::EnUs);
        assert_eq!(resolve_system_language(Some("de-DE")), Language::EnUs);
        assert_eq!(resolve_system_language(Some("")), Language::ZhCn);
        assert_eq!(resolve_system_language(None), Language::ZhCn);
        // `system` / empty / unknown preference uses the locale path.
        assert_eq!(
            resolve_language("system", Some("zh-Hans-CN")),
            Language::ZhCn
        );
        assert_eq!(resolve_language("system", Some("en-US")), Language::EnUs);
        assert_eq!(resolve_language("", Some("en-US")), Language::EnUs);
        assert_eq!(resolve_language("system", None), Language::ZhCn);
        // The real OS probe either returns a tag or nothing; both are valid.
        if let Some(tag) = system_locale_tag() {
            assert!(!tag.is_empty(), "Windows locale tag must not be empty");
            assert!(tag.contains('-'), "locale tag should carry a region: {tag}");
        }
    }

    #[test]
    fn applying_a_host_preference_switches_the_i18n_catalog_live() {
        zh(|| {
            i18n::set_active_language(Language::ZhCn);
            assert_eq!(i18n::t("File"), "文件");
            // `zh-CN` leaves the primary catalog untouched.
            assert_eq!(apply_host_preference("zh-CN"), Language::ZhCn);
            assert_eq!(i18n::t("File"), "文件");
            // `en-US` switches all catalog lookups to the English msgid.
            assert_eq!(apply_host_preference("en-US"), Language::EnUs);
            assert_eq!(i18n::active_language(), Language::EnUs);
            assert_eq!(i18n::t("File"), "File");
            assert_eq!(i18n::t("Saved Sessions"), "Saved Sessions");
            // Back to zh-CN restores the Chinese catalog.
            assert_eq!(apply_host_preference("zh-CN"), Language::ZhCn);
            assert_eq!(i18n::t("File"), "文件");
        });
    }

    #[test]
    fn every_covered_status_template_is_catalog_backed_with_identical_placeholders() {
        zh(|| {
            for (kind, template) in STATUS_TEMPLATES {
                let translated = i18n::t(template);
                assert_ne!(
                    translated, *template,
                    "status kind {kind} template is not in the zh-CN catalog: {template}"
                );
                let placeholders = |text: &str| {
                    let mut found: Vec<String> = Vec::new();
                    let mut rest = text;
                    while let Some(start) = rest.find('{') {
                        let Some(end) = rest[start..].find('}') else {
                            break;
                        };
                        found.push(rest[start..start + end + 1].to_owned());
                        rest = &rest[start + end + 1..];
                    }
                    found.sort();
                    found
                };
                assert_eq!(
                    placeholders(template),
                    placeholders(translated),
                    "status kind {kind} placeholder mismatch: {template} -> {translated}"
                );
            }
            let kinds: Vec<&str> = STATUS_TEMPLATES.iter().map(|(kind, _)| *kind).collect();
            let mut unique = kinds.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), kinds.len(), "duplicate status kind templates");
            assert!(covered_status_kind_count() >= 100);
        });
    }

    #[test]
    fn known_status_kinds_follow_the_active_language() {
        zh(|| {
            i18n::set_active_language(Language::ZhCn);
            let connected = localize_status(
                "session-connected",
                "alice@edge-01",
                "",
                "Connected to alice@edge-01.",
            );
            assert!(
                connected.contains("alice@edge-01") && connected != "Connected to alice@edge-01.",
                "zh-CN must render the catalog wording with the Host parameter: {connected}"
            );
            assert!(connected.contains("已连接"), "{connected}");
            let startup = localize_status(
                "startup-ready",
                "C:\\Users\\ops\\yshell",
                "3",
                "Runtime initialized. Config: C:\\Users\\ops\\yshell. Saved sessions discovered: 3.",
            );
            assert!(startup.contains("C:\\Users\\ops\\yshell"));
            assert!(startup.contains("3"));
            assert!(startup.contains("已保存会话"), "{startup}");

            // English: the msgid template with the same parameters.
            i18n::set_active_language(Language::EnUs);
            assert_eq!(
                localize_status(
                    "session-connected",
                    "alice@edge-01",
                    "",
                    "Connected to alice@edge-01."
                ),
                "Connected to alice@edge-01."
            );
            assert_eq!(
                localize_status(
                    "settings-close-confirm-enabled",
                    "",
                    "",
                    "Session close confirmation is enabled."
                ),
                "Session close confirmation is enabled."
            );
            assert_eq!(
                localize_status(
                    "settings-terminal-saved",
                    "10000",
                    "2000000",
                    "Saved terminal settings: scrollback=10000 lines, cap=2000000 cells."
                ),
                "Saved terminal settings: scrollback=10000 lines, cap=2000000 cells."
            );
            i18n::set_active_language(Language::ZhCn);
        });
    }

    #[test]
    fn unknown_kinds_and_raw_details_fall_back_to_the_host_english_text() {
        zh(|| {
            i18n::set_active_language(Language::ZhCn);
            // Unknown kind -> raw fallback, even in zh-CN.
            assert_eq!(
                localize_status(
                    "future-kind-not-covered",
                    "ignored",
                    "",
                    "Raw English detail for an unknown status kind."
                ),
                "Raw English detail for an unknown status kind."
            );
            // Empty kind -> raw fallback.
            assert_eq!(localize_status("", "", "", "Ready"), "Ready");
            // A covered kind with a raw detail parameter keeps that detail
            // verbatim inside the localized envelope.
            let failed = localize_status(
                "auth-prompt-error",
                "Permission denied (publickey).",
                "",
                "Authentication failed: Permission denied (publickey).",
            );
            assert!(
                failed.contains("Permission denied (publickey)."),
                "{failed}"
            );
            assert!(failed.contains("认证失败"), "{failed}");
            // And the English envelope returns the English sentence in en-US.
            i18n::set_active_language(Language::EnUs);
            assert_eq!(
                localize_status(
                    "auth-prompt-error",
                    "Permission denied (publickey).",
                    "",
                    "Authentication failed: Permission denied (publickey)."
                ),
                "Authentication failed: Permission denied (publickey)."
            );
            i18n::set_active_language(Language::ZhCn);
        });
    }

    #[test]
    fn expanded_status_kinds_localize_zh_and_keep_host_english_verbatim() {
        zh(|| {
            // (kind, param_1, param_2, Host raw English `status_text`)
            let cases = [
                ("tab-new", "", "", "Opened a new tab."),
                ("tab-activated", "build", "", "Activated tab `build`."),
                ("tab-renamed", "deploy", "", "Renamed tab to `deploy`."),
                (
                    "tab-close-confirm",
                    "build",
                    "",
                    "Confirm closing tab `build`: the session is still active.",
                ),
                (
                    "tabs-close-confirm",
                    "3",
                    "2",
                    "Confirm closing 3 tab(s): 2 still active connection(s).",
                ),
                ("tab-moved-pane", "2", "", "Moved tab to pane 2."),
                ("pane-focused", "1", "", "Focused pane 1."),
                ("pane-closed", "2", "", "Closed pane 2."),
                (
                    "input-sync-stopped",
                    "2",
                    "",
                    "Stopped input sync for 2 session(s).",
                ),
                (
                    "input-sync-member-on",
                    "build",
                    "on",
                    "`build` joined input sync.",
                ),
                ("transfer-paused", "x-1", "", "Paused transfer `x-1`."),
                ("transfers-paused-all", "2", "", "Paused 2 transfer(s)."),
                (
                    "transfers-cleared",
                    "1",
                    "",
                    "Cleared 1 completed transfer(s).",
                ),
                (
                    "transfer-retries-exhausted",
                    "x-1",
                    "2/3",
                    "Transfer `x-1` already used its 2/3 retries.",
                ),
                (
                    "terminal-copied-line",
                    "42",
                    "",
                    "Copied 42 characters from the current line.",
                ),
                (
                    "terminal-scrolled-back",
                    "5",
                    "",
                    "Terminal scrolled back 5 line(s) into scrollback.",
                ),
                (
                    "terminal-scroll-top",
                    "",
                    "",
                    "Terminal is already at the top of the scrollback buffer.",
                ),
                (
                    "terminal-paste-blocked-multiline",
                    "",
                    "",
                    "Multi-line paste is blocked in Settings → Terminal.",
                ),
                (
                    "settings-saved",
                    "dark",
                    "blue",
                    "Saved settings (app theme=dark, accent=blue).",
                ),
            ];
            i18n::set_active_language(Language::ZhCn);
            for (kind, param_1, param_2, raw) in cases {
                let zh_text = localize_status(kind, param_1, param_2, raw);
                assert_ne!(
                    zh_text, raw,
                    "zh-CN should localize covered kind {kind}: {zh_text}"
                );
                assert!(
                    zh_text
                        .chars()
                        .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
                    "zh-CN text for {kind} has no Chinese: {zh_text}"
                );
            }
            // en-US returns the Host raw sentence, byte for byte.
            i18n::set_active_language(Language::EnUs);
            for (kind, param_1, param_2, raw) in cases {
                assert_eq!(
                    localize_status(kind, param_1, param_2, raw),
                    raw,
                    "en-US must keep Host English for {kind}"
                );
            }
            i18n::set_active_language(Language::ZhCn);
        });
    }

    #[test]
    fn covered_param_tokens_localize_in_zh_and_stay_raw_in_en() {
        zh(|| {
            i18n::set_active_language(Language::ZhCn);
            assert_eq!(
                localize_status(
                    "split-workspace",
                    "horizontal",
                    "",
                    "Split workspace horizontal."
                ),
                "已拆分工作区（横向）。"
            );
            assert_eq!(
                localize_status(
                    "split-workspace",
                    "vertical",
                    "",
                    "Split workspace vertical."
                ),
                "已拆分工作区（纵向）。"
            );
            assert_eq!(
                localize_status("split-pane", "1", "vertical", "Split pane 1 vertical."),
                "已拆分窗格 1（纵向）。"
            );
            let not_failed = localize_status(
                "transfer-not-failed",
                "x-1",
                "running",
                "Only failed transfers can be retried; `x-1` is running.",
            );
            assert!(not_failed.contains("进行中"), "{not_failed}");
            assert!(not_failed.contains("x-1"), "{not_failed}");
            let already = localize_status(
                "transfer-already-terminal",
                "x-1",
                "paused",
                "Transfer `x-1` is already paused, so it was not cancelled.",
            );
            assert!(already.contains("已暂停"), "{already}");
            // Unknown tokens stay raw inside the localized envelope.
            let unknown = localize_status("split-workspace", "diagonal", "", "raw");
            assert!(unknown.contains("diagonal"), "{unknown}");
            let unknown_status = localize_status(
                "transfer-not-failed",
                "x-1",
                "exploded",
                "Only failed transfers can be retried; `x-1` is exploded.",
            );
            assert!(unknown_status.contains("exploded"), "{unknown_status}");
            assert!(
                unknown_status.contains("只有失败的传输"),
                "{unknown_status}"
            );
            // en-US keeps the raw tokens so the sentence matches Host English.
            i18n::set_active_language(Language::EnUs);
            assert_eq!(
                localize_status(
                    "split-workspace",
                    "horizontal",
                    "",
                    "Split workspace horizontal."
                ),
                "Split workspace horizontal."
            );
            assert_eq!(
                localize_status("split-pane", "1", "vertical", "Split pane 1 vertical."),
                "Split pane 1 vertical."
            );
            assert_eq!(
                localize_status(
                    "transfer-not-failed",
                    "x-1",
                    "running",
                    "Only failed transfers can be retried; `x-1` is running."
                ),
                "Only failed transfers can be retried; `x-1` is running."
            );
            assert_eq!(
                localize_status(
                    "transfer-already-terminal",
                    "x-1",
                    "paused",
                    "Transfer `x-1` is already paused, so it was not cancelled."
                ),
                "Transfer `x-1` is already paused, so it was not cancelled."
            );
            i18n::set_active_language(Language::ZhCn);
        });
    }

    #[test]
    fn stage_e_full_host_kind_coverage_includes_manager_editor_sftp_and_tunnel_kinds() {
        zh(|| {
            assert!(covered_status_kind_count() >= 400);
            let covered = |kind: &str| STATUS_TEMPLATES.iter().any(|(id, _)| *id == kind);
            for kind in [
                "clipboard-copied-local",
                "private-keys-opened",
                "proxies-opened",
                "host-keys-opened",
                "editor-tunnel-added",
                "folder-defaults-out-of-range",
                "sftp-not-ready",
                "sftp-chmod-applied",
                "logging-toggle",
                "terminal-search-found",
                "transfer-retry-failed",
                "quick-command-sent",
                "quick-command-saved",
                "quick-command-updated",
                "quick-command-group-saved",
                "quick-command-group-updated",
                "quick-command-group-deleted",
                "quick-command-group-reordered",
                "quick-command-group-missing",
                "quick-command-group-persist-failed",
                "quick-command-moved-to-group",
                "quick-command-moved-to-ungrouped",
                "quick-command-already-in-group",
                "session-connect-timeout",
                "tunnel-started",
                "tunnel-starting",
                "tunnel-stopped",
                "tunnel-stopping",
                "tunnel-start-failed",
                "tunnel-stop-failed",
                "tunnel-already-running",
                "tunnel-unavailable",
                "tunnel-remote-forward-refused",
            ] {
                assert!(covered(kind), "status kind {kind} must have a template");
            }
            // Manager / editor / SFTP / clipboard long-tail kinds (previously
            // fallback-only in GPUI) now render Chinese from the shared catalog.
            let text = |kind: &str, p1: &str, p2: &str| localize_status(kind, p1, p2, "");
            assert!(text("clipboard-copied-local", "2", "").contains("已复制 2 个本地条目"));
            assert!(text("private-keys-opened", "2", "").contains("2 个托管密钥"));
            assert!(text("proxies-opened", "1", "").contains("1 个托管配置"));
            assert!(text("host-keys-opened", "3", "").contains("3 个持久化主机密钥组"));
            let tunnel = text("editor-tunnel-added", "remote", "db");
            assert!(tunnel.contains("远程") && tunnel.contains("db"), "{tunnel}");
            let field = text(
                "folder-defaults-out-of-range",
                "appearance.font_size",
                "6–72",
            );
            assert!(
                field.contains("字号") && field.contains("6–72"),
                "theme field key must be localized: {field}"
            );
            let not_ready = text("sftp-not-ready", "upload", "");
            assert!(
                not_ready.contains("上传") && !not_ready.contains("uploading"),
                "{not_ready}"
            );
            assert!(text("logging-toggle", "on", "").contains("已启用"));
            assert!(text("logging-toggle", "off", "").contains("已禁用"));
            let search = text("terminal-search-found", "needle", "3");
            assert!(search.contains("needle") && search.contains("3") && search.contains("匹配"));
            assert!(text("transfer-retry-failed", "x-1", "").contains("无法重试传输 `x-1`"));
            assert!(text("quick-command-sent", "ls", "").contains("已运行快捷命令 `ls`"));
            assert!(text("quick-command-saved", "ls", "").contains("已保存快捷命令 `ls`"));
            assert!(text("quick-command-updated", "ls", "").contains("已更新快捷命令 `ls`"));
            let sr = text("sftp-sorted", "size", "ascending");
            assert!(sr.contains("大小") && sr.contains("↑"), "{sr}");
            let sd = text("sftp-sorted", "name", "descending");
            assert!(sd.contains("名称") && sd.contains("↓"), "{sd}");
            let rerun = text("sftp-conflict-rerun", "overwrite", "2");
            assert!(rerun.contains("覆盖") && rerun.contains("2"), "{rerun}");
            let chmod = text("sftp-chmod-applied", "600", "/tmp/a");
            assert!(
                chmod.contains("chmod 600") && chmod.contains("/tmp/a"),
                "{chmod}"
            );
            let timeout = text("session-connect-timeout", "alice@edge", "");
            assert!(
                timeout.contains("alice@edge") && timeout.contains("超时"),
                "{timeout}"
            );
            assert!(text("quick-command-group-saved", "Ops", "").contains("已保存分组 `Ops`"));
            let renamed = text("quick-command-group-updated", "New", "Old");
            assert!(
                renamed.contains("`Old`")
                    && renamed.contains("`New`")
                    && renamed.contains("重命名"),
                "{renamed}"
            );
            let deleted = text("quick-command-group-deleted", "Ops", "3");
            assert!(deleted.contains("已删除分组 `Ops`") && deleted.contains("3 个快捷命令"));
            assert!(text("quick-command-group-reordered", "Ops", "").contains("已移动分组 `Ops`"));
            assert!(text("quick-command-group-missing", "", "").contains("未找到快捷命令分组"));
            let persist = text("quick-command-group-persist-failed", "Ops", "disk full");
            assert!(
                persist.contains("无法保存快捷命令分组") && persist.contains("disk full"),
                "{persist}"
            );
            let moved = text("quick-command-moved-to-group", "ls", "Ops");
            assert!(
                moved.contains("`ls`") && moved.contains("分组 `Ops`"),
                "{moved}"
            );
            assert!(text("quick-command-moved-to-ungrouped", "ls", "").contains("移至未分组"));
            let already = text("quick-command-already-in-group", "ls", "Ops");
            assert!(
                already.contains("`ls`") && already.contains("`Ops`"),
                "{already}"
            );
            assert!(text("tunnel-started", "db", "").contains("已启动隧道 `db`"));
            assert!(text("tunnel-stopping", "db", "").contains("正在停止隧道 `db`"));
            assert!(text("tunnel-stop-failed", "db", "denied").contains("无法停止隧道 `db`"));
            assert!(text("tunnel-remote-forward-refused", "db", "refused")
                .contains("SSH 服务端拒绝了远程转发 `db`"));
            let unavailable = text("tunnel-unavailable", "db", "");
            assert!(unavailable.contains("端口转发"), "{unavailable}");
            let ready = text("mcp-listener-ready", "18765", "");
            assert!(ready.contains("18765") && ready.contains("就绪"), "{ready}");
            let failed = localize_status(
                "mcp-listener-failed",
                "",
                "",
                "MCP daemon failed to start: address in use",
            );
            assert_eq!(failed, "MCP 后台服务启动失败：address in use");
            i18n::set_active_language(Language::ZhCn);
        });
    }

    #[test]
    fn stage_e_optional_suffix_plural_and_variant_kinds_localize_in_both_languages() {
        zh(|| {
            // Optional trailing log-path suffix: tab-closed / tabs-closed.
            assert_eq!(
                localize_status("tab-closed", "build", "", "Closed tab `build`."),
                "已关闭标签 `build`。"
            );
            let closed_log = localize_status(
                "tab-closed",
                "build",
                "/tmp/yshell.log",
                "Closed tab `build`. Stopped logging; log file: `/tmp/yshell.log`.",
            );
            assert!(
                closed_log.contains("已关闭标签 `build`")
                    && closed_log.contains("已停止日志记录")
                    && closed_log.contains("/tmp/yshell.log"),
                "{closed_log}"
            );
            assert_eq!(
                localize_status("tabs-closed", "2", "", "Closed 2 tabs."),
                "已关闭 2 个标签。"
            );
            let tabs_log = localize_status(
                "tabs-closed",
                "2",
                "/tmp/yshell.log",
                "Closed 2 tab(s). Stopped logging; log file: `/tmp/yshell.log`.",
            );
            assert!(
                tabs_log.contains("已关闭 2 个标签")
                    && tabs_log.contains("已停止日志记录")
                    && tabs_log.contains("/tmp/yshell.log"),
                "{tabs_log}"
            );
            let active = localize_status(
                "tabs-closed-active",
                "2",
                "1",
                "Closed 2 tab(s); 1 active connection(s) were disconnected without confirmation.",
            );
            assert!(
                active.contains("已关闭 2 个标签") && active.contains("1 个活动连接被断开"),
                "{active}"
            );
            // Optional count suffix: sftp-ready.
            assert_eq!(
                localize_status("sftp-ready", "sess-1", "", "raw"),
                "运行时会话 `sess-1` 的 SFTP 会话已就绪。"
            );
            let loaded = localize_status(
                "sftp-ready",
                "sess-1",
                "3",
                "SFTP session ready. Loaded 3 SFTP entries from `sess-1`.",
            );
            assert!(
                loaded.contains("SFTP 会话已就绪")
                    && loaded.contains("`sess-1`")
                    && loaded.contains("3 个条目"),
                "{loaded}"
            );
            // Parameter-dependent alternatives.
            assert_eq!(
                localize_status("sftp-failed", "", "boom", "SFTP session failed: boom"),
                "SFTP 会话失败：boom"
            );
            assert_eq!(
                localize_status(
                    "sftp-failed",
                    "sess-1",
                    "boom",
                    "SFTP session failed for runtime session `sess-1`: boom"
                ),
                "运行时会话 `sess-1` 的 SFTP 会话失败：boom"
            );
            assert_eq!(
                localize_status("logging-error", "", "boom", "Terminal logging failed: boom"),
                "终端日志失败：boom"
            );
            assert_eq!(
                localize_status(
                    "logging-error",
                    "sess-1",
                    "boom",
                    "Terminal logging failed for `sess-1`: boom"
                ),
                "终端日志失败（`sess-1`）：boom"
            );
            assert_eq!(
                localize_status("sftp-disconnected", "", "", "raw"),
                "SFTP 会话已断开。请先连接运行时会话。"
            );
            assert_eq!(
                localize_status("sftp-disconnected", "sess-1", "", "raw"),
                "运行时会话 `sess-1` 的 SFTP 会话已断开。"
            );
            // Optional skip/failed counts.
            assert_eq!(
                localize_status("host-keys-imported", "2", "", ""),
                "已导入 2 个主机密钥。"
            );
            assert_eq!(
                localize_status("host-keys-imported", "2", "1", ""),
                "已导入 2 个主机密钥；跳过 1 行。"
            );
            assert_eq!(
                localize_status("sftp-local-moved", "2", "", ""),
                "已移动 2 个本地条目。"
            );
            assert_eq!(
                localize_status("sftp-local-moved", "2", "1", ""),
                "已移动 2 个本地条目。 1 个失败。"
            );
            assert_eq!(
                localize_status("clipboard-pasted-local", "3", "2", ""),
                "已粘贴 3 个本地条目。 2 个失败。"
            );
            assert_eq!(
                localize_status("editor-auth-test-succeeded", "edge", "", ""),
                "对 edge 的认证测试成功。"
            );
            assert_eq!(
                localize_status("editor-auth-test-succeeded", "edge", "2 ms", ""),
                "对 edge 的认证测试成功。启动：2 ms"
            );
            assert!(localize_status("editor-auth-test-loaded", "", "", "")
                .contains("已将已保存会话载入编辑器"));
            // Saved-session move: plain wording, and the sibling-collision
            // rename variant whose original name comes from the fallback.
            assert_eq!(
                localize_status(
                    "session-moved",
                    "One",
                    "Prod",
                    "Moved saved session `One` to `Prod`."
                ),
                "已将已保存会话 `One` 移至 `Prod`。"
            );
            assert_eq!(
                localize_status(
                    "session-moved",
                    "One 2",
                    "Prod",
                    "Moved saved session `One` to `Prod` as `One 2`."
                ),
                "已将已保存会话 `One` 移至 `Prod`，并重命名为 `One 2`。"
            );
            // One kind, several persistence-failure sentence variants.
            assert_eq!(
                localize_status(
                    "quick-command-persist-failed",
                    "ls",
                    "denied",
                    "Failed to delete quick command `ls`: denied"
                ),
                "删除快捷命令 `ls` 失败：denied"
            );
            assert_eq!(
                localize_status(
                    "quick-command-persist-failed",
                    "ls",
                    "denied",
                    "Failed to move quick command `ls`: denied"
                ),
                "移动快捷命令 `ls` 失败：denied"
            );
            assert_eq!(
                localize_status(
                    "quick-command-persist-failed",
                    "ls",
                    "denied",
                    "Failed to duplicate quick command `ls`: denied"
                ),
                "复制快捷命令 `ls` 失败：denied"
            );
            assert_eq!(
                localize_status(
                    "quick-command-persist-failed",
                    "ls",
                    "denied",
                    "Failed to reorder quick commands: denied"
                ),
                "重排快捷命令失败：denied"
            );
            assert_eq!(
                localize_status(
                    "quick-command-persist-failed",
                    "ls",
                    "denied",
                    "Failed to save quick commands: denied"
                ),
                "保存快捷命令失败：denied"
            );
            // Unknown kinds keep the raw Host English fallback even in zh-CN.
            assert_eq!(
                localize_status("future-kind", "p", "", "Raw future detail."),
                "Raw future detail."
            );
            i18n::set_active_language(Language::ZhCn);
        });

        i18n::set_active_language(Language::EnUs);
        // en-US keeps the Host `status_text` byte for byte whenever it exists.
        assert_eq!(
            localize_status("tabs-closed", "2", "", "Closed 2 tabs."),
            "Closed 2 tabs."
        );
        assert_eq!(
            localize_status("tab-closed", "build", "", "Closed tab `build`."),
            "Closed tab `build`."
        );
        assert_eq!(
            localize_status(
                "quick-command-group-updated",
                "New",
                "Old",
                "Renamed group `Old` to `New`."
            ),
            "Renamed group `Old` to `New`."
        );
        assert_eq!(
            localize_status(
                "session-moved",
                "One 2",
                "Prod",
                "Moved saved session `One` to `Prod` as `One 2`."
            ),
            "Moved saved session `One` to `Prod` as `One 2`."
        );
        assert_eq!(
            localize_status("session-moved", "One", "Prod", ""),
            "Moved saved session `One` to `Prod`."
        );
        // With no Host fallback, the English template is composed.
        assert_eq!(localize_status("tabs-closed", "2", "", ""), "Closed 2 tab.");
        assert_eq!(
            localize_status("tab-closed", "build", "/tmp/log", ""),
            "Closed tab `build`. Stopped logging; log file: `/tmp/log`."
        );
        assert_eq!(
            localize_status("host-keys-imported", "2", "1", ""),
            "Imported 2 host key; 1 line was skipped."
        );
        assert_eq!(
            localize_status("tunnel-started", "db", "", ""),
            "Started tunnel `db`."
        );
        assert_eq!(
            localize_status("sftp-ready", "sess-1", "3", ""),
            "SFTP session ready. Loaded 3 SFTP entry from `sess-1`."
        );
        assert_eq!(
            localize_status("quick-command-group-updated", "New", "Old", ""),
            "Renamed group `Old` to `New`."
        );
        assert_eq!(
            localize_status(
                "quick-command-persist-failed",
                "ls",
                "denied",
                "Failed to delete quick command `ls`: denied"
            ),
            "Failed to delete quick command `ls`: denied"
        );
        assert_eq!(
            localize_status("future-kind", "p", "", "Raw future detail."),
            "Raw future detail."
        );
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn host_find_and_logging_inline_errors_localize_known_text_and_keep_raw_detail() {
        zh(|| {
            assert_eq!(
                localize_find_error("Invalid regex: unclosed character class"),
                "正则表达式无效：unclosed character class"
            );
            assert_eq!(localize_find_error("Invalid regex"), "正则表达式无效");
            assert_eq!(
                localize_find_error("search backend exploded"),
                "search backend exploded"
            );
            assert_eq!(
                localize_logging_dialog_error("Enter a file name."),
                "输入文件名。"
            );
            assert_eq!(
                localize_logging_dialog_error("`.` and `..` are not valid file names."),
                "`.` 和 `..` 不是有效的文件名。"
            );
            assert_eq!(
                localize_logging_dialog_error("The file name cannot contain `:`."),
                "文件名不能包含 `:`。"
            );
            assert_eq!(
                localize_logging_dialog_error("Choose a folder for the log file."),
                "请选择日志文件夹。"
            );
            assert_eq!(
                localize_logging_dialog_error(
                    "The session is no longer available. Close the dialog and try again."
                ),
                "会话已不可用，请关闭对话框后重试。"
            );
            assert_eq!(
                localize_logging_dialog_error("Could not open log file `C:/a.log`: access denied"),
                "无法打开日志文件 `C:/a.log`: access denied"
            );
            assert_eq!(
                localize_logging_dialog_error("raw OS error 5"),
                "raw OS error 5"
            );
        });
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            localize_find_error("Invalid regex: unclosed character class"),
            "Invalid regex: unclosed character class"
        );
        assert_eq!(
            localize_logging_dialog_error("The file name cannot contain `:`."),
            "The file name cannot contain `:`."
        );
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn selection_summary_text_formats_characters_and_lines_in_both_languages() {
        zh(|| {
            i18n::set_active_language(Language::ZhCn);
            assert_eq!(selection_summary_text(123, 4), "已选择 123 个字符 · 4 行");
            assert_eq!(selection_summary_text(0, 1), "已选择 0 个字符 · 1 行");
            assert_eq!(selection_summary_text(1, 1), "已选择 1 个字符 · 1 行");

            i18n::set_active_language(Language::EnUs);
            assert_eq!(
                selection_summary_text(123, 4),
                "Selected 123 characters · 4 lines"
            );
            assert_eq!(
                selection_summary_text(0, 1),
                "Selected 0 characters · 1 lines"
            );
            assert_eq!(
                selection_summary_text(1, 1),
                "Selected 1 characters · 1 lines"
            );
        });
        // The helper restores nothing itself; tests leave the catalog zh-CN.
        assert_eq!(i18n::active_language(), Language::ZhCn);
    }

    #[test]
    fn connection_and_serial_status_kinds_localize_and_map_parameters() {
        zh(|| {
            let text = |kind: &str, p1: &str, p2: &str, fallback: &str| {
                localize_status(kind, p1, p2, fallback)
            };
            assert_eq!(
                text("connection-encoding-unavailable", "", "", "raw"),
                "字符编码只能在已连接的 SSH、Telnet 或串口终端上切换。"
            );
            let gbk = yshell_encoding::Encoding::from_id("gbk")
                .expect("gbk in catalog")
                .label();
            assert_eq!(
                text(
                    "connection-encoding-changed",
                    "gbk",
                    "",
                    "Character encoding set to GBK."
                ),
                format!("字符编码已设为 {gbk}。")
            );
            assert_eq!(
                text("session-local-disconnect-unavailable", "", "", "raw"),
                "本地 shell 标签没有可断开的远端连接。"
            );
            assert_eq!(
                text("session-reconnect-unavailable", "", "", "raw"),
                "没有可重连的上一次连接。"
            );
            assert_eq!(
                text(
                    "quick-connect-serial-ports",
                    "3",
                    "",
                    "Found 3 serial port(s)."
                ),
                "已找到 3 个串口。"
            );
            assert_eq!(
                text(
                    "quick-connect-serial-ports-failed",
                    "",
                    "",
                    "Could not list serial ports: access denied"
                ),
                "无法列出串口：access denied"
            );
            assert_eq!(
                text(
                    "session-save-manual-unavailable",
                    "",
                    "",
                    "Only manually created connections can be saved here."
                ),
                "这里只能保存手动创建的连接。"
            );
            assert_eq!(
                text(
                    "session-save-manual-unavailable",
                    "",
                    "",
                    "Saved sessions are edited in the Sessions editor."
                ),
                "已保存会话请在“会话”编辑器中修改。"
            );
            assert_eq!(
                text(
                    "session-reconnect-target-missing",
                    "saved-1",
                    "",
                    "The saved session `saved-1` no longer exists; cannot reconnect."
                ),
                "已保存会话 `saved-1` 已不存在，无法重连。"
            );
            assert_eq!(
                text(
                    "session-reconnect-target-invalid",
                    "saved-1",
                    "",
                    "invalid SSH algorithm allowlist for saved session `saved-1`: bad allowlist"
                ),
                "已保存会话 `saved-1` 的 SSH 算法允许列表无效：bad allowlist"
            );
            assert_eq!(
                text(
                    "session-reconnect-target-invalid",
                    "saved-1",
                    "",
                    "Invalid serial settings for saved session `saved-1`: serial port must not be empty"
                ),
                "已保存会话 `saved-1` 的串口设置无效：serial port must not be empty"
            );
            assert_eq!(
                text(
                    "session-reconnect-target-invalid",
                    "saved-1",
                    "",
                    "Serial parity Mark is not supported for saved session `saved-1`; choose None, Odd, or Even."
                ),
                "已保存会话 `saved-1` 不支持串口校验位 Mark；请选择 None、Odd 或 Even。"
            );
            assert_eq!(
                text(
                    "editor-prefilled",
                    "SSH",
                    "",
                    "Review the connection details before saving."
                ),
                "保存前请检查 `SSH` 的连接信息。"
            );
            assert_eq!(
                text(
                    "editor-prefilled",
                    "",
                    "",
                    "Review the connection details before saving."
                ),
                "保存前请检查连接信息。"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "GBK",
                    "2",
                    "2 character(s) cannot be encoded in GBK and were not sent: 中漢"
                ),
                "2 个字符无法使用 GBK 编码，未发送：中漢"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "",
                    "2",
                    "2 character(s) cannot be encoded and were not sent: 中漢"
                ),
                "2 个字符无法编码，未发送：中漢"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "GBK",
                    "1",
                    "sync target `git-bash`: 1 character(s) cannot be encoded in GBK and were not sent: é"
                ),
                "同步目标 `git-bash`：1 个字符无法使用 GBK 编码，未发送：é"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "GBK",
                    "3",
                    "2 character(s) cannot be encoded and were not sent: 中漢; sync target `git-bash`: 1 character(s) cannot be encoded in GBK and were not sent: é"
                ),
                "2 个字符无法编码，未发送：中漢；同步目标 `git-bash`：1 个字符无法使用 GBK 编码，未发送：é"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "GBK",
                    "1",
                    "1 character(s) cannot be encoded in GBK and nothing was sent: 中"
                ),
                "1 个字符无法使用 GBK 编码，未发送任何内容：中"
            );
            // A `"; "` inside the omitted characters is preserved verbatim.
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "",
                    "1",
                    "1 character(s) cannot be encoded and were not sent: ; 中"
                ),
                "1 个字符无法编码，未发送：; 中"
            );
            assert_eq!(
                text(
                    "terminal-input-unmappable",
                    "",
                    "",
                    "unrecognized Host detail"
                ),
                "unrecognized Host detail"
            );
            assert_eq!(
                text(
                    "serial-parity-unsupported",
                    "Mark",
                    "",
                    "Serial parity Mark is not supported; choose None, Odd, or Even."
                ),
                "不支持串口校验位 Mark；请选择 None、Odd 或 Even。"
            );
            assert_eq!(
                text(
                    "editor-serial-parity-unsupported",
                    "Space",
                    "",
                    "Serial parity `Space` is not supported; choose none, odd, or even."
                ),
                "不支持串口校验位 `Space`；请选择 none、odd 或 even。"
            );
            assert_eq!(
                text(
                    "settings-new-page-quick-connect-enabled",
                    "",
                    "",
                    "New pages will show Quick Connect."
                ),
                "新页面将显示快速连接。"
            );
            assert_eq!(
                text(
                    "settings-new-page-quick-connect-disabled",
                    "",
                    "",
                    "New pages will open directly in the local shell."
                ),
                "新页面将直接打开本地 shell。"
            );
            assert_eq!(
                text(
                    "quick-connect-closed",
                    "",
                    "",
                    "Closed the Quick Connect layer."
                ),
                "已关闭快速连接层。"
            );
            assert_eq!(
                text("serial-hex-toggled", "", "", "HEX display enabled."),
                "已开启 HEX 显示。"
            );
            assert_eq!(
                text("serial-hex-toggled", "", "", "HEX display disabled."),
                "已关闭 HEX 显示。"
            );
            assert_eq!(
                text("serial-hex-cleared", "", "", "Cleared the serial HEX log."),
                "已清空串口 HEX 日志。"
            );
            assert_eq!(
                text("serial-hex-sent", "", "", "Sent 2 hex byte(s)."),
                "已发送 2 个 HEX 字节。"
            );
            assert_eq!(
                text(
                    "serial-hex-newline-updated",
                    "",
                    "",
                    "HEX send newline set to CRLF."
                ),
                "HEX 发送换行符已设为 CRLF。"
            );
            assert_eq!(
                text(
                    "serial-hex-newline-invalid",
                    "",
                    "",
                    "Unknown HEX send newline `xx` (expected cr, lf or crlf)."
                ),
                "未知 HEX 发送换行符 “xx”（应为 cr、lf 或 crlf）。"
            );
            assert_eq!(
                text(
                    "serial-hex-send-invalid",
                    "",
                    "",
                    "Enter hex bytes to send (for example: 48 65 6C 6C 6F)."
                ),
                "请输入要发送的 HEX 字节（例如：48 65 6C 6C 6F）。"
            );
            assert_eq!(
                text(
                    "serial-operation-unavailable",
                    "",
                    "",
                    "HEX display requires a connected serial session."
                ),
                "HEX 显示 需要已连接的串口会话。"
            );
            assert_eq!(
                text(
                    "serial-operation-failed",
                    "",
                    "",
                    "No live serial session is attached."
                ),
                "没有已连接的串口会话。"
            );
            // Quick Connect error detail shares the inline form's mapping.
            assert_eq!(
                text(
                    "quick-connect-error",
                    "Enter a host name or address.",
                    "",
                    "Quick Connect error: Enter a host name or address."
                ),
                "快速连接错误：请输入主机名或地址。"
            );
            // en-US keeps the Host fallback sentence verbatim.
            i18n::set_active_language(Language::EnUs);
            assert_eq!(
                localize_status(
                    "connection-encoding-changed",
                    "gbk",
                    "",
                    "Character encoding set to GBK."
                ),
                "Character encoding set to GBK."
            );
            assert_eq!(
                localize_status(
                    "terminal-input-unmappable",
                    "GBK",
                    "1",
                    "1 character(s) cannot be encoded in GBK and were not sent: é"
                ),
                "1 character(s) cannot be encoded in GBK and were not sent: é"
            );
            assert_eq!(
                localize_status(
                    "editor-prefilled",
                    "SSH",
                    "",
                    "Review the connection details before saving."
                ),
                "Review the connection details before saving."
            );
            i18n::set_active_language(Language::ZhCn);
        });
    }
}

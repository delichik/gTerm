//! Session Logging modal for the GPUI main shell (Phase 7, **v1**).
//!
//! A self-contained in-shell modal that renders the Host-owned terminal
//! logging dialog (`logging_dialog_*` / `logging_*` / `terminal_logging_*`)
//! and sends edits through the existing Host `ui_call` surface. The Host
//! projection is the source of truth for visibility, validation errors, the
//! target file's existence, logging activity and every enablement flag.
//!
//! ## What v1 covers
//!
//! * **Start form** (`logging_active == false`): `Session: <name>`, a
//!   `Directory` input and a `File name` input (plain local buffers; printable
//!   characters, Space, Backspace, Ctrl+V paste as single-line text, Tab /
//!   Shift+Tab / Up / Down walk the focus chain: Directory → File name →
//!   Overwrite (when shown) → Sanitized → Raw → Timestamp → Record input →
//!   the input-confirm switch (when shown) → Cancel → Start Logging. Disabled
//!   and hidden stops are skipped; Space / Enter toggle the focused option or
//!   activate the focused button, typing returns to the active field, Enter on
//!   a field = Start, Esc = close). The Host's `file_name_error_text` /
//!   `path_error_text` are
//!   shown in red under the fields. When the Host reports `file_exists` the
//!   "This file already exists…" warning and an `Overwrite the existing file`
//!   switch appear. Options: `Format` — `Sanitized (plain text)` /
//!   `Raw (with ANSI escapes)` (mutually exclusive), `Timestamp`,
//!   `Record input` plus the local-input warning banner and the
//!   `I understand local input will be recorded` confirmation switch when
//!   recording is on.
//! * **Stop view** (`logging_active == true`): a success glyph, the
//!   "Recording terminal output to this file:" path from `logging_path_text`
//!   (falling back to `logging_file_name_text`), the mode derived from
//!   `logging_mode_text` (`Manual` / `Automatic` / `Off`), the
//!   `logging_file_name_text` file chip, and disabled `Open File` /
//!   `Open Folder` buttons when the Host reports them as available. The Host
//!   exposes **no** `ui_call` for opening a file/folder from the dialog, so v1
//!   deliberately does not guess one (the buttons are read-only / disabled).
//! * **Footer**: `Cancel` (or `Close` in the stop view) sends
//!   `close_logging_dialog`; `Start Logging` syncs the local directory / file
//!   name / option snapshot and then sends `start_logging_from_dialog`;
//!   `Stop Logging` sends `stop_logging_from_dialog`. The Host decides whether
//!   the dialog closes (success) or stays open with an error.
//! * **Closing**: Esc / × / scrim click / Cancel all send
//!   `close_logging_dialog`. While a Start/Stop call is in flight every close
//!   path (and every key) is disabled so a close cannot race the Host call.
//! * **Keyboard**: the modal owns every keydown while visible and the handler
//!   always returns `true`, so nothing leaks to the terminal, Quick Connect,
//!   menus or global shortcuts. Unknown named keys and command chords are
//!   swallowed; only Ctrl+V is interpreted (paste into the active field).
//!
//! ## Host semantics relied on
//!
//! * `update_logging_dialog_file_name` clears `overwrite_confirmed` and
//!   recomputes `file_name_error_text` / `file_exists` on the Host;
//!   `update_logging_dialog_directory` recomputes `file_exists`.
//!   `set_logging_dialog_options` carries the whole five-bool snapshot
//!   (`raw, timestamps, include_input, input_confirmed, overwrite_confirmed`)
//!   and normalizes `input_confirmed = include_input && input_confirmed`.
//!   `start_logging_from_dialog` refreshes the file state, validates, and
//!   closes the dialog only on success.
//! * The local option snapshot is optimistic: a toggle updates the local
//!   switches immediately and sends the new five-bool snapshot. A late echo of
//!   an older snapshot is ignored until the Host echoes the snapshot we last
//!   sent; once it matches, the pending marker clears and the Host is
//!   authoritative again. This is the same late-echo guard as the Quick
//!   Connect / Session Editor / Settings dialogs.
//! * The two text buffers are pending-aware in the same way: an edit records
//!   the expected echo; old projections cannot roll the field back while a
//!   newer echo is outstanding, and a Host-initiated change (no pending edit)
//!   is adopted. Closing (`visible == false`) clears every buffer, the option
//!   snapshot and all transient state; reopening seeds from the projection.
//! * `file_exists` and the error texts stay Host-owned. The local Start gate
//!   mirrors the Slint dialog's `can-start`: non-empty file name, no Host
//!   file-name error, `include_input ⇒ input_confirmed`,
//!   `file_exists ⇒ overwrite_confirmed`, plus `terminal_logging_start_enabled`
//!   (there is an active session). The Host still validates on Start: a stale
//!   local file name is re-checked by `start_logging_from_dialog`, which either
//!   returns an error text or starts.
//! * A Start failure arrives either as a projection with `path_error_text` /
//!   `file_name_error_text` set (Host validation/open error; the dialog stays
//!   open) or as the worker's `start_logging_from_dialog: <error>` status text.
//!   Both clear the pending state and show the error; nothing is assumed
//!   started. Success closes the dialog through the projection. A pending call
//!   also expires after [`ACTION_TIMEOUT`] with an inline failure message so
//!   Esc / Close can never stay locked forever.
//!
//! ## What v1 deliberately does **not** implement
//!
//! * Opening the log file / folder from the stop view (no Host `ui_call`).
//! * A directory picker ("Browse"): the Slint dialog used rfd in the app; the
//!   GPUI dialog edits the directory as plain text only.
//! * Caret movement, selection, Home/End/Delete inside a field; editing is
//!   append/backspace at the end of the active buffer.
//! * The global logging settings page (`Settings > Advanced` / config file),
//!   independent OS tool windows, i18n (English hardcoded, matching the other
//!   Phase 4–7 GPUI dialogs) and a scroll indicator.
//!
//! Contract used by `shell.rs`:
//!   * `ShellState.logging: LoggingView` (mapped from the wire in
//!     `terminal_frame::state_from_projection`)
//!   * `ShellView.logging_dialog: LoggingDialogState`
//!   * `ShellView::logging_dialog_visible()`
//!   * `ShellView::logging_dialog_overlay(theme, cx)`
//!   * `ShellView::handle_logging_dialog_key(ev, window, cx)`
//!   * `ShellView::set_state` calls `logging_dialog.sync(&state.logging)`.
//!   * `terminal_content_owns_keyboard` must treat a visible logging dialog as
//!     a modal (pass `|| self.logging_dialog_visible()` alongside the other
//!     modal flags), and the root render must attach `on_key_down`, skip the
//!     terminal scroll handler and paint the overlay while it is visible.

use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, Rgba, Role, SharedString, Stateful, Toggled, Window,
};
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// How long a `Start Logging` / `Stop Logging` call may stay in flight before
/// the pending state is dropped and an inline failure is shown. The dialog
/// stays open (unless the Host already closed it); nothing is assumed started
/// or stopped. Same budget as the Session Editor save.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(8);

/// Inline failure shown when a Start call did not produce a result in time.
pub const START_TIMEOUT_MESSAGE: &str = "Start did not complete. Check the path and try again.";
/// Inline failure shown when a Stop call did not produce a result in time.
pub const STOP_TIMEOUT_MESSAGE: &str = "Stop did not complete. The log may still be recording.";

/// Warning under the file-name field when the Host reports the file exists.
pub const OVERWRITE_HINT: &str =
    "This file already exists. Confirm to overwrite it, or choose another name.";
/// Warning banner shown while "Record input" is on.
pub const INPUT_WARNING: &str =
    "Local input (including passwords) is logged in plain text. Confirm before enabling.";
/// Label of the separate confirmation switch for recording local input.
pub const INPUT_CONFIRM_LABEL: &str = "I understand local input will be recorded";
/// Hint under "Record input" (from the Slint dialog).
pub const INPUT_HINT: &str = "Starts from now — existing scrollback is not written.";
/// Hint under the Directory field (from the Slint dialog).
pub const DIRECTORY_HINT: &str = "Default: the last used folder, or the configured logs directory.";

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// Host-projected terminal logging dialog state. Every field is copied 1:1
/// from the wire `ShellProjection`; nothing is invented here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoggingView {
    /// `logging_dialog_visible`: the logging dialog is open (start form or
    /// stop prompt).
    pub visible: bool,
    /// `logging_dialog_session_text`: display name of the target session.
    pub session_text: String,
    /// `logging_dialog_directory_text`: directory input text (Host draft).
    pub directory: String,
    /// `logging_dialog_file_name_text`: file-name input text (Host draft).
    pub file_name: String,
    /// `logging_dialog_file_name_error_text`: Host `validate_log_file_name`
    /// error; empty when valid.
    pub file_name_error_text: String,
    /// `logging_dialog_path_error_text`: directory / session / open failure.
    pub path_error_text: String,
    /// `logging_dialog_file_exists`: the target file already exists; drives the
    /// overwrite warning and confirmation switch.
    pub file_exists: bool,
    /// `logging_dialog_raw_format`: `true` = raw (ANSI preserved), `false` =
    /// sanitized plain text.
    pub raw_format: bool,
    /// `logging_dialog_timestamps`: prefix lines with local `[HH:MM:SS]`.
    pub timestamps: bool,
    /// `logging_dialog_include_input`: record local input (default off).
    pub include_input: bool,
    /// `logging_dialog_input_confirmed`: the user confirmed recording input;
    /// Host projects `include_input && input_confirmed`.
    pub input_confirmed: bool,
    /// `logging_dialog_overwrite_confirmed`: the user confirmed overwriting an
    /// existing file.
    pub overwrite_confirmed: bool,
    /// `logging_active`: the active session is writing a log (stop view).
    pub logging_active: bool,
    /// `logging_mode_text`: `off` / `auto` / `manual` (Host
    /// `SessionLoggingMode::id`).
    pub logging_mode_text: String,
    /// `logging_path_text`: active or most recent log file path; empty = none.
    pub logging_path_text: String,
    /// `logging_file_name_text`: file name only (directory stripped) of the
    /// active/recent log; empty when there is no log path.
    pub logging_file_name_text: String,
    /// `terminal_logging_start_enabled`: there is an active session.
    pub terminal_logging_start_enabled: bool,
    /// `terminal_logging_stop_enabled`: the active session is writing a log.
    pub terminal_logging_stop_enabled: bool,
    /// `terminal_logging_open_file_enabled`: the active/recent log file exists.
    pub terminal_logging_open_file_enabled: bool,
    /// `terminal_logging_open_folder_enabled`: the log file's directory exists.
    pub terminal_logging_open_folder_enabled: bool,
}

impl LoggingView {
    /// Map the real Host projection fields into the logging view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.logging_dialog_visible,
            session_text: projection.logging_dialog_session_text.clone(),
            directory: projection.logging_dialog_directory_text.clone(),
            file_name: projection.logging_dialog_file_name_text.clone(),
            file_name_error_text: projection.logging_dialog_file_name_error_text.clone(),
            path_error_text: projection.logging_dialog_path_error_text.clone(),
            file_exists: projection.logging_dialog_file_exists,
            raw_format: projection.logging_dialog_raw_format,
            timestamps: projection.logging_dialog_timestamps,
            include_input: projection.logging_dialog_include_input,
            input_confirmed: projection.logging_dialog_input_confirmed,
            overwrite_confirmed: projection.logging_dialog_overwrite_confirmed,
            logging_active: projection.logging_active,
            logging_mode_text: projection.logging_mode_text.clone(),
            logging_path_text: projection.logging_path_text.clone(),
            logging_file_name_text: projection.logging_file_name_text.clone(),
            terminal_logging_start_enabled: projection.terminal_logging_start_enabled,
            terminal_logging_stop_enabled: projection.terminal_logging_stop_enabled,
            terminal_logging_open_file_enabled: projection.terminal_logging_open_file_enabled,
            terminal_logging_open_folder_enabled: projection.terminal_logging_open_folder_enabled,
        }
    }

    /// Option snapshot projected by the Host (the five-bool Host shape).
    pub fn options(&self) -> LoggingOptions {
        LoggingOptions::from_view(self)
    }

    /// Full log path for the stop view: `logging_path_text`, falling back to
    /// the file-name-only field. Empty when the Host reported neither.
    pub fn display_path(&self) -> &str {
        let path = self.logging_path_text.trim();
        if path.is_empty() {
            self.logging_file_name_text.trim()
        } else {
            path
        }
    }

    /// Whether the Host reports the log file or its folder as openable. The
    /// dialog only shows the (disabled) Open File / Open Folder buttons when
    /// this is true; no Host `ui_call` exists to actually open them.
    pub fn open_controls_available(&self) -> bool {
        self.terminal_logging_open_file_enabled || self.terminal_logging_open_folder_enabled
    }
}

/// Human label for the Host `logging_mode_text` id (`off` / `auto` /
/// `manual`). Unknown non-empty values are shown verbatim so a future Host
/// mode is never hidden.
pub fn logging_mode_display(mode_text: &str) -> String {
    let trimmed = mode_text.trim();
    if trimmed.is_empty() {
        return "Off".to_owned();
    }
    if trimmed.eq_ignore_ascii_case("off") {
        return "Off".to_owned();
    }
    if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("automatic") {
        return "Automatic".to_owned();
    }
    if trimmed.eq_ignore_ascii_case("manual") {
        return "Manual".to_owned();
    }
    trimmed.to_owned()
}

/// Localized display label for the Host logging mode id. The English model
/// helper [`logging_mode_display`] stays unchanged for the pure-logic tests;
/// the stop view renders this version so zh-CN never shows `Automatic` /
/// `Manual`. Unknown non-empty values stay verbatim.
#[must_use]
pub fn logging_mode_label(mode_text: &str) -> String {
    let mode = logging_mode_display(mode_text);
    if i18n::is_english() {
        return mode;
    }
    match mode.as_str() {
        "Off" => i18n::t("Off").to_owned(),
        "Automatic" => i18n::t("automatic").to_owned(),
        "Manual" => i18n::t("manual").to_owned(),
        _ => mode,
    }
}

// ---------------------------------------------------------------------------
// Pure logic: options, fields, Host actions, validation (unit-tested below)
// ---------------------------------------------------------------------------

/// The five-bool logging dialog option snapshot. Field order matches the Host
/// `set_logging_dialog_options(raw_format, timestamps, include_input,
/// input_confirmed, overwrite_confirmed)` signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggingOptions {
    pub raw_format: bool,
    pub timestamps: bool,
    pub include_input: bool,
    pub input_confirmed: bool,
    pub overwrite_confirmed: bool,
}

impl Default for LoggingOptions {
    /// Host `LoggingDialogState::default()` values: sanitized, timestamps on,
    /// input off, nothing confirmed.
    fn default() -> Self {
        Self {
            raw_format: false,
            timestamps: true,
            include_input: false,
            input_confirmed: false,
            overwrite_confirmed: false,
        }
    }
}

impl LoggingOptions {
    /// Snapshot from the Host projection.
    pub fn from_view(view: &LoggingView) -> Self {
        Self {
            raw_format: view.raw_format,
            timestamps: view.timestamps,
            include_input: view.include_input,
            input_confirmed: view.input_confirmed,
            overwrite_confirmed: view.overwrite_confirmed,
        }
    }

    /// Host normalization: confirmation is meaningless (and always false)
    /// while recording local input is off.
    pub fn normalized(mut self) -> Self {
        if !self.include_input {
            self.input_confirmed = false;
        }
        self
    }

    /// The five `HostArg::Bool`s in the exact Host argument order.
    pub fn host_args(self) -> Vec<HostArg> {
        let normalized = self.normalized();
        vec![
            HostArg::Bool(normalized.raw_format),
            HostArg::Bool(normalized.timestamps),
            HostArg::Bool(normalized.include_input),
            HostArg::Bool(normalized.input_confirmed),
            HostArg::Bool(normalized.overwrite_confirmed),
        ]
    }
}

/// One of the two editable text fields in the start form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoggingField {
    #[default]
    Directory,
    FileName,
}

impl LoggingField {
    pub fn label(self) -> &'static str {
        match self {
            LoggingField::Directory => "Directory",
            LoggingField::FileName => "File name",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            LoggingField::Directory => "Log folder",
            LoggingField::FileName => "session-{timestamp}.log",
        }
    }

    pub fn next(self) -> Self {
        match self {
            LoggingField::Directory => LoggingField::FileName,
            LoggingField::FileName => LoggingField::Directory,
        }
    }

    pub fn previous(self) -> Self {
        self.next()
    }
}

/// Keyboard focus stops of the Logging dialog, in Tab order. The two text
/// fields come first, then the visible option rows, then the footer buttons.
/// Conditional rows (Overwrite only when the file exists, Record-input confirm
/// only while Record input is on) and a disabled Start/Stop button are skipped
/// by [`logging_focus_step`], so Tab only lands on rendered, actionable
/// controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoggingFocus {
    #[default]
    Directory,
    FileName,
    Overwrite,
    FormatSanitized,
    FormatRaw,
    Timestamps,
    RecordInput,
    InputConfirm,
    Cancel,
    StartStop,
}

impl LoggingFocus {
    /// The text field this stop edits, if any.
    pub fn text_field(self) -> Option<LoggingField> {
        match self {
            LoggingFocus::Directory => Some(LoggingField::Directory),
            LoggingFocus::FileName => Some(LoggingField::FileName),
            _ => None,
        }
    }

    /// Focus stop for one of the two text fields.
    pub fn of_field(field: LoggingField) -> Self {
        match field {
            LoggingField::Directory => LoggingFocus::Directory,
            LoggingField::FileName => LoggingFocus::FileName,
        }
    }
}

/// Which Logging stops are rendered and actionable in the current projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoggingFocusScope {
    /// Start form (false = the active "Stop Logging" view, which only has the
    /// footer buttons).
    pub start_form: bool,
    /// Overwrite row rendered (Host reports the target file exists).
    pub overwrite: bool,
    /// Record-input confirmation row rendered (Record input is on).
    pub input_confirm: bool,
    /// The footer Start/Stop button is enabled (no local block, no pending).
    pub start_stop_enabled: bool,
}

/// Tab order of every stop before conditional/disabled filtering.
pub const LOGGING_FOCUS_ORDER: [LoggingFocus; 10] = [
    LoggingFocus::Directory,
    LoggingFocus::FileName,
    LoggingFocus::Overwrite,
    LoggingFocus::FormatSanitized,
    LoggingFocus::FormatRaw,
    LoggingFocus::Timestamps,
    LoggingFocus::RecordInput,
    LoggingFocus::InputConfirm,
    LoggingFocus::Cancel,
    LoggingFocus::StartStop,
];

/// The stops offered in the current view, in visual order.
pub fn logging_focus_stops(scope: LoggingFocusScope) -> Vec<LoggingFocus> {
    LOGGING_FOCUS_ORDER
        .iter()
        .copied()
        .filter(|stop| match stop {
            LoggingFocus::Directory
            | LoggingFocus::FileName
            | LoggingFocus::FormatSanitized
            | LoggingFocus::FormatRaw
            | LoggingFocus::Timestamps
            | LoggingFocus::RecordInput => scope.start_form,
            LoggingFocus::Overwrite => scope.start_form && scope.overwrite,
            LoggingFocus::InputConfirm => scope.start_form && scope.input_confirm,
            LoggingFocus::Cancel => true,
            LoggingFocus::StartStop => scope.start_stop_enabled,
        })
        .collect()
}

/// Step one focus stop forward/backward with wrap-around, skipping stops that
/// are not rendered or are disabled. A stale focus (on a stop that just
/// disappeared) keeps moving from its position in the canonical order.
pub fn logging_focus_step(
    current: LoggingFocus,
    forward: bool,
    scope: LoggingFocusScope,
) -> LoggingFocus {
    let stops = logging_focus_stops(scope);
    if stops.is_empty() {
        return LoggingFocus::Cancel;
    }
    let len = LOGGING_FOCUS_ORDER.len();
    let mut index = LOGGING_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = LOGGING_FOCUS_ORDER[index];
        if stops.contains(&candidate) {
            return candidate;
        }
    }
    stops[0]
}

/// Which Host call is currently in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoggingPending {
    Start,
    Stop,
}

impl LoggingPending {
    /// Footer text while the call is in flight.
    pub fn progress_message(self) -> &'static str {
        match self {
            LoggingPending::Start => "Starting logging…",
            LoggingPending::Stop => "Stopping logging…",
        }
    }

    /// Inline failure used when the call times out or its error text is empty.
    pub fn timeout_message(self) -> &'static str {
        match self {
            LoggingPending::Start => START_TIMEOUT_MESSAGE,
            LoggingPending::Stop => STOP_TIMEOUT_MESSAGE,
        }
    }

    /// Host method name; the worker prefixes a failed `ui_call` status text
    /// with `"<method>: <error>"`.
    fn host_method(self) -> &'static str {
        match self {
            LoggingPending::Start => "start_logging_from_dialog",
            LoggingPending::Stop => "stop_logging_from_dialog",
        }
    }
}

/// Why `Start Logging` is disabled. `None` from
/// [`LoggingDialogState::start_block`] means the local gate passes (the Host
/// still validates on Start).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoggingStartBlock {
    /// A Start/Stop call is in flight.
    Pending,
    /// `terminal_logging_start_enabled` is false: there is no active session.
    NoSession,
    /// The directory buffer is empty / whitespace.
    DirectoryRequired,
    /// The file-name buffer is empty / whitespace.
    FileNameRequired,
    /// The Host reported a file-name validation error.
    FileNameInvalid,
    /// Recording local input is on but not separately confirmed.
    InputNotConfirmed,
    /// The Host reports the file exists but overwrite is not confirmed.
    OverwriteNotConfirmed,
}

impl LoggingStartBlock {
    /// Footer explanation shown next to the disabled Start button.
    pub fn message(self) -> &'static str {
        match self {
            LoggingStartBlock::Pending => "Starting logging…",
            LoggingStartBlock::NoSession => "Open a session before starting terminal logging.",
            LoggingStartBlock::DirectoryRequired => "Choose a folder for the log file.",
            LoggingStartBlock::FileNameRequired => "Enter a file name.",
            LoggingStartBlock::FileNameInvalid => "Fix the file name before starting.",
            LoggingStartBlock::InputNotConfirmed => {
                "Confirm that you understand local input will be recorded."
            }
            LoggingStartBlock::OverwriteNotConfirmed => {
                "Confirm overwrite, or choose another name."
            }
        }
    }

    /// True for real validation errors (shown in `critical`), false for
    /// "confirm to continue" states (shown in `caution`).
    pub fn is_error(self) -> bool {
        matches!(
            self,
            LoggingStartBlock::NoSession
                | LoggingStartBlock::DirectoryRequired
                | LoggingStartBlock::FileNameRequired
                | LoggingStartBlock::FileNameInvalid
        )
    }
}

/// Why `Stop Logging` is disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoggingStopBlock {
    /// A Start/Stop call is in flight.
    Pending,
    /// The Host no longer reports the active session as recording, or
    /// `terminal_logging_stop_enabled` is false.
    NotRecording,
}

impl LoggingStopBlock {
    pub fn message(self) -> &'static str {
        match self {
            LoggingStopBlock::Pending => "Stopping logging…",
            LoggingStopBlock::NotRecording => "This session is not recording a log.",
        }
    }
}

fn logging_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `open_logging_dialog` — opens the dialog for the active session (also
/// reachable through the existing `ShellAction::OpenLogging`).
pub fn open_logging_dialog_action() -> ShellAction {
    logging_ui_call("open_logging_dialog", Vec::new())
}

/// `close_logging_dialog` — Cancel / Close / Esc / × / scrim.
pub fn close_logging_dialog_action() -> ShellAction {
    logging_ui_call("close_logging_dialog", Vec::new())
}

/// `stop_logging_from_dialog` — Stop Logging in the stop view.
pub fn stop_logging_from_dialog_action() -> ShellAction {
    logging_ui_call("stop_logging_from_dialog", Vec::new())
}

/// `set_logging_dialog_options([raw, timestamps, include_input,
/// input_confirmed, overwrite_confirmed])`.
pub fn logging_options_action(options: LoggingOptions) -> ShellAction {
    logging_ui_call("set_logging_dialog_options", options.host_args())
}

/// Full-value update for one text buffer (`update_logging_dialog_directory` /
/// `update_logging_dialog_file_name`).
fn logging_text_update_action(field: LoggingField, value: &str) -> ShellAction {
    let method = match field {
        LoggingField::Directory => "update_logging_dialog_directory",
        LoggingField::FileName => "update_logging_dialog_file_name",
    };
    logging_ui_call(method, vec![HostArg::Str(value.to_owned())])
}

/// Keep only printable single-line characters (drops newlines, tabs, NUL and
/// every other control character; Unicode text is preserved).
fn filter_single_line_input(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

fn append_single_line_text(buffer: &mut String, text: &str) -> bool {
    let filtered = filter_single_line_input(text);
    if filtered.is_empty() {
        return false;
    }
    buffer.push_str(&filtered);
    true
}

/// Localized `Session: <name>` subtitle for the dialog header. The catalog
/// msgid `Session: {0}` renders `会话：<name>` in zh-CN (primary, unchanged)
/// and `Session: <name>` in en-US.
fn logging_session_line(session: &str) -> String {
    i18n::t("Session: {0}").replace("{0}", session.trim())
}

// ---------------------------------------------------------------------------
// Local input state (buffers, optimistic options, pending calls)
// ---------------------------------------------------------------------------

/// Local state for the Session Logging modal.
///
/// `directory` / `file_name` are the editable buffers (authoritative while an
/// echo is pending); `options` is the optimistic five-bool snapshot; the
/// `pending_*` fields track the last value sent to the Host so a late echo of
/// an older value can never roll the UI back. All transient state is cleared
/// as soon as the Host projection reports the dialog closed.
#[derive(Debug, Clone)]
pub struct LoggingDialogState {
    /// Directory buffer (plain text, editable).
    pub directory: String,
    /// Caret + selection of the directory buffer (char indices).
    pub directory_caret: Caret,
    /// File-name buffer (plain text, editable).
    pub file_name: String,
    /// Caret + selection of the file-name buffer (char indices).
    pub file_name_caret: Caret,
    /// Field that receives keyboard input.
    pub active_field: LoggingField,
    /// Keyboard focus stop inside the dialog (Tab / Shift+Tab), including the
    /// option rows and footer buttons. Starts on the Directory field.
    pub focus: LoggingFocus,
    /// Optimistic option snapshot (initialized from the Host on open).
    pub options: LoggingOptions,
    /// Whether the previous `sync` saw the dialog open (buffers seeded).
    pub rendered_open: bool,
    /// Host call currently in flight, if any. While set, every close path and
    /// every key is disabled.
    pub pending: Option<LoggingPending>,
    /// When the in-flight call was dispatched (timeout anchor).
    pub pending_started: Option<Instant>,
    /// Inline failure text for the last Start/Stop attempt (worker error or
    /// timeout). Cleared on the next edit / attempt / close.
    pub inline_error: Option<String>,
    /// Directory value whose echo we are waiting for; `None` = no local edit.
    pub pending_directory: Option<String>,
    /// File-name value whose echo we are waiting for; `None` = no local edit.
    pub pending_file_name: Option<String>,
    /// Option snapshot whose echo we are waiting for; `None` = Host is
    /// authoritative for the switches.
    pub pending_options: Option<LoggingOptions>,
}

impl Default for LoggingDialogState {
    fn default() -> Self {
        Self {
            directory: String::new(),
            directory_caret: Caret::default(),
            file_name: String::new(),
            file_name_caret: Caret::default(),
            active_field: LoggingField::Directory,
            focus: LoggingFocus::Directory,
            options: LoggingOptions::default(),
            rendered_open: false,
            pending: None,
            pending_started: None,
            inline_error: None,
            pending_directory: None,
            pending_file_name: None,
            pending_options: None,
        }
    }
}

impl LoggingDialogState {
    /// Synchronize the local state with the Host projection.
    ///
    /// * `visible == false` — clear every buffer, the option snapshot and all
    ///   transient state (closed / never opened).
    /// * Opening (first visible projection) — seed the buffers, options and
    ///   active field from the Host and clear transient state.
    /// * Still open — adopt Host-owned changes when no local edit is pending;
    ///   keep local values while an echo is outstanding so late projections
    ///   cannot roll back typing or toggles. Resolve a pending call from Host
    ///   error texts or the timeout.
    pub fn sync(&mut self, view: &LoggingView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &LoggingView, now: Instant) {
        if !view.visible {
            self.clear();
            return;
        }
        if !self.rendered_open {
            self.directory = view.directory.clone();
            self.directory_caret = Caret::end_of(&self.directory);
            self.file_name = view.file_name.clone();
            self.file_name_caret = Caret::end_of(&self.file_name);
            self.options = LoggingOptions::from_view(view).normalized();
            self.active_field = LoggingField::Directory;
            self.focus = LoggingFocus::Directory;
            self.rendered_open = true;
            self.pending = None;
            self.pending_started = None;
            self.inline_error = None;
            self.pending_directory = None;
            self.pending_file_name = None;
            self.pending_options = None;
            return;
        }

        // Directory: adopt Host changes only when no local echo is pending.
        match &self.pending_directory {
            Some(expected) if view.directory == *expected => self.pending_directory = None,
            Some(_) => {}
            None => {
                if self.directory != view.directory {
                    self.directory = view.directory.clone();
                    self.directory_caret = Caret::end_of(&self.directory);
                }
            }
        }
        // File name: same pending-aware rule.
        match &self.pending_file_name {
            Some(expected) if view.file_name == *expected => self.pending_file_name = None,
            Some(_) => {}
            None => {
                if self.file_name != view.file_name {
                    self.file_name = view.file_name.clone();
                    self.file_name_caret = Caret::end_of(&self.file_name);
                }
            }
        }
        // Options: keep the optimistic snapshot until the Host echoes exactly
        // what we last sent; otherwise the Host is authoritative.
        let projected = LoggingOptions::from_view(view).normalized();
        match self.pending_options {
            Some(expected) if projected == expected => {
                self.pending_options = None;
                self.options = expected;
            }
            Some(_) => {}
            None => self.options = projected,
        }
        // The active (Stop) view has no text fields or option rows: any stale
        // start-form focus lands on the Cancel button so the ring stays visible
        // on a rendered, actionable stop.
        if view.logging_active
            && !matches!(self.focus, LoggingFocus::Cancel | LoggingFocus::StartStop)
        {
            self.focus = LoggingFocus::Cancel;
        }

        // A Host validation / open error answers the in-flight Start call; the
        // projection's error text is shown instead of the inline failure.
        if self.pending == Some(LoggingPending::Start)
            && (!view.path_error_text.trim().is_empty()
                || !view.file_name_error_text.trim().is_empty())
        {
            self.pending = None;
            self.pending_started = None;
            return;
        }
        self.observe_timeout(now);
    }

    /// Clear every buffer and transient flag (dialog closed).
    fn clear(&mut self) {
        self.directory.clear();
        self.directory_caret = Caret::default();
        self.file_name.clear();
        self.file_name_caret = Caret::default();
        self.active_field = LoggingField::Directory;
        self.focus = LoggingFocus::Directory;
        self.options = LoggingOptions::default();
        self.rendered_open = false;
        self.pending = None;
        self.pending_started = None;
        self.inline_error = None;
        self.pending_directory = None;
        self.pending_file_name = None;
        self.pending_options = None;
    }

    /// Current text of one field buffer.
    pub fn field_text(&self, field: LoggingField) -> &str {
        match field {
            LoggingField::Directory => &self.directory,
            LoggingField::FileName => &self.file_name,
        }
    }

    fn field_text_mut(&mut self, field: LoggingField) -> &mut String {
        match field {
            LoggingField::Directory => &mut self.directory,
            LoggingField::FileName => &mut self.file_name,
        }
    }

    /// Caret + selection of one field buffer (char indices, for painting and
    /// tests).
    #[must_use]
    pub fn field_caret(&self, field: LoggingField) -> Caret {
        match field {
            LoggingField::Directory => self.directory_caret,
            LoggingField::FileName => self.file_name_caret,
        }
    }

    /// Record that the active field now differs from the Host projection and
    /// clear a stale inline failure. A file-name edit also clears the local
    /// overwrite confirmation (the Host does the same in
    /// `update_logging_dialog_file_name`).
    fn note_edit(&mut self, field: LoggingField) {
        self.inline_error = None;
        match field {
            LoggingField::Directory => {
                self.pending_directory = Some(self.directory.clone());
            }
            LoggingField::FileName => {
                self.pending_file_name = Some(self.file_name.clone());
                if self.options.overwrite_confirmed {
                    self.options.overwrite_confirmed = false;
                }
                // The Host clears `overwrite_confirmed` when it applies the
                // new file name; track that expected snapshot so an older
                // projection cannot restore the overwrite flag.
                self.pending_options = Some(self.options);
            }
        }
    }

    /// Insert typed / pasted / IME-committed single-line text at the active
    /// field's caret (replacing any selection). Returns `true` when the buffer
    /// changed.
    pub fn append_text(&mut self, text: &str) -> bool {
        let field = self.active_field;
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return false;
        }
        let changed = match field {
            LoggingField::Directory => {
                text_edit::insert(&mut self.directory, &mut self.directory_caret, &filtered)
            }
            LoggingField::FileName => {
                text_edit::insert(&mut self.file_name, &mut self.file_name_caret, &filtered)
            }
        };
        if !changed {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Backspace the active field: remove the selection, or the character
    /// before the caret. Returns `true` when something was removed.
    pub fn backspace(&mut self) -> bool {
        let field = self.active_field;
        let changed = match field {
            LoggingField::Directory => {
                text_edit::backspace(&mut self.directory, &mut self.directory_caret)
            }
            LoggingField::FileName => {
                text_edit::backspace(&mut self.file_name, &mut self.file_name_caret)
            }
        };
        if !changed {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Delete forward in the active field: remove the selection, or the
    /// character at the caret. Returns `true` when something was removed.
    pub fn delete_text(&mut self) -> bool {
        let field = self.active_field;
        let changed = match field {
            LoggingField::Directory => {
                text_edit::delete(&mut self.directory, &mut self.directory_caret)
            }
            LoggingField::FileName => {
                text_edit::delete(&mut self.file_name, &mut self.file_name_caret)
            }
        };
        if !changed {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Move the active field's caret (Left/Right/Home/End/word jumps); with
    /// `extend` (Shift held) the selection anchor is kept.
    pub fn move_caret(&mut self, motion: Motion, extend: bool) -> bool {
        match self.active_field {
            LoggingField::Directory => {
                text_edit::move_caret(&self.directory, &mut self.directory_caret, motion, extend)
            }
            LoggingField::FileName => {
                text_edit::move_caret(&self.file_name, &mut self.file_name_caret, motion, extend)
            }
        }
    }

    /// Select all text in the active field (Ctrl+A).
    pub fn select_all(&mut self) -> bool {
        match self.active_field {
            LoggingField::Directory => {
                text_edit::select_all(&self.directory, &mut self.directory_caret)
            }
            LoggingField::FileName => {
                text_edit::select_all(&self.file_name, &mut self.file_name_caret)
            }
        }
    }

    /// Selected text of the active field (Ctrl+C), if any.
    #[must_use]
    pub fn copy_selection(&self) -> Option<String> {
        match self.active_field {
            LoggingField::Directory => self
                .directory_caret
                .selection(&self.directory)
                .map(str::to_owned),
            LoggingField::FileName => self
                .file_name_caret
                .selection(&self.file_name)
                .map(str::to_owned),
        }
    }

    /// Cut the active field's selection (Ctrl+X): returns the removed text.
    pub fn cut_selection(&mut self) -> Option<String> {
        let field = self.active_field;
        let cut = match field {
            LoggingField::Directory => {
                text_edit::cut(&mut self.directory, &mut self.directory_caret)?
            }
            LoggingField::FileName => {
                text_edit::cut(&mut self.file_name, &mut self.file_name_caret)?
            }
        };
        self.note_edit(field);
        Some(cut)
    }

    /// Remember the last option snapshot sent and return the Host call.
    fn commit_options(&mut self) -> ShellAction {
        self.options = self.options.normalized();
        self.pending_options = Some(self.options);
        logging_options_action(self.options)
    }

    /// Select the `Sanitized` (`false`) or `Raw` (`true`) format. The two
    /// radio options are mutually exclusive through the single `raw_format`
    /// bool; every other option is preserved.
    pub fn set_raw_format(&mut self, raw: bool) -> ShellAction {
        self.inline_error = None;
        self.options.raw_format = raw;
        self.commit_options()
    }

    /// Toggle the line-timestamp switch.
    pub fn toggle_timestamps(&mut self) -> ShellAction {
        self.inline_error = None;
        self.options.timestamps = !self.options.timestamps;
        self.commit_options()
    }

    /// Toggle "Record input". Turning it off revokes the separate confirmation
    /// (Host normalizes `input_confirmed = include_input && input_confirmed`).
    pub fn toggle_include_input(&mut self) -> ShellAction {
        self.inline_error = None;
        self.options.include_input = !self.options.include_input;
        if !self.options.include_input {
            self.options.input_confirmed = false;
        }
        self.commit_options()
    }

    /// Toggle the "I understand local input will be recorded" confirmation.
    /// Only meaningful while "Record input" is on; it can never become true
    /// while recording is off.
    pub fn toggle_input_confirmed(&mut self) -> ShellAction {
        self.inline_error = None;
        self.options.input_confirmed = self.options.include_input && !self.options.input_confirmed;
        self.commit_options()
    }

    /// Toggle the overwrite confirmation.
    pub fn toggle_overwrite_confirmed(&mut self) -> ShellAction {
        self.inline_error = None;
        self.options.overwrite_confirmed = !self.options.overwrite_confirmed;
        self.commit_options()
    }

    /// Why `Start Logging` is disabled for the current local state and Host
    /// view, or `None` when the local gate passes.
    ///
    /// Mirrors the Slint dialog's `can-start` plus the Host
    /// `terminal_logging_start_enabled` flag. `file_exists` and the error
    /// texts are Host-owned; a stale local file name is re-validated by the
    /// Host when `start_logging_from_dialog` runs.
    pub fn start_block(&self, view: &LoggingView) -> Option<LoggingStartBlock> {
        if self.pending.is_some() {
            return Some(LoggingStartBlock::Pending);
        }
        if !view.terminal_logging_start_enabled {
            return Some(LoggingStartBlock::NoSession);
        }
        if self.directory.trim().is_empty() {
            return Some(LoggingStartBlock::DirectoryRequired);
        }
        if self.file_name.trim().is_empty() {
            return Some(LoggingStartBlock::FileNameRequired);
        }
        if !view.file_name_error_text.trim().is_empty() {
            return Some(LoggingStartBlock::FileNameInvalid);
        }
        if self.options.include_input && !self.options.input_confirmed {
            return Some(LoggingStartBlock::InputNotConfirmed);
        }
        if view.file_exists && !self.options.overwrite_confirmed {
            return Some(LoggingStartBlock::OverwriteNotConfirmed);
        }
        None
    }

    /// Why `Stop Logging` is disabled, or `None` when it can be pressed.
    pub fn stop_block(&self, view: &LoggingView) -> Option<LoggingStopBlock> {
        if self.pending.is_some() {
            return Some(LoggingStopBlock::Pending);
        }
        if !view.logging_active || !view.terminal_logging_stop_enabled {
            return Some(LoggingStopBlock::NotRecording);
        }
        None
    }

    /// The ordered Host calls for `Start Logging`.
    ///
    /// The local directory / file-name buffers and the full five-bool option
    /// snapshot are sent first, **then** `start_logging_from_dialog`, so the
    /// Host validates and starts with exactly what the user sees. The option
    /// snapshot comes after the file-name update on purpose:
    /// `update_logging_dialog_file_name` clears `overwrite_confirmed` on the
    /// Host, and the following `set_logging_dialog_options` restores the
    /// user's confirmation before the start call.
    pub fn start_actions(&self, _view: &LoggingView) -> Vec<ShellAction> {
        vec![
            logging_text_update_action(LoggingField::Directory, &self.directory),
            logging_text_update_action(LoggingField::FileName, &self.file_name),
            logging_options_action(self.options),
            logging_ui_call("start_logging_from_dialog", Vec::new()),
        ]
    }

    /// `start_actions` when the local gate passes, otherwise `None`.
    pub fn try_start_actions(&self, view: &LoggingView) -> Option<Vec<ShellAction>> {
        if self.start_block(view).is_some() {
            return None;
        }
        Some(self.start_actions(view))
    }

    /// `stop_logging_from_dialog`.
    pub fn stop_action(&self) -> ShellAction {
        stop_logging_from_dialog_action()
    }

    /// `close_logging_dialog`.
    pub fn close_action(&self) -> ShellAction {
        close_logging_dialog_action()
    }

    /// Mark a Start call as in flight (the caller has checked `start_block`).
    pub fn begin_start(&mut self, now: Instant) {
        self.pending = Some(LoggingPending::Start);
        self.pending_started = Some(now);
        self.inline_error = None;
    }

    /// Mark a Stop call as in flight (the caller has checked `stop_block`).
    pub fn begin_stop(&mut self, now: Instant) {
        self.pending = Some(LoggingPending::Stop);
        self.pending_started = Some(now);
        self.inline_error = None;
    }

    /// Resolve an in-flight call from the worker's failure status text
    /// (`"<method>: <error>"`). Anything else (the Host's success sentence, an
    /// unrelated status) is ignored.
    pub fn observe_status(&mut self, status_text: &str) {
        let Some(kind) = self.pending else {
            return;
        };
        let trimmed = status_text.trim();
        let Some(rest) = trimmed.strip_prefix(kind.host_method()) else {
            return;
        };
        let Some(detail) = rest.strip_prefix(':') else {
            return;
        };
        let detail = detail.trim();
        self.pending = None;
        self.pending_started = None;
        self.inline_error = Some(if detail.is_empty() {
            kind.timeout_message().to_owned()
        } else {
            match kind {
                LoggingPending::Start => {
                    i18n::t("Could not start logging: {0}").replace("{0}", detail)
                }
                LoggingPending::Stop => {
                    i18n::t("Could not stop logging: {0}").replace("{0}", detail)
                }
            }
        });
    }

    /// Drop an in-flight call that has not resolved within [`ACTION_TIMEOUT`]
    /// and show an inline failure. The dialog stays open; nothing is assumed
    /// started or stopped.
    pub fn observe_timeout(&mut self, now: Instant) {
        let Some(kind) = self.pending else {
            return;
        };
        let expired = self
            .pending_started
            .is_some_and(|started| now.saturating_duration_since(started) >= ACTION_TIMEOUT);
        if expired {
            self.pending = None;
            self.pending_started = None;
            self.inline_error = Some(kind.timeout_message().to_owned());
        }
    }
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the Auth / Settings / Editor cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoggingButtonKind {
    Primary,
    Secondary,
    Critical,
}

/// One dialog button: 28 px tall, 4 px radius, accent fill for the primary
/// action, neutral `control_bg` for secondary and `critical` fill for the
/// destructive action. Disabled buttons have no hover, no click handler, no
/// pointer cursor and a dimmed fill.
fn logging_button(
    id: &'static str,
    label: &'static str,
    kind: LoggingButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(i18n::t(label))
        // E4: real AccessKit disabled state while the action is gated.
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs();
    if focused {
        button = button.border_1().border_color(theme.focus_ring);
    }
    button = match kind {
        LoggingButtonKind::Primary => button
            .bg(theme.accent)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.accent_text),
        LoggingButtonKind::Secondary => {
            button.bg(theme.control_bg).text_color(theme.text_secondary)
        }
        LoggingButtonKind::Critical => button
            .bg(theme.critical)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.accent_text),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                LoggingButtonKind::Primary => style.bg(theme.accent_hover),
                LoggingButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                LoggingButtonKind::Critical => style.opacity(0.9),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        button = button.opacity(0.5).cursor_not_allowed();
    }
    // E4: delayed hover hint mirrors the localized accessible label.
    accessibility::with_tooltip(
        button.child(i18n::t(label)),
        SharedString::from(i18n::t(label)),
        theme,
    )
}

/// Whole-row on/off switch (Settings dialog idiom): `Role::Switch` +
/// `aria_toggled`, switch control on the right.
fn switch_control(theme: &Theme, on: bool) -> Div {
    div()
        .flex_none()
        .w(px(32.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .bg(if on { theme.accent } else { theme.control_bg })
        .border_1()
        .border_color(if on { theme.accent } else { theme.border })
        .flex()
        .flex_row()
        .items_center()
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .child(div().size(px(12.0)).rounded_full().bg(if on {
            theme.accent_text
        } else {
            theme.text_muted
        }))
}

fn switch_with_label(theme: &Theme, on: bool) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_none()
        .child(switch_control(theme, on))
        .child(
            div()
                .text_xs()
                .text_color(if on {
                    theme.text_primary
                } else {
                    theme.text_muted
                })
                .child(if on { i18n::t("On") } else { i18n::t("Off") }),
        )
}

/// Selected-state radio dot.
fn radio_dot(theme: &Theme, selected: bool) -> Div {
    let dot = div()
        .flex_none()
        .size(px(14.0))
        .rounded_full()
        .border_1()
        .border_color(if selected {
            theme.accent
        } else {
            theme.text_muted
        })
        .flex()
        .items_center()
        .justify_center();
    if selected {
        dot.child(div().size(px(6.0)).rounded_full().bg(theme.accent))
    } else {
        dot
    }
}

/// A fixed-width label cell shared by the form rows (Directory / File name /
/// Format / Timestamp / Record input).
fn logging_label_cell(label: &'static str, theme: &Theme) -> Div {
    div()
        .w(px(104.0))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(i18n::t(label)),
        )
        .child(div().text_xs().text_color(theme.critical).child("*"))
}

/// A form row: label column + flexible control column.
fn logging_form_row(
    label: &'static str,
    required: bool,
    control: impl IntoElement,
    theme: &Theme,
) -> Div {
    let label_cell = if required {
        logging_label_cell(label, theme)
    } else {
        div()
            .w(px(104.0))
            .flex_none()
            .text_xs()
            .text_color(theme.text_secondary)
            .child(i18n::t(label))
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .w_full()
        .flex_none()
        .child(label_cell)
        .child(div().flex_1().min_w_0().child(control))
}

/// Indented hint line under a form row (aligned with the control column).
fn logging_hint(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .w_full()
        .flex_none()
        .pl(px(116.0))
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.into())
}

/// Indented red error line with a warning glyph.
fn logging_error_line(text: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_1p5()
        .w_full()
        .flex_none()
        .pl(px(116.0))
        .child(
            div()
                .flex_none()
                .child(icons::icon("warning", 13.0, theme.critical)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(
                    crate::view::language::localize_logging_dialog_error(text),
                )),
        )
}

/// Section heading inside the body ("Destination", "Options").
fn logging_section_title(title: &'static str, theme: &Theme) -> Div {
    div()
        .w_full()
        .flex_none()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .child(i18n::t(title))
}

/// Caution-wash panel used by the overwrite prompt and the local-input
/// warning.
fn logging_caution_box(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .flex_none()
        .p_3()
        .rounded_md()
        .bg(theme.caution.opacity(0.08))
        .border_1()
        .border_color(theme.caution.opacity(0.35))
}

/// Neutral informational banner with a shield icon (read-only notice).
fn logging_note(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .w_full()
        .flex_none()
        .p_2()
        .rounded_md()
        .bg(theme.surface_bg)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex_none()
                .child(icons::icon("shield", 14.0, theme.text_muted)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(text.into()),
        )
}

/// One single-line input row. The modal's key handler routes keyboard input to
/// `active_field`, so the focused field shows the accent focus border and
/// caret. Values are plain (non-secret) text.
fn logging_text_field(
    id: &'static str,
    field: LoggingField,
    value: &str,
    caret: Caret,
    active: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(i18n::t(field.label()))
        .aria_placeholder(field.placeholder());
    if !value.is_empty() {
        el = el.aria_value(SharedString::from(value.to_owned()));
    }
    let mut el = el
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_h(px(32.0))
        .px_3()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if active {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .cursor_text()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                let focus_changed = this.logging_dialog.focus != LoggingFocus::of_field(field);
                let field_changed = this.logging_dialog.active_field != field;
                this.logging_dialog.focus = LoggingFocus::of_field(field);
                if field_changed {
                    this.logging_dialog.active_field = field;
                }
                if focus_changed || field_changed {
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.logging_dialog.active_field = field;
                this.logging_dialog.focus = LoggingFocus::of_field(field);
                let target = match field {
                    LoggingField::Directory => {
                        crate::view::text_context_menu::TextMenuTarget::LoggingDirectory
                    }
                    LoggingField::FileName => {
                        crate::view::text_context_menu::TextMenuTarget::LoggingFileName
                    }
                };
                this.open_text_context_menu(
                    target,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
    // Stage F / task-4: the focused field keeps its caret row while an IME
    // composition is being painted, so the inline preedit shows even when the
    // buffer is still empty (placeholder + bare caret hidden meanwhile).
    let painting_preedit = super::ime_preedit::is_painting();
    if value.is_empty() && !(active && painting_preedit) {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_muted)
                .child(field.placeholder()),
        );
        if active {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
    } else if active {
        el = el.child(super::ime_preedit::field_row(
            value,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        ));
    } else {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_primary)
                .child(SharedString::from(value.to_owned())),
        );
    }
    el
}

/// A switch row inside the 104 px form grid (Timestamp / Record input).
fn logging_switch_row(
    id: &'static str,
    label: &'static str,
    on: bool,
    focus_stop: LoggingFocus,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(i18n::t(label))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .w_full()
        .flex_none()
        .min_h(px(28.0))
        .rounded_md()
        .when(focused, |el| {
            el.bg(theme.selection_bg)
                .border_1()
                .border_color(theme.focus_ring)
        })
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.logging_dialog.focus = focus_stop;
                on_click(this, window, cx);
            }),
        )
        .child(
            div()
                .w(px(104.0))
                .flex_none()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(i18n::t(label)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .child(switch_with_label(theme, on)),
        )
}

/// Full-width switch row used inside the caution panels (overwrite / input
/// confirmation): label on the left, switch on the right.
fn logging_toggle_row(
    id: &'static str,
    label: &'static str,
    on: bool,
    focus_stop: LoggingFocus,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(i18n::t(label))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .w_full()
        .flex_none()
        .min_h(px(28.0))
        .px_2()
        .rounded_md()
        .when(focused, |el| {
            el.bg(theme.selection_bg)
                .border_1()
                .border_color(theme.focus_ring)
        })
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.logging_dialog.focus = focus_stop;
                on_click(this, window, cx);
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.text_primary)
                .child(i18n::t(label)),
        )
        .child(switch_with_label(theme, on))
}

/// One radio option of the Format row (`Sanitized` / `Raw`).
fn logging_radio(
    id: &'static str,
    label: &'static str,
    selected: bool,
    focus_stop: LoggingFocus,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        // ListItem + aria_selected (same idiom as the Settings language /
        // appearance segmented controls): AccessKit exposes it as UIA
        // SelectionItem, while Role::RadioButton exposes no UIA pattern at
        // all. UIA Select then activates the real click handler.
        .role(Role::ListItem)
        .aria_label(i18n::t(label))
        .aria_selected(selected)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_none()
        .min_h(px(28.0))
        .px_2()
        .rounded_md()
        .when(focused, |el| {
            el.bg(theme.selection_bg)
                .border_1()
                .border_color(theme.focus_ring)
        })
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.logging_dialog.focus = focus_stop;
                on_click(this, window, cx);
            }),
        )
        .child(radio_dot(theme, selected))
        .child(
            div()
                .text_xs()
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .child(i18n::t(label)),
        )
}

/// Full-window scrim: `theme.scrim`, centered card, `occlude()` so nothing
/// behind the modal can be hovered or clicked. Left click requests close
/// through the Host (ignored while a call is pending); right/middle clicks are
/// only swallowed.
fn logging_scrim(card: Stateful<Div>, theme: &Theme, cx: &mut Context<ShellView>) -> Stateful<Div> {
    div()
        .id("logging-scrim")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme.scrim)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.logging_dialog_request_close(window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .child(card)
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl LoggingDialogState {
    /// Right-click context-menu capability snapshot for one logging field.
    /// (`editable` is additionally gated on `!logging_active` by the caller,
    /// which owns the projected view.)
    #[must_use]
    pub(crate) fn text_menu_caps(
        &self,
        field: LoggingField,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        let active = self.active_field == field;
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: active && self.field_caret(field).has_selection(),
            has_text: !self.field_text(field).is_empty(),
            editable: active && self.pending.is_none(),
            masked: false,
            paste_available: false,
        }
    }
}

impl ShellView {
    pub(crate) fn logging_dialog_visible(&self) -> bool {
        self.state().logging.visible
    }

    /// Append typed / pasted text to the active field and send the full new
    /// value to the Host (`update_logging_dialog_directory` /
    /// `update_logging_dialog_file_name`).
    fn logging_dialog_append_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let field = self.logging_dialog.active_field;
        if self.logging_dialog.append_text(text) {
            let value = self.logging_dialog.field_text(field).to_owned();
            self.dispatch(logging_text_update_action(field, &value), window, cx);
            cx.notify();
        }
    }

    fn logging_dialog_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let field = self.logging_dialog.active_field;
        if self.logging_dialog.backspace() {
            let value = self.logging_dialog.field_text(field).to_owned();
            self.dispatch(logging_text_update_action(field, &value), window, cx);
            cx.notify();
        }
    }

    /// Push the active field's current value to the Host after a local edit
    /// (Delete / cut) and re-render.
    fn logging_dialog_commit_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.logging_dialog.active_field;
        let value = self.logging_dialog.field_text(field).to_owned();
        self.dispatch(logging_text_update_action(field, &value), window, cx);
        cx.notify();
    }

    /// Delete forward in the active field and push the new value to the Host.
    fn logging_dialog_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        if self.logging_dialog.delete_text() {
            self.logging_dialog_commit_field(window, cx);
        }
    }

    /// Cut the active field's selection to the clipboard and push the new
    /// value to the Host.
    fn logging_dialog_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        if let Some(text) = self.logging_dialog.cut_selection() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.logging_dialog_commit_field(window, cx);
        }
    }

    /// Caret movement / selection in the active field (local only; no Host
    /// call — the buffer text does not change).
    fn logging_dialog_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if self.logging_dialog.move_caret(motion, extend) {
            cx.notify();
        }
    }

    /// Esc / × / scrim / Cancel / Close. Ignored while a Start/Stop call is in
    /// flight so a close request cannot race the Host.
    fn logging_dialog_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        self.dispatch(self.logging_dialog.close_action(), window, cx);
    }

    /// Radio click: Sanitized (`raw == false`) / Raw (`raw == true`).
    fn logging_dialog_set_format(
        &mut self,
        raw: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let action = self.logging_dialog.set_raw_format(raw);
        self.dispatch(action, window, cx);
        cx.notify();
    }

    fn logging_dialog_toggle_timestamps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let action = self.logging_dialog.toggle_timestamps();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    fn logging_dialog_toggle_include_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let action = self.logging_dialog.toggle_include_input();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    fn logging_dialog_toggle_input_confirmed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let action = self.logging_dialog.toggle_input_confirmed();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    fn logging_dialog_toggle_overwrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let action = self.logging_dialog.toggle_overwrite_confirmed();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Start button / Enter: validate locally, mark the call pending, then
    /// send the full-buffer sync calls followed by `start_logging_from_dialog`.
    /// The dialog closes only when the Host projection says `visible = false`;
    /// a failure keeps it open with the Host error or the inline failure.
    fn logging_dialog_begin_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let view = self.state().logging.clone();
        let Some(actions) = self.logging_dialog.try_start_actions(&view) else {
            // The footer already shows why Start is disabled; no Host call.
            return;
        };
        self.logging_dialog.begin_start(Instant::now());
        for action in actions {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Stop button: validate the Host flags, mark the call pending, then send
    /// `stop_logging_from_dialog`.
    fn logging_dialog_begin_stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        let view = self.state().logging.clone();
        if self.logging_dialog.stop_block(&view).is_some() {
            return;
        }
        self.logging_dialog.begin_stop(Instant::now());
        let action = self.logging_dialog.stop_action();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Activate the focused non-text stop: toggle the focused option row, close
    /// with Cancel, or run Start / Stop. Text-field stops edit through the
    /// regular key path instead.
    fn logging_dialog_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logging_dialog.pending.is_some() {
            return;
        }
        match self.logging_dialog.focus {
            LoggingFocus::Directory | LoggingFocus::FileName => {}
            LoggingFocus::Overwrite => self.logging_dialog_toggle_overwrite(window, cx),
            LoggingFocus::FormatSanitized => self.logging_dialog_set_format(false, window, cx),
            LoggingFocus::FormatRaw => self.logging_dialog_set_format(true, window, cx),
            LoggingFocus::Timestamps => self.logging_dialog_toggle_timestamps(window, cx),
            LoggingFocus::RecordInput => self.logging_dialog_toggle_include_input(window, cx),
            LoggingFocus::InputConfirm => self.logging_dialog_toggle_input_confirmed(window, cx),
            LoggingFocus::Cancel => self.logging_dialog_request_close(window, cx),
            LoggingFocus::StartStop => {
                if self.state().logging.logging_active {
                    self.logging_dialog_begin_stop(window, cx);
                } else {
                    self.logging_dialog_begin_start(window, cx);
                }
            }
        }
    }

    /// Header: "Session Logging" + `Session: <name>` line + × close button.
    fn logging_dialog_header(
        &self,
        view: &LoggingView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.logging_dialog.pending.is_some();
        let session = view.session_text.trim();
        let mut title_block = div().flex().flex_col().gap_1().flex_1().min_w_0().child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(i18n::t("Session Logging")),
        );
        if !session.is_empty() {
            title_block = title_block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        div()
                            .flex_none()
                            .child(icons::icon("terminal", 13.0, theme.text_muted)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(logging_session_line(session))),
                    ),
            );
        }

        let mut close = div()
            .id("logging-close")
            .role(Role::Button)
            .aria_label(i18n::t("Close Session Logging"))
            .size(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .text_color(theme.text_muted)
            .child("×");
        if pending {
            close = close.opacity(0.4).cursor_not_allowed().on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            );
        } else {
            close = close
                .cursor_pointer()
                .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.logging_dialog_request_close(window, cx);
                    }),
                );
        }

        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_5()
            .pt_4()
            .pb_3()
            .child(title_block)
            .child(close)
    }

    /// Start form body: Destination + Options.
    fn logging_start_form(
        &self,
        view: &LoggingView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let state = &self.logging_dialog;
        let mut destination = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .flex_none()
            .child(logging_section_title("Destination", theme))
            .child(logging_form_row(
                "Directory",
                true,
                logging_text_field(
                    "logging-directory",
                    LoggingField::Directory,
                    &state.directory,
                    state.directory_caret,
                    state.focus == LoggingFocus::Directory,
                    theme,
                    cx,
                ),
                theme,
            ))
            .child(logging_hint(i18n::t(DIRECTORY_HINT), theme))
            .child(logging_form_row(
                "File name",
                true,
                logging_text_field(
                    "logging-file-name",
                    LoggingField::FileName,
                    &state.file_name,
                    state.file_name_caret,
                    state.focus == LoggingFocus::FileName,
                    theme,
                    cx,
                ),
                theme,
            ));

        if !view.file_name_error_text.trim().is_empty() {
            destination = destination.child(logging_error_line(&view.file_name_error_text, theme));
        }
        if view.file_exists {
            let mut overwrite = logging_caution_box(theme).child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(
                        div()
                            .flex_none()
                            .child(icons::icon("warning", 14.0, theme.caution)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.caution)
                            .child(i18n::t(OVERWRITE_HINT)),
                    ),
            );
            overwrite = overwrite.child(logging_toggle_row(
                "logging-overwrite",
                "Overwrite the existing file",
                state.options.overwrite_confirmed,
                LoggingFocus::Overwrite,
                state.focus == LoggingFocus::Overwrite,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_toggle_overwrite(window, cx),
            ));
            destination = destination.child(overwrite);
        }
        if !view.path_error_text.trim().is_empty() {
            destination = destination.child(logging_error_line(&view.path_error_text, theme));
        }

        let mut options = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .flex_none()
            .child(logging_section_title("Options", theme))
            .child(logging_form_row(
                "Format",
                false,
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .child(logging_radio(
                        "logging-format-sanitized",
                        "Sanitized (plain text)",
                        !state.options.raw_format,
                        LoggingFocus::FormatSanitized,
                        state.focus == LoggingFocus::FormatSanitized,
                        theme,
                        cx,
                        |this, window, cx| this.logging_dialog_set_format(false, window, cx),
                    ))
                    .child(logging_radio(
                        "logging-format-raw",
                        "Raw (with ANSI escapes)",
                        state.options.raw_format,
                        LoggingFocus::FormatRaw,
                        state.focus == LoggingFocus::FormatRaw,
                        theme,
                        cx,
                        |this, window, cx| this.logging_dialog_set_format(true, window, cx),
                    )),
                theme,
            ))
            .child(logging_switch_row(
                "logging-timestamps",
                "Timestamp",
                state.options.timestamps,
                LoggingFocus::Timestamps,
                state.focus == LoggingFocus::Timestamps,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_toggle_timestamps(window, cx),
            ))
            .child(logging_switch_row(
                "logging-record-input",
                "Record input",
                state.options.include_input,
                LoggingFocus::RecordInput,
                state.focus == LoggingFocus::RecordInput,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_toggle_include_input(window, cx),
            ))
            .child(logging_hint(i18n::t(INPUT_HINT), theme));

        if state.options.include_input {
            options = options.child(
                logging_caution_box(theme)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_2()
                            .w_full()
                            .flex_none()
                            .child(div().flex_none().child(icons::icon(
                                "warning",
                                14.0,
                                theme.caution,
                            )))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(theme.caution)
                                    .child(i18n::t(INPUT_WARNING)),
                            ),
                    )
                    .child(logging_toggle_row(
                        "logging-input-confirm",
                        INPUT_CONFIRM_LABEL,
                        state.options.input_confirmed,
                        LoggingFocus::InputConfirm,
                        state.focus == LoggingFocus::InputConfirm,
                        theme,
                        cx,
                        |this, window, cx| this.logging_dialog_toggle_input_confirmed(window, cx),
                    )),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .flex_none()
            .child(destination)
            .child(options)
    }

    /// Stop view body: current path, mode / file chips and the read-only Open
    /// File / Open Folder buttons when the Host reports them as available.
    fn logging_stop_view(
        &self,
        view: &LoggingView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let path = view.display_path().to_owned();
        let mode = logging_mode_label(&view.logging_mode_text);
        let file_name = view.logging_file_name_text.trim().to_owned();

        let mut body = div().flex().flex_col().gap_3().w_full().flex_none().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .flex_none()
                        .child(icons::icon("check", 16.0, theme.success)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(i18n::t("Recording terminal output to this file:")),
                ),
        );

        let (path_text, path_color) = if path.is_empty() {
            (
                i18n::t("No log file path reported yet.").to_owned(),
                theme.text_muted,
            )
        } else {
            (path.clone(), theme.text_primary)
        };
        body = body.child(
            div()
                .w_full()
                .flex_none()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(theme.input_bg)
                .border_1()
                .border_color(theme.input_border)
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .text_color(path_color)
                        .child(SharedString::from(path_text)),
                ),
        );

        let mut meta = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_4()
            .w_full()
            .flex_none()
            .child(logging_meta("Mode", &mode, theme));
        if !file_name.is_empty() {
            meta = meta.child(logging_meta("File", &file_name, theme));
        }
        body = body.child(meta);

        if view.open_controls_available() {
            let mut open_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .flex_none();
            if view.terminal_logging_open_file_enabled {
                open_row = open_row.child(logging_button(
                    "logging-open-file",
                    "Open File",
                    LoggingButtonKind::Secondary,
                    false,
                    false,
                    theme,
                    cx,
                    |_this, _window, _cx| {},
                ));
            }
            if view.terminal_logging_open_folder_enabled {
                open_row = open_row.child(logging_button(
                    "logging-open-folder",
                    "Open Folder",
                    LoggingButtonKind::Secondary,
                    false,
                    false,
                    theme,
                    cx,
                    |_this, _window, _cx| {},
                ));
            }
            body = body.child(open_row).child(logging_note(
                theme,
                "Opening the log file or folder is not available from this dialog in this build.",
            ));
        }

        body
    }

    /// Footer: pending / inline error / local Start-gate explanation on the
    /// left; Cancel/Close and Start/Stop on the right.
    fn logging_dialog_footer(
        &self,
        view: &LoggingView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.logging_dialog.pending;
        let inline_error = self.logging_dialog.inline_error.clone();
        let active = view.logging_active;
        let focus = self.logging_dialog.focus;
        let start_block = self.logging_dialog.start_block(view);
        let stop_block = self.logging_dialog.stop_block(view);

        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0();
        if let Some(kind) = pending {
            left = left.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(kind.progress_message()),
            );
        } else if let Some(error) = inline_error {
            left = left
                .child(
                    div()
                        .flex_none()
                        .child(icons::icon("warning", 14.0, theme.critical)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme.critical)
                        .child(SharedString::from(error)),
                );
        } else if !active {
            if let Some(block) = start_block {
                let color = if block.is_error() {
                    theme.critical
                } else {
                    theme.caution
                };
                left = left.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(color)
                        .child(i18n::t(block.message())),
                );
            }
        } else if let Some(block) = stop_block {
            left = left.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(i18n::t(block.message())),
            );
        }

        let close_label = if active { "Close" } else { "Cancel" };
        let mut buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_none()
            .child(logging_button(
                "logging-cancel",
                close_label,
                LoggingButtonKind::Secondary,
                pending.is_none(),
                focus == LoggingFocus::Cancel,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_request_close(window, cx),
            ));
        if active {
            let stop_enabled = stop_block.is_none();
            let stop_label = if pending == Some(LoggingPending::Stop) {
                "Stopping…"
            } else {
                "Stop Logging"
            };
            buttons = buttons.child(logging_button(
                "logging-stop",
                stop_label,
                LoggingButtonKind::Critical,
                stop_enabled,
                focus == LoggingFocus::StartStop && stop_enabled,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_begin_stop(window, cx),
            ));
        } else {
            let start_enabled = start_block.is_none();
            let start_label = if pending == Some(LoggingPending::Start) {
                "Starting…"
            } else {
                "Start Logging"
            };
            buttons = buttons.child(logging_button(
                "logging-start",
                start_label,
                LoggingButtonKind::Primary,
                start_enabled,
                focus == LoggingFocus::StartStop && start_enabled,
                theme,
                cx,
                |this, window, cx| this.logging_dialog_begin_start(window, cx),
            ));
        }

        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_5()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(left)
            .child(buttons)
    }

    /// Session Logging overlay: full-window scrim + centered 600 px card with a
    /// scrollable body. `None` when the Host projection reports the dialog
    /// closed.
    pub(crate) fn logging_dialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().logging.visible {
            return None;
        }
        // Defensive sync: `set_state` already calls `sync`, but the overlay may
        // be rendered after a projection that arrived between calls.
        let view = self.state().logging.clone();
        self.logging_dialog.sync(&view);
        let status_text = self.state().status.status_text.clone();
        self.logging_dialog.observe_status(&status_text);
        self.logging_dialog.observe_timeout(Instant::now());

        let header = self.logging_dialog_header(&view, theme, cx);
        let body_content = if view.logging_active {
            self.logging_stop_view(&view, theme, cx)
        } else {
            self.logging_start_form(&view, theme, cx)
        };
        let body = div()
            .id("logging-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_5()
            .pb_4()
            .overflow_y_scroll()
            .child(body_content);
        let footer = self.logging_dialog_footer(&view, theme, cx);

        // Stage E / E6 (task-86): full-page native Logging window (native
        // titlebar only; no scrim, card border/shadow or duplicate header/×).
        let embedded = self.tool_kind.is_some();
        let card = div()
            .id("logging-card")
            .role(Role::Dialog)
            .aria_label(i18n::t("Session Logging"))
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .when(embedded, |el| el.w_full().h_full().bg(theme.window_bg))
            .when(!embedded, |el| {
                el.w(px(600.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
            // Clicks inside the card (fields, switches, buttons) must never
            // count as a scrim click. Button listeners run first in the bubble
            // phase; this then stops the event before it reaches the scrim.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .when(!embedded, |el| el.child(header))
            .child(body)
            .child(footer);

        if embedded {
            return Some(
                div()
                    .id("logging-scrim")
                    .occlude()
                    .flex()
                    .flex_col()
                    .size_full()
                    .bg(theme.window_bg)
                    .child(card),
            );
        }
        Some(logging_scrim(card, theme, cx))
    }

    /// Keyboard routing while the Session Logging dialog is visible.
    ///
    /// The root handler calls this before the terminal / Quick Connect / menus
    /// and stops propagation when it returns `true`. Every key is consumed here
    /// (the only `false` is the defensive "dialog not visible" check), so
    /// nothing can leak behind the modal — including unknown named keys and
    /// command chords. While a Start/Stop call is pending, every key (Esc
    /// included) is swallowed.
    pub(crate) fn handle_logging_dialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().logging.visible {
            return false;
        }
        // Resolve a pending call from the latest Host status text / timeout
        // and refresh the local view of the projection.
        let view = self.state().logging.clone();
        self.logging_dialog.sync(&view);
        let status_text = self.state().status.status_text.clone();
        self.logging_dialog.observe_status(&status_text);
        self.logging_dialog.observe_timeout(Instant::now());

        // While a Start/Stop call is in flight every key is swallowed
        // (including Esc) so no close request can race the Host call. The
        // projection, the worker error or the timeout resolves the pending
        // state.
        if self.logging_dialog.pending.is_some() {
            return true;
        }

        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let editable = !view.logging_active;
        // Which stops Tab may land on in this projection: start-form rows only
        // while editable, conditional rows only while rendered, Start/Stop only
        // while enabled.
        let scope = LoggingFocusScope {
            start_form: editable,
            overwrite: editable && view.file_exists,
            input_confirm: editable && self.logging_dialog.options.include_input,
            start_stop_enabled: if editable {
                self.logging_dialog.start_block(&view).is_none()
            } else {
                self.logging_dialog.stop_block(&view).is_none()
            },
        };

        // Dead keys / compose starts follow the same policy as the auth
        // dialogs and Quick Connect: only AltGr appends its produced
        // character; every other prefer-character key is swallowed.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                if editable {
                    self.logging_dialog.focus =
                        LoggingFocus::of_field(self.logging_dialog.active_field);
                    self.logging_dialog_append_text(text, window, cx);
                }
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                if editable {
                    // Ctrl chords edit the last active text field; bring the
                    // focus ring/caret back there.
                    self.logging_dialog.focus =
                        LoggingFocus::of_field(self.logging_dialog.active_field);
                }
                let letter = |target: char| {
                    let target = target.to_string();
                    keystroke.key.eq_ignore_ascii_case(&target)
                        || keystroke
                            .key_char
                            .as_deref()
                            .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
                };
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::Home),
                    "end" => Some(Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    self.logging_dialog_move_caret(motion, modifiers.shift, cx);
                    return true;
                }
                if letter('v') {
                    // Ctrl+V: paste into the active buffer at the caret as
                    // single-line text (control chars / newlines are dropped).
                    if editable {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.logging_dialog_append_text(&text, window, cx);
                        }
                    }
                    return true;
                }
                if letter('a') {
                    if editable {
                        self.logging_dialog.select_all();
                        cx.notify();
                    }
                    return true;
                }
                if letter('c') {
                    if let Some(text) = self.logging_dialog.copy_selection() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
                if letter('x') && editable {
                    self.logging_dialog_cut(window, cx);
                    return true;
                }
            }
            // Every other chord is swallowed so no terminal shortcut, menu or
            // Quick Connect action can fire behind the modal.
            return true;
        }

        // Focus on an option row or a footer button: Enter / Space activate it,
        // Up / Down step the focus chain, and typing/editing keys hop back to
        // the active text field (editable start form only). Everything else is
        // consumed so it never leaks behind the dialog.
        if self.logging_dialog.focus.text_field().is_none() {
            match keystroke.key.as_str() {
                "tab" | "escape" | "esc" => {}
                "enter" | "return" | "space" => {
                    self.logging_dialog_activate_focus(window, cx);
                    return true;
                }
                "down" | "arrowdown" | "arrow_down" | "up" | "arrowup" | "arrow_up" => {
                    let forward =
                        matches!(keystroke.key.as_str(), "down" | "arrowdown" | "arrow_down");
                    let next = logging_focus_step(self.logging_dialog.focus, forward, scope);
                    self.logging_dialog.focus = next;
                    if let Some(field) = next.text_field() {
                        self.logging_dialog.active_field = field;
                    }
                    cx.notify();
                    return true;
                }
                "backspace" | "bs" | "delete" | "del" | "home" | "end" | "left" | "arrowleft"
                | "arrow_left" | "right" | "arrowright" | "arrow_right" => {
                    if editable {
                        self.logging_dialog.focus =
                            LoggingFocus::of_field(self.logging_dialog.active_field);
                        cx.notify();
                    } else {
                        return true;
                    }
                }
                _ => {
                    let printable = keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|text| !text.is_empty())
                        || keystroke.key.chars().count() == 1;
                    if printable && editable {
                        self.logging_dialog.focus =
                            LoggingFocus::of_field(self.logging_dialog.active_field);
                        cx.notify();
                    } else {
                        return true;
                    }
                }
            }
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => self.logging_dialog_request_close(window, cx),
            // Enter = Start (non-destructive). In the stop view Enter does
            // nothing: Stop is only triggered by the explicit Stop button.
            "enter" | "return" => {
                if editable {
                    self.logging_dialog_begin_start(window, cx);
                }
            }
            "tab" => {
                let next = logging_focus_step(self.logging_dialog.focus, !modifiers.shift, scope);
                self.logging_dialog.focus = next;
                if let Some(field) = next.text_field() {
                    self.logging_dialog.active_field = field;
                }
                cx.notify();
            }
            "down" | "arrowdown" | "arrow_down" => {
                let next = logging_focus_step(self.logging_dialog.focus, true, scope);
                self.logging_dialog.focus = next;
                if let Some(field) = next.text_field() {
                    self.logging_dialog.active_field = field;
                }
                cx.notify();
            }
            "up" | "arrowup" | "arrow_up" => {
                let next = logging_focus_step(self.logging_dialog.focus, false, scope);
                self.logging_dialog.focus = next;
                if let Some(field) = next.text_field() {
                    self.logging_dialog.active_field = field;
                }
                cx.notify();
            }
            "backspace" | "bs" => {
                if editable {
                    self.logging_dialog_backspace(window, cx);
                }
            }
            "delete" | "del" => {
                if editable {
                    self.logging_dialog_delete(window, cx);
                }
            }
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Motion::Left,
                    "right" | "arrowright" | "arrow_right" => Motion::Right,
                    "home" => Motion::Home,
                    _ => Motion::End,
                };
                self.logging_dialog_move_caret(motion, modifiers.shift, cx);
            }
            "space" => {
                if editable {
                    self.logging_dialog_append_text(" ", window, cx);
                }
            }
            _ => {
                if editable {
                    if let Some(text) = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                    {
                        self.logging_dialog_append_text(text, window, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let text = keystroke.key.clone();
                        self.logging_dialog_append_text(&text, window, cx);
                    }
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        true
    }
}

/// Read-only "Label value" chip used by the stop view (Mode / File).
fn logging_meta(label: &'static str, value: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .flex_none()
        .min_w_0()
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(i18n::t(label)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(SharedString::from(value.to_owned())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
        ShellAction::HostUiCall { method, args }
    }

    fn method_and_args(action: &ShellAction) -> (&'static str, &[HostArg]) {
        match action {
            ShellAction::HostUiCall { method, args } => (method, args.as_slice()),
            other => panic!("unexpected non-Host action: {other:?}"),
        }
    }

    fn string_arg(value: &str) -> HostArg {
        HostArg::Str(value.to_owned())
    }

    /// An open start-form view for the `Prod web` session with the Host
    /// defaults (sanitized, timestamps on, input off, nothing confirmed).
    fn base_view() -> LoggingView {
        LoggingView {
            visible: true,
            session_text: "Prod web".to_owned(),
            directory: "C:\\logs".to_owned(),
            file_name: "prod-2026.log".to_owned(),
            timestamps: true,
            terminal_logging_start_enabled: true,
            logging_mode_text: "off".to_owned(),
            ..LoggingView::default()
        }
    }

    /// A stop-view for a manually started log.
    fn recording_view() -> LoggingView {
        LoggingView {
            logging_active: true,
            logging_mode_text: "manual".to_owned(),
            logging_path_text: "C:\\logs\\prod-2026.log".to_owned(),
            logging_file_name_text: "prod-2026.log".to_owned(),
            terminal_logging_stop_enabled: true,
            terminal_logging_open_file_enabled: true,
            terminal_logging_open_folder_enabled: true,
            ..base_view()
        }
    }

    fn opened_state(view: &LoggingView) -> LoggingDialogState {
        let mut state = LoggingDialogState::default();
        state.sync(view);
        state
    }

    fn projection_with_logging() -> ShellProjection {
        let mut projection = ShellProjection::default();
        projection.logging_dialog_visible = true;
        projection.logging_dialog_session_text = "Prod web".to_owned();
        projection.logging_dialog_directory_text = "C:\\logs".to_owned();
        projection.logging_dialog_file_name_text = "prod-2026.log".to_owned();
        projection.logging_dialog_file_name_error_text =
            "The file name cannot contain `/`.".to_owned();
        projection.logging_dialog_path_error_text = "Choose a folder for the log file.".to_owned();
        projection.logging_dialog_file_exists = true;
        projection.logging_dialog_raw_format = true;
        projection.logging_dialog_timestamps = false;
        projection.logging_dialog_include_input = true;
        projection.logging_dialog_input_confirmed = true;
        projection.logging_dialog_overwrite_confirmed = true;
        projection.logging_active = true;
        projection.logging_mode_text = "manual".to_owned();
        projection.logging_path_text = "C:\\logs\\prod-2026.log".to_owned();
        projection.logging_file_name_text = "prod-2026.log".to_owned();
        projection.terminal_logging_start_enabled = true;
        projection.terminal_logging_stop_enabled = true;
        projection.terminal_logging_open_file_enabled = true;
        projection.terminal_logging_open_folder_enabled = true;
        projection
    }

    // ---- from_projection / view helpers ---------------------------------

    #[test]
    fn from_projection_default_is_hidden_and_empty() {
        let projection = ShellProjection::default();
        let view = LoggingView::from_projection(&projection);
        assert_eq!(view, LoggingView::default());
        assert!(!view.visible);
        assert!(!view.logging_active);
        assert_eq!(view.display_path(), "");
        assert!(!view.open_controls_available());
        assert_eq!(logging_mode_display(&view.logging_mode_text), "Off");
    }

    #[test]
    fn from_projection_maps_every_logging_field() {
        let view = LoggingView::from_projection(&projection_with_logging());
        assert_eq!(
            view,
            LoggingView {
                visible: true,
                session_text: "Prod web".to_owned(),
                directory: "C:\\logs".to_owned(),
                file_name: "prod-2026.log".to_owned(),
                file_name_error_text: "The file name cannot contain `/`.".to_owned(),
                path_error_text: "Choose a folder for the log file.".to_owned(),
                file_exists: true,
                raw_format: true,
                timestamps: false,
                include_input: true,
                input_confirmed: true,
                overwrite_confirmed: true,
                logging_active: true,
                logging_mode_text: "manual".to_owned(),
                logging_path_text: "C:\\logs\\prod-2026.log".to_owned(),
                logging_file_name_text: "prod-2026.log".to_owned(),
                terminal_logging_start_enabled: true,
                terminal_logging_stop_enabled: true,
                terminal_logging_open_file_enabled: true,
                terminal_logging_open_folder_enabled: true,
            }
        );
        assert_eq!(view.display_path(), "C:\\logs\\prod-2026.log");
        assert!(view.open_controls_available());
        assert!(view.options().raw_format);
        assert!(!view.options().timestamps);
    }

    #[test]
    fn display_path_falls_back_to_the_file_name_and_open_controls_follow_the_flags() {
        let mut view = base_view();
        assert_eq!(view.display_path(), "");
        assert!(!view.open_controls_available());
        view.logging_file_name_text = "fallback.log".to_owned();
        assert_eq!(view.display_path(), "fallback.log");
        view.logging_path_text = "C:\\logs\\full.log".to_owned();
        assert_eq!(view.display_path(), "C:\\logs\\full.log");
        view.terminal_logging_open_folder_enabled = true;
        assert!(view.open_controls_available());
    }

    #[test]
    fn mode_display_maps_the_host_ids_and_preserves_unknown_values() {
        assert_eq!(logging_mode_display("off"), "Off");
        assert_eq!(logging_mode_display("auto"), "Automatic");
        assert_eq!(logging_mode_display("manual"), "Manual");
        assert_eq!(logging_mode_display(" Manual "), "Manual");
        assert_eq!(logging_mode_display(""), "Off");
        assert_eq!(logging_mode_display("custom"), "custom");
    }

    // ---- options snapshot / five-bool order ------------------------------

    #[test]
    fn options_from_view_and_host_args_keep_the_five_bool_order() {
        let view = LoggingView {
            raw_format: false,
            timestamps: true,
            include_input: true,
            input_confirmed: false,
            overwrite_confirmed: true,
            ..base_view()
        };
        let options = LoggingOptions::from_view(&view);
        assert_eq!(
            options,
            LoggingOptions {
                raw_format: false,
                timestamps: true,
                include_input: true,
                input_confirmed: false,
                overwrite_confirmed: true,
            }
        );
        let action = logging_options_action(options);
        let (method, args) = method_and_args(&action);
        assert_eq!(method, "set_logging_dialog_options");
        assert_eq!(
            args,
            &[
                HostArg::Bool(false),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(false),
                HostArg::Bool(true),
            ]
        );

        // A second, different pattern makes any swap between the five slots
        // observable.
        let action = logging_options_action(LoggingOptions {
            raw_format: true,
            timestamps: false,
            include_input: true,
            input_confirmed: true,
            overwrite_confirmed: false,
        });
        let (_, args) = method_and_args(&action);
        assert_eq!(
            args,
            &[
                HostArg::Bool(true),
                HostArg::Bool(false),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(false),
            ]
        );
    }

    #[test]
    fn normalized_options_never_send_a_confirmation_while_input_is_off() {
        let options = LoggingOptions {
            raw_format: false,
            timestamps: true,
            include_input: false,
            input_confirmed: true,
            overwrite_confirmed: false,
        };
        assert!(!options.normalized().input_confirmed);
        let action = logging_options_action(options);
        let (_, args) = method_and_args(&action);
        assert_eq!(
            args,
            &[
                HostArg::Bool(false),
                HostArg::Bool(true),
                HostArg::Bool(false),
                HostArg::Bool(false),
                HostArg::Bool(false),
            ]
        );
    }

    #[test]
    fn set_raw_format_keeps_the_other_options_and_sends_a_full_snapshot() {
        let view = base_view();
        let mut state = opened_state(&view);
        state.options.timestamps = true;
        state.options.include_input = true;
        state.options.input_confirmed = true;
        state.options.overwrite_confirmed = true;
        state.pending_options = None;

        let action = state.set_raw_format(true);
        assert!(state.options.raw_format);
        assert!(state.options.timestamps);
        assert!(state.options.include_input);
        assert!(state.options.input_confirmed);
        assert!(state.options.overwrite_confirmed);
        assert_eq!(state.pending_options, Some(state.options));
        let (method, args) = method_and_args(&action);
        assert_eq!(method, "set_logging_dialog_options");
        assert_eq!(
            args,
            &[
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(true),
            ]
        );

        // Back to Sanitized: only raw changes.
        let action = state.set_raw_format(false);
        let (_, args) = method_and_args(&action);
        assert_eq!(args[0], HostArg::Bool(false));
        assert_eq!(
            &args[1..],
            &[
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(true),
            ]
        );
    }

    #[test]
    fn toggling_options_uses_the_real_host_call_and_tracks_pending() {
        let view = base_view();
        let mut state = opened_state(&view);

        let action = state.toggle_timestamps();
        assert!(!state.options.timestamps);
        assert_eq!(state.pending_options, Some(state.options));
        let (method, args) = method_and_args(&action);
        assert_eq!(method, "set_logging_dialog_options");
        assert_eq!(
            args,
            &[
                HostArg::Bool(false),
                HostArg::Bool(false),
                HostArg::Bool(false),
                HostArg::Bool(false),
                HostArg::Bool(false),
            ]
        );

        // Turning Record input on does not confirm it.
        let _ = state.toggle_include_input();
        assert!(state.options.include_input);
        assert!(!state.options.input_confirmed);

        // The separate confirmation can then be granted.
        let action = state.toggle_input_confirmed();
        assert!(state.options.input_confirmed);
        let (_, args) = method_and_args(&action);
        assert_eq!(
            args,
            &[
                HostArg::Bool(false),
                HostArg::Bool(false),
                HostArg::Bool(true),
                HostArg::Bool(true),
                HostArg::Bool(false),
            ]
        );

        // Turning Record input off revokes the confirmation.
        let action = state.toggle_include_input();
        assert!(!state.options.include_input);
        assert!(!state.options.input_confirmed);
        let (_, args) = method_and_args(&action);
        assert_eq!(args[2], HostArg::Bool(false));
        assert_eq!(args[3], HostArg::Bool(false));

        // The confirmation can never be granted while recording is off.
        let action = state.toggle_input_confirmed();
        assert!(!state.options.include_input);
        assert!(!state.options.input_confirmed);
        let (_, args) = method_and_args(&action);
        assert_eq!(args[3], HostArg::Bool(false));

        let action = state.toggle_overwrite_confirmed();
        assert!(state.options.overwrite_confirmed);
        let (_, args) = method_and_args(&action);
        assert_eq!(args[4], HostArg::Bool(true));
    }

    // ---- sync / buffers ---------------------------------------------------

    #[test]
    fn sync_initializes_buffers_and_options_when_the_dialog_opens() {
        let mut view = base_view();
        view.raw_format = true;
        view.timestamps = false;
        view.include_input = true;
        view.input_confirmed = true;
        view.overwrite_confirmed = true;
        let state = opened_state(&view);
        assert_eq!(state.directory, "C:\\logs");
        assert_eq!(state.file_name, "prod-2026.log");
        assert_eq!(state.active_field, LoggingField::Directory);
        assert!(state.rendered_open);
        assert_eq!(
            state.options,
            LoggingOptions {
                raw_format: true,
                timestamps: false,
                include_input: true,
                input_confirmed: true,
                overwrite_confirmed: true,
            }
        );
        assert!(state.pending.is_none());
        assert!(state.pending_directory.is_none());
        assert!(state.pending_file_name.is_none());
        assert!(state.pending_options.is_none());
    }

    #[test]
    fn sync_keeps_local_buffers_while_open_so_late_echoes_cannot_roll_back_typing() {
        let view = base_view();
        let mut state = opened_state(&view);

        // Edit the directory, then the file name.
        state.active_field = LoggingField::Directory;
        assert!(state.append_text("\\sub"));
        assert_eq!(state.directory, "C:\\logs\\sub");
        assert_eq!(state.pending_directory.as_deref(), Some("C:\\logs\\sub"));
        state.active_field = LoggingField::FileName;
        assert!(state.append_text("x"));
        assert_eq!(state.file_name, "prod-2026.logx");
        assert_eq!(state.pending_file_name.as_deref(), Some("prod-2026.logx"));

        // An older projection (the original values) arrives: no rollback.
        state.sync(&view);
        assert_eq!(state.directory, "C:\\logs\\sub");
        assert_eq!(state.file_name, "prod-2026.logx");
        assert_eq!(state.pending_directory.as_deref(), Some("C:\\logs\\sub"));
        assert_eq!(state.pending_file_name.as_deref(), Some("prod-2026.logx"));

        // The Host echoes the directory but not the file name yet.
        let mut echo = view.clone();
        echo.directory = "C:\\logs\\sub".to_owned();
        state.sync(&echo);
        assert_eq!(state.pending_directory, None);
        assert_eq!(state.directory, "C:\\logs\\sub");
        assert_eq!(state.pending_file_name.as_deref(), Some("prod-2026.logx"));
        assert_eq!(state.file_name, "prod-2026.logx");

        // The file-name echo arrives and clears the pending edit.
        echo.file_name = "prod-2026.logx".to_owned();
        state.sync(&echo);
        assert_eq!(state.pending_file_name, None);
        assert_eq!(state.file_name, "prod-2026.logx");

        // With no pending edit, a Host-initiated change is adopted.
        let mut host_change = echo.clone();
        host_change.directory = "D:\\other".to_owned();
        host_change.file_name = "host.log".to_owned();
        state.sync(&host_change);
        assert_eq!(state.directory, "D:\\other");
        assert_eq!(state.file_name, "host.log");
    }

    #[test]
    fn sync_clears_everything_when_the_dialog_closes_and_reseeds_on_reopen() {
        let mut view = base_view();
        view.raw_format = true;
        view.timestamps = false;
        let mut state = opened_state(&view);
        state.active_field = LoggingField::FileName;
        assert!(state.append_text("x"));
        state.toggle_timestamps();
        state.begin_start(Instant::now());
        state.inline_error = Some("boom".to_owned());

        let mut closed = view.clone();
        closed.visible = false;
        state.sync(&closed);
        assert!(!state.rendered_open);
        assert_eq!(state.directory, "");
        assert_eq!(state.file_name, "");
        assert_eq!(state.active_field, LoggingField::Directory);
        assert_eq!(state.options, LoggingOptions::default());
        assert!(state.pending.is_none());
        assert!(state.pending_started.is_none());
        assert!(state.inline_error.is_none());
        assert!(state.pending_directory.is_none());
        assert!(state.pending_file_name.is_none());
        assert!(state.pending_options.is_none());

        // A second closed projection is a harmless no-op.
        state.sync(&closed);
        assert!(!state.rendered_open);

        // Reopen: the Host values seed the buffers again.
        let mut reopened = view.clone();
        reopened.directory = "D:\\new-logs".to_owned();
        reopened.file_name = "new.log".to_owned();
        reopened.timestamps = true;
        reopened.raw_format = false;
        state.sync(&reopened);
        assert!(state.rendered_open);
        assert_eq!(state.directory, "D:\\new-logs");
        assert_eq!(state.file_name, "new.log");
        assert_eq!(state.active_field, LoggingField::Directory);
        assert_eq!(
            state.options,
            LoggingOptions {
                raw_format: false,
                timestamps: true,
                include_input: false,
                input_confirmed: false,
                overwrite_confirmed: false,
            }
        );
    }

    #[test]
    fn file_name_edit_clears_local_overwrite_confirmation_and_tracks_the_host_echo() {
        let mut view = base_view();
        view.file_exists = true;
        view.overwrite_confirmed = true;
        let mut state = opened_state(&view);
        assert!(state.options.overwrite_confirmed);
        assert!(state.pending_options.is_none());

        state.active_field = LoggingField::FileName;
        assert!(state.append_text("2"));
        assert_eq!(state.file_name, "prod-2026.log2");
        // The Host clears overwrite_confirmed in update_logging_dialog_file_name.
        assert!(!state.options.overwrite_confirmed);
        assert_eq!(
            state
                .pending_options
                .map(|options| options.overwrite_confirmed),
            Some(false)
        );

        // An older projection still saying "overwrite confirmed, exists" must
        // not restore the flag or roll the name back.
        state.sync(&view);
        assert_eq!(state.file_name, "prod-2026.log2");
        assert!(!state.options.overwrite_confirmed);
        assert!(state.pending_options.is_some());

        // The Host echo after the file-name update: new name, overwrite false,
        // file no longer exists.
        let mut echo = view.clone();
        echo.file_name = "prod-2026.log2".to_owned();
        echo.overwrite_confirmed = false;
        echo.file_exists = false;
        state.sync(&echo);
        assert_eq!(state.pending_file_name, None);
        assert_eq!(state.pending_options, None);
        assert!(!state.options.overwrite_confirmed);
        assert_eq!(state.file_name, "prod-2026.log2");
    }

    #[test]
    fn sync_keeps_optimistic_options_until_the_host_echo_matches() {
        let view = base_view();
        let mut state = opened_state(&view);
        assert!(state.options.timestamps);

        let _ = state.toggle_timestamps();
        assert!(!state.options.timestamps);
        let pending = state.pending_options.expect("toggle records pending");

        // A stale projection with timestamps still on is ignored.
        state.sync(&view);
        assert!(!state.options.timestamps);
        assert_eq!(state.pending_options, Some(pending));

        // The matching echo clears the pending marker.
        let mut echo = view.clone();
        echo.timestamps = false;
        state.sync(&echo);
        assert_eq!(state.pending_options, None);
        assert!(!state.options.timestamps);

        // With no pending marker, a Host-initiated change is authoritative.
        let mut host_change = echo.clone();
        host_change.timestamps = true;
        state.sync(&host_change);
        assert!(state.options.timestamps);
    }

    #[test]
    fn two_quick_toggles_only_accept_the_latest_snapshot() {
        let view = base_view();
        let mut state = opened_state(&view);
        let _ = state.toggle_timestamps(); // false
        let _ = state.toggle_timestamps(); // back to true
        let pending = state.pending_options.expect("pending");
        assert!(pending.timestamps);

        // Echo of the first toggle (timestamps false) must not roll back.
        let mut first_echo = view.clone();
        first_echo.timestamps = false;
        state.sync(&first_echo);
        assert!(state.options.timestamps);
        assert_eq!(state.pending_options, Some(pending));

        // Echo of the second toggle matches and clears pending.
        let mut second_echo = view.clone();
        second_echo.timestamps = true;
        state.sync(&second_echo);
        assert!(state.options.timestamps);
        assert_eq!(state.pending_options, None);
    }

    // ---- text editing -----------------------------------------------------

    #[test]
    fn single_line_filter_keeps_printable_text_and_drops_control_characters() {
        assert_eq!(filter_single_line_input("a\nb\tc\rd"), "abcd");
        assert_eq!(filter_single_line_input("  a b  "), "  a b  ");
        assert_eq!(filter_single_line_input("日志-2026.log"), "日志-2026.log");
        assert_eq!(filter_single_line_input("\u{0000}\u{0007}\n"), "");
        assert_eq!(
            filter_single_line_input("C:\\logs\\子目录"),
            "C:\\logs\\子目录"
        );
    }

    #[test]
    fn append_and_backspace_edit_only_the_active_field() {
        let view = base_view();
        let mut state = opened_state(&view);
        assert_eq!(state.active_field, LoggingField::Directory);

        assert!(state.append_text("\\a\nb\tc"));
        assert_eq!(state.directory, "C:\\logs\\abc");
        assert_eq!(state.file_name, "prod-2026.log");
        assert!(state.backspace());
        assert_eq!(state.directory, "C:\\logs\\ab");
        assert!(!state.append_text("\u{0007}\n"));
        assert_eq!(state.directory, "C:\\logs\\ab");

        state.active_field = LoggingField::FileName;
        assert!(state.append_text("中.log"));
        assert_eq!(state.file_name, "prod-2026.log中.log");
        assert_eq!(state.directory, "C:\\logs\\ab");
        assert!(state.backspace());
        assert_eq!(state.file_name, "prod-2026.log中.lo");

        // Backspace on an empty buffer reports no change.
        state.active_field = LoggingField::Directory;
        state.directory.clear();
        assert!(!state.backspace());
        assert_eq!(state.directory, "");
    }

    #[test]
    fn text_update_actions_map_each_field_to_its_real_host_method_and_full_value() {
        assert_eq!(
            logging_text_update_action(LoggingField::Directory, "D:\\logs"),
            call(
                "update_logging_dialog_directory",
                vec![string_arg("D:\\logs")]
            )
        );
        assert_eq!(
            logging_text_update_action(LoggingField::FileName, "a.log"),
            call("update_logging_dialog_file_name", vec![string_arg("a.log")])
        );
    }

    // ---- Start gate -------------------------------------------------------

    #[test]
    fn start_block_requires_active_session_directory_file_name_and_no_host_error() {
        let view = base_view();
        let mut state = opened_state(&view);
        assert_eq!(state.start_block(&view), None);

        let mut no_session = view.clone();
        no_session.terminal_logging_start_enabled = false;
        assert_eq!(
            state.start_block(&no_session),
            Some(LoggingStartBlock::NoSession)
        );
        assert!(LoggingStartBlock::NoSession.is_error());

        state.directory = "   ".to_owned();
        assert_eq!(
            state.start_block(&view),
            Some(LoggingStartBlock::DirectoryRequired)
        );
        state.directory = "C:\\logs".to_owned();

        state.file_name = "  ".to_owned();
        assert_eq!(
            state.start_block(&view),
            Some(LoggingStartBlock::FileNameRequired)
        );
        state.file_name = "prod.log".to_owned();

        let mut invalid = view.clone();
        invalid.file_name_error_text = "The file name cannot contain `/`.".to_owned();
        assert_eq!(
            state.start_block(&invalid),
            Some(LoggingStartBlock::FileNameInvalid)
        );
        assert!(LoggingStartBlock::FileNameInvalid.is_error());
        assert_eq!(
            LoggingStartBlock::FileNameRequired.message(),
            "Enter a file name."
        );
    }

    #[test]
    fn start_block_requires_input_confirmation_while_recording_input() {
        let view = base_view();
        let mut state = opened_state(&view);
        let _ = state.toggle_include_input();
        assert!(state.options.include_input);
        assert!(!state.options.input_confirmed);
        assert_eq!(
            state.start_block(&view),
            Some(LoggingStartBlock::InputNotConfirmed)
        );
        assert!(!LoggingStartBlock::InputNotConfirmed.is_error());

        let _ = state.toggle_input_confirmed();
        assert_eq!(state.start_block(&view), None);

        // Turning recording back off also clears the confirmation and passes.
        let _ = state.toggle_include_input();
        assert!(!state.options.include_input);
        assert!(!state.options.input_confirmed);
        assert_eq!(state.start_block(&view), None);
    }

    #[test]
    fn start_block_requires_overwrite_confirmation_when_the_file_exists() {
        let mut view = base_view();
        view.file_exists = true;
        let mut state = opened_state(&view);
        assert_eq!(
            state.start_block(&view),
            Some(LoggingStartBlock::OverwriteNotConfirmed)
        );
        assert!(!LoggingStartBlock::OverwriteNotConfirmed.is_error());

        let _ = state.toggle_overwrite_confirmed();
        assert_eq!(state.start_block(&view), None);

        // The Host stops reporting the file: overwrite is no longer required.
        let mut gone = view.clone();
        gone.file_exists = false;
        let state = opened_state(&gone);
        assert_eq!(state.start_block(&gone), None);
    }

    #[test]
    fn start_block_is_pending_while_a_call_is_in_flight_and_pending_options_do_not_block() {
        let view = base_view();
        let mut state = opened_state(&view);

        // A pending option echo does not block Start: start_actions re-sends
        // the local snapshot.
        let _ = state.toggle_timestamps();
        assert!(state.pending_options.is_some());
        assert_eq!(state.start_block(&view), None);

        state.begin_start(Instant::now());
        assert_eq!(state.start_block(&view), Some(LoggingStartBlock::Pending));

        let mut state = opened_state(&view);
        state.begin_stop(Instant::now());
        assert_eq!(state.start_block(&view), Some(LoggingStartBlock::Pending));
        assert_eq!(state.stop_block(&view), Some(LoggingStopBlock::Pending));
    }

    // ---- Start / Stop / Close actions -------------------------------------

    #[test]
    fn start_actions_sync_directory_file_name_and_options_before_starting() {
        let view = base_view();
        let mut state = opened_state(&view);
        state.active_field = LoggingField::Directory;
        assert!(state.append_text("\\sub"));
        state.active_field = LoggingField::FileName;
        assert!(state.append_text(".bak"));
        let _ = state.toggle_timestamps();
        let _ = state.set_raw_format(true);
        let _ = state.toggle_include_input();
        let _ = state.toggle_input_confirmed();
        let _ = state.toggle_overwrite_confirmed();

        let actions = state.try_start_actions(&view).expect("local gate passes");
        assert_eq!(actions.len(), 4);

        let expected = [
            (
                "update_logging_dialog_directory",
                vec![string_arg("C:\\logs\\sub")],
            ),
            (
                "update_logging_dialog_file_name",
                vec![string_arg("prod-2026.log.bak")],
            ),
            (
                "set_logging_dialog_options",
                vec![
                    HostArg::Bool(true),
                    HostArg::Bool(false),
                    HostArg::Bool(true),
                    HostArg::Bool(true),
                    HostArg::Bool(true),
                ],
            ),
            ("start_logging_from_dialog", vec![]),
        ];
        for (action, (method, args)) in actions.iter().zip(expected) {
            let (actual_method, actual_args) = method_and_args(action);
            assert_eq!(actual_method, method);
            assert_eq!(actual_args, args.as_slice());
        }
    }

    #[test]
    fn try_start_actions_is_none_when_the_local_gate_blocks() {
        let mut view = base_view();
        let state = opened_state(&view);
        assert!(state.try_start_actions(&view).is_some());

        view.file_exists = true;
        assert!(state.try_start_actions(&view).is_none());
        assert!(state.start_actions(&view).len() == 4);

        view.file_exists = false;
        view.terminal_logging_start_enabled = false;
        assert!(state.try_start_actions(&view).is_none());

        let mut view = base_view();
        view.file_name_error_text = "Enter a file name.".to_owned();
        assert!(state.try_start_actions(&view).is_none());
    }

    #[test]
    fn stop_block_requires_an_active_recording_and_the_host_flag() {
        let view = recording_view();
        let state = opened_state(&view);
        assert_eq!(state.stop_block(&view), None);

        let mut no_flag = view.clone();
        no_flag.terminal_logging_stop_enabled = false;
        assert_eq!(
            state.stop_block(&no_flag),
            Some(LoggingStopBlock::NotRecording)
        );

        let mut not_active = view.clone();
        not_active.logging_active = false;
        assert_eq!(
            state.stop_block(&not_active),
            Some(LoggingStopBlock::NotRecording)
        );

        let mut state = opened_state(&view);
        state.begin_stop(Instant::now());
        assert_eq!(state.stop_block(&view), Some(LoggingStopBlock::Pending));
    }

    #[test]
    fn stop_close_and_open_use_the_real_host_methods() {
        let view = recording_view();
        let state = opened_state(&view);
        assert_eq!(
            state.stop_action(),
            call("stop_logging_from_dialog", vec![])
        );
        assert_eq!(state.close_action(), call("close_logging_dialog", vec![]));
        assert_eq!(
            open_logging_dialog_action(),
            call("open_logging_dialog", vec![])
        );
        assert_eq!(
            close_logging_dialog_action(),
            call("close_logging_dialog", vec![])
        );
        assert_eq!(
            stop_logging_from_dialog_action(),
            call("stop_logging_from_dialog", vec![])
        );
    }

    // ---- pending resolution ----------------------------------------------

    #[test]
    fn a_host_validation_error_projection_clears_a_pending_start() {
        let view = base_view();
        let mut state = opened_state(&view);
        state.begin_start(Instant::now());
        assert_eq!(state.pending, Some(LoggingPending::Start));

        let mut error = view.clone();
        error.file_name_error_text = "The file name cannot contain `/`.".to_owned();
        state.sync(&error);
        assert_eq!(state.pending, None);
        assert_eq!(state.pending_started, None);
        assert_eq!(state.inline_error, None);

        let mut state = opened_state(&view);
        state.begin_start(Instant::now());
        let mut path_error = view.clone();
        path_error.path_error_text = "Choose a folder for the log file.".to_owned();
        state.sync(&path_error);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
    }

    #[test]
    fn worker_error_status_clears_pending_and_shows_an_inline_failure() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        let view = base_view();
        let mut state = opened_state(&view);
        state.begin_start(Instant::now());
        // Unrelated status text is ignored.
        state.observe_status("Logging terminal output to `C:\\logs\\a.log`.");
        assert_eq!(state.pending, Some(LoggingPending::Start));
        state.observe_status("start_logging_from_dialog");
        assert_eq!(state.pending, Some(LoggingPending::Start));

        state.observe_status(
            "start_logging_from_dialog: could not open log file `C:\\logs\\a.log`: denied",
        );
        assert_eq!(state.pending, None);
        assert_eq!(state.pending_started, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法启动日志记录：could not open log file `C:\\logs\\a.log`: denied")
        );

        // Stop failure arrives the same way.
        let mut state = opened_state(&recording_view());
        state.begin_stop(Instant::now());
        state.observe_status("stop_logging_from_dialog: flush failed");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法停止日志记录：flush failed")
        );

        // An empty detail falls back to the generic message.
        let mut state = opened_state(&view);
        state.begin_start(Instant::now());
        state.observe_status("start_logging_from_dialog: ");
        assert_eq!(state.inline_error.as_deref(), Some(START_TIMEOUT_MESSAGE));

        // en-US: the inline failure prefix is English and the Host detail stays
        // verbatim (unknown details are never rewritten).
        i18n::set_active_language(Language::EnUs);
        let mut state = opened_state(&view);
        state.begin_start(Instant::now());
        state.observe_status(
            "start_logging_from_dialog: could not open log file `C:\\logs\\a.log`: denied",
        );
        assert_eq!(
            state.inline_error.as_deref(),
            Some("Could not start logging: could not open log file `C:\\logs\\a.log`: denied")
        );
        let mut state = opened_state(&view);
        state.begin_stop(Instant::now());
        state.observe_status("stop_logging_from_dialog: flush failed");
        assert_eq!(
            state.inline_error.as_deref(),
            Some("Could not stop logging: flush failed")
        );
        assert!(!state
            .inline_error
            .as_deref()
            .unwrap_or("")
            .chars()
            .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)));
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn pending_calls_expire_after_the_timeout_without_closing_the_dialog() {
        let view = base_view();
        let mut state = opened_state(&view);
        let started = Instant::now();
        state.begin_start(started);

        state.observe_timeout(started + ACTION_TIMEOUT - Duration::from_millis(1));
        assert_eq!(state.pending, Some(LoggingPending::Start));
        assert!(state.inline_error.is_none());

        state.observe_timeout(started + ACTION_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.pending_started, None);
        assert_eq!(state.inline_error.as_deref(), Some(START_TIMEOUT_MESSAGE));
        // Still open, still editable, still Start-able (a retry).
        assert!(state.rendered_open);
        assert_eq!(state.start_block(&view), None);

        // The same timeout resolves a pending Stop.
        let mut state = opened_state(&recording_view());
        state.begin_stop(started);
        state.observe_timeout(started + ACTION_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some(STOP_TIMEOUT_MESSAGE));

        // With nothing pending the timeout is a no-op.
        let mut state = opened_state(&view);
        state.observe_timeout(started + ACTION_TIMEOUT * 2);
        assert!(state.inline_error.is_none());
    }

    #[test]
    fn a_successful_stop_closes_the_dialog_through_the_projection_and_clears_pending() {
        let view = recording_view();
        let mut state = opened_state(&view);
        state.begin_stop(Instant::now());
        // The first projection is still the active state: the pending call
        // stays in flight.
        state.sync(&view);
        assert_eq!(state.pending, Some(LoggingPending::Stop));

        // The Host stops the log and closes the dialog: everything is cleared.
        let mut closed = view.clone();
        closed.visible = false;
        closed.logging_active = false;
        closed.logging_mode_text = "off".to_owned();
        closed.terminal_logging_stop_enabled = false;
        state.sync(&closed);
        assert!(!state.rendered_open);
        assert_eq!(state.pending, None);
        assert!(state.directory.is_empty());
        assert!(state.file_name.is_empty());
        assert!(state.inline_error.is_none());
    }

    #[test]
    fn a_new_edit_or_attempt_clears_the_inline_failure() {
        let view = base_view();
        let mut state = opened_state(&view);
        state.inline_error = Some("Could not start logging: denied".to_owned());
        state.active_field = LoggingField::FileName;
        assert!(state.append_text("x"));
        assert!(state.inline_error.is_none());

        state.inline_error = Some("Could not start logging: denied".to_owned());
        let _ = state.toggle_timestamps();
        assert!(state.inline_error.is_none());

        state.inline_error = Some("Could not start logging: denied".to_owned());
        state.begin_start(Instant::now());
        assert!(state.inline_error.is_none());
    }

    #[test]
    fn default_state_is_closed_empty_and_not_pending() {
        let state = LoggingDialogState::default();
        assert!(!state.rendered_open);
        assert_eq!(state.directory, "");
        assert_eq!(state.file_name, "");
        assert_eq!(state.active_field, LoggingField::Directory);
        assert_eq!(state.options, LoggingOptions::default());
        assert!(state.options.timestamps);
        assert!(state.pending.is_none());
        assert!(state.pending_started.is_none());
        assert!(state.inline_error.is_none());
        assert!(state.pending_directory.is_none());
        assert!(state.pending_file_name.is_none());
        assert!(state.pending_options.is_none());
    }

    #[test]
    fn field_cycle_covers_both_fields_in_both_directions() {
        assert_eq!(LoggingField::Directory.next(), LoggingField::FileName);
        assert_eq!(LoggingField::FileName.next(), LoggingField::Directory);
        assert_eq!(LoggingField::Directory.previous(), LoggingField::FileName);
        assert_eq!(LoggingField::FileName.previous(), LoggingField::Directory);
        assert_eq!(LoggingField::Directory.label(), "Directory");
        assert_eq!(LoggingField::FileName.label(), "File name");
    }

    #[test]
    fn session_header_subtitle_follows_the_active_language() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(logging_session_line("ops@edge-01"), "会话：ops@edge-01");
        assert_eq!(logging_session_line("  build  "), "会话：build");

        i18n::set_active_language(Language::EnUs);
        assert_eq!(logging_session_line("ops@edge-01"), "Session: ops@edge-01");
        assert_eq!(logging_session_line("  build  "), "Session: build");
        // Host session names are data and stay verbatim in both languages.
        assert_eq!(logging_session_line("生产-01"), "Session: 生产-01");

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(logging_session_line("ops@edge-01"), "会话：ops@edge-01");
    }
}

/// Stage E / E10b: shared single-line [`text_edit`] caret / selection model in
/// the Logging directory + file-name buffers.
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn open_state(dir: &str, file: &str) -> LoggingDialogState {
        let view = LoggingView {
            visible: true,
            directory: dir.to_owned(),
            file_name: file.to_owned(),
            ..LoggingView::default()
        };
        let mut state = LoggingDialogState::default();
        state.sync(&view);
        state
    }

    #[test]
    fn logging_caret_edits_in_the_middle_and_each_field_keeps_its_own_caret() {
        let mut state = open_state("C:\\logs", "session.log");
        assert_eq!(
            state.field_caret(LoggingField::Directory),
            Caret::at(7),
            "opening seeds the caret at the end of the Host draft"
        );
        assert!(state.move_caret(Motion::Home, false));
        assert!(state.append_text("D:\\"));
        assert_eq!(state.directory, "D:\\C:\\logs");
        assert_eq!(state.field_caret(LoggingField::Directory), Caret::at(3));

        // Tab to File name: its own caret is still at the end; insert mid-word.
        state.active_field = LoggingField::FileName;
        assert_eq!(state.field_caret(LoggingField::FileName), Caret::at(11));
        assert!(state.move_caret(Motion::Left, false));
        assert!(state.append_text("!"));
        assert_eq!(state.file_name, "session.lo!g");
        assert_eq!(state.field_caret(LoggingField::FileName), Caret::at(11));

        // Shift+Home extends from the anchor (the caret) to the start; Ctrl+A
        // selects the whole draft; Ctrl+C / Ctrl+X semantics.
        assert!(state.move_caret(Motion::Home, true));
        assert_eq!(state.copy_selection().as_deref(), Some("session.lo!"));
        assert!(state.select_all());
        assert_eq!(state.copy_selection().as_deref(), Some("session.lo!g"));
        let cut = state.cut_selection().expect("cut selection");
        assert_eq!(cut, "session.lo!g");
        assert_eq!(state.file_name, "");
        assert_eq!(state.field_caret(LoggingField::FileName), Caret::at(0));
        assert!(state.append_text("new.log"));
        assert_eq!(state.file_name, "new.log");
        // Control characters are still filtered at the caret.
        assert!(!state.append_text("\r\n\t"));
        assert_eq!(state.file_name, "new.log");
    }

    #[test]
    fn logging_backspace_delete_word_motion_and_select_all() {
        let mut state = open_state("alpha beta", "x.log");
        // Directory field: word jump to the start of "beta", then type.
        assert!(state.move_caret(Motion::WordLeft, false));
        assert_eq!(state.field_caret(LoggingField::Directory), Caret::at(6));
        assert!(state.append_text("big "));
        assert_eq!(state.directory, "alpha big beta");
        // Shift+WordRight selects "beta"; Delete removes the selection.
        assert!(state.move_caret(Motion::WordRight, true));
        assert_eq!(
            state.copy_selection().as_deref(),
            Some("beta"),
            "selection text for copy"
        );
        assert!(state.delete_text());
        assert_eq!(state.directory, "alpha big ");
        assert_eq!(state.field_caret(LoggingField::Directory), Caret::at(10));
        // Backspace removes the trailing space; Backspace again removes "g".
        assert!(state.backspace());
        assert_eq!(state.directory, "alpha big");
        assert!(state.backspace());
        assert_eq!(state.directory, "alpha bi");
        // Ctrl+A selects all; Backspace clears the selection in one edit.
        assert!(state.select_all());
        assert_eq!(state.copy_selection().as_deref(), Some("alpha bi"));
        assert!(state.backspace());
        assert_eq!(state.directory, "");
        assert!(!state.backspace());
        assert!(!state.delete_text());
    }

    #[test]
    fn logging_echo_keeps_the_caret_and_host_changes_adopt_with_caret_at_end() {
        let mut state = open_state("C:\\logs", "session.log");
        assert!(state.move_caret(Motion::Home, false));
        assert!(state.append_text("D:\\"));
        // The Host echo of the exact value we sent (as the projection carries
        // it) must not move the caret back to the end.
        let echo = LoggingView {
            visible: true,
            directory: "D:\\C:\\logs".to_owned(),
            file_name: "session.log".to_owned(),
            ..LoggingView::default()
        };
        state.sync(&echo);
        state.sync(&echo);
        assert_eq!(state.directory, "D:\\C:\\logs");
        assert_eq!(state.field_caret(LoggingField::Directory), Caret::at(3));
        // A Host-initiated directory change (no local edit pending) is adopted
        // with the caret at the end of the new value.
        let host = LoggingView {
            visible: true,
            directory: "E:\\host-logs".to_owned(),
            file_name: "other.log".to_owned(),
            ..LoggingView::default()
        };
        state.sync(&host);
        assert_eq!(state.directory, "E:\\host-logs");
        assert_eq!(state.field_caret(LoggingField::Directory), Caret::at(12));
        assert_eq!(state.file_name, "other.log");
        assert_eq!(state.field_caret(LoggingField::FileName), Caret::at(9));
    }

    #[test]
    fn focus_chain_follows_visual_order_and_wraps() {
        let scope = LoggingFocusScope {
            start_form: true,
            overwrite: false,
            input_confirm: false,
            start_stop_enabled: true,
        };
        let stops = logging_focus_stops(scope);
        assert_eq!(
            stops,
            vec![
                LoggingFocus::Directory,
                LoggingFocus::FileName,
                LoggingFocus::FormatSanitized,
                LoggingFocus::FormatRaw,
                LoggingFocus::Timestamps,
                LoggingFocus::RecordInput,
                LoggingFocus::Cancel,
                LoggingFocus::StartStop,
            ]
        );
        let mut focus = LoggingFocus::Directory;
        for expected in &stops[1..] {
            focus = logging_focus_step(focus, true, scope);
            assert_eq!(focus, *expected);
        }
        assert_eq!(
            logging_focus_step(focus, true, scope),
            LoggingFocus::Directory
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::Directory, false, scope),
            LoggingFocus::StartStop
        );
    }

    #[test]
    fn focus_chain_includes_conditional_rows_only_when_rendered() {
        let scope = LoggingFocusScope {
            start_form: true,
            overwrite: true,
            input_confirm: true,
            start_stop_enabled: true,
        };
        assert_eq!(
            logging_focus_stops(scope),
            vec![
                LoggingFocus::Directory,
                LoggingFocus::FileName,
                LoggingFocus::Overwrite,
                LoggingFocus::FormatSanitized,
                LoggingFocus::FormatRaw,
                LoggingFocus::Timestamps,
                LoggingFocus::RecordInput,
                LoggingFocus::InputConfirm,
                LoggingFocus::Cancel,
                LoggingFocus::StartStop,
            ]
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::FileName, true, scope),
            LoggingFocus::Overwrite
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::RecordInput, true, scope),
            LoggingFocus::InputConfirm
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::InputConfirm, true, scope),
            LoggingFocus::Cancel
        );
    }

    #[test]
    fn focus_chain_skips_disabled_start_and_stop_view_stops() {
        let scope = LoggingFocusScope {
            start_form: true,
            overwrite: false,
            input_confirm: false,
            start_stop_enabled: false,
        };
        assert_eq!(
            logging_focus_step(LoggingFocus::Cancel, true, scope),
            LoggingFocus::Directory
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::FormatRaw, true, scope),
            LoggingFocus::Timestamps
        );
        let stop_scope = LoggingFocusScope {
            start_form: false,
            overwrite: false,
            input_confirm: false,
            start_stop_enabled: true,
        };
        assert_eq!(
            logging_focus_stops(stop_scope),
            vec![LoggingFocus::Cancel, LoggingFocus::StartStop]
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::Directory, true, stop_scope),
            LoggingFocus::Cancel
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::Cancel, true, stop_scope),
            LoggingFocus::StartStop
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::StartStop, true, stop_scope),
            LoggingFocus::Cancel
        );
        let stop_disabled = LoggingFocusScope {
            start_form: false,
            overwrite: false,
            input_confirm: false,
            start_stop_enabled: false,
        };
        assert_eq!(
            logging_focus_stops(stop_disabled),
            vec![LoggingFocus::Cancel]
        );
        assert_eq!(
            logging_focus_step(LoggingFocus::Cancel, true, stop_disabled),
            LoggingFocus::Cancel
        );
    }

    #[test]
    fn sync_resets_focus_on_open_and_lands_on_cancel_in_stop_view() {
        let mut state = LoggingDialogState::default();
        state.focus = LoggingFocus::StartStop;
        state.sync(&LoggingView {
            visible: true,
            ..LoggingView::default()
        });
        assert_eq!(state.focus, LoggingFocus::Directory);
        state.focus = LoggingFocus::Timestamps;
        state.sync(&LoggingView {
            visible: true,
            logging_active: true,
            ..LoggingView::default()
        });
        assert_eq!(state.focus, LoggingFocus::Cancel);
        state.focus = LoggingFocus::StartStop;
        state.sync(&LoggingView {
            visible: true,
            logging_active: true,
            ..LoggingView::default()
        });
        assert_eq!(state.focus, LoggingFocus::StartStop);
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn logging_mode_label_localizes_mode_words_without_changing_the_english_model() {
        set_active_language(Language::ZhCn);
        assert_eq!(logging_mode_label("auto"), "自动");
        assert_eq!(logging_mode_label("manual"), "手动");
        assert_eq!(logging_mode_label("off"), "关");
        // Unknown mode ids stay verbatim.
        assert_eq!(logging_mode_label("custom"), "custom");
        // The pure-logic model helper stays English for the existing tests.
        assert_eq!(logging_mode_display("auto"), "Automatic");
        assert_eq!(logging_mode_display("manual"), "Manual");

        set_active_language(Language::EnUs);
        assert_eq!(logging_mode_label("auto"), "Automatic");
        assert_eq!(logging_mode_label("manual"), "Manual");
        assert_eq!(logging_mode_label("off"), "Off");
        set_active_language(Language::ZhCn);
    }
}

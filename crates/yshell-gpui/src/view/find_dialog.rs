//! In-shell **Find in Terminal** dialog (Phase 7, Xshell-style find v1).
//!
//! In the native modeless `gTerm - Find` tool window the surface is full-bleed
//! (the OS titlebar is the only titlebar: no inner title/×, scrim, card border
//! or shadow) and the window is locked to the compact content size. The
//! in-shell fallback (`tool_kind == None`) keeps the full-window scrim +
//! centered 560 px card, built from the v2 [`Theme`] tokens and the same
//! card/controls vocabulary as the Settings, Auth and Session Editor modals.
//!
//! ## Data flow
//!
//! * [`FindView`] mirrors the real Host `AppProjection` find fields 1:1
//!   (`terminal_search_*` / `terminal_find_across_*`); [`FindView::from_projection`]
//!   is the only constructor and the lead maps it into `ShellState.find`.
//! * [`FindDialogState`] owns the local modal state: `open` (the Host has no
//!   "find visible" flag — visibility is Shell-local, like Slint
//!   `terminal-find-visible`) and the plain-text query buffer. The Host owns
//!   the committed query, the four option flags, the matches and any error.
//! * Every Host interaction goes through `ShellAction::HostUiCall` with
//!   `HostArg::{Str, Bool, Int}`; no new `ShellAction` variants and no Host
//!   protocol changes:
//!
//!   | UI action | Host `ui_call` |
//!   |---|---|
//!   | Enter / **Search** | `find_in_active_terminal([query])` |
//!   | **Next** | `select_next_terminal_match([])` |
//!   | **Previous** | `select_previous_terminal_match([])` |
//!   | across row click | `activate_terminal_find_across_match([index])` |
//!   | Case sensitive | `set_terminal_search_case_sensitive([bool])` |
//!   | Whole word | `set_terminal_search_whole_word([bool])` |
//!   | Regular expression | `set_terminal_search_regex([bool])` |
//!   | Search all tabs | `set_terminal_search_across([bool])` |
//!   | Close / Esc / scrim / × | none: local `open = false` |
//!
//! ## Query semantics
//!
//! * Typing edits the local buffer only; nothing is sent per keystroke (no
//!   IPC churn). Enter / **Search** commits the complete buffer with
//!   `find_in_active_terminal([query])`.
//! * The Host treats an empty/whitespace query as "clear the search"
//!   (`refresh_terminal_search_for_active_session` clears matches and reports
//!   `prompt`). So Enter on an empty buffer is allowed and sends `""`; this is
//!   how a mouse/keyboard user clears a previous search.
//! * Toggling an option calls the matching `set_terminal_search_*` method. The
//!   Host re-runs the search with its *current* query, so when the local
//!   buffer has unsubmitted text that differs from the Host query the dialog
//!   first commits the local buffer (`find_in_active_terminal(local)`) and then
//!   sends the toggle. With no pending text the toggle is a single call.
//! * **Next** / **Previous** are enabled only when the Host reports matches
//!   for the current query, no error, and no query/toggle round trip is in
//!   flight. In across mode the Host rotates the selected across row.
//! * **Sync / stale echoes**: `FindDialogState::sync` never rolls the local
//!   buffer back to an older Host echo. A query committed with Enter is kept
//!   as `pending_query` until the Host echoes exactly that value; while it is
//!   pending any different Host query is treated as a stale echo. With no
//!   pending commit, a Host-initiated query change (e.g. the Host clears the
//!   search when the active tab changes) is adopted into the buffer. Closing
//!   clears the pending marker; the next open re-seeds from the Host query.
//!
//! ## UI
//!
//! * Header: native window shows the shared 20 px page title `Find in
//!   Terminal` (the OS titlebar owns close); the in-shell card shows the
//!   34 px search badge + 18 px title + ghost `close` (same close path as Esc).
//! * Query field: always focused, plain text, placeholder switches to
//!   `Regex (Rust syntax)` when Regular expression is on. Printable keys /
//!   AltGr / Backspace / Ctrl+V (single-line, control characters dropped) /
//!   Enter, Left/Right/Home/End (Shift selects), Delete, Ctrl+A/C/X/V and
//!   word jumps edit at the caret via `view::text_edit` (shared single-line
//!   model); typing/paste/IME commit insert at the caret and replace any
//!   selection. The field paints the caret at its real position plus a
//!   selection wash.
//! * Four 28 px toggle chips: Case sensitive, Whole word, Regular expression,
//!   Search all tabs (`Role::CheckBox`, `aria_toggled`; accent-soft when on).
//! * Status line: `"3 matches · 2/3"` (or `"1 match · 1/1"`) from
//!   `match_count` / 1-based `current_index`; in across mode
//!   `"3 tabs with matches · 2/3"`. Empty query → a prompt; no hits → "No
//!   matches …". `error_text` (invalid regex) replaces the summary in
//!   `theme.critical`.
//! * Across mode shows a scrollable list of `across_rows` (title, match
//!   count, mono snippet); the selected row (`across_selected_index`, 0-based;
//!   `-1` = none) is highlighted; clicking a row sends
//!   `activate_terminal_find_across_match([index])` (the Host activates that
//!   tab and leaves across mode). Empty list → a prompt/no-match message.
//! * Footer: shared 56 px form footer (28 px inset) with **Close** on the left
//!   and **Previous**, **Next**, **Search** (primary) on the right, all shared
//!   30 px buttons. Next / Previous are dimmed and inert while nothing is
//!   navigable. The in-shell fallback uses the same row inside the 24 px card
//!   padding.
//!
//! ## Keyboard / mouse ownership
//!
//! While `open`, [`ShellView::handle_find_dialog_key`] consumes **every**
//! keydown (returns `true`), including unknown named keys and all chords other
//! than Ctrl+V, so nothing leaks to the terminal, Quick Connect, a menu or the
//! popup behind the dialog. Esc closes the dialog before anything else sees
//! it. The scrim/card call `occlude()` and stop propagation for left, right
//! and middle clicks; a left click on the scrim closes, clicks inside the card
//! never do.
//!
//! Tab / Shift+Tab walk the dialog's focus stops in visual order:
//! Query → Case sensitive → Whole word → Regular expression → Search all tabs
//! → Close → Previous → Next → Search (wrap). Previous/Next are skipped while
//! they are disabled. Space / Enter toggle the focused checkbox or activate
//! the focused button; typing or editing keys (Backspace/Delete/arrows/
//! Home/End/Ctrl chords) hop back to the query field first. The header `×`
//! shares the Esc / Close stop and is not a separate tab stop.
//!
//! Not in v1: the separate modeless Xshell-style Find tool window, Up/Down
//! direction radio (the Host only exposes next/previous), F3-in-terminal
//! shortcut, regex help, search history, and incremental search while typing
//! (Enter/Search only).

use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, KeyDownEvent, MouseButton, Rgba,
    Role, SharedString, Stateful, Toggled, Window,
};
use yshell_gpui_wire::{ShellProjection, TerminalFindAcrossRow};

use super::accessibility;
use super::dialog_style;
use super::i18n;
use super::icons;
use super::settings_style;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// Card title / dialog accessible name.
pub const FIND_DIALOG_TITLE: &str = "Find in Terminal";
/// Width of the centered Find card in logical pixels. The native Find window
/// is exactly this wide: the full-bleed content keeps the same 16 px padding,
/// so the card's content area has the same inner width.
pub(crate) const FIND_CARD_WIDTH: f32 = 560.0;
/// Fixed card height in across-tabs mode so the result list gets a bounded,
/// scrollable height. The card still clamps to the window (`max_h_full`), and
/// the list is the flexible child that absorbs the difference.
const FIND_CARD_HEIGHT_ACROSS: f32 = 500.0;
/// Height of the compact native Find window without the across-tabs list: the
/// form content (field, options, status, footer) plus padding and room for a
/// wrapped multi-line regex error. The window is fixed-size; longer errors
/// scroll inside it instead of being clipped.
pub(crate) const FIND_WINDOW_HEIGHT: f32 = 280.0;
/// Height of the native Find window with the across-tabs result list (same as
/// the in-shell card height, so the list keeps its bounded scroll height).
pub(crate) const FIND_WINDOW_HEIGHT_ACROSS: f32 = FIND_CARD_HEIGHT_ACROSS;
/// Maximum height of the scrollable across-tabs result list.
const ACROSS_LIST_MAX_HEIGHT: f32 = 240.0;

/// One SSH tab hit in across-tabs mode, mirrored from the wire
/// [`TerminalFindAcrossRow`] (Host `TerminalFindAcrossRow`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindAcrossRow {
    /// Opaque `TabData.id` of the tab that owns the hit.
    pub tab_id: String,
    /// Tab display title.
    pub title: String,
    /// Matched visible line with up to 24 characters of context each side.
    pub snippet: String,
    /// Number of matches on that tab's visible screen.
    pub match_count: i32,
}

impl From<&TerminalFindAcrossRow> for FindAcrossRow {
    fn from(row: &TerminalFindAcrossRow) -> Self {
        Self {
            tab_id: row.tab_id.clone(),
            title: row.title.clone(),
            snippet: row.snippet.clone(),
            match_count: row.match_count,
        }
    }
}

impl From<TerminalFindAcrossRow> for FindAcrossRow {
    fn from(row: TerminalFindAcrossRow) -> Self {
        Self {
            tab_id: row.tab_id,
            title: row.title,
            snippet: row.snippet,
            match_count: row.match_count,
        }
    }
}

/// Host-projected Find state (mirrors the real `terminal_search_*` /
/// `terminal_find_across_*` fields of `AppProjection`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindView {
    /// `terminal_search_query_text`: committed query (untrimmed).
    pub query_text: String,
    /// `terminal_search_case_sensitive`: Case sensitive.
    pub case_sensitive: bool,
    /// `terminal_search_whole_word`: Whole word.
    pub whole_word: bool,
    /// `terminal_search_regex`: Regular expression.
    pub regex: bool,
    /// `terminal_search_error_text`: invalid-regex / search error; empty clean.
    pub error_text: String,
    /// `terminal_search_kind_text`: `prompt` / `invalid` / `empty` / `found`.
    pub kind_text: String,
    /// `terminal_search_match_count`: match count; in across mode the row count.
    pub match_count: i32,
    /// `terminal_search_current_index`: 1-based current match; 0 when none.
    pub current_index: i32,
    /// `terminal_search_across`: Search all tabs.
    pub across: bool,
    /// `terminal_find_across_rows`: per-tab hits in tab order.
    pub across_rows: Vec<FindAcrossRow>,
    /// `terminal_find_across_selected_index`: 0-based selected row; -1 none.
    pub across_selected_index: i32,
}

impl FindView {
    /// Mirror the real Host find fields from the wire projection.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            query_text: projection.terminal_search_query_text.clone(),
            case_sensitive: projection.terminal_search_case_sensitive,
            whole_word: projection.terminal_search_whole_word,
            regex: projection.terminal_search_regex,
            error_text: projection.terminal_search_error_text.clone(),
            kind_text: projection.terminal_search_kind_text.clone(),
            match_count: projection.terminal_search_match_count,
            current_index: projection.terminal_search_current_index,
            across: projection.terminal_search_across,
            across_rows: projection
                .terminal_find_across_rows
                .iter()
                .map(FindAcrossRow::from)
                .collect(),
            across_selected_index: projection.terminal_find_across_selected_index,
        }
    }

    /// The committed query is non-empty after trimming (the Host uses the same
    /// rule to decide `prompt` vs `empty`/`found`).
    pub fn has_query(&self) -> bool {
        !self.query_text.trim().is_empty()
    }

    /// The across list is visible (`Search all tabs` is on).
    pub fn across_visible(&self) -> bool {
        self.across
    }

    /// 0-based selected across row, validated against the row list. `None`
    /// when not in across mode, the list is empty, or the Host sent `-1` /
    /// an out-of-range index.
    pub fn selected_across_index(&self) -> Option<usize> {
        if !self.across || self.across_rows.is_empty() {
            return None;
        }
        usize::try_from(self.across_selected_index)
            .ok()
            .filter(|index| *index < self.across_rows.len())
    }
}

/// The four Host-backed search options, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindOption {
    CaseSensitive,
    WholeWord,
    Regex,
    Across,
}

impl FindOption {
    /// Display order: two rows of two checkboxes.
    pub const ALL: [FindOption; 4] = [
        FindOption::CaseSensitive,
        FindOption::WholeWord,
        FindOption::Regex,
        FindOption::Across,
    ];

    /// Checkbox label (also the accessible name).
    pub fn label(self) -> &'static str {
        match self {
            FindOption::CaseSensitive => "Case sensitive",
            FindOption::WholeWord => "Whole word",
            FindOption::Regex => "Regular expression",
            FindOption::Across => "Search all tabs",
        }
    }

    /// Stable element id for the checkbox row.
    pub fn element_id(self) -> &'static str {
        match self {
            FindOption::CaseSensitive => "find-option-case-sensitive",
            FindOption::WholeWord => "find-option-whole-word",
            FindOption::Regex => "find-option-regex",
            FindOption::Across => "find-option-across",
        }
    }

    /// Current Host-projected value of the option.
    pub fn is_on(self, view: &FindView) -> bool {
        match self {
            FindOption::CaseSensitive => view.case_sensitive,
            FindOption::WholeWord => view.whole_word,
            FindOption::Regex => view.regex,
            FindOption::Across => view.across,
        }
    }

    /// Host `ui_call` that sets this option to `enabled`.
    pub fn action(self, enabled: bool) -> ShellAction {
        match self {
            FindOption::CaseSensitive => find_case_sensitive_action(enabled),
            FindOption::WholeWord => find_whole_word_action(enabled),
            FindOption::Regex => find_regex_action(enabled),
            FindOption::Across => find_across_action(enabled),
        }
    }
}

/// Keyboard focus stops of the Find dialog, in Tab order. The query field is
/// the default stop; the four option rows, footer buttons and Close follow in
/// visual order. Disabled Previous/Next are skipped by [`find_focus_step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FindFocus {
    #[default]
    Query,
    Option(FindOption),
    Close,
    Previous,
    Next,
    Search,
}

/// The complete Tab order (before disabled stops are skipped).
pub const FIND_FOCUS_ORDER: [FindFocus; 9] = [
    FindFocus::Query,
    FindFocus::Option(FindOption::CaseSensitive),
    FindFocus::Option(FindOption::WholeWord),
    FindFocus::Option(FindOption::Regex),
    FindFocus::Option(FindOption::Across),
    FindFocus::Close,
    FindFocus::Previous,
    FindFocus::Next,
    FindFocus::Search,
];

/// Step the Find focus one stop forward/backward with wrap-around. Disabled
/// Previous/Next (no navigable matches) are skipped so Tab never lands on an
/// inert button. A stale focus on a now-disabled stop is moved from its own
/// position, so the order stays predictable.
pub fn find_focus_step(current: FindFocus, forward: bool, can_navigate: bool) -> FindFocus {
    let len = FIND_FOCUS_ORDER.len();
    let mut index = FIND_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = FIND_FOCUS_ORDER[index];
        if can_navigate || !matches!(candidate, FindFocus::Previous | FindFocus::Next) {
            return candidate;
        }
    }
    FindFocus::Query
}

// ---------------------------------------------------------------------------
// Host action mapping (pure, unit-tested)
// ---------------------------------------------------------------------------

fn find_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// Commit `query` to the Host: `find_in_active_terminal([query])`.
///
/// An empty query is still sent: the Host treats it as "clear the search"
/// (matches cleared, kind `prompt`).
pub fn find_search_action(query: &str) -> ShellAction {
    find_ui_call(
        "find_in_active_terminal",
        vec![HostArg::Str(query.to_owned())],
    )
}

/// Select the next match / next across row: `select_next_terminal_match([])`.
pub fn find_next_action() -> ShellAction {
    find_ui_call("select_next_terminal_match", vec![])
}

/// Select the previous match / previous across row:
/// `select_previous_terminal_match([])`.
pub fn find_previous_action() -> ShellAction {
    find_ui_call("select_previous_terminal_match", vec![])
}

/// Activate one across row: `activate_terminal_find_across_match([index])`.
pub fn find_activate_across_action(index: i32) -> ShellAction {
    find_ui_call(
        "activate_terminal_find_across_match",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `set_terminal_search_case_sensitive([enabled])`.
pub fn find_case_sensitive_action(enabled: bool) -> ShellAction {
    find_ui_call(
        "set_terminal_search_case_sensitive",
        vec![HostArg::Bool(enabled)],
    )
}

/// `set_terminal_search_whole_word([enabled])`.
pub fn find_whole_word_action(enabled: bool) -> ShellAction {
    find_ui_call(
        "set_terminal_search_whole_word",
        vec![HostArg::Bool(enabled)],
    )
}

/// `set_terminal_search_regex([enabled])`.
pub fn find_regex_action(enabled: bool) -> ShellAction {
    find_ui_call("set_terminal_search_regex", vec![HostArg::Bool(enabled)])
}

/// `set_terminal_search_across([enabled])`.
pub fn find_across_action(enabled: bool) -> ShellAction {
    find_ui_call("set_terminal_search_across", vec![HostArg::Bool(enabled)])
}

/// Actions for clicking one option checkbox.
///
/// When the local buffer differs from the Host's committed query, the local
/// buffer is committed first so the Host re-runs the search with the text the
/// user actually sees (the `set_terminal_search_*` methods refresh using the
/// Host's stored query). With no pending text this is just the toggle call.
pub fn find_option_actions(
    option: FindOption,
    enabled: bool,
    local_query: &str,
    host_query: &str,
) -> Vec<ShellAction> {
    let mut actions = Vec::with_capacity(2);
    if local_query != host_query {
        actions.push(find_search_action(local_query));
    }
    actions.push(option.action(enabled));
    actions
}

/// Whether Next / Previous can do anything: the Host reports matches for a
/// non-empty query and no error. (The overlay additionally requires that no
/// query/toggle round trip is pending and that the local buffer equals the
/// committed query.)
pub fn find_can_navigate(view: &FindView) -> bool {
    view.error_text.trim().is_empty() && view.has_query() && view.match_count > 0
}

/// Human-readable match summary shown under the query field.
///
/// * error → `""` (the error line is rendered instead);
/// * empty/whitespace query → a prompt (across mode: "Enter text to search
///   across all open tabs.");
/// * no matches → "No matches in the visible terminal." / "No matches in any
///   open tab.";
/// * found → `"{n} match(es) · {current}/{n}"`, or in across mode
///   `"{n} tab(s) with matches · {current}/{n}"` where `current` is the
///   Host's 1-based index clamped into `1..=n`.
pub fn find_summary_text(view: &FindView) -> String {
    if !view.error_text.trim().is_empty() {
        return String::new();
    }
    if !view.has_query() {
        return if view.across {
            "Enter text to search across all open tabs.".to_owned()
        } else {
            "Type a search term and press Enter.".to_owned()
        };
    }
    let count = view.match_count.max(0);
    if count == 0 {
        return if view.across {
            "No matches in any open tab.".to_owned()
        } else {
            "No matches in the visible terminal.".to_owned()
        };
    }
    let current = view.current_index.clamp(1, count);
    if view.across {
        format!(
            "{count} {} with matches · {current}/{count}",
            if count == 1 { "tab" } else { "tabs" }
        )
    } else {
        format!(
            "{count} {} · {current}/{count}",
            if count == 1 { "match" } else { "matches" }
        )
    }
}

/// Translate a local count template and fill `{0}` / `{1}` placeholders.
fn find_count_text(template: &'static str, args: &[&str]) -> String {
    // Single pass: the old per-argument `String::replace(format!(...))` loop
    // allocated a placeholder String plus a fresh copy of the whole text once
    // per argument, on every across-tab row render.
    let localized = i18n::t(template);
    let extra = args.iter().map(|value| value.len()).sum::<usize>();
    let mut text = String::with_capacity(localized.len() + extra);
    let mut rest = localized;
    while let Some(start) = rest.find('{') {
        text.push_str(&rest[..start]);
        let after = &rest[start..];
        let bytes = after.as_bytes();
        if let (Some(digit), Some(&b'}')) = (bytes.get(1).copied(), bytes.get(2)) {
            if digit.is_ascii_digit() {
                if let Some(value) = args.get(usize::from(digit - b'0')) {
                    text.push_str(value);
                    rest = &after[3..];
                    continue;
                }
            }
        }
        text.push('{');
        rest = &after[1..];
    }
    text.push_str(rest);
    text
}

/// Localized summary shown in the Find card. `en-US` renders the same natural
/// English sentence as [`find_summary_text`] (`1 match · 1/1`,
/// `3 tabs with matches · 2/3`); `zh-CN` keeps the primary-language wording
/// (`1 个匹配 · 1/1`, `3 个标签页有匹配 · 2/3`). The model helper above stays
/// English so existing pure-logic tests can assert exact values.
pub fn find_summary_display_text(view: &FindView) -> String {
    if !view.error_text.trim().is_empty() {
        return String::new();
    }
    if i18n::is_english() {
        return find_summary_text(view);
    }
    if !view.has_query() {
        return if view.across {
            i18n::t("Enter text to search across all open tabs.").to_owned()
        } else {
            i18n::t("Type a search term and press Enter.").to_owned()
        };
    }
    let count = view.match_count.max(0);
    if count == 0 {
        return if view.across {
            i18n::t("No matches in any open tab.").to_owned()
        } else {
            i18n::t("No matches in the visible terminal.").to_owned()
        };
    }
    let current = view.current_index.clamp(1, count);
    let count_text = count.to_string();
    let current_text = current.to_string();
    if view.across {
        find_count_text(
            if count == 1 {
                "{0} tab with matches · {1}/{0}"
            } else {
                "{0} tabs with matches · {1}/{0}"
            },
            &[count_text.as_str(), current_text.as_str()],
        )
    } else {
        find_count_text(
            if count == 1 {
                "{0} match · {1}/{0}"
            } else {
                "{0} matches · {1}/{0}"
            },
            &[count_text.as_str(), current_text.as_str()],
        )
    }
}

/// Filter text for the single-line query buffer: keep printable characters
/// (including spaces and non-ASCII), drop control characters such as the
/// `\r` / `\n` / `\t` a pasted block may carry.
fn filter_single_line_query(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Append printable text to the query buffer; returns `true` when it changed.
pub fn find_append_text(query: &mut String, text: &str) -> bool {
    let filtered = filter_single_line_query(text);
    if filtered.is_empty() {
        return false;
    }
    query.push_str(&filtered);
    true
}

/// Remove the last Unicode scalar from the query buffer; returns `true` when
/// something was removed.
pub fn find_backspace(query: &mut String) -> bool {
    query.pop().is_some()
}

/// Insert typed / pasted / IME-committed text at the caret (replacing any
/// selection) with the single-line filter; returns `true` when it changed.
pub fn find_insert(query: &mut String, caret: &mut Caret, text: &str) -> bool {
    let filtered = filter_single_line_query(text);
    if filtered.is_empty() {
        return false;
    }
    text_edit::insert(query, caret, &filtered)
}

/// Caret-aware Backspace: remove the selection or the character before the
/// caret. Returns `true` when something was removed.
pub fn find_backspace_at(query: &mut String, caret: &mut Caret) -> bool {
    text_edit::backspace(query, caret)
}

/// Delete forward: remove the selection or the character at the caret.
pub fn find_delete(query: &mut String, caret: &mut Caret) -> bool {
    text_edit::delete(query, caret)
}

impl FindDialogState {
    /// Right-click context-menu capability snapshot for the query field.
    #[must_use]
    pub(crate) fn text_menu_caps(&self) -> crate::view::text_context_menu::TextMenuCaps {
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.open && self.query_caret.has_selection(),
            has_text: !self.query.is_empty(),
            editable: self.open,
            masked: false,
            paste_available: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Local modal state
// ---------------------------------------------------------------------------

/// Shell-local state of the Find dialog: visibility + the plain-text query
/// buffer. Everything else (committed query, option flags, matches, error,
/// across rows) is Host-projected through [`FindView`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindDialogState {
    /// Dialog visibility. The Host has no find-visible flag; opening is local
    /// (`ShellAction::OpenFind` → [`Self::open_seeded`]) and closing is local
    /// (`open = false`).
    pub open: bool,
    /// Local query buffer (plain text, never masked).
    pub query: String,
    /// Caret + selection of the query buffer (char indices into `query`).
    pub query_caret: Caret,
    /// A query committed to the Host whose exact echo has not arrived yet.
    /// While set, a different Host query is treated as a stale echo and never
    /// rolls back the local buffer.
    pending_query: Option<String>,
    /// The last Host-projected query this state has observed, used to detect
    /// Host-initiated changes (e.g. the Host clearing the search on tab switch).
    last_host_query: Option<String>,
    /// Keyboard focus stop inside the dialog (Tab / Shift+Tab). Reset to the
    /// query field whenever the dialog opens or closes.
    pub focus: FindFocus,
}

impl FindDialogState {
    /// Open the dialog seeded with the Host's current committed query. Called
    /// by `ShellView::dispatch` for `ShellAction::OpenFind`; clears any stale
    /// pending marker from a previous open cycle.
    pub fn open_seeded(&mut self, view: &FindView) {
        self.open = true;
        self.query = view.query_text.clone();
        self.query_caret = Caret::end_of(&self.query);
        self.pending_query = None;
        self.last_host_query = Some(view.query_text.clone());
        self.focus = FindFocus::Query;
    }

    /// Close the dialog locally. The Host owns no close-find method and keeps
    /// its search state; the next open re-seeds from the Host query.
    pub fn close(&mut self) {
        self.open = false;
        self.pending_query = None;
        self.focus = FindFocus::Query;
    }

    /// Record that `query` is being committed to the Host (Enter / Search, or
    /// the implicit commit before an option toggle).
    pub fn begin_submit(&mut self, query: &str) {
        self.pending_query = Some(query.to_owned());
    }

    /// A commit is waiting for its Host echo.
    pub fn is_pending(&self) -> bool {
        self.pending_query().is_some()
    }

    /// The query awaiting its Host echo, if any.
    pub fn pending_query(&self) -> Option<&str> {
        self.pending_query.as_deref()
    }

    /// The last Host query observed by this state.
    pub fn last_host_query(&self) -> Option<&str> {
        self.last_host_query.as_deref()
    }

    /// Reconcile the local buffer with a freshly projected Host view.
    ///
    /// * Closed: only remember the Host query (the buffer is left alone and
    ///   the next open re-seeds it).
    /// * Open with a pending commit: if the Host now echoes exactly the
    ///   pending query, the commit is settled; any other Host value is an
    ///   older echo and the local buffer is kept as typed.
    /// * Open without a pending commit: a Host query that differs from the
    ///   last observed one is a Host-initiated change and is adopted (this is
    ///   how a Host-side clear or a menu-seeded query reaches the buffer).
    pub fn sync(&mut self, view: &FindView) {
        if !self.open {
            self.pending_query = None;
            self.last_host_query = Some(view.query_text.clone());
            return;
        }
        if let Some(pending) = self.pending_query.as_ref() {
            if view.query_text == *pending {
                self.pending_query = None;
                self.last_host_query = Some(view.query_text.clone());
            }
            // A different Host query is an older echo: keep the local buffer
            // and the last observed Host query so typing is never rolled back.
            return;
        }
        if self.last_host_query() != Some(view.query_text.as_str()) {
            self.query = view.query_text.clone();
            self.query_caret = Caret::end_of(&self.query);
        }
        self.last_host_query = Some(view.query_text.clone());
    }
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    /// Whether the local Find dialog is open. The Host projection has no
    /// find-visible flag; this is the render/key/gate predicate.
    pub(crate) fn find_dialog_visible(&self) -> bool {
        self.find_dialog.open
    }

    /// Close the dialog locally and re-render. No Host call (the Host has no
    /// close-find method and keeps its search state).
    fn close_find_dialog(&mut self, cx: &mut Context<Self>) {
        self.find_dialog.close();
        cx.notify();
    }

    /// Commit the local buffer with Enter / the Search button.
    fn submit_find_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.find_dialog.query.clone();
        self.find_dialog.begin_submit(&query);
        self.dispatch(find_search_action(&query), window, cx);
        cx.notify();
    }

    /// Toggle one Host-backed option. If the local buffer has unsubmitted text
    /// it is committed first so the Host refreshes the search with the query
    /// the user sees.
    fn apply_find_option(
        &mut self,
        option: FindOption,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host_query = self.state().find.query_text.clone();
        let local_query = self.find_dialog.query.clone();
        let actions = find_option_actions(option, enabled, &local_query, &host_query);
        if local_query != host_query {
            self.find_dialog.begin_submit(&local_query);
        }
        for action in actions {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Next / Previous. Inert unless the Host reports navigable matches for
    /// the current query and no commit is pending.
    fn navigate_find_match(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().find.clone();
        if !find_can_navigate(&view)
            || self.find_dialog.is_pending()
            || self.find_dialog.query != view.query_text
        {
            return;
        }
        self.dispatch(
            if forward {
                find_next_action()
            } else {
                find_previous_action()
            },
            window,
            cx,
        );
    }

    /// Activate the focused non-query stop: toggle the focused option, close,
    /// or run Previous / Next / Search. The Query stop handles its own keys in
    /// [`Self::handle_find_dialog_key`].
    fn activate_find_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.find_dialog.focus {
            FindFocus::Query => {}
            FindFocus::Option(option) => {
                let on = option.is_on(&self.state().find);
                self.apply_find_option(option, !on, window, cx);
            }
            FindFocus::Close => self.close_find_dialog(cx),
            FindFocus::Previous => self.navigate_find_match(false, window, cx),
            FindFocus::Next => self.navigate_find_match(true, window, cx),
            FindFocus::Search => self.submit_find_query(window, cx),
        }
    }

    /// Click on an across-tabs row: activate that tab and its first match.
    fn activate_find_across_row(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().find.clone();
        if !view.across
            || index < 0
            || usize::try_from(index).map_or(true, |index| index >= view.across_rows.len())
        {
            return;
        }
        self.dispatch(find_activate_across_action(index), window, cx);
    }

    /// Full-window scrim + centered Find card. `None` while the dialog is
    /// closed. Painted last by `ShellView::render`; the scrim/card occlude the
    /// shell and stop mouse propagation.
    ///
    /// The native Find window is a full-bleed Ink & Paper page: shared 20 px
    /// page title, 28 px body inset, 32 px field, 28 px option chips and 30 px
    /// buttons in the shared 56 px footer. The in-shell fallback keeps the
    /// scrim and the centered 560 px floating card (`overlay_bg` +
    /// `menu_border` + 12 px radius + shadow) with the dialog badge header and
    /// a ghost close.
    pub(crate) fn find_dialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.find_dialog.open {
            return None;
        }
        // Native Find window: full-bleed content, native titlebar is the only
        // titlebar (no inner ×, no scrim, no rounded card/shadow/black
        // surround). The in-shell fallback keeps the historical centered card.
        let embedded = self.tool_kind.is_some();
        // Borrow the projected view / local query for this frame instead of
        // deep-cloning `FindView` (across-rows vector + strings) every frame.
        let view = &self.state().find;
        let query = &self.find_dialog.query;
        let focus = self.find_dialog.focus;
        let summary = find_summary_display_text(view);
        let error = crate::view::language::localize_find_error(&view.error_text);
        let across_visible = view.across_visible();
        // Next/Previous also require the local buffer to match the committed
        // query and no round trip to be in flight, so they never rotate the
        // previous query's matches while the user is typing a new one.
        let can_navigate = find_can_navigate(view)
            && !self.find_dialog.is_pending()
            && query.as_str() == view.query_text.as_str();

        // --- Header ----------------------------------------------------------
        // Native tool window: shared 22 px page title (no inner ×; the OS
        // titlebar owns close). In-shell card: plain 19 px title + ghost close;
        // search is routine, so it carries no boxed header badge.
        let header = if embedded {
            settings_style::form_page_header(i18n::t(FIND_DIALOG_TITLE), "", theme)
        } else {
            let close = div()
                .id("find-dialog-close-x")
                .role(Role::Button)
                .aria_label(i18n::t("Close Find dialog"))
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(settings_style::FORM_RADIUS))
                .cursor_pointer()
                .text_color(theme.text_muted)
                .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.close_find_dialog(cx);
                }))
                .child(icons::icon("close", icons::ICON_SM, theme.text_muted));
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_3()
                .w_full()
                .min_w_0()
                .flex_none()
                .px(px(dialog_style::DIALOG_PAD))
                .pt(px(dialog_style::DIALOG_PAD))
                .pb(px(14.0))
                .child(dialog_style::header_text(
                    i18n::t(FIND_DIALOG_TITLE),
                    "",
                    theme,
                ))
                .child(close)
        };

        // --- Query field (32 px shared control surface) ----------------------
        let placeholder = if view.regex {
            i18n::t("Regex (Rust syntax)")
        } else {
            i18n::t("Search terminal text")
        };
        let mut field = settings_style::form_control_surface(theme, focus == FindFocus::Query)
            .id("find-dialog-input")
            .role(Role::TextInput)
            .aria_label(i18n::t("Find what"))
            .aria_placeholder(placeholder);
        if !query.is_empty() {
            field = field.aria_value(SharedString::from(query.as_str()));
        }
        let field = field
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::FindQuery,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            )
            .child(icons::icon("search", icons::ICON_SM, theme.text_muted))
            // Stage F / task-4: a focused empty query field keeps its caret row
            // while an inline IME preedit is painted, so composing text shows.
            .child(
                if query.is_empty()
                    && !(focus == FindFocus::Query && super::ime_preedit::is_painting())
                {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.5))
                                .text_color(theme.text_muted)
                                .child(placeholder),
                        )
                } else {
                    text_edit::line_with_caret(
                        query.as_str(),
                        self.find_dialog.query_caret,
                        13.5,
                        theme.text_primary,
                        theme.accent,
                        Rgba {
                            a: 0.32,
                            ..theme.accent
                        },
                    )
                },
            );

        // --- Option chips: 28 px toggles on one row (wraps only if needed) ---
        let mut options = div()
            .id("find-dialog-options")
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .w_full()
            .flex_none();
        for option in FindOption::ALL {
            options = options.child(find_checkbox(
                option.element_id(),
                option,
                option.is_on(view),
                focus == FindFocus::Option(option),
                theme,
                cx,
            ));
        }

        // --- Status / error line ---------------------------------------------
        let status = if !error.is_empty() {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .w_full()
                .flex_none()
                .child(div().flex_none().mt(px(1.0)).child(icons::icon(
                    "warning",
                    icons::ICON_SM,
                    theme.critical,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
                        .text_color(theme.critical)
                        .child(SharedString::from(error.as_str())),
                )
        } else {
            let found = view.has_query() && view.match_count > 0;
            div()
                .w_full()
                .flex_none()
                .text_size(px(12.0))
                .text_color(if found {
                    theme.text_secondary
                } else {
                    theme.text_muted
                })
                .child(SharedString::from(summary.as_str()))
        };

        // --- Across-tabs result list ------------------------------------------
        let across_section: Option<Div> = if across_visible {
            let mut list = div()
                .id("find-dialog-across-list")
                .flex()
                .flex_col()
                .gap_0p5()
                .w_full()
                .flex_1()
                .min_h_0()
                .max_h(px(ACROSS_LIST_MAX_HEIGHT))
                .p(px(4.0))
                .rounded(px(settings_style::FORM_CARD_RADIUS))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface_bg)
                .overflow_y_scroll();
            if view.across_rows.is_empty() {
                let empty_text = if view.has_query() {
                    i18n::t("No matches in any open tab.")
                } else {
                    i18n::t("Enter text to search across all open tabs.")
                };
                list = list.child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .px_2()
                        .child(
                            div()
                                .flex_none()
                                .size(px(34.0))
                                .rounded(px(9.0))
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.control_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::icon("search", icons::ICON_MD, theme.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_muted)
                                .child(empty_text),
                        ),
                );
            } else {
                let selected_index = view.selected_across_index();
                for (index, row) in view.across_rows.iter().enumerate() {
                    let selected = selected_index == Some(index);
                    let row_index = i32::try_from(index).unwrap_or(i32::MAX);
                    let row_id = SharedString::from(format!("find-across-row-{index}"));
                    let row_count = row.match_count.to_string();
                    let aria_label = SharedString::from(find_count_text(
                        if row.match_count == 1 {
                            "{0} — {1} match"
                        } else {
                            "{0} — {1} matches"
                        },
                        &[row.title.as_str(), row_count.as_str()],
                    ));
                    let item = div()
                        .id(row_id)
                        // E4c: selectable match row - ListItem maps to UIA
                        // SelectionItem (Select/RemoveFromSelection dispatch a
                        // real click when the selection changes); a Button with
                        // aria-selected exposes neither Invoke nor SelectionItem.
                        .role(Role::ListItem)
                        .aria_label(aria_label)
                        .aria_selected(selected)
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .w_full()
                        .flex_none()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(settings_style::FORM_RADIUS))
                        .cursor_pointer()
                        .when(selected, |el| el.bg(theme.accent_soft))
                        .hover(move |style| {
                            style.bg(if selected {
                                theme.accent_soft
                            } else {
                                theme.hover_bg
                            })
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev, window, cx| {
                                cx.stop_propagation();
                                this.activate_find_across_row(row_index, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .w_full()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(SharedString::from(row.title.as_str())),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_muted)
                                        .child(SharedString::from(find_count_text(
                                            if row.match_count == 1 {
                                                "{0} match"
                                            } else {
                                                "{0} matches"
                                            },
                                            &[row_count.as_str()],
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(theme.text_secondary)
                                .child(SharedString::from(row.snippet.as_str())),
                        );
                    list = list.child(item);
                }
            }
            let count_note = if view.across_rows.is_empty() {
                String::new()
            } else {
                let tabs = view.across_rows.len().to_string();
                find_count_text(
                    if view.across_rows.len() == 1 {
                        "{0} tab with matches"
                    } else {
                        "{0} tabs with matches"
                    },
                    &[tabs.as_str()],
                )
            };
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .w_full()
                            .flex_none()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .child(i18n::t("Matches in open tabs")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .child(SharedString::from(count_note)),
                            ),
                    )
                    .child(list),
            )
        } else {
            None
        };

        // --- Footer: Close left, Previous / Next / Search right. The native
        // window uses the shared 56 px form footer; the in-shell card uses the
        // 24 px card padding.
        let action_group = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_none()
            .child(find_button(
                "find-dialog-previous",
                "Previous",
                false,
                can_navigate,
                focus == FindFocus::Previous,
                theme,
                cx,
                |this, window, cx| this.navigate_find_match(false, window, cx),
            ))
            .child(find_button(
                "find-dialog-next",
                "Next",
                false,
                can_navigate,
                focus == FindFocus::Next,
                theme,
                cx,
                |this, window, cx| this.navigate_find_match(true, window, cx),
            ))
            .child(find_button(
                "find-dialog-search",
                "Search",
                true,
                true,
                focus == FindFocus::Search,
                theme,
                cx,
                |this, window, cx| this.submit_find_query(window, cx),
            ));
        let close_button = find_button(
            "find-dialog-close",
            "Close",
            false,
            true,
            focus == FindFocus::Close,
            theme,
            cx,
            |this, _window, cx| this.close_find_dialog(cx),
        );
        let footer = if embedded {
            settings_style::form_footer(theme)
                .child(close_button)
                .child(action_group)
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .flex_none()
                .px(px(dialog_style::DIALOG_PAD))
                .pb(px(dialog_style::DIALOG_PAD))
                .pt(px(12.0))
                .child(close_button)
                .child(action_group)
        };

        // --- Body: 28 px page inset in the native window, 24 px card padding
        // in the in-shell card. Non-across content scrolls if a long regex
        // error wraps past the compact window so the footer stays pinned.
        let mut body = div()
            .id("find-dialog-body")
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .px(px(if embedded {
                settings_style::FORM_PAGE_PAD_X
            } else {
                dialog_style::DIALOG_PAD
            }))
            .pb(px(if embedded { 12.0 } else { 14.0 }))
            .when(!across_visible, |el| el.overflow_y_scroll())
            .child(field)
            .child(options)
            .child(status);
        if let Some(section) = across_section {
            body = body.child(section);
        }

        // --- Surface: full-bleed native page or floating in-shell card --------
        let surface = if embedded {
            div()
                .size_full()
                .min_w_0()
                .bg(theme.window_bg)
                .overflow_hidden()
        } else {
            dialog_style::modal_card(theme)
                .w(px(FIND_CARD_WIDTH))
                .when(across_visible, |el| el.h(px(FIND_CARD_HEIGHT_ACROSS)))
                .max_w_full()
                .max_h_full()
                .overflow_hidden()
        };
        let card = surface
            .id("find-dialog-card")
            .role(Role::Dialog)
            .aria_label(i18n::t(FIND_DIALOG_TITLE))
            .occlude()
            .flex()
            .flex_col()
            .min_h_0()
            // Button/row listeners run first in the bubble phase; this handler
            // then stops the event before it reaches the scrim's close click.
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
            .child(header)
            .child(body)
            .child(footer);

        if embedded {
            return Some(
                div()
                    .id("find-dialog-fullbleed")
                    .occlude()
                    .flex()
                    .flex_col()
                    .size_full()
                    .bg(theme.window_bg)
                    .child(card),
            );
        }

        let scrim = div()
            .id("find-dialog-scrim")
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
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.close_find_dialog(cx);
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
            .child(card);

        Some(scrim)
    }

    /// Modal keyboard contract while the Find dialog is open: **every** key is
    /// consumed and `true` is returned so the root handler stops propagation
    /// (nothing reaches the terminal, Quick Connect, a menu or the popup, and
    /// Windows does not turn the key into a `WM_CHAR` for the terminal).
    ///
    /// Returns `false` only when the dialog is closed (defensive; the root
    /// handler checks [`Self::find_dialog_visible`] first).
    pub(crate) fn handle_find_dialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.find_dialog.open {
            return false;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        // Dead keys / compose starts follow the same policy as Quick Connect,
        // the terminal and the auth prompts: only AltGr appends its produced
        // character; every other prefer-character key is swallowed without
        // typing the dead accent.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.find_dialog.focus = FindFocus::Query;
                self.find_append_query(text, cx);
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                // Every plain Ctrl chord edits the query buffer; hop focus
                // back to the field first so the caret is visible again.
                self.find_dialog.focus = FindFocus::Query;
                let letter = |target: char| {
                    let target = target.to_string();
                    keystroke.key.eq_ignore_ascii_case(&target)
                        || keystroke
                            .key_char
                            .as_deref()
                            .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
                };
                if letter('v') {
                    // Ctrl+V: paste as single-line query text (control characters /
                    // newlines are dropped, never sent to the Host); inserted at the
                    // caret, replacing any selection.
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.find_append_query(&text, cx);
                    }
                    return true;
                }
                if letter('a') {
                    text_edit::select_all(
                        &self.find_dialog.query,
                        &mut self.find_dialog.query_caret,
                    );
                    cx.notify();
                    return true;
                }
                if letter('c') {
                    if let Some(text) = self
                        .find_dialog
                        .query_caret
                        .selection(&self.find_dialog.query)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    }
                    return true;
                }
                if letter('x') {
                    if let Some(text) = text_edit::cut(
                        &mut self.find_dialog.query,
                        &mut self.find_dialog.query_caret,
                    ) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.notify();
                    }
                    return true;
                }
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::Home),
                    "end" => Some(Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    if text_edit::move_caret(
                        &self.find_dialog.query,
                        &mut self.find_dialog.query_caret,
                        motion,
                        modifiers.shift,
                    ) {
                        cx.notify();
                    }
                    return true;
                }
            }
            // Every other chord is swallowed so no terminal shortcut, menu,
            // Quick Connect action or window command can fire behind the modal.
            return true;
        }

        // When focus is on one of the option checkboxes or footer buttons,
        // Enter / Space activate that stop. Typing or editing keys hop back to
        // the query field and keep their normal editing meaning below; other
        // named keys are swallowed so they never leak behind the dialog.
        if self.find_dialog.focus != FindFocus::Query {
            match keystroke.key.as_str() {
                "tab" | "escape" | "esc" | "f3" => {}
                "enter" | "return" | "space" => {
                    self.activate_find_focus(window, cx);
                    return true;
                }
                "backspace" | "bs" | "delete" | "del" | "left" | "arrowleft" | "arrow_left"
                | "right" | "arrowright" | "arrow_right" | "home" | "end" => {
                    self.find_dialog.focus = FindFocus::Query;
                    cx.notify();
                }
                _ => {
                    let printable = keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|text| !text.is_empty())
                        || keystroke.key.chars().count() == 1;
                    if printable {
                        self.find_dialog.focus = FindFocus::Query;
                        cx.notify();
                    } else {
                        return true;
                    }
                }
            }
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => self.close_find_dialog(cx),
            // Tab / Shift+Tab walk the dialog's stops; disabled Previous/Next
            // are skipped so the ring never lands on an inert button.
            "tab" => {
                let view = self.state().find.clone();
                let can_navigate = find_can_navigate(&view)
                    && !self.find_dialog.is_pending()
                    && self.find_dialog.query == view.query_text;
                self.find_dialog.focus =
                    find_focus_step(self.find_dialog.focus, !modifiers.shift, can_navigate);
                cx.notify();
            }
            "enter" | "return" => self.submit_find_query(window, cx),
            "backspace" | "bs" => {
                if find_backspace_at(
                    &mut self.find_dialog.query,
                    &mut self.find_dialog.query_caret,
                ) {
                    cx.notify();
                }
            }
            "delete" | "del" => {
                if find_delete(
                    &mut self.find_dialog.query,
                    &mut self.find_dialog.query_caret,
                ) {
                    cx.notify();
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
                if text_edit::move_caret(
                    &self.find_dialog.query,
                    &mut self.find_dialog.query_caret,
                    motion,
                    modifiers.shift,
                ) {
                    cx.notify();
                }
            }
            "space" => self.find_append_query(" ", cx),
            "f3" => {
                if modifiers.shift {
                    self.navigate_find_match(false, window, cx);
                } else {
                    self.navigate_find_match(true, window, cx);
                }
            }
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.find_append_query(text, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.find_append_query(&text, cx);
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        true
    }

    /// Append printable text to the local query buffer and re-render.
    fn find_append_query(&mut self, text: &str, cx: &mut Context<Self>) {
        if find_insert(
            &mut self.find_dialog.query,
            &mut self.find_dialog.query_caret,
            text,
        ) {
            cx.notify();
        }
    }
}

// ---------------------------------------------------------------------------
// Local visual helpers (v2 neutral tokens, same vocabulary as Settings/Auth)
// ---------------------------------------------------------------------------

/// Option chip: 28 px high, 6 px radius; accent-soft + semibold when on and a
/// 1 px focus ring when focused. The whole chip is the hit target and
/// announces `Role::CheckBox` + `aria_toggled`. Clicking sends the toggle
/// through [`ShellView::apply_find_option`] (which may commit a pending query
/// first).
fn find_checkbox(
    id: &'static str,
    option: FindOption,
    on: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let label = i18n::t(option.label());
    let hover_bg = if on {
        theme.accent_soft
    } else {
        theme.control_hover_bg
    };
    let row = div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(settings_style::FORM_RADIUS))
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else if on {
            theme.accent.opacity(0.45)
        } else {
            theme.border
        })
        .bg(if on {
            theme.accent_soft
        } else if focused {
            theme.selection_bg
        } else {
            theme.control_bg
        })
        .text_size(px(12.5))
        .text_color(if on {
            theme.text_primary
        } else {
            theme.text_secondary
        })
        .when(on, |el| el.font_weight(FontWeight::SEMIBOLD))
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_click(cx.listener(move |this, _ev, window, cx| {
            cx.stop_propagation();
            this.apply_find_option(option, !on, window, cx);
        }))
        .child(label);
    // E4: delayed hover hint mirrors the option label.
    accessibility::with_tooltip(row, SharedString::from(label), theme)
}

/// Modal footer button: the shared 30 px Ink & Paper form button (primary
/// accent fill for Search, neutral secondary otherwise), keeping the localized
/// aria label and tooltip. Disabled buttons keep the disabled tier, show a
/// not-allowed cursor and have no click handler (so no Host call can fire).
#[allow(clippy::too_many_arguments)]
fn find_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let text = SharedString::from(i18n::t(label));
    let button = settings_style::form_button(
        SharedString::from(id),
        text.clone(),
        text.clone(),
        if primary {
            settings_style::FormButtonTone::Primary
        } else {
            settings_style::FormButtonTone::Secondary
        },
        focused,
        enabled,
        theme,
        cx,
        on_click,
    );
    accessibility::with_tooltip(button, text, theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn across_row(tab_id: &str, title: &str, snippet: &str, match_count: i32) -> FindAcrossRow {
        FindAcrossRow {
            tab_id: tab_id.to_owned(),
            title: title.to_owned(),
            snippet: snippet.to_owned(),
            match_count,
        }
    }

    fn view_with_query(query: &str) -> FindView {
        FindView {
            query_text: query.to_owned(),
            ..FindView::default()
        }
    }

    fn projection_with_find() -> ShellProjection {
        let mut projection = ShellProjection::default();
        projection.terminal_search_query_text = "error".to_owned();
        projection.terminal_search_case_sensitive = true;
        projection.terminal_search_whole_word = true;
        projection.terminal_search_regex = true;
        projection.terminal_search_error_text = String::new();
        projection.terminal_search_kind_text = "found".to_owned();
        projection.terminal_search_match_count = 3;
        projection.terminal_search_current_index = 2;
        projection.terminal_search_across = true;
        projection.terminal_find_across_rows = vec![
            TerminalFindAcrossRow {
                tab_id: "tab-1".to_owned(),
                title: "web-01".to_owned(),
                snippet: "…error: connection refused…".to_owned(),
                match_count: 2,
            },
            TerminalFindAcrossRow {
                tab_id: "tab-2".to_owned(),
                title: "web-02".to_owned(),
                snippet: "error".to_owned(),
                match_count: 1,
            },
        ];
        projection.terminal_find_across_selected_index = 1;
        projection
    }

    // ---- from_projection -------------------------------------------------

    #[test]
    fn from_projection_default_is_empty() {
        let view = FindView::from_projection(&ShellProjection::default());
        assert_eq!(view, FindView::default());
        assert!(!view.has_query());
        assert!(!view.across_visible());
        assert_eq!(view.selected_across_index(), None);
        assert!(!find_can_navigate(&view));
        assert_eq!(
            find_summary_text(&view),
            "Type a search term and press Enter."
        );
    }

    #[test]
    fn from_projection_maps_every_find_field() {
        let projection = projection_with_find();
        let view = FindView::from_projection(&projection);
        assert_eq!(view.query_text, "error");
        assert!(view.case_sensitive);
        assert!(view.whole_word);
        assert!(view.regex);
        assert_eq!(view.error_text, "");
        assert_eq!(view.kind_text, "found");
        assert_eq!(view.match_count, 3);
        assert_eq!(view.current_index, 2);
        assert!(view.across);
        assert_eq!(view.across_selected_index, 1);
        assert_eq!(
            view.across_rows,
            vec![
                across_row("tab-1", "web-01", "…error: connection refused…", 2),
                across_row("tab-2", "web-02", "error", 1),
            ]
        );
        assert!(view.has_query());
        assert!(view.across_visible());
    }

    #[test]
    fn from_projection_maps_error_state() {
        let mut projection = ShellProjection::default();
        projection.terminal_search_query_text = "[".to_owned();
        projection.terminal_search_regex = true;
        projection.terminal_search_error_text =
            "Invalid regex: unclosed character class".to_owned();
        projection.terminal_search_kind_text = "invalid".to_owned();
        projection.terminal_search_match_count = 0;
        projection.terminal_search_current_index = 0;
        let view = FindView::from_projection(&projection);
        assert_eq!(view.error_text, "Invalid regex: unclosed character class");
        assert_eq!(view.kind_text, "invalid");
        assert!(!find_can_navigate(&view));
        assert_eq!(find_summary_text(&view), "");
    }

    #[test]
    fn selected_across_row_requires_valid_zero_based_index() {
        let mut view = FindView {
            query_text: "error".to_owned(),
            across: true,
            across_rows: vec![
                across_row("tab-1", "web-01", "snippet-1", 2),
                across_row("tab-2", "web-02", "snippet-2", 1),
            ],
            ..FindView::default()
        };
        view.across_selected_index = 1;
        assert_eq!(view.selected_across_index(), Some(1));
        assert_eq!(
            view.selected_across_index()
                .and_then(|index| view.across_rows.get(index))
                .map(|row| row.title.as_str()),
            Some("web-02")
        );

        view.across_selected_index = -1;
        assert_eq!(view.selected_across_index(), None);

        view.across_selected_index = 2;
        assert_eq!(
            view.selected_across_index(),
            None,
            "out of range is ignored"
        );

        view.across_selected_index = 0;
        view.across = false;
        assert_eq!(view.selected_across_index(), None, "not in across mode");

        view.across = true;
        view.across_rows.clear();
        assert_eq!(view.selected_across_index(), None, "empty list");
    }

    // ---- summary / enabled state -----------------------------------------

    #[test]
    fn summary_reports_matches_and_one_based_current_index() {
        let view = FindView {
            query_text: "error".to_owned(),
            match_count: 3,
            current_index: 2,
            kind_text: "found".to_owned(),
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&view), "3 matches · 2/3");
        assert!(find_can_navigate(&view));

        let single = FindView {
            query_text: "error".to_owned(),
            match_count: 1,
            current_index: 1,
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&single), "1 match · 1/1");
        assert!(find_can_navigate(&single));
    }

    #[test]
    fn summary_clamps_current_index_into_range() {
        let zero = FindView {
            query_text: "error".to_owned(),
            match_count: 3,
            current_index: 0,
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&zero), "3 matches · 1/3");
        let high = FindView {
            current_index: 99,
            ..zero.clone()
        };
        assert_eq!(find_summary_text(&high), "3 matches · 3/3");
    }

    #[test]
    fn summary_prompts_for_empty_or_whitespace_query() {
        assert_eq!(
            find_summary_text(&view_with_query("")),
            "Type a search term and press Enter."
        );
        assert_eq!(
            find_summary_text(&view_with_query("   ")),
            "Type a search term and press Enter."
        );
        let across = FindView {
            query_text: "  ".to_owned(),
            across: true,
            ..FindView::default()
        };
        assert_eq!(
            find_summary_text(&across),
            "Enter text to search across all open tabs."
        );
        assert!(!find_can_navigate(&across));
    }

    #[test]
    fn summary_reports_no_matches_in_both_modes() {
        let terminal = FindView {
            query_text: "needle".to_owned(),
            kind_text: "empty".to_owned(),
            match_count: 0,
            current_index: 0,
            ..FindView::default()
        };
        assert_eq!(
            find_summary_text(&terminal),
            "No matches in the visible terminal."
        );
        assert!(!find_can_navigate(&terminal));

        let across = FindView {
            query_text: "needle".to_owned(),
            across: true,
            kind_text: "empty".to_owned(),
            match_count: 0,
            current_index: 0,
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&across), "No matches in any open tab.");
        assert!(!find_can_navigate(&across));
    }

    #[test]
    fn summary_reports_across_rows_and_current_selection() {
        let view = FindView {
            query_text: "error".to_owned(),
            across: true,
            match_count: 3,
            current_index: 2,
            across_rows: vec![
                across_row("tab-1", "web-01", "s1", 2),
                across_row("tab-2", "web-02", "s2", 1),
                across_row("tab-3", "web-03", "s3", 4),
            ],
            across_selected_index: 1,
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&view), "3 tabs with matches · 2/3");
        assert!(find_can_navigate(&view));

        let single = FindView {
            match_count: 1,
            current_index: 1,
            across_rows: vec![across_row("tab-1", "web-01", "s1", 2)],
            across_selected_index: 0,
            ..view
        };
        assert_eq!(find_summary_text(&single), "1 tab with matches · 1/1");
    }

    #[test]
    fn display_summary_and_count_labels_localize_for_both_languages() {
        use crate::view::language::Language;

        let terminal = FindView {
            query_text: "error".to_owned(),
            kind_text: "found".to_owned(),
            match_count: 3,
            current_index: 2,
            ..FindView::default()
        };
        let single = FindView {
            match_count: 1,
            current_index: 1,
            ..terminal.clone()
        };
        let across = FindView {
            across: true,
            match_count: 3,
            current_index: 2,
            ..terminal.clone()
        };
        let one_tab = FindView {
            across: true,
            match_count: 1,
            current_index: 1,
            ..terminal.clone()
        };
        let empty = FindView {
            kind_text: "empty".to_owned(),
            match_count: 0,
            current_index: 0,
            ..terminal.clone()
        };

        // zh-CN primary wording is unchanged.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(find_summary_display_text(&terminal), "3 个匹配 · 2/3");
        assert_eq!(find_summary_display_text(&single), "1 个匹配 · 1/1");
        assert_eq!(find_summary_display_text(&across), "3 个标签页有匹配 · 2/3");
        assert_eq!(
            find_summary_display_text(&one_tab),
            "1 个标签页有匹配 · 1/1"
        );
        assert_eq!(
            find_summary_display_text(&empty),
            i18n::t("No matches in the visible terminal.")
        );
        assert_eq!(
            find_summary_display_text(&FindView::default()),
            i18n::t("Type a search term and press Enter.")
        );
        assert_eq!(find_count_text("{0} match", &["1"]), "1 个匹配");
        assert_eq!(find_count_text("{0} matches", &["2"]), "2 个匹配");
        assert_eq!(
            find_count_text("{0} — {1} matches", &["web-01", "2"]),
            "web-01 — 2 个匹配"
        );
        assert_eq!(
            find_count_text("{0} — {1} match", &["web-01", "1"]),
            "web-01 — 1 个匹配"
        );
        assert_eq!(
            find_count_text("{0} tab with matches", &["1"]),
            "1 个标签页有匹配"
        );
        assert_eq!(
            find_count_text("{0} tabs with matches", &["3"]),
            "3 个标签页有匹配"
        );

        // en-US: natural English singular/plural and prompts.
        i18n::set_active_language(Language::EnUs);
        assert_eq!(find_summary_display_text(&terminal), "3 matches · 2/3");
        assert_eq!(find_summary_display_text(&single), "1 match · 1/1");
        assert_eq!(
            find_summary_display_text(&across),
            "3 tabs with matches · 2/3"
        );
        assert_eq!(
            find_summary_display_text(&one_tab),
            "1 tab with matches · 1/1"
        );
        assert_eq!(
            find_summary_display_text(&empty),
            "No matches in the visible terminal."
        );
        assert_eq!(
            find_summary_display_text(&FindView::default()),
            "Type a search term and press Enter."
        );
        assert_eq!(find_count_text("{0} match", &["1"]), "1 match");
        assert_eq!(find_count_text("{0} matches", &["2"]), "2 matches");
        assert_eq!(
            find_count_text("{0} — {1} matches", &["web-01", "2"]),
            "web-01 — 2 matches"
        );
        assert_eq!(
            find_count_text("{0} — {1} match", &["web-01", "1"]),
            "web-01 — 1 match"
        );
        assert_eq!(
            find_count_text("{0} tab with matches", &["1"]),
            "1 tab with matches"
        );
        assert_eq!(
            find_count_text("{0} tabs with matches", &["3"]),
            "3 tabs with matches"
        );
        // Error still hides the summary in both modes.
        let errored = FindView {
            error_text: "Invalid regex".to_owned(),
            ..terminal.clone()
        };
        assert_eq!(find_summary_display_text(&errored), "");

        // Back to the primary language for any later assertion on this thread.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(find_summary_display_text(&terminal), "3 个匹配 · 2/3");
    }

    #[test]
    fn error_hides_summary_and_disables_navigation() {
        let view = FindView {
            query_text: "[".to_owned(),
            regex: true,
            error_text: "Invalid regex: unclosed character class".to_owned(),
            kind_text: "invalid".to_owned(),
            // Even a stale non-zero count must not make navigation possible
            // while the Host reports an error.
            match_count: 3,
            current_index: 1,
            ..FindView::default()
        };
        assert_eq!(find_summary_text(&view), "");
        assert!(!find_can_navigate(&view));
    }

    #[test]
    fn navigation_requires_a_non_empty_query() {
        let view = FindView {
            query_text: "  ".to_owned(),
            match_count: 2,
            current_index: 1,
            ..FindView::default()
        };
        assert!(!find_can_navigate(&view));
    }

    // ---- Host action mapping ---------------------------------------------

    #[test]
    fn search_action_commits_the_complete_query_as_a_string() {
        let action = find_search_action("ERROR 42");
        assert_eq!(
            action,
            ShellAction::HostUiCall {
                method: "find_in_active_terminal",
                args: vec![HostArg::Str("ERROR 42".to_owned())],
            }
        );
        // Empty query is still sent: Host semantics = clear matches.
        assert_eq!(
            find_search_action(""),
            ShellAction::HostUiCall {
                method: "find_in_active_terminal",
                args: vec![HostArg::Str(String::new())],
            }
        );
    }

    #[test]
    fn next_and_previous_actions_are_argument_free_host_calls() {
        assert_eq!(
            find_next_action(),
            ShellAction::HostUiCall {
                method: "select_next_terminal_match",
                args: vec![],
            }
        );
        assert_eq!(
            find_previous_action(),
            ShellAction::HostUiCall {
                method: "select_previous_terminal_match",
                args: vec![],
            }
        );
    }

    #[test]
    fn across_row_activation_sends_an_integer_index() {
        assert_eq!(
            find_activate_across_action(2),
            ShellAction::HostUiCall {
                method: "activate_terminal_find_across_match",
                args: vec![HostArg::Int(2)],
            }
        );
        assert_eq!(
            find_activate_across_action(0),
            ShellAction::HostUiCall {
                method: "activate_terminal_find_across_match",
                args: vec![HostArg::Int(0)],
            }
        );
    }

    #[test]
    fn each_option_maps_to_its_host_toggle_with_a_bool_argument() {
        let cases = [
            (
                FindOption::CaseSensitive,
                "set_terminal_search_case_sensitive",
            ),
            (FindOption::WholeWord, "set_terminal_search_whole_word"),
            (FindOption::Regex, "set_terminal_search_regex"),
            (FindOption::Across, "set_terminal_search_across"),
        ];
        for (option, method) in cases {
            assert_eq!(
                option.action(true),
                ShellAction::HostUiCall {
                    method,
                    args: vec![HostArg::Bool(true)],
                }
            );
            assert_eq!(
                option.action(false),
                ShellAction::HostUiCall {
                    method,
                    args: vec![HostArg::Bool(false)],
                }
            );
        }
    }

    #[test]
    fn option_labels_ids_and_state_readers_match_the_host_flags() {
        assert_eq!(
            FindOption::ALL.map(FindOption::label),
            [
                "Case sensitive",
                "Whole word",
                "Regular expression",
                "Search all tabs"
            ]
        );
        assert_eq!(
            FindOption::ALL.map(FindOption::element_id),
            [
                "find-option-case-sensitive",
                "find-option-whole-word",
                "find-option-regex",
                "find-option-across"
            ]
        );
        let view = FindView {
            case_sensitive: true,
            whole_word: false,
            regex: true,
            across: false,
            ..FindView::default()
        };
        assert!(FindOption::CaseSensitive.is_on(&view));
        assert!(!FindOption::WholeWord.is_on(&view));
        assert!(FindOption::Regex.is_on(&view));
        assert!(!FindOption::Across.is_on(&view));

        let other = FindView {
            case_sensitive: false,
            whole_word: true,
            regex: false,
            across: true,
            ..FindView::default()
        };
        assert!(!FindOption::CaseSensitive.is_on(&other));
        assert!(FindOption::WholeWord.is_on(&other));
        assert!(!FindOption::Regex.is_on(&other));
        assert!(FindOption::Across.is_on(&other));
    }

    #[test]
    fn option_toggle_is_one_call_when_local_query_matches_the_host() {
        assert_eq!(
            find_option_actions(FindOption::Regex, true, "error", "error"),
            vec![find_regex_action(true)]
        );
        assert_eq!(
            find_option_actions(FindOption::Across, false, "", ""),
            vec![find_across_action(false)]
        );
    }

    #[test]
    fn option_toggle_commits_unsubmitted_local_text_first() {
        assert_eq!(
            find_option_actions(FindOption::CaseSensitive, true, "new text", "old"),
            vec![
                find_search_action("new text"),
                find_case_sensitive_action(true),
            ]
        );
        // Clearing the buffer locally and toggling also commits the clear so
        // the Host does not refresh the old query.
        assert_eq!(
            find_option_actions(FindOption::WholeWord, true, "", "old"),
            vec![find_search_action(""), find_whole_word_action(true)]
        );
    }

    // ---- query buffer helpers --------------------------------------------

    #[test]
    fn append_keeps_printable_unicode_and_drops_control_characters() {
        let mut query = String::new();
        assert!(find_append_text(&mut query, "Err 错误 42"));
        assert_eq!(query, "Err 错误 42");
        assert!(find_append_text(&mut query, " a\tb\r\nc "));
        assert_eq!(query, "Err 错误 42 abc ");
        assert!(!find_append_text(&mut query, "\r\n\t"));
        assert_eq!(query, "Err 错误 42 abc ");
    }

    #[test]
    fn backspace_pops_one_unicode_scalar_at_a_time() {
        let mut query = "aé错😀".to_owned();
        assert!(find_backspace(&mut query));
        assert_eq!(query, "aé错");
        assert!(find_backspace(&mut query));
        assert_eq!(query, "aé");
        assert!(find_backspace(&mut query));
        assert_eq!(query, "a");
        assert!(find_backspace(&mut query));
        assert_eq!(query, "");
        assert!(!find_backspace(&mut query));
    }

    // ---- FindDialogState: open / seed / close ----------------------------

    #[test]
    fn default_state_is_closed_and_empty() {
        let state = FindDialogState::default();
        assert!(!state.open);
        assert_eq!(state.query, "");
        assert!(!state.is_pending());
        assert_eq!(state.pending_query(), None);
        assert_eq!(state.last_host_query(), None);
    }

    #[test]
    fn open_seeded_copies_the_host_query_and_clears_stale_pending() {
        let mut state = FindDialogState::default();
        state.begin_submit("stale");
        let view = view_with_query("seeded");
        state.open_seeded(&view);
        assert!(state.open);
        assert_eq!(state.query, "seeded");
        assert!(!state.is_pending());
        assert_eq!(state.last_host_query(), Some("seeded"));
    }

    #[test]
    fn close_is_local_and_clears_pending_but_keeps_the_buffer() {
        let mut state = FindDialogState::default();
        state.open_seeded(&view_with_query("old"));
        state.query.push_str("-typed");
        state.begin_submit("old-typed");
        state.close();
        assert!(!state.open);
        assert_eq!(state.query, "old-typed");
        assert!(!state.is_pending());
    }

    // ---- FindDialogState::sync: pending-aware echo handling --------------

    #[test]
    fn sync_ignores_a_stale_echo_while_a_commit_is_pending() {
        let mut state = FindDialogState::default();
        let mut host = view_with_query("old");
        state.open_seeded(&host);
        // The user types a new query and presses Enter before the old echo
        // (still "old") has arrived.
        state.query = "older".to_owned();
        state.begin_submit("older");
        state.sync(&host);
        assert_eq!(state.query, "older", "stale echo must not roll back typing");
        assert!(state.is_pending());
        assert_eq!(state.last_host_query(), Some("old"));

        // The matching echo settles the commit and leaves the buffer alone.
        host.query_text = "older".to_owned();
        state.sync(&host);
        assert_eq!(state.query, "older");
        assert!(!state.is_pending());
        assert_eq!(state.last_host_query(), Some("older"));
    }

    #[test]
    fn sync_adopts_host_initiated_changes_when_nothing_is_pending() {
        let mut state = FindDialogState::default();
        state.open_seeded(&view_with_query("foo"));
        // Host clears the search (e.g. active tab changed).
        state.sync(&view_with_query(""));
        assert_eq!(state.query, "");
        assert_eq!(state.last_host_query(), Some(""));
        // A later Host-seeded query is adopted too.
        state.sync(&view_with_query("bar"));
        assert_eq!(state.query, "bar");
        // Repeating the same Host value is a no-op and never touches local
        // typing.
        state.query = "bar-typed".to_owned();
        state.sync(&view_with_query("bar"));
        assert_eq!(state.query, "bar-typed");
    }

    #[test]
    fn sync_while_closed_only_tracks_the_host_query() {
        let mut state = FindDialogState::default();
        state.open_seeded(&view_with_query("foo"));
        state.query = "foo-typed".to_owned();
        state.close();
        state.sync(&view_with_query("bar"));
        assert!(!state.open);
        assert_eq!(state.query, "foo-typed", "closed dialog keeps its buffer");
        assert!(!state.is_pending());
        assert_eq!(state.last_host_query(), Some("bar"));

        // Re-opening seeds from the current Host value.
        state.open_seeded(&view_with_query("bar"));
        assert!(state.open);
        assert_eq!(state.query, "bar");
    }

    #[test]
    fn typing_after_enter_survives_the_matching_echo() {
        let mut state = FindDialogState::default();
        let mut host = view_with_query("");
        state.open_seeded(&host);
        state.query = "err".to_owned();
        state.begin_submit("err");
        // User keeps typing while the commit is in flight.
        state.query.push_str("or");
        assert_eq!(state.query, "error");
        host.query_text = "err".to_owned();
        state.sync(&host);
        assert_eq!(
            state.query, "error",
            "echo settles but does not truncate typing"
        );
        assert!(!state.is_pending());
        assert_eq!(state.last_host_query(), Some("err"));
    }

    #[test]
    fn a_second_commit_supersedes_the_first_pending_query() {
        let mut state = FindDialogState::default();
        let mut host = view_with_query("");
        state.open_seeded(&host);
        state.query = "foo".to_owned();
        state.begin_submit("foo");
        state.query = "foobar".to_owned();
        state.begin_submit("foobar");
        // Echo of the first commit is stale.
        host.query_text = "foo".to_owned();
        state.sync(&host);
        assert_eq!(state.query, "foobar");
        assert!(state.is_pending());
        // Echo of the second commit settles it.
        host.query_text = "foobar".to_owned();
        state.sync(&host);
        assert_eq!(state.query, "foobar");
        assert!(!state.is_pending());
    }

    #[test]
    fn host_clear_after_a_settled_commit_is_adopted() {
        let mut state = FindDialogState::default();
        let mut host = view_with_query("foo");
        state.open_seeded(&host);
        state.begin_submit("foo");
        state.sync(&host);
        assert!(!state.is_pending());
        host.query_text.clear();
        state.sync(&host);
        assert_eq!(state.query, "");
    }

    #[test]
    fn reopen_after_close_reseeds_from_host_and_clears_pending() {
        let mut state = FindDialogState::default();
        let mut host = view_with_query("first");
        state.open_seeded(&host);
        state.query = "first-edit".to_owned();
        state.begin_submit("first-edit");
        state.close();
        // A late echo of the old commit arrives while closed.
        host.query_text = "first-edit".to_owned();
        state.sync(&host);
        assert!(!state.open);
        assert!(!state.is_pending());
        assert_eq!(state.last_host_query(), Some("first-edit"));

        state.open_seeded(&host);
        assert!(state.open);
        assert_eq!(state.query, "first-edit");
        assert!(!state.is_pending());
    }

    #[test]
    fn sync_never_touches_the_query_while_a_commit_is_pending() {
        let mut state = FindDialogState::default();
        state.open_seeded(&view_with_query("old"));
        state.query = "brand-new".to_owned();
        state.begin_submit("brand-new");
        for host_query in ["old", "older", "", "something-else"] {
            state.sync(&view_with_query(host_query));
            assert_eq!(state.query, "brand-new");
            assert!(state.is_pending());
        }
        state.sync(&view_with_query("brand-new"));
        assert!(!state.is_pending());
        assert_eq!(state.query, "brand-new");
    }

    #[test]
    fn caret_model_inserts_at_caret_replaces_selection_and_selects_all() {
        let mut query = "hello world".to_owned();
        let mut caret = Caret::end_of(&query);
        assert!(text_edit::move_caret(
            &query,
            &mut caret,
            Motion::Home,
            false
        ));
        for _ in 0..6 {
            text_edit::move_caret(&query, &mut caret, Motion::Right, false);
        }
        assert_eq!(caret, Caret::at(6));
        // Typing in the middle ("hello " + "big " + "world").
        assert!(find_insert(&mut query, &mut caret, "big "));
        assert_eq!(query, "hello big world");
        assert_eq!(caret, Caret::at(10));
        // Ctrl+Shift+Left selects "big"; a multi-char IME commit replaces it.
        text_edit::move_caret(&query, &mut caret, Motion::WordLeft, true);
        assert_eq!(caret.selection(&query), Some("big "));
        assert!(find_insert(&mut query, &mut caret, "美丽 "));
        assert_eq!(query, "hello 美丽 world");
        assert_eq!(caret, Caret::at(9));
        // Ctrl+A + Ctrl+X (cut) then paste round-trips.
        assert!(text_edit::select_all(&query, &mut caret));
        let cut = text_edit::cut(&mut query, &mut caret).expect("cut selection");
        assert_eq!(cut, "hello 美丽 world");
        assert_eq!(query, "");
        assert!(find_insert(&mut query, &mut caret, &cut));
        assert_eq!(query, "hello 美丽 world");
        assert_eq!(caret, Caret::at(14));
        // Control characters / newlines are still filtered at the caret.
        assert!(!find_insert(&mut query, &mut caret, "\r\n\t"));
        assert_eq!(query, "hello 美丽 world");
    }

    #[test]
    fn caret_model_backspace_delete_home_end_and_shift_selection() {
        let mut query = "abcde".to_owned();
        let mut caret = Caret::at(2);
        assert!(find_backspace_at(&mut query, &mut caret));
        assert_eq!(query, "acde");
        assert_eq!(caret, Caret::at(1));
        assert!(find_delete(&mut query, &mut caret));
        assert_eq!(query, "ade");
        assert_eq!(caret, Caret::at(1));
        // Shift+End selects "de"; Delete removes the selection.
        assert!(text_edit::move_caret(&query, &mut caret, Motion::End, true));
        assert_eq!(caret.selection(&query), Some("de"));
        assert!(find_delete(&mut query, &mut caret));
        assert_eq!(query, "a");
        assert_eq!(caret, Caret::at(1));
        // End then Backspace removes the last scalar; Home then Backspace no-ops.
        text_edit::move_caret(&query, &mut caret, Motion::End, false);
        assert!(find_backspace_at(&mut query, &mut caret));
        assert_eq!(query, "");
        assert!(!find_backspace_at(&mut query, &mut caret));
        assert!(!find_delete(&mut query, &mut caret));
    }

    #[test]
    fn seeded_host_query_puts_the_caret_at_the_end_and_sync_adoption_clamps_it() {
        let mut state = FindDialogState::default();
        state.open_seeded(&view_with_query("seeded"));
        assert_eq!(state.query_caret, Caret::at(6));
        // Editing at the caret then a stale echo keeps caret + buffer intact.
        text_edit::move_caret(&state.query, &mut state.query_caret, Motion::Home, false);
        assert!(find_insert(&mut state.query, &mut state.query_caret, "x"));
        assert_eq!(state.query, "xseeded");
        assert_eq!(state.query_caret, Caret::at(1));
        // A Host-initiated query change is adopted with the caret at the end.
        state.sync(&view_with_query("host-new"));
        assert_eq!(state.query, "host-new");
        assert_eq!(state.query_caret, Caret::at(8));
    }

    #[test]
    fn focus_order_is_visual_and_wraps_in_both_directions() {
        let mut focus = FindFocus::Query;
        let mut seen = vec![focus];
        for _ in 0..FIND_FOCUS_ORDER.len() - 1 {
            focus = find_focus_step(focus, true, true);
            seen.push(focus);
        }
        assert_eq!(seen, FIND_FOCUS_ORDER.to_vec());
        assert_eq!(find_focus_step(focus, true, true), FindFocus::Query);
        assert_eq!(
            find_focus_step(FindFocus::Query, false, true),
            FindFocus::Search
        );
        assert_eq!(
            find_focus_step(FindFocus::Search, false, true),
            FindFocus::Next
        );
    }

    #[test]
    fn focus_skips_disabled_previous_and_next_forward_and_backward() {
        // Forward: Across -> Close -> Search (Previous/Next skipped).
        assert_eq!(
            find_focus_step(FindFocus::Option(FindOption::Across), true, false),
            FindFocus::Close
        );
        assert_eq!(
            find_focus_step(FindFocus::Close, true, false),
            FindFocus::Search
        );
        // Backward: Search -> Close -> Across.
        assert_eq!(
            find_focus_step(FindFocus::Search, false, false),
            FindFocus::Close
        );
        assert_eq!(
            find_focus_step(FindFocus::Close, false, false),
            FindFocus::Option(FindOption::Across)
        );
        // Stale focus on a now-disabled stop keeps moving from its position.
        assert_eq!(
            find_focus_step(FindFocus::Next, true, false),
            FindFocus::Search
        );
        assert_eq!(
            find_focus_step(FindFocus::Previous, false, false),
            FindFocus::Close
        );
        assert_eq!(
            find_focus_step(FindFocus::Previous, true, false),
            FindFocus::Search
        );
    }

    #[test]
    fn open_and_close_reset_focus_to_query() {
        let mut state = FindDialogState::default();
        assert_eq!(state.focus, FindFocus::Query);
        state.open_seeded(&view_with_query("x"));
        state.focus = FindFocus::Search;
        state.close();
        assert_eq!(state.focus, FindFocus::Query);
        state.focus = FindFocus::Close;
        state.open_seeded(&view_with_query("x"));
        assert_eq!(state.focus, FindFocus::Query);
    }
}

//! Pure, GPUI-independent terminal input adapter for the GPUI spike.
//!
//! This module is the contract between GPUI events and the Host UI-call
//! vocabulary used by the existing Slint Shell. It intentionally contains no
//! GPUI, Slint, window or socket types, so every branch can be unit-tested with
//! `rustc --test`.
//!
//! # What the existing product does (source of truth)
//!
//! * `crates/yshell-app/src/remote_shell.rs` (`window.on_terminal_key`) and
//!   `crates/yshell-app/src/bootstrap.rs` (`handle_terminal_key`) are the two
//!   Shell-side key routers. Both keep clipboard shortcuts in the Shell and
//!   forward every other key to the Host, which VT-encodes it with
//!   `yshell_terminal::keys` against the live `KeyMode` (DECCKM application
//!   cursor). The adapter therefore emits *key descriptions*, not bytes.
//! * `crates/yshell-terminal/src/keys.rs` is the only key encoder. Its input
//!   alphabet is a Slint private-use key code (`\u{F700}` = Up, ...). We map
//!   GPUI's named keys onto those same codes so one Host encoder serves both
//!   UIs.
//! * Clipboard shortcuts (identical in both routers): `Ctrl+Shift+C` always
//!   copies; `Ctrl+C` copies only when a terminal selection is active and is
//!   otherwise forwarded as ^C; `Ctrl+V` (also with Shift) and `Shift+Insert`
//!   paste. `Ctrl+Shift+V` pastes in both existing routers.
//! * Scrollback shortcuts exist only in the local bootstrap router, not in
//!   `remote_shell.rs`: `Shift+PageUp/PageDown` scroll one viewport page,
//!   `Shift+Home` scrolls to the top, `Shift+End` jumps to the bottom. The
//!   remote router forwards those chords as modified CSI keys. Both behaviours
//!   are reachable via [`TerminalInputAction`] and the choice is the caller's
//!   (`TerminalInputState::scrollback_shortcuts`).
//! * Remote wheel: GPUI turns a wheel event into whole terminal lines and
//!   calls `scroll_active_terminal_fast` once per event with the full batch
//!   (`WheelScroll::take_lines`, see item 4). Positive is wheel up / into
//!   scrollback. There is no 16 ms smoothing queue between the event and the
//!   Host call.
//! * Local window shortcuts (F5/F11/Ctrl+N/Ctrl+O/...) are dispatched by the
//!   Slint window BEFORE the terminal; `remote_shell.rs` has no equivalent
//!   global shortcut table yet. Those are application actions, not terminal
//!   input, and are deliberately out of this adapter (report to lead).
//!
//! # Deliberate product decisions / open points (do not treat as verified)
//!
//! 1. **IME / preedit.** The Slint Shell has no IME preedit rendering or
//!    handling at all: only committed text ever reaches the PTY. [`ImeState`],
//!    [`map_ime`] and the [`ImeCommitAdapter`] / [`map_input_handler`] layer
//!    below mirror that: composition updates never produce bytes; only the
//!    committed text goes out through [`TerminalInputAction::SendText`]
//!    (`send_active_terminal_input`, raw UTF-8). Whether GPUI should draw
//!    inline preedit, where, and how a cancelled composition is reported are
//!    open product/UI questions; nothing here renders preedit. **Commit-only
//!    wiring is now in `view/shell.rs` + `main.rs`** (task-13): `ShellView`
//!    implements `EntityInputHandler`, registers `window.handle_input` from
//!    its workspace canvas paint, and forwards only committed text through
//!    `send_active_terminal_input`; `claims_keydown` keeps plain keydown
//!    typing from being typed a second time via `WM_CHAR`. See
//!    "EntityInputHandler wiring" below for the exact contract. Real
//!    Microsoft Pinyin / Japanese IME input, candidate-window placement and
//!    real cancel/unmark behaviour have not been exercised end to end;
//!    everything not read from GPUI's source is marked unverified there.
//! 2. **AltGr and dead keys.** Windows GPUI (`process_key` in
//!    `gpui_platform_windows`) reports AltGr as `ctrl+alt` plus
//!    `prefer_character_input = true` and the actual character in `key_char`.
//!    Encoding that as Ctrl+Alt would emit a control byte, so this adapter
//!    forwards such keys as plain text (no modifiers). This is consistent with
//!    Windows text input, but the Slint Shell never distinguishes AltGr
//!    explicitly (Slint reports it as Ctrl+Alt), so this is an improvement to
//!    confirm rather than a copied behaviour. AltGr is resolved before the
//!    clipboard chords: AltGr+C is `ctrl+alt` + key `"c"` +
//!    `key_char = "ć"`; letting the Ctrl+C branch see it would copy / send
//!    `^C` instead of typing the character. **Dead keys** are also marked
//!    `prefer_character_input`, but Windows `ToUnicode` returns a negative
//!    count and still leaves the dead accent in the output buffer, so GPUI
//!    reports `key_char = Some("'")` / `Some("^")` / `Some("`")` for them.
//!    They are therefore swallowed because of the `prefer_character_input`
//!    flag, never because `key_char` is missing; typing `key_char` would emit
//!    a stray accent. The composed result arrives on the *next* keydown's
//!    `key_char` (`"â"`, `prefer_character_input = false`; see
//!    [`map_key`]) and is forwarded as text. No preedit is invented here.
//! 3. **Meta/Win.** `encode_key` ignores `meta`. It is passed through for
//!    completeness; the existing global shortcut table ignores Alt/Meta.
//! 4. **Wheel delta units.** GPUI's Windows backend delivers a mouse notch as
//!    `ScrollDelta::Lines(y)` where `y` is already `wheel_scroll_lines`
//!    (Windows default 3), so `y` is used as the line delta directly and is
//!    never multiplied by 3 again (that would scroll 9 lines per notch).
//!    `ScrollDelta::Pixels` (precision touchpads / touch) is divided by the
//!    active terminal's logical cell height, with
//!    [`WHEEL_PIXELS_PER_LINE`] as the fallback when no height is available.
//!    [`WheelScroll::take_lines`] carries fractional rows into the next event
//!    and returns the whole lines to send immediately; there is no 16 ms
//!    smoothing queue or per-line Host round trip.
//! 5. **Shift+PageUp/PageDown/Home/End remote vs local.** See above; default
//!    state forwards them like the remote router, caller may enable local
//!    scrollback semantics.
//! 6. **Find bar.** Only when a find bar is visible does `F3` / `Shift+F3`
//!    mean next/previous and `Esc` dismiss; otherwise those keys go to the
//!    terminal. That is the Slint `terminal_focus.key-pressed` behaviour.
//!    The adapter returns [`TerminalInputAction::FindNext`] etc.; the caller
//!    owns showing/hiding the bar and invoking the Host find calls.
//! 7. **App-level shortcuts / Ctrl+Q.** This adapter is terminal-only: it maps
//!    `Ctrl+Q` to `SendKey` like any other Ctrl chord, never to Quit.
//!    `main_window.slint::dispatch-global-shortcut` consumes Ctrl+Q (and the
//!    other window shortcuts) for the local Slint Shell and the local
//!    `bootstrap.rs` router calls it before the terminal handler, while the
//!    remote `remote_shell.rs` terminal router forwards Ctrl+Q to the PTY. The
//!    GPUI main binds `ctrl-q` to Quit and returns before `map_key`, matching
//!    the local shortcut table but without Slint's quit-confirmation dialog.
//!    Which of the two is intended, and whether the confirmation is needed,
//!    is a product decision to confirm with the user; the other global
//!    shortcuts (F5/F11/Ctrl+N/O/S/F/K/B, Ctrl+Shift+S/K/O) are not wired yet.
//!    The adapter never decides this: if the caller does not intercept,
//!    `Ctrl+Q` (like any other Ctrl chord) reaches the Host as `SendKey`.
//!
//! # Caller mapping (GPUI keydown)
//!
//! ```ignore
//! let key = GpuiKey {
//!     key: &ev.keystroke.key,
//!     key_char: ev.keystroke.key_char.as_deref(),
//!     ctrl: ev.keystroke.modifiers.control,
//!     alt: ev.keystroke.modifiers.alt,
//!     shift: ev.keystroke.modifiers.shift,
//!     meta: ev.keystroke.modifiers.platform,
//!     prefer_character_input: ev.prefer_character_input,
//! };
//! let action = map_key(&state, &key);
//! if claims_keydown(&state, &key) {
//!     // Windows: skip TranslateMessage, so no WM_CHAR reaches the
//!     // EntityInputHandler for a key already handled here.
//!     cx.stop_propagation();
//! }
//! match action {
//!     TerminalInputAction::None => {}
//!     TerminalInputAction::CopySelection => worker.send(HostCommand::CopySelection),
//!     TerminalInputAction::Paste => {
//!         let text = cx.read_from_clipboard().and_then(|item| item.text());
//!         let (method, args) = paste_ui_call(text.as_deref());
//!         worker.send(HostCommand::UiCall { method: method.to_owned(), args });
//!     }
//!     action => if let Some((method, args)) = action.to_ui_call() {
//!         worker.send(HostCommand::UiCall { method: method.to_owned(), args });
//!     }
//! }
//! ```
//!
//! `CopySelection` deliberately has no Host call inside [`TerminalInputAction::to_ui_call`]:
//! the worker owns the two-step `copy_active_terminal_selection` +
//! `terminal_clipboard_text` sequence and returns the text in `HostEvent::Clipboard`.
//!
//! # EntityInputHandler wiring (implemented in ShellView + main.rs)
//!
//! The adapter in this file is pure; the GPUI trait implementation and the
//! `window.handle_input(...)` call live in `view/shell.rs` (workspace canvas
//! paint) and the keydown dedupe in `main.rs` (task-13). The facts below come from the
//! GPUI 0.3.0 sources in this workspace (`vendor/gpui/src/input.rs`,
//! `platform.rs`, `window.rs`) and from `gpui_platform_windows-0.3.0` in the
//! Cargo registry (`src/events.rs`, `src/platform.rs`, `src/keyboard.rs`).
//! Real IME input has not been exercised end to end; platform behaviour
//! inferred from that source is marked below.
//!
//! ## Windows backend event mapping
//!
//! * `WM_CHAR` -> `EntityInputHandler::replace_text_in_range(None, text)`
//!   (`handle_char_msg`). `parse_char_message` drops control characters and
//!   joins UTF-16 surrogate pairs, so Ctrl chords / CR / TAB never arrive
//!   here.
//! * `WM_IME_COMPOSITION` -> for `GCS_RESULTSTR` first
//!   `replace_text_in_range(None, result)`; for `GCS_COMPSTR`,
//!   `replace_and_mark_text_in_range(None, comp_string, caret)` — in that
//!   order when both bits are set (`handle_ime_composition_inner`). An
//!   `lparam == 0` message (Japanese IME "no composition") calls
//!   `replace_text_in_range(None, "")`.
//! * `WM_IME_STARTCOMPOSITION` -> `selected_text_range(false)` then
//!   `bounds_for_range(range)`; only when both return `Some` does GPUI move
//!   the composition/candidate window (`retrieve_caret_position` /
//!   `handle_ime_position`). `update_ime_enabled` (run from `draw_window`,
//!   i.e. on each rendered frame / `WM_PAINT`) enables the IME only while the
//!   registered handler's `accepts_text_input` returns `true`.
//! * `unmark_text` is **never called by the Windows backend**
//!   (`PlatformInputHandler::unmark_text` is `dead_code` on Windows); it is
//!   still implemented/tested because the trait requires it on other
//!   platforms.
//! * Keydown: `translate_accelerator` calls `handle_keydown_msg` first and
//!   runs `TranslateMessage` only when the GPUI input callback reported the
//!   event as *unhandled* (`DispatchEventResult::propagate == true`, i.e.
//!   nobody called `cx.stop_propagation()`). `TranslateMessage` is what
//!   turns a printable keydown into `WM_CHAR` -> `replace_text_in_range`.
//!   **Claiming a keydown with `cx.stop_propagation()` therefore suppresses
//!   its `WM_CHAR`**.
//! * Keys consumed by an active IME arrive as `WM_KEYDOWN VK_PROCESSKEY`
//!   (0xE5). GPUI maps that virtual key to no GPUI key
//!   (`MapVirtualKeyW(VK_PROCESSKEY, VK_TO_CHAR)` returns 0; probed locally),
//!   so `map_key` is not called for composing keys and the composition
//!   reaches only the `InputHandler`. (Windows IMM behaviour; not verified
//!   with a real IME here.)
//! * `prefer_character_input`: `process_key` returns `(key_char, true)` when
//!   `ToUnicode` returns a negative count (dead key; the dead accent is left
//!   in `key_char`) or when Ctrl/Alt/Win changes the produced character
//!   (AltGr). Plain and Shift keys, and Ctrl chords (control char filtered),
//!   come back with `prefer_character_input = false`.
//!
//! ## ShellView / main.rs contract
//!
//! 1. `ShellView` stores `ime: terminal_input::ImeCommitAdapter` and
//!    implements `gpui::EntityInputHandler`. Add an action sink (e.g.
//!    `Rc<dyn Fn(TerminalInputAction, &mut Window, &mut App)>`, parallel to
//!    the existing `KeyHandler`) so the trait methods can forward
//!    `SendText` to the worker.
//! 2. One predicate decides whether the terminal owns platform text input:
//!    `!quick_connect.visible && matches!(workspace_content(), Terminal{..})`
//!    — the same value `main.rs` already passes to `terminal_input_state` as
//!    `focused` (add `key_handler.is_some()` if the keydown route must exist
//!    for plain typing). `EntityInputHandler::accepts_text_input` returns
//!    it; every text callback starts with
//!    `self.ime.set_accepts_text(accepts)` (see [`ImeCommitAdapter`]).
//! 3. Register the handler from a paint callback on the terminal area. The
//!    natural site is the existing `gpui::canvas` in `ShellView::workspace`
//!    (the one that already registers `window.on_mouse_event` for pointer
//!    selection): its paint closure receives the workspace `bounds` and
//!    `cx: &mut App`, and the function already has `entity = cx.entity()`.
//!    Add `window.handle_input` there (pass the ShellView's `focus` handle in,
//!    or clone it from the entity), e.g.:
//!    ```ignore
//!    move |bounds, _size, window, cx| {
//!        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
//!        // ... existing window.on_mouse_event registrations ...
//!    }
//!    ```
//!    `Window::handle_input` registers only while `focus.is_focused(window)`;
//!    a frame that does not call it clears the platform handler. `bounds` is
//!    what `bounds_for_range` receives as `element_bounds`; pass the terminal
//!    image bounds so the IME candidate window can be placed near it.
//! 4. `replace_text_in_range(replacement_range, text, ...)`: call
//!    `self.ime.handle(ImeHandlerEvent::ReplaceText { replacement_range:
//!    replacement_range.clone(), text: text.to_owned() })`. Non-empty text
//!    yields `TerminalInputAction::SendText(text)` -> send
//!    `send_active_terminal_input` exactly like the keydown `SendText` arm.
//!    Empty text, or an event while the terminal does not accept text input,
//!    yields `None`.
//! 5. `replace_and_mark_text_in_range(range_utf16, new_text,
//!    new_selected_range, ...)`: call
//!    `self.ime.handle(ImeHandlerEvent::MarkText(new_text.to_owned()))`.
//!    Ignore the two UTF-16 ranges and the returned `None`: there is no
//!    terminal document to mark and no preedit is painted (open product
//!    question). Only `preedit()` / `is_composing()` change.
//! 6. `unmark_text(...)`: `self.ime.handle(ImeHandlerEvent::UnmarkText)`;
//!    drops a pending composition without sending it.
//! 7. `paste(item, ...)`: **override it**. The default impl calls
//!    `replace_text_in_range(None, text)`, which this adapter treats as a raw
//!    commit and would bypass Host paste semantics. If the terminal owns
//!    input: `if let Some((method, args)) =
//!    handler_paste_ui_call(item.text().as_deref()) { send ... }` — i.e. the
//!    same `paste_text_into_terminal` call Ctrl+V uses. A non-text item does
//!    nothing (no Host-buffer fallback for platform paste). Ctrl+V on
//!    Windows never reaches `paste`: it is a keydown, so `map_key` ->
//!    `TerminalInputAction::Paste` -> `cx.read_from_clipboard()` +
//!    `paste_ui_call(...)`, unchanged.
//! 8. `selected_text_range` -> `Some(UTF16Selection { range: 0..0, reversed:
//!    false })`; `bounds_for_range(_, element_bounds, ...)` -> `Some(Bounds {
//!    origin, size })` for the caret cell (terminal image origin + cursor
//!    column/row * cell size / window scale; if the view does not track the
//!    cursor, a small rect near the terminal's bottom-left is a
//!    better-than-nothing default). `text_for_range`, `marked_text_range`,
//!    `character_index_for_point` -> `None`. `accepts_text_input` as in (2);
//!    other trait methods keep their defaults.
//! 9. **Dedupe with the flat keyboard path (`main.rs`):** inside the
//!    `set_key_handler` closure (currently `main.rs::run` around the
//!    `match map_key(&input, &key)`), call `cx.stop_propagation()` when
//!    [`claims_keydown`]`(&input, &key)` is true (it covers every non-`None`
//!    action and the swallowed dead-key/AltGr starts; add `claims_keydown` to
//!    the `terminal_input` import list). On Windows that skips
//!    `TranslateMessage`, so a typed `a` is sent once from `map_key` and
//!    never also arrives as `WM_CHAR` -> `replace_text_in_range`. Do not
//!    content-dedupe in the adapter: identical adjacent commits are legal
//!    (typing `a` twice, or an IME committing a directly inserted character),
//!    so the adapter cannot distinguish a duplicate `WM_CHAR` from a real
//!    commit. If keydown claiming is not done, do not install this handler
//!    while plain keydown typing is active — printable keys would double-type.
//!    Quick Connect: keep its keys on the keydown path and make sure
//!    `accepts_text_input` is `false` while the overlay is visible (the
//!    adapter drops any stale handler event); if QC later gets IME it needs
//!    its own handler.
//! 10. **Ctrl+Q / global shortcuts** stay a product decision (item 7). They
//!     are intercepted (or not) before `map_key`; `claims_keydown` claims
//!     whatever reaches the terminal handler, so a bound global action must
//!     be dispatched before that closure runs (GPUI key bindings run before
//!     keydown listeners and stop propagation when they fire).

use std::ops::Range;

use serde_json::{json, Value};

/// Slint-compatible private-use key codes consumed by `yshell_terminal::keys`.
mod codes {
    pub const RETURN: &str = "\u{000a}";
    pub const BACKSPACE: &str = "\u{0008}";
    pub const TAB: &str = "\u{0009}";
    pub const BACKTAB: &str = "\u{0019}";
    pub const ESCAPE: &str = "\u{001b}";
    pub const DELETE: &str = "\u{007f}";
    pub const UP: &str = "\u{F700}";
    pub const DOWN: &str = "\u{F701}";
    pub const LEFT: &str = "\u{F702}";
    pub const RIGHT: &str = "\u{F703}";
    pub const F1: &str = "\u{F704}";
    pub const F2: &str = "\u{F705}";
    pub const F3: &str = "\u{F706}";
    pub const F4: &str = "\u{F707}";
    pub const F5: &str = "\u{F708}";
    pub const F6: &str = "\u{F709}";
    pub const F7: &str = "\u{F70A}";
    pub const F8: &str = "\u{F70B}";
    pub const F9: &str = "\u{F70C}";
    pub const F10: &str = "\u{F70D}";
    pub const F11: &str = "\u{F70E}";
    pub const F12: &str = "\u{F70F}";
    pub const INSERT: &str = "\u{F727}";
    pub const HOME: &str = "\u{F729}";
    pub const END: &str = "\u{F72B}";
    pub const PAGE_UP: &str = "\u{F72C}";
    pub const PAGE_DOWN: &str = "\u{F72D}";
}

/// The parts of GPUI's `KeyDownEvent` that terminal input cares about.
///
/// Build this from `ev.keystroke`: `key`, `key_char`, modifiers
/// (`modifiers.platform` is `meta`), and `ev.prefer_character_input`.
/// `key` should be the unmodified GPUI key name (`"a"`, `"up"`, `"f5"`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuiKey<'a> {
    pub key: &'a str,
    pub key_char: Option<&'a str>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub prefer_character_input: bool,
}

/// UI-side state snapshot needed to interpret a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalInputState {
    /// Terminal owns keyboard focus (a focused find field, dialog, etc. is
    /// not terminal input).
    pub focused: bool,
    /// `selection_active` in the terminal projection.
    pub has_selection: bool,
    /// Find bar is visible (F3/Shift+F3 find next/previous, Esc dismisses).
    pub find_visible: bool,
    /// Accepted for API symmetry with `KeyMode`; the Host owns the live
    /// DECCKM mode and encodes with it, so the adapter does not use this to
    /// build bytes. Kept so callers can pass projection state without
    /// branching.
    pub application_cursor: bool,
    /// Visible terminal rows; used for Shift+PageUp/PageDown scrollback
    /// pages when `scrollback_shortcuts` is on (`rows - 1`, min 1, fallback
    /// 10, exactly like the local bootstrap router).
    pub viewport_rows: u16,
    /// Enable the local bootstrap scrollback chords (Shift+PageUp/PageDown/
    /// Home/End). `false` forwards them as modified terminal keys like
    /// `remote_shell.rs`.
    pub scrollback_shortcuts: bool,
    /// Legacy clipboard chords inside the terminal adapter (Ctrl+C selection
    /// copy / Ctrl+V paste / Shift+Insert). The GPUI main window disables this
    /// because copy/paste now come from the unified keymap's Terminal-scope
    /// bindings (`docs/design/shortcuts.md`); pure adapter tests keep the
    /// historical default so the Slint-era behavior stays covered.
    pub clipboard_shortcuts: bool,
}

impl Default for TerminalInputState {
    fn default() -> Self {
        Self {
            focused: true,
            has_selection: false,
            find_visible: false,
            application_cursor: false,
            viewport_rows: 24,
            scrollback_shortcuts: false,
            clipboard_shortcuts: true,
        }
    }
}

/// A fully described terminal input intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalInputAction {
    /// Consume and do nothing.
    None,
    /// Copy active terminal selection to the OS clipboard. The GPUI worker
    /// command is `HostCommand::CopySelection`; see module docs.
    CopySelection,
    /// Read the OS clipboard and paste. Use [`paste_ui_call`] with the
    /// clipboard text (`None` when unavailable) to choose the Host call.
    Paste,
    /// Forward to `send_active_terminal_key_fast`; the Host VT-encodes.
    SendKey {
        text: String,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    },
    /// Forward text as raw UTF-8 bytes (`send_active_terminal_input`), used
    /// for committed IME text and AltGr characters. No VT encoding is applied.
    SendText(String),
    /// Scroll the terminal viewport by `lines` (positive = into scrollback /
    /// up), using `scroll_active_terminal_fast`.
    Scroll { lines: i32 },
    /// Jump to the live bottom (`scroll_active_terminal_to_bottom_fast`).
    ScrollToBottom,
    /// Select the next terminal find match.
    FindNext,
    /// Select the previous terminal find match.
    FindPrev,
    /// Close the find bar (caller hides it; no Host call).
    DismissFind,
}

impl TerminalInputAction {
    /// The Host UI call for this action, or `None` when the Shell must act
    /// locally (`None`, `CopySelection`, `Paste`, `DismissFind`).
    #[must_use]
    pub fn to_ui_call(&self) -> Option<(&'static str, Value)> {
        match self {
            TerminalInputAction::SendKey {
                text,
                ctrl,
                alt,
                shift,
                meta,
            } => Some((
                "send_active_terminal_key_fast",
                json!([text, ctrl, alt, shift, meta]),
            )),
            TerminalInputAction::SendText(text) => {
                Some(("send_active_terminal_input", json!([text])))
            }
            TerminalInputAction::Scroll { lines } => {
                Some(("scroll_active_terminal_fast", json!([lines])))
            }
            TerminalInputAction::ScrollToBottom => {
                Some(("scroll_active_terminal_to_bottom_fast", json!([])))
            }
            TerminalInputAction::FindNext => Some(("select_next_terminal_match", json!([]))),
            TerminalInputAction::FindPrev => Some(("select_previous_terminal_match", json!([]))),
            TerminalInputAction::None
            | TerminalInputAction::CopySelection
            | TerminalInputAction::Paste
            | TerminalInputAction::DismissFind => None,
        }
    }
}

/// Host UI call for the paste clipboard state.
///
/// Mirrors both Shell routers: clipboard text (including an empty string,
/// which the Host treats as a no-op) goes to `paste_text_into_terminal`;
/// unavailable clipboard (`None`) falls back to the Host-side
/// `paste_terminal_clipboard` buffer.
#[must_use]
pub fn paste_ui_call(text: Option<&str>) -> (&'static str, Value) {
    match text {
        Some(text) => ("paste_text_into_terminal", json!([text])),
        None => ("paste_terminal_clipboard", json!([])),
    }
}

/// `Ctrl+Alt+]` (the connection banner's "escape to local shell" chord):
/// control + alt, no Shift/Win, on the `]` key. Only the exact chord matches;
/// `Ctrl+]`, `Alt+]`, `Ctrl+Shift+]` / `}` and every other key stay on their
/// existing path. This is the pure chord half; the main shell only acts on it
/// in its terminal workspace with a disconnectable remote connection and no
/// modal / Quick Connect / text input / menu / dock / tool-window state.
#[must_use]
pub fn is_local_shell_escape_chord(
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
) -> bool {
    ctrl && alt && !shift && !meta && matches!(key, "]" | "bracketright")
}

/// Map a GPUI key press to a terminal intent.
///
/// Order of precedence (matches the Slint Shell):
/// 1. not focused -> `None`;
/// 2. visible find bar: F3 / Shift+F3 / Esc;
/// 3. `prefer_character_input` keys: AltGr (`ctrl+alt`) sends the produced
///    character as plain text (so AltGr+C types a character, not Ctrl+C); any
///    other `prefer_character_input` key is a dead key / compose start and is
///    swallowed — even when GPUI reports the dead accent in `key_char`. The
///    composed result arrives on the next keydown's `key_char`;
/// 4. clipboard chords: Ctrl+Shift+C (always copy), Ctrl+C with selection
///    (copy; without selection falls through to ^C), Ctrl+V (any Shift) and
///    Shift+Insert paste;
/// 5. optional local scrollback chords (Shift+PageUp/PageDown/Home/End);
/// 6. special keys -> Host key codes; printable keys with no Ctrl/Alt/Meta
///    -> typed text; other chords -> their printable produced character when
///    GPUI has one (Alt+Shift+letter), otherwise the base key description with
///    modifiers (Ctrl chords whose control `key_char` is filtered/stripped).
///
/// Key repeat (`KeyDownEvent::is_held`) is not part of the API: every call
/// represents one key-down to forward; the caller should not filter repeats
/// (Slint repeats likewise keep typing). Use [`claims_keydown`] to decide
/// whether the caller must `cx.stop_propagation()` on Windows. `default_prevented`
/// is the caller's concern.
#[must_use]
pub fn map_key(state: &TerminalInputState, key: &GpuiKey<'_>) -> TerminalInputAction {
    if !state.focused {
        return TerminalInputAction::None;
    }

    let named = key.key.to_ascii_lowercase();

    // --- Find bar (Slint terminal_focus.key-pressed, E10) -----------------
    if state.find_visible {
        match named.as_str() {
            "f3" => {
                return if key.shift {
                    TerminalInputAction::FindPrev
                } else {
                    TerminalInputAction::FindNext
                };
            }
            "escape" | "esc" => return TerminalInputAction::DismissFind,
            _ => {}
        }
    }

    // --- Platform character input: AltGr / dead keys ------------------------
    // Must run BEFORE the clipboard chords. On a Windows AltGr layout
    // AltGr+C arrives as ctrl=true, alt=true, key="c", key_char="ć",
    // prefer_character_input=true; the Ctrl+C branch would otherwise copy or
    // send ^C instead of typing the character. AltGr+V with no produced
    // character (or a dead AltGr key) must not fall through to Paste either.
    //
    // A plain dead key is ALSO marked `prefer_character_input=true`, but
    // Windows `ToUnicode` leaves the dead accent in its output buffer while
    // returning a negative count, so GPUI's `process_key` reports e.g.
    // `key_char = Some("'")` or `Some("^")` for it. Forwarding that
    // `key_char` (or falling back to the base key) would type a stray accent
    // and break the composition. Swallow every non-AltGr
    // `prefer_character_input` key regardless of `key_char`.
    if key.prefer_character_input {
        if key.ctrl && key.alt {
            return match key.key_char.filter(|text| !text.is_empty()) {
                Some(text) => TerminalInputAction::SendText(text.to_owned()),
                // No character produced (e.g. dead AltGr key): nothing to send.
                None => TerminalInputAction::None,
            };
        }
        return TerminalInputAction::None;
    }

    // --- Clipboard shortcuts (legacy adapter path) -------------------------
    // The GPUI window now resolves Terminal-scope keymap bindings before this
    // adapter (Xshell 8: Ctrl+Insert copy, Shift+Insert paste) and disables the
    // legacy block below; Ctrl+C/V reach the PTY as raw control keys. Pure
    // adapter tests keep `clipboard_shortcuts = true`.
    if state.clipboard_shortcuts {
        let char_key = key.key_char.and_then(single_lowercase);
        let lowered_key = char_key.or_else(|| single_lowercase(key.key));
        let is_control_char_c = key.key_char == Some("\u{3}");
        // GPUI's Windows backend strips control characters from `key_char`
        // (`process_key` in gpui_platform_windows), so Ctrl+C, Ctrl+Shift+C and
        // Ctrl+V normally arrive with `key_char == None` and only the logical key
        // name ("c"/"v"). Match either the produced character or the key name.
        let letter_is = |target: char| lowered_key == Some(target) || named == target.to_string();
        if key.ctrl && key.shift && letter_is('c') {
            return TerminalInputAction::CopySelection;
        }
        if key.ctrl && !key.shift && (letter_is('c') || is_control_char_c) {
            if state.has_selection {
                return TerminalInputAction::CopySelection;
            }
            // No selection: forward as ^C regardless of how GPUI named it.
            return TerminalInputAction::SendKey {
                text: "c".to_owned(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false,
            };
        }
        if (key.ctrl && letter_is('v')) || (key.shift && is_insert(&named)) {
            return TerminalInputAction::Paste;
        }
    }

    // --- Optional local scrollback chords (bootstrap-only behaviour) -------
    if state.scrollback_shortcuts && key.shift {
        match named.as_str() {
            "pageup" => {
                let rows = if state.viewport_rows == 0 {
                    10
                } else {
                    i32::from(state.viewport_rows.saturating_sub(1)).max(1)
                };
                return TerminalInputAction::Scroll { lines: rows };
            }
            "pagedown" => {
                let rows = if state.viewport_rows == 0 {
                    10
                } else {
                    i32::from(state.viewport_rows.saturating_sub(1)).max(1)
                };
                return TerminalInputAction::Scroll { lines: -rows };
            }
            "home" => return TerminalInputAction::Scroll { lines: i32::MAX },
            "end" => return TerminalInputAction::ScrollToBottom,
            _ => {}
        }
    }

    // --- Special / named keys ---------------------------------------------
    if let Some(code) = special_key_code(&named) {
        // Shift is preserved for Host encoding: Shift+Tab -> CSI Z,
        // Shift+arrow -> CSI 1;2A, Shift+F3/F5..., Shift+Insert, etc.
        return send_key(code, key, true);
    }

    // Printable key with no command modifier: prefer the produced character
    // (layout-, Shift- and CapsLock-resolved), forwarded as literal text.
    // The Host's `encode_key` ignores `shift` for plain text, so when GPUI
    // had no `key_char` we must resolve Shift ourselves for ASCII letters
    // (Windows reports Shift+A as key "a" + shift + key_char "A"; shifted
    // digits/OEM keys already arrive as the shifted key name, e.g. "!" with
    // shift cleared, so the base key is the produced character for them).
    if !key.ctrl && !key.alt && !key.meta {
        if let Some(ch) = key.key_char {
            if !ch.is_empty() {
                // A Shift chord with a single base letter: forward the
                // literal upper-case text to keep the existing `SendKey`
                // text semantics; shift is irrelevant to Host text encoding
                // but is kept for parity with Slint's event.modifiers.
                return send_key(ch, key, true);
            }
        }
        if key.key.chars().count() == 1 {
            let text: String = if key.shift {
                key.key
                    .chars()
                    .map(|ch| {
                        if ch.is_ascii_lowercase() {
                            ch.to_ascii_uppercase()
                        } else {
                            ch
                        }
                    })
                    .collect()
            } else {
                key.key.to_owned()
            };
            return send_key(&text, key, true);
        }
        // Named key we do not know (media key, menu, ...): swallow, never
        // type a raw name into the shell.
        return TerminalInputAction::None;
    }

    // Command-modified key (Ctrl / Alt / Meta; AltGr was handled above).
    // Prefer a printable produced character when GPUI has one: Alt+Shift+A
    // arrives as key "a" + key_char "A" + alt+shift, and Slint forwards that
    // shift-resolved text (the Host encoder turns Alt+text into ESC+text).
    // Control characters are filtered out of `key_char` on Windows, so Ctrl
    // chords (whose produced char is a C0 code) still fall back to the base
    // key name below and are VT-encoded by the Host. Ctrl+C/V were handled
    // above. Meta is ignored by the terminal encoder but passed along.
    if let Some(text) = key.key_char.filter(|text| is_printable_text(text)) {
        return send_key(text, key, false);
    }
    if key.key.chars().count() == 1 {
        return send_key(key.key, key, false);
    }

    // Unknown chord (e.g. Ctrl+F13): consume as no-op rather than risk
    // sending a literal key name as text.
    TerminalInputAction::None
}

/// Text decision for a `prefer_character_input` keydown in the **Quick Connect**
/// target field (the overlay owns its own key routing; it does not call
/// [`map_key`]).
///
/// The rule is the same one [`map_key`] applies to the terminal, so dead keys
/// behave identically in both text owners:
///
/// * `None` — not a `prefer_character_input` key: the caller's normal key
///   handling (printable `key_char` append, Esc/Enter/Backspace, chords) runs;
/// * `Some(Some(text))` — AltGr (`ctrl + alt` + `prefer_character_input`) with
///   a non-empty produced `key_char`: append `text` literally;
/// * `Some(None)` — consume the key without appending anything. This covers a
///   dead-key / compose start even when GPUI reports the dead accent in
///   `key_char` (Windows `ToUnicode` leaves it in the buffer, e.g. `'`, `^`,
///   `` ` ``, `´`), and an AltGr key that produced no character. The composed
///   result arrives on the next keydown's `key_char` with
///   `prefer_character_input = false`.
///
/// Previously the Quick Connect handler only special-cased AltGr and then fell
/// through to the generic "append `key_char`" branch, which typed the dead
/// accent literally (e.g. `^` before `e` instead of the composed `ê`).
#[must_use]
pub fn quick_connect_prefer_text<'a>(
    prefer_character_input: bool,
    ctrl: bool,
    alt: bool,
    key_char: Option<&'a str>,
) -> Option<Option<&'a str>> {
    if !prefer_character_input {
        return None;
    }
    if ctrl && alt {
        return Some(key_char.filter(|text| !text.is_empty()));
    }
    // Dead key / compose start (or a non-AltGr prefer-character key): swallow
    // the accent; never append it as literal text.
    Some(None)
}

/// Whether the Shell must claim this keydown from GPUI
/// (`cx.stop_propagation()`) so the platform does not deliver the same
/// keystroke a second time as text.
///
/// Windows GPUI runs `TranslateMessage` after a `WM_KEYDOWN` only when the
/// GPUI input callback reported the event as unhandled (`propagate == true`,
/// i.e. nobody called `cx.stop_propagation()`). `TranslateMessage` is what
/// produces `WM_CHAR`, which the Windows backend hands to
/// `EntityInputHandler::replace_text_in_range`; [`map_input_handler`]
/// forwards any non-empty text there as [`TerminalInputAction::SendText`].
/// A printable key that [`map_key`] already forwarded would therefore be
/// typed twice unless its keydown is claimed (or the handler for plain
/// typing is not installed — see the module-level wiring contract). Claim:
///
/// * every keydown with a non-`None` action (typed text, special keys,
///   clipboard chords, scroll/find actions, Ctrl+Q when it reaches the
///   terminal), and
/// * every swallowed character-input key (`prefer_character_input`: dead-key
///   starts and AltGr keys with no produced character), which must not fall
///   through to `WM_CHAR` either.
///
/// Not claimed: unfocused keys (the terminal is not the text-input owner) and
/// unknown named keys that produce nothing (`menu`, `ctrl+f13`; Windows
/// generates no `WM_CHAR` for them). GPUI key bindings run before keydown
/// listeners and stop propagation themselves when they fire, so a claimed
/// keydown never suppresses a global action that already ran; if the product
/// wants Ctrl+Q to quit, intercept it before `map_key` as `main.rs` does now
/// (or drop the binding to forward it to the PTY like `remote_shell.rs`).
///
/// Call this only from the terminal's own key handler, not for Quick
/// Connect's overlay handler (whose `accepts_text_input` gate is `false`).
#[allow(dead_code)]
#[must_use]
pub fn claims_keydown(state: &TerminalInputState, key: &GpuiKey<'_>) -> bool {
    if !state.focused {
        return false;
    }
    key.prefer_character_input || map_key(state, key) != TerminalInputAction::None
}

fn is_insert(named: &str) -> bool {
    named == "insert" || named == "ins"
}

fn single_lowercase(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_alphabetic() => Some(ch.to_ascii_lowercase()),
        _ => None,
    }
}

/// Non-empty text with no control characters: GPUI's `key_char` for a
/// command-modified chord that actually produced printable text.
fn is_printable_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

fn send_key(text: &str, key: &GpuiKey<'_>, allow_shift: bool) -> TerminalInputAction {
    TerminalInputAction::SendKey {
        text: text.to_owned(),
        ctrl: key.ctrl,
        alt: key.alt,
        shift: allow_shift && key.shift,
        meta: key.meta,
    }
}

/// Map GPUI's named keys onto the Slint private-use codes that
/// `yshell_terminal::keys` recognises.
fn special_key_code(named: &str) -> Option<&'static str> {
    Some(match named {
        "enter" | "return" => codes::RETURN,
        "tab" => codes::TAB,
        "backtab" => codes::BACKTAB,
        "backspace" | "bs" => codes::BACKSPACE,
        "escape" | "esc" => codes::ESCAPE,
        "delete" | "del" => codes::DELETE,
        "insert" | "ins" => codes::INSERT,
        "up" | "arrowup" => codes::UP,
        "down" | "arrowdown" => codes::DOWN,
        "left" | "arrowleft" => codes::LEFT,
        "right" | "arrowright" => codes::RIGHT,
        "home" => codes::HOME,
        "end" => codes::END,
        "pageup" | "page_up" | "pgup" => codes::PAGE_UP,
        "pagedown" | "page_down" | "pgdn" => codes::PAGE_DOWN,
        "space" => " ",
        "f1" => codes::F1,
        "f2" => codes::F2,
        "f3" => codes::F3,
        "f4" => codes::F4,
        "f5" => codes::F5,
        "f6" => codes::F6,
        "f7" => codes::F7,
        "f8" => codes::F8,
        "f9" => codes::F9,
        "f10" => codes::F10,
        "f11" => codes::F11,
        "f12" => codes::F12,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Wheel scroll: platform delta -> whole terminal lines
// ---------------------------------------------------------------------------

/// Fallback height of one terminal row in logical pixels, used only when the
/// caller cannot measure the active terminal's cell height. Windows mouse
/// wheels arrive as `ScrollDelta::Lines` and never need this; it exists for
/// pixel-precision touchpads / touch panning.
pub const WHEEL_PIXELS_PER_LINE: f32 = 20.0;

/// Vertical wheel travel in the units GPUI reports it: text lines
/// (`ScrollDelta::Lines`, already multiplied by the OS wheel setting) or
/// logical pixels (`ScrollDelta::Pixels`, precision touchpads / touch).
///
/// Positive is wheel up / into scrollback, matching the Host
/// `scroll_active_terminal_fast` direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    Lines(f32),
    Pixels(f32),
}

/// Turns platform wheel deltas into whole terminal lines without any Host
/// round trip between those lines.
///
/// One `ScrollDelta::Lines(3.0)` notch sends exactly 3 lines in a single
/// `TerminalInputAction::Scroll` call. `Pixels` is divided by the active
/// terminal's logical cell height so a touchpad pan moves the view by the
/// distance the content actually moved. Fractional rows are carried into the
/// next event; no smoothing timer or momentum queue sits between the wheel
/// event and the Host call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelScroll {
    /// Sub-line travel not yet emitted, in lines, in the direction it arrived.
    carry: f64,
}

impl WheelScroll {
    /// New accumulator with no fractional carry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop fractional carry (terminal key pressed, scrollbar jump).
    pub fn cancel(&mut self) {
        self.carry = 0.0;
    }

    /// Convert one wheel delta into whole lines to send immediately in one
    /// Host call. `line_height` is the active terminal's logical cell height
    /// in pixels; non-finite or non-positive values fall back to
    /// [`WHEEL_PIXELS_PER_LINE`].
    ///
    /// Returns 0 when the event does not complete a whole line or the delta is
    /// non-finite. A direction reversal discards the old direction's carry so
    /// the reversed movement starts immediately.
    #[must_use]
    pub fn take_lines(&mut self, delta: WheelDelta, line_height: f32) -> i32 {
        let lines = match delta {
            WheelDelta::Lines(lines) => f64::from(lines),
            WheelDelta::Pixels(pixels) => {
                let height = if line_height.is_finite() && line_height > 0.0 {
                    f64::from(line_height)
                } else {
                    f64::from(WHEEL_PIXELS_PER_LINE)
                };
                f64::from(pixels) / height
            }
        };
        if !lines.is_finite() || lines == 0.0 {
            return 0;
        }
        if (self.carry > 0.0 && lines < 0.0) || (self.carry < 0.0 && lines > 0.0) {
            self.carry = 0.0;
        }
        let total = self.carry + lines;
        let whole = total.trunc();
        self.carry = total - whole;
        if whole >= f64::from(i32::MAX) {
            i32::MAX
        } else if whole <= f64::from(i32::MIN) {
            i32::MIN
        } else {
            whole as i32
        }
    }
}

// ---------------------------------------------------------------------------
// IME commit adapter (no preedit rendering in the existing product)
// ---------------------------------------------------------------------------

/// What GPUI's `InputHandler` reports for text input.
///
/// This is the normalized event consumed by [`map_ime`]. The GPUI
/// `EntityInputHandler` callbacks are normalized to it by [`map_input_handler`]
/// and the stateful ShellView wrapper [`ImeCommitAdapter`]. Connected to the
/// GPUI main since task-13: `ShellView` implements `EntityInputHandler` and
/// registers `window.handle_input`, so commits reach the Host through
/// `send_active_terminal_input`. Real IME events remain unverified end to end
/// (see the module-level "IME / preedit" and "EntityInputHandler wiring"
/// notes). This pure adapter is covered by tests.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImeEvent {
    /// Composition updated. Mirrors "composing but not committed": the
    /// existing product never sends preedit bytes to the PTY and has no
    /// preedit display. The caller may render `text` itself; this adapter
    /// only tracks it and returns [`TerminalInputAction::None`]. An empty
    /// `text` clears the composition.
    Preedit(String),
    /// Composition committed with `replace_text_in_range` text. Empty text
    /// clears the composition and sends nothing.
    Commit(String),
    /// Composition cancelled/cleared (`unmark_text`, empty preedit, or the
    /// Windows `lparam == 0` "no composition" message). Clearing never sends
    /// bytes and never commits the old preedit.
    Cancel,
}

/// Tracks whether a composition is in progress so callers can decide how to
/// display it. Preedit is never forwarded to the Host.
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImeState {
    preedit: String,
}

#[allow(dead_code)]
impl ImeState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current uncommitted composition text (for optional rendering).
    #[must_use]
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    #[must_use]
    pub fn is_composing(&self) -> bool {
        !self.preedit.is_empty()
    }
}

/// Apply an IME event. Only [`ImeEvent::Commit`] produces Host input, and it
/// goes through [`TerminalInputAction::SendText`] (`send_active_terminal_input`,
/// raw UTF-8), never through key encoding. An empty commit sends nothing.
#[allow(dead_code)]
#[must_use]
pub fn map_ime(state: &mut ImeState, event: ImeEvent) -> TerminalInputAction {
    match event {
        ImeEvent::Preedit(text) => {
            state.preedit = text;
            TerminalInputAction::None
        }
        ImeEvent::Commit(text) => {
            state.preedit.clear();
            if text.is_empty() {
                TerminalInputAction::None
            } else {
                TerminalInputAction::SendText(text)
            }
        }
        ImeEvent::Cancel => {
            state.preedit.clear();
            TerminalInputAction::None
        }
    }
}

/// Normalized text event of GPUI's `EntityInputHandler` callbacks that can
/// change the composition or produce text.
///
/// Mirrors the GPUI trait methods one-to-one (see the module-level
/// "EntityInputHandler wiring" contract for how a `ShellView` implements
/// them). There is deliberately no preedit-variant with a visual meaning: the
/// terminal only tracks preedit in [`ImeState`] and never sends or paints it.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImeHandlerEvent {
    /// `replace_and_mark_text_in_range(range_utf16, new_text, new_selected_range)`.
    ///
    /// Marks or replaces the uncommitted composition. Windows backend: sent
    /// for `GCS_COMPSTR` and for the empty string that clears/cancels a
    /// composition. `new_text` is tracked in [`ImeState::preedit`] and never
    /// sent to the PTY; an empty `new_text` clears the composition.
    /// `range_utf16` / `new_selected_range` are UTF-16 offsets into an editor
    /// document the terminal does not have and are not part of this event.
    MarkText(String),
    /// `replace_text_in_range(replacement_range, text)`.
    ///
    /// Inserts text. Windows backend: `GCS_RESULTSTR` (the IME committed
    /// `text`), `WM_CHAR` characters, GPUI's synthetic `dispatch_input`, and
    /// direct commits with no preceding composition. Non-empty `text` becomes
    /// [`TerminalInputAction::SendText`]; empty `text` (e.g. the Windows
    /// `lparam == 0` "no composition" message) sends nothing and clears any
    /// pending preedit. `replacement_range` is carried for fidelity but
    /// ignored: the terminal has no editable document buffer (the PTY / line
    /// editor owns editing), so the committed text is what goes to the PTY.
    ReplaceText {
        replacement_range: Option<Range<usize>>,
        text: String,
    },
    /// `unmark_text()`.
    ///
    /// Ends the composing state without inserting text. GPUI's trait defines
    /// it as "remove the IME composing state", not as a commit; the Windows
    /// backend never calls it. This adapter therefore drops any tracked
    /// preedit and never sends bytes: an unmark alone is not a commit.
    UnmarkText,
}

/// Translate one normalized GPUI text-input callback into a terminal action,
/// updating [`ImeState`]. A thin normalization over [`map_ime`]; the policy
/// lives there:
///
/// * `MarkText` -> [`ImeEvent::Preedit`]: track / replace / clear preedit,
///   return `None`;
/// * `ReplaceText` -> [`ImeEvent::Commit`]: clear preedit; non-empty `text`
///   becomes [`TerminalInputAction::SendText`] (`send_active_terminal_input`,
///   raw UTF-8), empty `text` becomes `None`;
/// * `UnmarkText` -> [`ImeEvent::Cancel`]: clear preedit, return `None`.
///
/// Only a commit can produce bytes, and only the newly committed text: an old
/// preedit is never flushed, whether the composition is replaced, cleared,
/// cancelled or committed. A commit without a preceding composition is
/// forwarded (a Windows IME may commit punctuation directly, and
/// `WM_CHAR`/`dispatch_input` arrive the same way). Two identical adjacent
/// commits both send: content is never deduplicated here because the adapter
/// cannot tell a duplicate `WM_CHAR` from a real commit — dedupe lives at the
/// keydown boundary instead (see [`claims_keydown`]).
///
/// The `#[must_use]` return is important: callers must forward
/// [`TerminalInputAction::SendText`] to the Host. Composition events always
/// return `None`.
#[allow(dead_code)]
#[must_use]
pub fn map_input_handler(state: &mut ImeState, event: ImeHandlerEvent) -> TerminalInputAction {
    match event {
        ImeHandlerEvent::MarkText(text) => map_ime(state, ImeEvent::Preedit(text)),
        ImeHandlerEvent::ReplaceText { text, .. } => map_ime(state, ImeEvent::Commit(text)),
        ImeHandlerEvent::UnmarkText => map_ime(state, ImeEvent::Cancel),
    }
}

/// ShellView-side commit adapter: [`ImeState`] plus the "the terminal
/// currently owns platform text input" gate.
///
/// A GPUI `EntityInputHandler` is only meant to receive text for the focused
/// input owner, but the terminal's handler can still be called while the
/// Quick Connect overlay owns the keyboard or after the active tab is no
/// longer a terminal (the platform handler catches up on the next frame).
/// Events are passed through [`map_input_handler`] only while
/// [`Self::accepts_text`] is `true`; otherwise they are dropped and any
/// tracked preedit is cleared, so text composed for another surface can never
/// be committed to the PTY later.
///
/// `ShellView` usage:
///
/// ```ignore
/// // In every EntityInputHandler text callback, before building the event:
/// let accepts = self.terminal_owns_text_input();
/// self.ime.set_accepts_text(accepts);
/// let action = self.ime.handle(ImeHandlerEvent::ReplaceText {
///     replacement_range,
///     text: text.to_owned(),
/// });
/// if let TerminalInputAction::SendText(_) = &action {
///     self.send_terminal_action(action, cx); // send_active_terminal_input
/// }
/// ```
///
/// `EntityInputHandler::accepts_text_input` must return the same predicate;
/// it is what lets the Windows backend enable the IME context
/// (`update_ime_enabled`) only while the terminal owns the keyboard. The
/// default (`accepts_text == false`) fails closed: nothing is forwarded until
/// `set_accepts_text(true)` is called. Turning the gate off is a cancel
/// (preedit is discarded, nothing is sent); turning it on never sends.
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImeCommitAdapter {
    state: ImeState,
    accepts_text: bool,
}

#[allow(dead_code)]
impl ImeCommitAdapter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the terminal currently owns platform text input; mirrors
    /// `EntityInputHandler::accepts_text_input`.
    #[must_use]
    pub fn accepts_text(&self) -> bool {
        self.accepts_text
    }

    /// Update the gate. `false` discards any pending composition (and never
    /// sends); `true` only allows future events through.
    pub fn set_accepts_text(&mut self, accepts: bool) {
        self.accepts_text = accepts;
        if !accepts {
            self.state = ImeState::new();
        }
    }

    /// Current uncommitted composition text (for optional rendering; this
    /// adapter never paints it and never sends it to the PTY).
    #[must_use]
    pub fn preedit(&self) -> &str {
        self.state.preedit()
    }

    #[must_use]
    pub fn is_composing(&self) -> bool {
        self.state.is_composing()
    }

    /// Apply one normalized GPUI text-input callback. Returns
    /// [`TerminalInputAction::SendText`] only for a non-empty commit while
    /// [`Self::accepts_text`] is `true`; every other event returns
    /// [`TerminalInputAction::None`] (and clears/drops any pending preedit as
    /// described on [`map_input_handler`]).
    #[must_use]
    pub fn handle(&mut self, event: ImeHandlerEvent) -> TerminalInputAction {
        if !self.accepts_text {
            self.state = ImeState::new();
            return TerminalInputAction::None;
        }
        map_input_handler(&mut self.state, event)
    }
}

/// Host UI call for `EntityInputHandler::paste(item)` — a
/// *platform-initiated* paste carrying its own clipboard item (not the
/// Windows Ctrl+V keydown, which is [`map_key`] -> [`TerminalInputAction::Paste`]
/// and goes through [`paste_ui_call`] with the OS clipboard).
///
/// Only plain text is pasted, through the same `paste_text_into_terminal` call
/// Ctrl+V uses. A non-text item returns `None` (do nothing; a platform paste
/// must not fall back to the Host's own clipboard buffer). `ShellView` must
/// override the default `EntityInputHandler::paste`, which would call
/// `replace_text_in_range` and turn a paste into a raw [`SendText`] commit.
///
/// [`SendText`]: TerminalInputAction::SendText
#[allow(dead_code)]
#[must_use]
pub fn handler_paste_ui_call(text: Option<&str>) -> Option<(&'static str, Value)> {
    text.map(|text| paste_ui_call(Some(text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key<'a>(name: &'a str) -> GpuiKey<'a> {
        GpuiKey {
            key: name,
            key_char: None,
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            prefer_character_input: false,
        }
    }

    fn key_char<'a>(name: &'a str, ch: &'a str) -> GpuiKey<'a> {
        GpuiKey {
            key_char: Some(ch),
            ..key(name)
        }
    }

    fn mark(text: &str) -> ImeHandlerEvent {
        ImeHandlerEvent::MarkText(text.to_owned())
    }

    fn replace(text: &str) -> ImeHandlerEvent {
        ImeHandlerEvent::ReplaceText {
            replacement_range: None,
            text: text.to_owned(),
        }
    }

    fn state() -> TerminalInputState {
        TerminalInputState::default()
    }

    fn send(action: &TerminalInputAction) -> (&str, &str, bool, bool, bool, bool) {
        match action {
            TerminalInputAction::SendKey {
                text,
                ctrl,
                alt,
                shift,
                meta,
            } => (text.as_str(), text.as_str(), *ctrl, *alt, *shift, *meta),
            other => panic!("expected SendKey, got {other:?}"),
        }
    }

    #[test]
    fn unfocused_is_ignored() {
        let mut s = state();
        s.focused = false;
        assert_eq!(map_key(&s, &key_char("a", "a")), TerminalInputAction::None);
        assert_eq!(map_key(&s, &key("f3")), TerminalInputAction::None);
        let mut cp = key("c");
        cp.ctrl = true;
        assert_eq!(map_key(&s, &cp), TerminalInputAction::None);
    }

    #[test]
    fn keymap_owned_clipboard_leaves_ctrl_c_and_v_to_the_terminal() {
        let mut s = state();
        s.clipboard_shortcuts = false;
        s.has_selection = true;

        let mut copy = key("c");
        copy.ctrl = true;
        assert_eq!(
            map_key(&s, &copy),
            TerminalInputAction::SendKey {
                text: "c".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            },
            "Ctrl+C with a selection is no longer copied by the legacy adapter"
        );

        let mut paste = key("v");
        paste.ctrl = true;
        assert_eq!(
            map_key(&s, &paste),
            TerminalInputAction::SendKey {
                text: "v".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            },
            "Ctrl+V is raw terminal input; Shift+Insert is the keymap Paste binding"
        );

        // Ctrl+Insert / Shift+Insert are resolved by the unified keymap in the
        // GPUI window; with the legacy adapter clipboard block disabled they
        // fall through to the ordinary named/control-key encoder.
        let mut insert_copy = key("insert");
        insert_copy.ctrl = true;
        assert!(matches!(
            map_key(&s, &insert_copy),
            TerminalInputAction::SendKey { .. }
        ));
        let mut insert_paste = key("insert");
        insert_paste.shift = true;
        assert!(matches!(
            map_key(&s, &insert_paste),
            TerminalInputAction::SendKey { .. }
        ));
    }

    #[test]
    fn plain_letters_and_shift_use_produced_character() {
        let action = map_key(&state(), &key_char("a", "a"));
        assert_eq!(
            action,
            TerminalInputAction::SendKey {
                text: "a".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
        // GPUI keeps shift=true for letter keys while key_char is uppercase.
        let mut upper = key_char("a", "A");
        upper.shift = true;
        assert_eq!(
            map_key(&state(), &upper),
            TerminalInputAction::SendKey {
                text: "A".into(),
                ctrl: false,
                alt: false,
                shift: true,
                meta: false
            }
        );
        // Without key_char the adapter resolves Shift itself for ASCII
        // letters: the Host's `encode_key` maps plain text verbatim and does
        // NOT apply `shift`, so sending the lowercase base key would type "a".
        let mut plain = key("a");
        plain.shift = true;
        assert_eq!(
            map_key(&state(), &plain),
            TerminalInputAction::SendKey {
                text: "A".into(),
                ctrl: false,
                alt: false,
                shift: true,
                meta: false
            }
        );
    }

    #[test]
    fn unicode_key_char_is_literal_text() {
        let action = map_key(&state(), &key_char("a", "中"));
        assert_eq!(
            action,
            TerminalInputAction::SendKey {
                text: "中".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn named_keys_map_to_host_codes() {
        let cases = [
            ("enter", "\n"),
            ("tab", "\t"),
            ("backspace", "\u{8}"),
            ("escape", "\u{1b}"),
            ("delete", "\u{7f}"),
            ("insert", "\u{F727}"),
            ("up", "\u{F700}"),
            ("down", "\u{F701}"),
            ("left", "\u{F702}"),
            ("right", "\u{F703}"),
            ("home", "\u{F729}"),
            ("end", "\u{F72B}"),
            ("pageup", "\u{F72C}"),
            ("pagedown", "\u{F72D}"),
            ("space", " "),
            ("f1", "\u{F704}"),
            ("f4", "\u{F707}"),
            ("f5", "\u{F708}"),
            ("f12", "\u{F70F}"),
        ];
        for (name, code) in cases {
            let action = map_key(&state(), &key(name));
            assert_eq!(
                action,
                TerminalInputAction::SendKey {
                    text: code.into(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false
                },
                "key {name}"
            );
        }
    }

    #[test]
    fn modified_named_keys_keep_modifiers() {
        let mut k = key("up");
        k.ctrl = true;
        k.shift = true;
        assert_eq!(send(&map_key(&state(), &k)).2, true);
        assert_eq!(send(&map_key(&state(), &k)).4, true);

        let mut tab = key("tab");
        tab.shift = true;
        assert_eq!(
            map_key(&state(), &tab).to_ui_call().unwrap().1,
            json!(["\t", false, false, true, false])
        );

        let mut enter = key("enter");
        enter.alt = true;
        assert_eq!(send(&map_key(&state(), &enter)).3, true);
        assert_eq!(send(&map_key(&state(), &enter)).0, "\n");
    }

    #[test]
    fn ctrl_letter_uses_base_key_and_passes_modifier() {
        let mut k = key_char("c", "\u{3}");
        k.ctrl = true;
        // Without selection, Ctrl+C is ^C to the terminal.
        assert_eq!(
            map_key(&state(), &k),
            TerminalInputAction::SendKey {
                text: "c".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );
        let mut a = key_char("a", "\u{1}");
        a.ctrl = true;
        assert_eq!(
            map_key(&state(), &a),
            TerminalInputAction::SendKey {
                text: "a".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn ctrl_c_copies_with_selection_only() {
        let mut s = state();
        s.has_selection = true;
        let mut k = key("c");
        k.ctrl = true;
        assert_eq!(map_key(&s, &k), TerminalInputAction::CopySelection);
        // Selection does not make Ctrl+Shift+C-only copy required; plain
        // Ctrl+C copies when selection exists in both Shell routers.
        s.has_selection = false;
        assert!(matches!(
            map_key(&s, &k),
            TerminalInputAction::SendKey { .. }
        ));
    }

    #[test]
    fn ctrl_shift_c_always_copies_even_without_selection() {
        let mut k = key("c");
        k.ctrl = true;
        k.shift = true;
        assert_eq!(map_key(&state(), &k), TerminalInputAction::CopySelection);
        // GPUI may report the uppercase key char for Shift+C.
        let mut upper = key_char("C", "C");
        upper.ctrl = true;
        upper.shift = true;
        assert_eq!(
            map_key(&state(), &upper),
            TerminalInputAction::CopySelection
        );
    }

    #[test]
    fn paste_chords() {
        let mut v = key("v");
        v.ctrl = true;
        v.shift = true;
        assert_eq!(map_key(&state(), &v), TerminalInputAction::Paste);
        v.shift = false;
        assert_eq!(map_key(&state(), &v), TerminalInputAction::Paste);

        let mut insert = key("insert");
        insert.shift = true;
        assert_eq!(map_key(&state(), &insert), TerminalInputAction::Paste);
        assert_eq!(map_key(&state(), &insert), TerminalInputAction::Paste);

        // Ctrl+Insert is NOT paste in the Slint routers; it is forwarded.
        insert.shift = false;
        insert.ctrl = true;
        assert!(matches!(
            map_key(&state(), &insert),
            TerminalInputAction::SendKey { .. }
        ));
    }

    #[test]
    fn find_bar_keys() {
        let mut s = state();
        s.find_visible = true;
        assert_eq!(map_key(&s, &key("f3")), TerminalInputAction::FindNext);
        let mut prev = key("f3");
        prev.shift = true;
        assert_eq!(map_key(&s, &prev), TerminalInputAction::FindPrev);
        assert_eq!(
            map_key(&s, &key("escape")),
            TerminalInputAction::DismissFind
        );
        // Other keys still go to the terminal.
        assert_eq!(
            map_key(&s, &key_char("a", "a")),
            TerminalInputAction::SendKey {
                text: "a".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
        // Hidden find bar: F3 is an ordinary terminal key.
        s.find_visible = false;
        assert!(matches!(
            map_key(&s, &key("f3")),
            TerminalInputAction::SendKey { .. }
        ));
    }

    #[test]
    fn scrollback_shortcuts_are_local_opt_in() {
        let mut s = state();
        s.viewport_rows = 24;
        let mut pgup = key("pageup");
        pgup.shift = true;
        // Remote default: forwarded as modified key.
        assert_eq!(
            map_key(&s, &pgup),
            TerminalInputAction::SendKey {
                text: "\u{F72C}".into(),
                ctrl: false,
                alt: false,
                shift: true,
                meta: false
            }
        );
        s.scrollback_shortcuts = true;
        assert_eq!(
            map_key(&s, &pgup),
            TerminalInputAction::Scroll { lines: 23 }
        );
        let mut pgdn = pgup;
        pgdn.key = "pagedown";
        assert_eq!(
            map_key(&s, &pgdn),
            TerminalInputAction::Scroll { lines: -23 }
        );
        let mut home = pgup;
        home.key = "home";
        assert_eq!(
            map_key(&s, &home),
            TerminalInputAction::Scroll { lines: i32::MAX }
        );
        let mut end = pgup;
        end.key = "end";
        assert_eq!(map_key(&s, &end), TerminalInputAction::ScrollToBottom);
        // Unmodified paging stays terminal input even with local shortcuts.
        s.viewport_rows = 0;
        assert_eq!(
            map_key(&s, &key("pageup")).to_ui_call().unwrap().0,
            "send_active_terminal_key_fast"
        );
        let mut weird = pgup;
        weird.key = "home";
        assert_eq!(
            map_key(&s, &weird),
            TerminalInputAction::Scroll { lines: i32::MAX }
        );
    }

    #[test]
    fn altgr_forwards_character_as_plain_text() {
        let mut k = key_char("q", "@");
        k.ctrl = true;
        k.alt = true;
        k.prefer_character_input = true;
        assert_eq!(
            map_key(&state(), &k),
            TerminalInputAction::SendText("@".into())
        );
        k.key_char = None;
        assert_eq!(map_key(&state(), &k), TerminalInputAction::None);
    }

    #[test]
    fn altgr_does_not_trigger_clipboard_chords_or_paste() {
        // AltGr+C on a Windows layout: ctrl+alt + key "c" + produced "ć".
        let mut altgr_c = key_char("c", "ć");
        altgr_c.ctrl = true;
        altgr_c.alt = true;
        altgr_c.prefer_character_input = true;
        // With and without a selection the character is typed; it must never
        // be classified as Ctrl+C (copy) or as ^C.
        assert_eq!(
            map_key(&state(), &altgr_c),
            TerminalInputAction::SendText("ć".into())
        );
        let mut with_selection = state();
        with_selection.has_selection = true;
        assert_eq!(
            map_key(&with_selection, &altgr_c),
            TerminalInputAction::SendText("ć".into())
        );

        // AltGr+Shift+C (e.g. "©") is a character, not Ctrl+Shift+C copy.
        let mut altgr_shift_c = key_char("c", "©");
        altgr_shift_c.ctrl = true;
        altgr_shift_c.alt = true;
        altgr_shift_c.shift = true;
        altgr_shift_c.prefer_character_input = true;
        assert_eq!(
            map_key(&state(), &altgr_shift_c),
            TerminalInputAction::SendText("©".into())
        );

        // AltGr+V that produced no character must not fall through to paste.
        let mut dead_altgr_v = key("v");
        dead_altgr_v.ctrl = true;
        dead_altgr_v.alt = true;
        dead_altgr_v.prefer_character_input = true;
        assert_eq!(map_key(&state(), &dead_altgr_v), TerminalInputAction::None);

        // A real Ctrl+Alt+C without character-input preference keeps the
        // existing Ctrl+C semantics: copy with selection, otherwise ^C.
        let mut ctrl_alt_c = key("c");
        ctrl_alt_c.ctrl = true;
        ctrl_alt_c.alt = true;
        assert_eq!(
            map_key(&with_selection, &ctrl_alt_c),
            TerminalInputAction::CopySelection
        );
        assert_eq!(
            map_key(&state(), &ctrl_alt_c),
            TerminalInputAction::SendKey {
                text: "c".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn clipboard_chords_match_when_gpui_strips_control_key_char() {
        // gpui_platform_windows filters control characters out of `key_char`,
        // so Ctrl+C / Ctrl+Shift+C / Ctrl+V arrive with key_char = None and
        // only the logical key name ("c" / "v"); they must still work.
        let mut copy = key("c");
        copy.ctrl = true;
        let mut selected = state();
        selected.has_selection = true;
        assert_eq!(
            map_key(&selected, &copy),
            TerminalInputAction::CopySelection
        );
        assert_eq!(
            map_key(&state(), &copy),
            TerminalInputAction::SendKey {
                text: "c".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );

        let mut copy_shift = key("c");
        copy_shift.ctrl = true;
        copy_shift.shift = true;
        assert_eq!(
            map_key(&state(), &copy_shift),
            TerminalInputAction::CopySelection
        );
        // An uppercase key name is matched case-insensitively too.
        let mut upper = key("C");
        upper.ctrl = true;
        upper.shift = true;
        assert_eq!(
            map_key(&state(), &upper),
            TerminalInputAction::CopySelection
        );

        let mut paste = key("v");
        paste.ctrl = true;
        assert_eq!(map_key(&state(), &paste), TerminalInputAction::Paste);
        let mut paste_shift = key("v");
        paste_shift.ctrl = true;
        paste_shift.shift = true;
        assert_eq!(map_key(&state(), &paste_shift), TerminalInputAction::Paste);

        // Defensive: a platform that hands back the C0 character still works.
        let mut c0 = key_char("c", "\u{3}");
        c0.ctrl = true;
        assert_eq!(map_key(&selected, &c0), TerminalInputAction::CopySelection);
        assert!(matches!(
            map_key(&state(), &c0),
            TerminalInputAction::SendKey { ctrl: true, .. }
        ));
    }

    #[test]
    fn ctrl_q_is_plain_terminal_input_for_the_caller_to_intercept() {
        // The adapter is terminal-only: Ctrl+Q is forwarded like any Ctrl
        // chord. The GPUI main binds ctrl-q to Quit and returns before map_key
        // (local Slint shortcut-table behaviour); remote_shell.rs forwards it
        // to the Host instead. That choice belongs to the caller/product.
        let mut q = key("q");
        q.ctrl = true;
        assert_eq!(
            map_key(&state(), &q),
            TerminalInputAction::SendKey {
                text: "q".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );
        assert_eq!(
            map_key(&state(), &q).to_ui_call().unwrap().0,
            "send_active_terminal_key_fast"
        );
    }

    #[test]
    fn dead_key_is_swallowed_even_when_gpui_reports_the_dead_accent_in_key_char() {
        // Windows `ToUnicode` returns a negative count for a dead key but
        // leaves the accent in its output buffer. GPUI's `process_key` slices
        // that buffer, so a US-International dead key arrives as
        // `key_char = Some("'")` / `Some("^")` / `Some("`")` with
        // `prefer_character_input = true` (probed with ToUnicodeEx against
        // `00020409`). None of these may be typed as text or trigger chords.
        for (name, accent) in [("'", "'"), ("6", "^"), ("`", "`")] {
            let mut dead = key_char(name, accent);
            dead.prefer_character_input = true;
            assert_eq!(
                map_key(&state(), &dead),
                TerminalInputAction::None,
                "dead key {name} must not type {accent:?}"
            );
            assert!(claims_keydown(&state(), &dead), "dead key {name}");
        }
        // Shifted dead key (Shift+6 on US-International gives "^").
        let mut shifted = key_char("6", "^");
        shifted.prefer_character_input = true;
        shifted.shift = true;
        assert_eq!(map_key(&state(), &shifted), TerminalInputAction::None);
        // Dead key with Alt only: still a compose start, not a chord.
        let mut alt_dead = key_char("6", "^");
        alt_dead.prefer_character_input = true;
        alt_dead.alt = true;
        assert_eq!(map_key(&state(), &alt_dead), TerminalInputAction::None);
        // Ctrl + dead key must not fall through to Ctrl+V Paste or ^V.
        let mut ctrl_dead = key_char("v", "ˇ");
        ctrl_dead.prefer_character_input = true;
        ctrl_dead.ctrl = true;
        assert_eq!(map_key(&state(), &ctrl_dead), TerminalInputAction::None);
        // A dead key with AltGr-like flags and no character is swallowed too.
        let mut dead_altgr = key("6");
        dead_altgr.prefer_character_input = true;
        dead_altgr.ctrl = true;
        dead_altgr.alt = true;
        assert_eq!(map_key(&state(), &dead_altgr), TerminalInputAction::None);

        // The composed result arrives on the next keydown: ToUnicode consumed
        // the dead state, so `key_char` is the composed character and
        // `prefer_character_input` is false.
        let composed = key_char("a", "â");
        assert_eq!(
            map_key(&state(), &composed),
            TerminalInputAction::SendKey {
                text: "â".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
        assert!(claims_keydown(&state(), &composed));
        // If a platform routes the composed result through text input instead,
        // the same character arrives as a commit and goes out as raw text.
        let mut ime = ImeState::new();
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Commit("â".into())),
            TerminalInputAction::SendText("â".into())
        );
    }

    #[test]
    fn quick_connect_dead_key_is_swallowed_and_altgr_keeps_its_character() {
        // Quick Connect has its own key routing (the overlay owns the keyboard
        // and does not call `map_key`), but `prefer_character_input` must mean
        // the same thing there: a dead-key/compose start is consumed without
        // appending the dead accent, even though GPUI reports it in `key_char`.
        for accent in ["'", "^", "`", "´", "¨"] {
            assert_eq!(
                quick_connect_prefer_text(true, false, false, Some(accent)),
                Some(None),
                "dead accent {accent:?} must not be typed literally in Quick Connect"
            );
        }
        // Shifted dead key (Shift+6 on US-International gives "^").
        assert_eq!(
            quick_connect_prefer_text(true, false, false, Some("^")),
            Some(None)
        );
        // A dead key with Ctrl or Alt only is still a compose start, not a
        // clipboard chord / AltGr character.
        assert_eq!(
            quick_connect_prefer_text(true, true, false, Some("ˇ")),
            Some(None)
        );
        assert_eq!(
            quick_connect_prefer_text(true, false, true, Some("^")),
            Some(None)
        );
        // AltGr (Ctrl+Alt + prefer_character_input) keeps its produced char.
        assert_eq!(
            quick_connect_prefer_text(true, true, true, Some("ć")),
            Some(Some("ć"))
        );
        assert_eq!(
            quick_connect_prefer_text(true, true, true, Some("€")),
            Some(Some("€"))
        );
        // AltGr with no produced character is consumed without appending.
        assert_eq!(
            quick_connect_prefer_text(true, true, true, None),
            Some(None)
        );
        assert_eq!(
            quick_connect_prefer_text(true, true, true, Some("")),
            Some(None)
        );
        // Not a prefer-character key: the caller's normal key handling applies
        // (plain printable `key_char`, composed result from the next keydown,
        // Enter/Esc/Backspace, Ctrl+V, ...).
        for (ctrl, alt) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(
                quick_connect_prefer_text(false, ctrl, alt, Some("a")),
                None,
                "plain key ctrl={ctrl} alt={alt} must use normal Quick Connect handling"
            );
        }
        // The composed result after a dead key arrives with prefer=false and is
        // appended by the normal branch; the helper just says "not special".
        assert_eq!(
            quick_connect_prefer_text(false, false, false, Some("â")),
            None
        );
        // And the same dead-key rule still holds for the terminal path (shared
        // policy): the helper does not diverge from map_key.
        let mut dead = key_char("6", "^");
        dead.prefer_character_input = true;
        assert_eq!(map_key(&state(), &dead), TerminalInputAction::None);
        assert_eq!(
            quick_connect_prefer_text(
                dead.prefer_character_input,
                dead.ctrl,
                dead.alt,
                dead.key_char
            ),
            Some(None)
        );
    }

    #[test]
    fn shift_fallback_resolves_ascii_letters_because_the_host_encoder_ignores_shift_for_text() {
        use yshell_terminal::encode_key;
        // The Host encodes `SendKey` text verbatim for plain text; `shift` only
        // drives CSI modifiers and Tab in `yshell_terminal::keys`. Forwarding
        // base key "a" with shift=true would therefore type lowercase "a".
        assert_eq!(encode_key("a", false, false, true, false), b"a");
        assert_eq!(encode_key("A", false, false, true, false), b"A");
        let mut shifted = key("a");
        shifted.shift = true;
        let action = map_key(&state(), &shifted);
        assert_eq!(
            action,
            TerminalInputAction::SendKey {
                text: "A".into(),
                ctrl: false,
                alt: false,
                shift: true,
                meta: false
            }
        );
        // The wire action reaches the Host with the resolved upper-case text.
        assert_eq!(
            action.to_ui_call().unwrap().1,
            json!(["A", false, false, true, false])
        );
        // An empty key_char is treated like a missing one.
        let mut empty = key_char("a", "");
        empty.shift = true;
        assert_eq!(send(&map_key(&state(), &empty)).0, "A");
        // GPUI Windows already reports Shift+digit/OEM as the shifted key name
        // with shift cleared (get_keystroke_key); verbatim text is correct.
        let mut bang = key_char("!", "!");
        bang.shift = false;
        assert_eq!(send(&map_key(&state(), &bang)).0, "!");
        assert_eq!(send(&map_key(&state(), &bang)).4, false);
        // Numpad/Enter/Backspace still go through the named-key branch.
        assert_eq!(send(&map_key(&state(), &key("enter"))).0, "\n");
    }

    #[test]
    fn command_chords_prefer_printable_key_char_but_keep_control_chords_on_the_base_key() {
        use yshell_terminal::encode_key;
        // Windows: Alt+Shift+A = key "a", key_char "A", alt+shift (ToUnicode
        // with Alt+Shift returns "A", equal to the no-modifier state, so
        // prefer_character_input is false). Slint forwards the shift-resolved
        // text with Alt and the Host encoder prefixes it with ESC.
        let mut alt_shift_a = key_char("a", "A");
        alt_shift_a.alt = true;
        alt_shift_a.shift = true;
        let action = map_key(&state(), &alt_shift_a);
        assert_eq!(
            action,
            TerminalInputAction::SendKey {
                text: "A".into(),
                ctrl: false,
                alt: true,
                shift: false,
                meta: false
            }
        );
        assert_eq!(
            action.to_ui_call().unwrap().1,
            json!(["A", false, true, false, false])
        );
        assert_eq!(encode_key("A", false, true, false, false), b"\x1bA");
        // Alt+letter without Shift: key_char equals the base key -> unchanged.
        let mut alt_f = key_char("f", "f");
        alt_f.alt = true;
        assert_eq!(
            map_key(&state(), &alt_f),
            TerminalInputAction::SendKey {
                text: "f".into(),
                ctrl: false,
                alt: true,
                shift: false,
                meta: false
            }
        );
        // Meta is ignored by the terminal encoder (Slint parity), and the
        // produced uppercase text is preserved rather than the base "a".
        let mut meta_shift_a = key_char("a", "A");
        meta_shift_a.meta = true;
        meta_shift_a.shift = true;
        let meta_action = map_key(&state(), &meta_shift_a);
        assert_eq!(send(&meta_action).0, "A");
        assert_eq!(send(&meta_action).5, true);
        assert_eq!(encode_key("A", false, false, false, true), b"A");
        // Control characters in key_char (defensive: a platform that does not
        // strip them) are not printable text: Ctrl+A uses the base key and
        // the Host maps it to 0x01, exactly as before.
        let mut ctrl_a = key_char("a", "\u{1}");
        ctrl_a.ctrl = true;
        let action = map_key(&state(), &ctrl_a);
        assert_eq!(send(&action).0, "a");
        assert_eq!(send(&action).2, true);
        assert_eq!(encode_key("a", true, false, false, false), vec![0x01]);
        // Real Ctrl+Alt+C without an AltGr character and without a selection:
        // the adapter sends plain ^C, matching the local bootstrap router
        // (`send_active_terminal_key("\u{3}", false, false, false, false)`).
        // remote_shell.rs would forward the original Alt+Meta as ESC ^C; this
        // is the one known Slint-router divergence left as a product decision
        // (the AltGr branch above covers layouts that produce a character).
        let mut ctrl_alt_c = key("c");
        ctrl_alt_c.ctrl = true;
        ctrl_alt_c.alt = true;
        assert_eq!(
            map_key(&state(), &ctrl_alt_c),
            TerminalInputAction::SendKey {
                text: "c".into(),
                ctrl: true,
                alt: false,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn claims_keydown_covers_terminal_keys_and_swallowed_character_input_only() {
        let focused = state();
        let mut selected = state();
        selected.has_selection = true;
        // Typed text, special keys, clipboard chords, Ctrl+Q passthrough and
        // swallowed character input are all claimed, so Windows GPUI skips
        // TranslateMessage for them and produces no follow-up WM_CHAR.
        let mut copy = key("c");
        copy.ctrl = true;
        let mut paste = key("v");
        paste.ctrl = true;
        let mut shift_insert = key("insert");
        shift_insert.shift = true;
        let mut shift_tab = key("tab");
        shift_tab.shift = true;
        let mut ctrl_q = key("q");
        ctrl_q.ctrl = true;
        let mut shift_a = key("a");
        shift_a.shift = true;
        let mut dead = key_char("6", "^");
        dead.prefer_character_input = true;
        let mut altgr = key_char("q", "@");
        altgr.ctrl = true;
        altgr.alt = true;
        altgr.prefer_character_input = true;
        let mut altgr_dead = key("q");
        altgr_dead.ctrl = true;
        altgr_dead.alt = true;
        altgr_dead.prefer_character_input = true;
        for (label, s, k) in [
            ("plain letter", focused, key_char("a", "a")),
            ("shifted letter without key_char", focused, shift_a),
            ("digit key", focused, key_char("5", "5")),
            ("space", focused, key("space")),
            ("enter", focused, key("enter")),
            ("backspace", focused, key("backspace")),
            ("arrow", focused, key("up")),
            ("tab", focused, key("tab")),
            ("shift+tab", focused, shift_tab),
            ("ctrl+c without selection", focused, copy),
            ("ctrl+c with selection", selected, copy),
            ("ctrl+shift+c", focused, {
                let mut k = key("c");
                k.ctrl = true;
                k.shift = true;
                k
            }),
            ("ctrl+v", focused, paste),
            ("shift+insert", focused, shift_insert),
            ("ctrl+q passthrough", focused, ctrl_q),
            ("altgr character", focused, altgr),
            ("altgr dead key", focused, altgr_dead),
            ("dead key with key_char", focused, dead),
        ] {
            assert!(claims_keydown(&s, &k), "{label}");
        }

        // Unknown named keys produce no bytes and Windows generates no WM_CHAR
        // for them; leaving them unclaimed costs nothing.
        let menu = key("menu");
        assert_eq!(map_key(&focused, &menu), TerminalInputAction::None);
        assert!(!claims_keydown(&focused, &menu));
        let mut ctrl_f13 = key("f13");
        ctrl_f13.ctrl = true;
        assert_eq!(map_key(&focused, &ctrl_f13), TerminalInputAction::None);
        assert!(!claims_keydown(&focused, &ctrl_f13));

        // Unfocused: the terminal does not own the keyboard, so nothing is
        // claimed and nothing is sent.
        let unfocused = TerminalInputState {
            focused: false,
            ..state()
        };
        for k in [key_char("a", "a"), dead, altgr, ctrl_q, copy] {
            assert!(!claims_keydown(&unfocused, &k), "{k:?}");
        }

        // Find-bar actions are terminal-owned decisions and are claimed.
        let mut find = state();
        find.find_visible = true;
        let f3 = key("f3");
        assert_eq!(map_key(&find, &f3), TerminalInputAction::FindNext);
        assert!(claims_keydown(&find, &f3));
        let escape = key("escape");
        assert_eq!(map_key(&find, &escape), TerminalInputAction::DismissFind);
        assert!(claims_keydown(&find, &escape));
    }

    #[test]
    fn repeat_keydowns_are_each_forwarded_without_content_dedupe() {
        // Holding a key produces repeated KeyDownEvents (`is_held = true`),
        // which GPUI delivers as ordinary keydowns with the same key_char.
        // Every repeat must forward, exactly like Slint's repeating keys.
        let a = key_char("a", "a");
        for _ in 0..3 {
            assert!(claims_keydown(&state(), &a));
            let action = map_key(&state(), &a);
            assert_eq!(
                action,
                TerminalInputAction::SendKey {
                    text: "a".into(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false
                }
            );
            assert_eq!(
                action.to_ui_call().unwrap().1,
                json!(["a", false, false, false, false])
            );
        }
        // Backspace/BackTab repeats likewise.
        let bs = key("backspace");
        assert_eq!(map_key(&state(), &bs), map_key(&state(), &bs));
        assert!(claims_keydown(&state(), &bs));
    }

    #[test]
    fn digits_and_shifted_oem_use_key_char() {
        // GPUI clears shift and reports the shifted symbol for OEM/digits.
        let mut k = key_char("7", "&");
        k.shift = false;
        assert_eq!(
            map_key(&state(), &k),
            TerminalInputAction::SendKey {
                text: "&".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
        // Numpad keys arrive as ordinary digits.
        assert_eq!(
            map_key(&state(), &key_char("5", "5")),
            TerminalInputAction::SendKey {
                text: "5".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn alt_chord_uses_base_key_and_alt_modifier() {
        let mut k = key_char("f", "f");
        k.alt = true;
        assert_eq!(
            map_key(&state(), &k),
            TerminalInputAction::SendKey {
                text: "f".into(),
                ctrl: false,
                alt: true,
                shift: false,
                meta: false
            }
        );
    }

    #[test]
    fn meta_and_unknown_named_keys() {
        let mut k = key("f13");
        k.ctrl = true;
        assert_eq!(map_key(&state(), &k), TerminalInputAction::None);
        let menu = map_key(&state(), &key("menu"));
        assert_eq!(menu, TerminalInputAction::None);
        let mut a = key("a");
        a.meta = true;
        assert_eq!(
            map_key(&state(), &a),
            TerminalInputAction::SendKey {
                text: "a".into(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: true
            }
        );
    }

    #[test]
    fn ui_call_shapes() {
        let send = TerminalInputAction::SendKey {
            text: "c".into(),
            ctrl: true,
            alt: false,
            shift: false,
            meta: false,
        };
        assert_eq!(
            send.to_ui_call(),
            Some((
                "send_active_terminal_key_fast",
                json!(["c", true, false, false, false])
            ))
        );
        assert_eq!(
            TerminalInputAction::SendText("你好".into()).to_ui_call(),
            Some(("send_active_terminal_input", json!(["你好"])))
        );
        assert_eq!(
            TerminalInputAction::Scroll { lines: 23 }.to_ui_call(),
            Some(("scroll_active_terminal_fast", json!([23])))
        );
        assert_eq!(
            TerminalInputAction::ScrollToBottom.to_ui_call(),
            Some(("scroll_active_terminal_to_bottom_fast", json!([])))
        );
        assert_eq!(
            TerminalInputAction::FindNext.to_ui_call(),
            Some(("select_next_terminal_match", json!([])))
        );
        assert_eq!(
            TerminalInputAction::FindPrev.to_ui_call(),
            Some(("select_previous_terminal_match", json!([])))
        );
        for local in [
            TerminalInputAction::None,
            TerminalInputAction::CopySelection,
            TerminalInputAction::Paste,
            TerminalInputAction::DismissFind,
        ] {
            assert_eq!(local.to_ui_call(), None);
        }
    }

    #[test]
    fn paste_fallback_matches_host_buffer_contract() {
        assert_eq!(
            paste_ui_call(Some("ls\r")),
            ("paste_text_into_terminal", json!(["ls\r"]))
        );
        assert_eq!(
            paste_ui_call(Some("")),
            ("paste_text_into_terminal", json!([""]))
        );
        assert_eq!(paste_ui_call(None), ("paste_terminal_clipboard", json!([])));
    }

    #[test]
    fn wheel_lines_keep_os_notch_size_in_one_batch() {
        let mut wheel = WheelScroll::new();
        // GPUI Windows already turns one notch into `wheel_scroll_lines`
        // (default 3): send that whole delta once, never 3 * 3.
        assert_eq!(wheel.take_lines(WheelDelta::Lines(3.0), 20.0), 3);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(-3.0), 20.0), -3);
        // A 1-line OS wheel setting stays one line instead of being inflated to 3.
        assert_eq!(wheel.take_lines(WheelDelta::Lines(1.0), 20.0), 1);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(-1.0), 20.0), -1);
        // Zero / non-finite deltas send nothing.
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.0), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(f32::NAN), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(f32::INFINITY), 20.0), 0);
    }

    #[test]
    fn wheel_fractional_lines_accumulate_and_reverse_cleanly() {
        let mut wheel = WheelScroll::new();
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.25), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 1);
        // Reversal drops the old direction's carry and sends the new direction.
        assert_eq!(wheel.take_lines(WheelDelta::Lines(-1.0), 20.0), -1);
        let mut wheel = WheelScroll::new();
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.75), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(-1.0), 20.0), -1);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 0);
    }

    #[test]
    fn wheel_pixels_use_terminal_line_height_and_carry() {
        // 120 logical px of touchpad pan at a 20 px terminal row = 6 rows sent
        // as one batch; there is no per-row Host round trip.
        let mut wheel = WheelScroll::new();
        assert_eq!(wheel.take_lines(WheelDelta::Pixels(120.0), 20.0), 6);
        assert_eq!(wheel.take_lines(WheelDelta::Pixels(-50.0), 20.0), -2);
        // Fractional pixel travel carries: 30 px (1.5 rows) then 10 px (0.5 rows).
        let mut wheel = WheelScroll::new();
        assert_eq!(wheel.take_lines(WheelDelta::Pixels(30.0), 20.0), 1);
        assert_eq!(wheel.take_lines(WheelDelta::Pixels(10.0), 20.0), 1);
        // Invalid line heights fall back to WHEEL_PIXELS_PER_LINE.
        let mut wheel = WheelScroll::new();
        assert_eq!(
            wheel.take_lines(WheelDelta::Pixels(WHEEL_PIXELS_PER_LINE), 0.0),
            1
        );
        assert_eq!(
            wheel.take_lines(WheelDelta::Pixels(WHEEL_PIXELS_PER_LINE), f32::NAN),
            1
        );
    }

    #[test]
    fn wheel_cancel_drops_carry_only() {
        let mut wheel = WheelScroll::new();
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 0);
        wheel.cancel();
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 0);
        assert_eq!(wheel.take_lines(WheelDelta::Lines(0.5), 20.0), 1);
    }

    #[test]
    fn ime_preedit_is_never_sent_and_commit_is_raw_text() {
        let mut ime = ImeState::new();
        assert!(!ime.is_composing());
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Preedit("ni".into())),
            TerminalInputAction::None
        );
        assert!(ime.is_composing());
        assert_eq!(ime.preedit(), "ni");
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Preedit("nihao".into())),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "nihao");
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Commit("你好".into())),
            TerminalInputAction::SendText("你好".into())
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Preedit("x".into())),
            TerminalInputAction::None
        );
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Cancel),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "");
        assert_eq!(
            map_ime(&mut ime, ImeEvent::Commit(String::new())),
            TerminalInputAction::None
        );
        // Commit path maps to the raw-UTF-8 Host input call, never key encoding.
        let (method, args) = TerminalInputAction::SendText("你好".into())
            .to_ui_call()
            .unwrap();
        assert_eq!(method, "send_active_terminal_input");
        assert_eq!(args, json!(["你好"]));
    }

    // --- GPUI EntityInputHandler -> commit adapter ---------------------------

    #[test]
    fn ime_handler_tracks_preedit_but_only_the_commit_reaches_the_pty() {
        let mut ime = ImeState::new();
        // GCS_COMPSTR updates (Windows calls replace_and_mark_text_in_range):
        // no bytes ever, only the tracked preedit changes.
        assert_eq!(
            map_input_handler(&mut ime, mark("ni")),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "ni");
        assert!(ime.is_composing());
        assert_eq!(
            map_input_handler(&mut ime, mark("nihao")),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "nihao");
        // GCS_RESULTSTR commit (replace_text_in_range): exactly the committed
        // text goes to the Host as raw UTF-8, never through key encoding.
        let commit = map_input_handler(&mut ime, replace("你好"));
        assert_eq!(commit, TerminalInputAction::SendText("你好".into()));
        assert_eq!(
            commit.to_ui_call(),
            Some(("send_active_terminal_input", json!(["你好"])))
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");
        // Windows may also send a GCS_COMPSTR-cleared mark with/after the
        // result; it must neither send nor resurrect the preedit.
        assert_eq!(
            map_input_handler(&mut ime, mark("")),
            TerminalInputAction::None
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");
        // Another composition right after the commit starts clean.
        assert_eq!(
            map_input_handler(&mut ime, mark("hao")),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "hao");
        assert!(ime.is_composing());
    }

    #[test]
    fn ime_handler_cancel_replace_and_empty_commits_never_flush_the_old_preedit() {
        let mut ime = ImeState::new();
        // Cancel via unmark_text: the old preedit is discarded, not committed.
        // (Windows never calls unmark_text; the trait requires it elsewhere.)
        assert_eq!(
            map_input_handler(&mut ime, mark("ni")),
            TerminalInputAction::None
        );
        assert_eq!(
            map_input_handler(&mut ime, ImeHandlerEvent::UnmarkText),
            TerminalInputAction::None
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");

        // Cancel via an empty mark (GCS_COMPSTR cleared when composition ends
        // without a result, e.g. Esc in the IME).
        let _ = map_input_handler(&mut ime, mark("zhong"));
        assert_eq!(
            map_input_handler(&mut ime, mark("")),
            TerminalInputAction::None
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");

        // Cancel via an empty replace_text: Windows sends
        // replace_text_in_range(None, "") for `lparam == 0` ("no composition",
        // Japanese IME). Nothing may be sent for the pending preedit.
        let _ = map_input_handler(&mut ime, mark("x"));
        assert_eq!(
            map_input_handler(&mut ime, replace("")),
            TerminalInputAction::None
        );
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");

        // Replacing the composition tracks the new candidate and sends
        // nothing: intermediate candidates never reach the PTY.
        let _ = map_input_handler(&mut ime, mark("ni"));
        assert_eq!(
            map_input_handler(&mut ime, mark("你")),
            TerminalInputAction::None
        );
        assert_eq!(ime.preedit(), "你");

        // A commit equal to the current preedit sends the text exactly once,
        // then clears it; the old preedit is not flushed a second time.
        let commit = map_input_handler(&mut ime, replace("你"));
        assert_eq!(commit, TerminalInputAction::SendText("你".into()));
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");

        // A non-None replacement_range is still just committed text to the
        // terminal, which has no editable document buffer (Windows always
        // passes None; carried for fidelity).
        let _ = map_input_handler(&mut ime, mark("hao"));
        let committed = map_input_handler(
            &mut ime,
            ImeHandlerEvent::ReplaceText {
                replacement_range: Some(0..2),
                text: "好".into(),
            },
        );
        assert_eq!(committed, TerminalInputAction::SendText("好".into()));
        assert!(!ime.is_composing());
        // Unmark after a commit is a harmless no-op.
        assert_eq!(
            map_input_handler(&mut ime, ImeHandlerEvent::UnmarkText),
            TerminalInputAction::None
        );
        assert!(!ime.is_composing());
    }

    #[test]
    fn ime_handler_commits_without_preedit_are_forwarded_and_identical_commits_are_not_deduped() {
        let mut ime = ImeState::new();
        // An IME may commit punctuation directly; WM_CHAR and GPUI's
        // dispatch_input also arrive as replace_text without any prior mark.
        assert_eq!(
            map_input_handler(&mut ime, replace("，")),
            TerminalInputAction::SendText("，".into())
        );
        // Typing "a" twice, or committing the same candidate twice, must both
        // be sent: identical adjacent commits are legal, so the adapter never
        // dedupes by content (dedupe is the keydown/WM_CHAR boundary rule in
        // `claims_keydown`).
        assert_eq!(
            map_input_handler(&mut ime, replace("a")),
            TerminalInputAction::SendText("a".into())
        );
        assert_eq!(
            map_input_handler(&mut ime, replace("a")),
            TerminalInputAction::SendText("a".into())
        );
        // Commit equal to the tracked preedit still sends once.
        assert_eq!(
            map_input_handler(&mut ime, mark("a")),
            TerminalInputAction::None
        );
        assert_eq!(
            map_input_handler(&mut ime, replace("a")),
            TerminalInputAction::SendText("a".into())
        );
        assert!(!ime.is_composing());
        // Multi-codepoint / emoji / combining text passes through verbatim as
        // raw UTF-8 (the Host sends the bytes as-is).
        for text in ["👩‍💻", "e\u{301}", "日本語のテキスト"] {
            assert_eq!(
                map_input_handler(&mut ime, replace(text)),
                TerminalInputAction::SendText(text.to_owned()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn ime_commit_adapter_fails_closed_and_drops_composition_for_other_input_owners() {
        let mut ime = ImeCommitAdapter::new();
        assert!(!ime.accepts_text());
        assert_eq!(ime.preedit(), "");
        assert!(!ime.is_composing());
        // Default is fail closed: even a commit is dropped.
        assert_eq!(ime.handle(mark("ni")), TerminalInputAction::None);
        assert_eq!(ime.handle(replace("你")), TerminalInputAction::None);
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");

        // Enabling the gate sends nothing by itself.
        ime.set_accepts_text(true);
        assert!(ime.accepts_text());
        assert_eq!(ime.handle(mark("ni")), TerminalInputAction::None);
        assert!(ime.is_composing());
        assert_eq!(ime.preedit(), "ni");
        assert_eq!(
            ime.handle(replace("你")),
            TerminalInputAction::SendText("你".into())
        );
        assert!(!ime.is_composing());

        // Quick Connect overlay opens mid-composition: gate off discards the
        // preedit, and a stale commit/clear delivered to the terminal's
        // handler afterwards is dropped.
        ime.set_accepts_text(true);
        let _ = ime.handle(mark("nihao"));
        assert!(ime.is_composing());
        ime.set_accepts_text(false);
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.handle(replace("你好")), TerminalInputAction::None);
        assert_eq!(
            ime.handle(ImeHandlerEvent::UnmarkText),
            TerminalInputAction::None
        );

        // Back on the terminal: only new text after re-enabling is sent; the
        // old preedit was already dropped and cannot be resurrected by a
        // trailing empty mark/unmark/empty replace.
        ime.set_accepts_text(true);
        assert_eq!(ime.handle(mark("")), TerminalInputAction::None);
        assert_eq!(
            ime.handle(ImeHandlerEvent::UnmarkText),
            TerminalInputAction::None
        );
        assert_eq!(ime.handle(replace("")), TerminalInputAction::None);
        assert_eq!(ime.handle(mark("hao")), TerminalInputAction::None);
        assert_eq!(ime.preedit(), "hao");
        assert_eq!(
            ime.handle(replace("好")),
            TerminalInputAction::SendText("好".into())
        );
        assert!(!ime.is_composing());

        // Turning the gate off while composing discards it; turning it back
        // on cannot commit the discarded text.
        let _ = ime.handle(mark("x"));
        ime.set_accepts_text(false);
        ime.set_accepts_text(true);
        assert!(!ime.is_composing());
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.handle(replace("")), TerminalInputAction::None);
    }

    #[test]
    fn platform_paste_stays_on_the_host_paste_path_and_ctrl_v_remains_a_keydown_paste() {
        // EntityInputHandler::paste(item) (platform-initiated paste): plain
        // text uses the same Host call as Ctrl+V; non-text items do nothing
        // and must NOT fall back to the Host's own clipboard buffer.
        assert_eq!(
            handler_paste_ui_call(Some("ls\r")),
            Some(("paste_text_into_terminal", json!(["ls\r"])))
        );
        assert_eq!(
            handler_paste_ui_call(Some("")),
            Some(("paste_text_into_terminal", json!([""])))
        );
        assert_eq!(handler_paste_ui_call(None), None);

        // Ctrl+V / Ctrl+Shift+V stay keydown -> Paste (local action, no UI
        // call; the caller reads the OS clipboard and uses `paste_ui_call`),
        // never `replace_text_in_range` / a raw SendText commit.
        let mut v = key("v");
        v.ctrl = true;
        let paste = map_key(&state(), &v);
        assert_eq!(paste, TerminalInputAction::Paste);
        assert_eq!(paste.to_ui_call(), None);
        assert!(claims_keydown(&state(), &v));
        let mut shift_v = v;
        shift_v.shift = true;
        assert_eq!(map_key(&state(), &shift_v), TerminalInputAction::Paste);
        // A plain `v` is still typed through the keydown path.
        assert_eq!(send(&map_key(&state(), &key_char("v", "v"))).0, "v");
    }

    #[test]
    fn local_shell_escape_chord_is_only_ctrl_alt_right_bracket() {
        assert!(is_local_shell_escape_chord("]", true, true, false, false));
        // Every other modifier combination / key stays untouched.
        for (key, ctrl, alt, shift, meta) in [
            ("]", true, false, false, false),
            ("]", false, true, false, false),
            ("]", true, true, true, false),
            ("}", true, true, false, false),
            ("]", true, true, false, true),
            ("[", true, true, false, false),
            ("q", true, true, false, false),
        ] {
            assert!(
                !is_local_shell_escape_chord(key, ctrl, alt, shift, meta),
                "must not match {key} ctrl={ctrl} alt={alt} shift={shift} meta={meta}"
            );
        }
    }
}

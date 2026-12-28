//! Native modeless **Keyboard Shortcuts** tool window.
//!
//! One surface for the whole shortcut system: overview, search, context
//! filter, record, clear, conflict replacement and reset. It sends only the
//! Host `set_keymap_binding` / `reset_keymap_binding(s)` UiCalls and displays
//! the next Host projection; nothing is changed optimistically
//! (docs/design/shortcuts.md §6).

use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::shortcuts::{
    binding_spec, command_spec, BindingState, KeyChord, ResolvedBinding, ResolvedKeymap,
    ShortcutScope,
};
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role,
    ScrollHandle, SharedString, Stateful, Window,
};

/// Native window content size, also used by `tool_window.rs`.
pub(crate) const SHORTCUTS_WINDOW_WIDTH: f32 = 880.0;
pub(crate) const SHORTCUTS_WINDOW_HEIGHT: f32 = 600.0;

/// Filter pills at the top of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutsFilter {
    All,
    Scope(ShortcutScope),
    Unset,
}

impl ShortcutsFilter {
    pub const ALL: [ShortcutsFilter; 6] = [
        ShortcutsFilter::All,
        ShortcutsFilter::Scope(ShortcutScope::App),
        ShortcutsFilter::Scope(ShortcutScope::Window),
        ShortcutsFilter::Scope(ShortcutScope::Terminal),
        ShortcutsFilter::Scope(ShortcutScope::Dock),
        ShortcutsFilter::Unset,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ShortcutsFilter::All => "All",
            ShortcutsFilter::Scope(scope) => scope.label(),
            ShortcutsFilter::Unset => "Unset",
        }
    }

    #[must_use]
    pub fn matches(self, binding: &ResolvedBinding) -> bool {
        match self {
            ShortcutsFilter::All => true,
            ShortcutsFilter::Scope(scope) => binding.spec.scope == scope,
            ShortcutsFilter::Unset => binding.chord.is_none(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutsFocus {
    Filter,
    Search,
    List,
    Record,
    Clear,
    Restore,
    ResetAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingConflict {
    pub target_binding_id: String,
    pub chord: KeyChord,
    pub conflict_binding_ids: Vec<String>,
}

#[derive(Debug)]
pub struct ShortcutsWindowState {
    pub open: bool,
    pub query: String,
    pub query_caret: Caret,
    pub filter: ShortcutsFilter,
    pub focus: ShortcutsFocus,
    /// Index into the currently filtered row list (clamped on render/key).
    pub selected: usize,
    pub recording: Option<String>,
    pub pending_conflict: Option<PendingConflict>,
    pub reset_confirm: bool,
    pub scroll: ScrollHandle,
}

impl Default for ShortcutsWindowState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            query_caret: Caret::default(),
            filter: ShortcutsFilter::All,
            focus: ShortcutsFocus::Search,
            selected: 0,
            recording: None,
            pending_conflict: None,
            reset_confirm: false,
            scroll: ScrollHandle::new(),
        }
    }
}

impl ShortcutsWindowState {
    /// Open/reset the window state (called by `with_tool`).
    pub fn open(&mut self) {
        *self = Self {
            open: true,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        self.open = false;
        self.recording = None;
        self.pending_conflict = None;
        self.reset_confirm = false;
    }

    /// Rows visible for the current query/filter, as indices into
    /// `ResolvedKeymap::bindings()`.
    #[must_use]
    pub fn visible_indices(&self, keymap: &ResolvedKeymap) -> Vec<usize> {
        visible_binding_indices(keymap, &self.query, self.filter)
    }

    #[must_use]
    pub fn visible_count(&self, keymap: &ResolvedKeymap) -> usize {
        self.visible_indices(keymap).len()
    }

    /// Selected binding, clamped to the visible list.
    #[must_use]
    pub fn selected_binding<'a>(&self, keymap: &'a ResolvedKeymap) -> Option<&'a ResolvedBinding> {
        let indices = self.visible_indices(keymap);
        if indices.is_empty() {
            return None;
        }
        let index = indices[self.selected.min(indices.len() - 1)];
        keymap.bindings().get(index)
    }

    /// Clamp the selected row after the filter/query changes.
    pub fn clamp_selection(&mut self, keymap: &ResolvedKeymap) {
        let len = self.visible_count(keymap);
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(len - 1);
        }
    }

    pub fn set_filter(&mut self, filter: ShortcutsFilter, keymap: &ResolvedKeymap) {
        self.filter = filter;
        self.selected = 0;
        self.reset_confirm = false;
        self.clamp_selection(keymap);
    }

    pub fn set_query(&mut self, query: String, keymap: &ResolvedKeymap) {
        self.query = query;
        self.query_caret.clamp(&self.query);
        self.selected = 0;
        self.reset_confirm = false;
        self.clamp_selection(keymap);
    }

    pub fn move_selection(&mut self, keymap: &ResolvedKeymap, delta: isize) {
        let len = self.visible_count(keymap);
        if len == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected.min(len - 1) as isize;
        self.selected = (current + delta).clamp(0, len as isize - 1) as usize;
        self.reset_confirm = false;
    }

    pub fn move_selection_to(&mut self, keymap: &ResolvedKeymap, index: usize) {
        let len = self.visible_count(keymap);
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = index.min(len - 1);
        }
        self.reset_confirm = false;
    }

    /// Whether any override (custom chord or explicit clear) exists.
    #[must_use]
    pub fn has_overrides(&self, keymap: &ResolvedKeymap) -> bool {
        keymap
            .bindings()
            .iter()
            .any(|binding| matches!(binding.state, BindingState::Custom | BindingState::Cleared))
    }

    /// Enabled focus stops in Tab order.
    #[must_use]
    pub fn focus_stops(&self, keymap: &ResolvedKeymap) -> Vec<ShortcutsFocus> {
        if self.recording.is_some() || self.pending_conflict.is_some() || self.reset_confirm {
            return Vec::new();
        }
        let mut stops = vec![ShortcutsFocus::Search];
        if !self.visible_indices(keymap).is_empty() {
            stops.push(ShortcutsFocus::List);
        }
        if let Some(binding) = self.selected_binding(keymap) {
            if binding.spec.recordable {
                stops.push(ShortcutsFocus::Record);
            }
            if binding.chord.is_some() {
                stops.push(ShortcutsFocus::Clear);
            }
            if matches!(binding.state, BindingState::Custom | BindingState::Cleared) {
                stops.push(ShortcutsFocus::Restore);
            }
        }
        if self.has_overrides(keymap) {
            stops.push(ShortcutsFocus::ResetAll);
        }
        stops.push(ShortcutsFocus::Filter);
        stops
    }

    /// Move focus to the next/previous enabled stop (wrapping).
    pub fn step_focus(&mut self, keymap: &ResolvedKeymap, forward: bool) {
        let stops = self.focus_stops(keymap);
        if stops.is_empty() {
            return;
        }
        let position = stops
            .iter()
            .position(|stop| *stop == self.focus)
            .unwrap_or(0);
        let next = if forward {
            (position + 1) % stops.len()
        } else if position == 0 {
            stops.len() - 1
        } else {
            position - 1
        };
        self.focus = stops[next];
        self.clamp_selection(keymap);
    }
}

/// Filtered row indices for `query` (case-insensitive tokens, matches command
/// label in either language, command id, scope, chord text) and `filter`.
#[must_use]
pub fn visible_binding_indices(
    keymap: &ResolvedKeymap,
    query: &str,
    filter: ShortcutsFilter,
) -> Vec<usize> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|token| token.to_lowercase())
        .collect();
    keymap
        .bindings()
        .iter()
        .enumerate()
        .filter(|(_, binding)| filter.matches(binding))
        .filter(|(_, binding)| {
            if tokens.is_empty() {
                return true;
            }
            let command = command_spec(binding.spec.command);
            let label_en = command
                .map(|spec| spec.label)
                .unwrap_or(binding.spec.command);
            let label_local = i18n::t(label_en);
            let scope_local = i18n::t(binding.spec.scope.label());
            let chord = binding
                .chord
                .as_ref()
                .map(KeyChord::display)
                .unwrap_or_default();
            let haystack = format!(
                "{label_local} {label_en} {} {} {scope_local} {chord}",
                binding.spec.command,
                binding.spec.scope.id()
            )
            .to_lowercase();
            tokens.iter().all(|token| haystack.contains(token))
        })
        .map(|(index, _)| index)
        .collect()
}

/// Convert the live keydown into a recordable chord. Pure modifier presses,
/// AltGr character input, Win/meta chords (OS-owned) and plain typing keys are
/// rejected; Esc is handled by the caller as "cancel recording".
#[must_use]
pub fn recorded_chord(ev: &KeyDownEvent) -> Option<KeyChord> {
    let modifiers = ev.keystroke.modifiers;
    if modifiers.function || modifiers.platform {
        return None;
    }
    if modifiers.control
        && modifiers.alt
        && (ev.prefer_character_input
            || ev
                .keystroke
                .key_char
                .as_deref()
                .is_some_and(|text| !text.is_empty()))
    {
        return None;
    }
    let chord = KeyChord::from_key(
        &ev.keystroke.key,
        modifiers.control,
        modifiers.shift,
        modifiers.alt,
        false,
    )?;
    chord.is_recordable().then_some(chord)
}

fn command_label(binding: &ResolvedBinding) -> String {
    let label = command_spec(binding.spec.command)
        .map(|spec| spec.label)
        .unwrap_or(binding.spec.command);
    i18n::t(label).to_owned()
}

fn state_label(binding: &ResolvedBinding) -> &'static str {
    match binding.state {
        BindingState::Default => i18n::t("Default"),
        BindingState::Custom => i18n::t("Changed"),
        BindingState::Cleared => i18n::t("Cleared"),
        BindingState::Unset => i18n::t("Unset"),
    }
}

fn binding_status(binding: &ResolvedBinding, keymap: &ResolvedKeymap) -> String {
    if let Some(chord) = &binding.chord {
        if !keymap.conflicts_for(binding.spec.id, chord).is_empty() {
            return i18n::t("Conflict").to_owned();
        }
        if keymap.inactive_in_terminal(binding) {
            return i18n::t("Inactive in terminal").to_owned();
        }
    }
    state_label(binding).to_owned()
}

fn chord_text(binding: &ResolvedBinding) -> String {
    binding
        .chord
        .as_ref()
        .map(KeyChord::display)
        .unwrap_or_else(|| i18n::t("Not set").to_owned())
}

impl ShellView {
    /// Open/reset the local Keyboard Shortcuts window state (tool window).
    pub(crate) fn shortcuts_dialog_visible(&self) -> bool {
        self.shortcuts_dialog.open
    }

    fn close_shortcuts_dialog(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_dialog.close();
        cx.notify();
    }

    fn shortcuts_selected_binding(&self) -> Option<super::shortcuts::BindingSpec> {
        let binding = self.shortcuts_dialog.selected_binding(&self.state.keymap)?;
        Some(binding.spec)
    }

    fn shortcuts_dispatch_set(
        &mut self,
        binding_id: &str,
        chord: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(
            ShellAction::HostUiCall {
                method: "set_keymap_binding",
                args: vec![
                    HostArg::Str(binding_id.to_owned()),
                    HostArg::Str(chord.to_owned()),
                ],
            },
            window,
            cx,
        );
    }

    fn shortcuts_dispatch_reset(
        &mut self,
        binding_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(
            ShellAction::HostUiCall {
                method: "reset_keymap_binding",
                args: vec![HostArg::Str(binding_id.to_owned())],
            },
            window,
            cx,
        );
    }

    fn shortcuts_dispatch_reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(
            ShellAction::HostUiCall {
                method: "reset_keymap_bindings",
                args: Vec::new(),
            },
            window,
            cx,
        );
    }

    fn shortcuts_start_recording(&mut self, cx: &mut Context<Self>) {
        let Some(spec) = self.shortcuts_selected_binding() else {
            return;
        };
        if !spec.recordable {
            return;
        }
        self.shortcuts_dialog.recording = Some(spec.id.to_owned());
        self.shortcuts_dialog.pending_conflict = None;
        self.shortcuts_dialog.reset_confirm = false;
        cx.notify();
    }

    fn shortcuts_record_chord(
        &mut self,
        chord: KeyChord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(binding_id) = self.shortcuts_dialog.recording.clone() else {
            return;
        };
        self.shortcuts_dialog.recording = None;
        let conflicts: Vec<String> = self
            .state
            .keymap
            .conflicts_for(&binding_id, &chord)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if conflicts.is_empty() {
            self.shortcuts_dispatch_set(&binding_id, &chord.canonical(), window, cx);
        } else {
            self.shortcuts_dialog.pending_conflict = Some(PendingConflict {
                target_binding_id: binding_id,
                chord,
                conflict_binding_ids: conflicts,
            });
        }
        cx.notify();
    }

    fn shortcuts_confirm_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.shortcuts_dialog.pending_conflict.take() else {
            return;
        };
        for id in &pending.conflict_binding_ids {
            self.shortcuts_dispatch_set(id, "", window, cx);
        }
        self.shortcuts_dispatch_set(
            &pending.target_binding_id,
            &pending.chord.canonical(),
            window,
            cx,
        );
        self.shortcuts_dialog.reset_confirm = false;
        cx.notify();
    }

    fn shortcuts_clear_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.shortcuts_selected_binding() else {
            return;
        };
        let active = self
            .shortcuts_dialog
            .selected_binding(&self.state.keymap)
            .is_some_and(|binding| binding.chord.is_some());
        if !active {
            return;
        }
        self.shortcuts_dispatch_set(spec.id, "", window, cx);
        self.shortcuts_dialog.reset_confirm = false;
        cx.notify();
    }

    fn shortcuts_restore_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.shortcuts_selected_binding() else {
            return;
        };
        let overridden = self
            .shortcuts_dialog
            .selected_binding(&self.state.keymap)
            .is_some_and(|binding| {
                matches!(binding.state, BindingState::Custom | BindingState::Cleared)
            });
        if !overridden {
            return;
        }
        self.shortcuts_dispatch_reset(spec.id, window, cx);
        self.shortcuts_dialog.reset_confirm = false;
        cx.notify();
    }

    /// Activate the focused stop (Enter/Space or mouse click).
    fn activate_shortcuts_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shortcuts_dialog.focus {
            ShortcutsFocus::Search | ShortcutsFocus::Filter | ShortcutsFocus::List => {}
            ShortcutsFocus::Record => self.shortcuts_start_recording(cx),
            ShortcutsFocus::Clear => self.shortcuts_clear_selected(window, cx),
            ShortcutsFocus::Restore => self.shortcuts_restore_selected(window, cx),
            ShortcutsFocus::ResetAll => {
                if self.shortcuts_dialog.reset_confirm {
                    self.shortcuts_dialog.reset_confirm = false;
                    self.shortcuts_dispatch_reset_all(window, cx);
                } else {
                    self.shortcuts_dialog.reset_confirm = true;
                    cx.notify();
                }
            }
        }
    }

    fn shortcuts_step_filter(&mut self, forward: bool, cx: &mut Context<Self>) {
        let current = ShortcutsFilter::ALL
            .iter()
            .position(|filter| *filter == self.shortcuts_dialog.filter)
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % ShortcutsFilter::ALL.len()
        } else if current == 0 {
            ShortcutsFilter::ALL.len() - 1
        } else {
            current - 1
        };
        self.shortcuts_dialog
            .set_filter(ShortcutsFilter::ALL[next], &self.state.keymap);
        cx.notify();
    }

    fn shortcuts_insert_search_text(&mut self, text: &str, cx: &mut Context<Self>) {
        // Single-line search: drop control characters and newlines.
        let mut changed = false;
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            let mut buf = [0u8; 4];
            let piece = ch.encode_utf8(&mut buf);
            if text_edit::insert(
                &mut self.shortcuts_dialog.query,
                &mut self.shortcuts_dialog.query_caret,
                piece,
            ) {
                changed = true;
            }
        }
        if changed {
            self.shortcuts_dialog
                .query_caret
                .clamp(&self.shortcuts_dialog.query);
            self.shortcuts_dialog.selected = 0;
            self.shortcuts_dialog.reset_confirm = false;
            self.shortcuts_dialog.clamp_selection(&self.state.keymap);
            cx.notify();
        }
    }

    fn shortcuts_edit_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let ctrl = modifiers.control && !modifiers.alt && !modifiers.platform;
        let letter = |target: char| {
            let target = target.to_string();
            keystroke.key.eq_ignore_ascii_case(&target)
                || keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
        };
        if ctrl {
            if letter('v') {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.shortcuts_insert_search_text(&text, cx);
                }
                return true;
            }
            if letter('a') {
                text_edit::select_all(
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                );
                cx.notify();
                return true;
            }
            if letter('c') {
                if let Some(text) = self
                    .shortcuts_dialog
                    .query_caret
                    .selection(&self.shortcuts_dialog.query)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                }
                return true;
            }
            if letter('x') {
                let cut = text_edit::cut(
                    &mut self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                );
                if let Some(text) = cut {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                self.shortcuts_dialog.selected = 0;
                self.shortcuts_dialog.clamp_selection(&self.state.keymap);
                cx.notify();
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
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                    motion,
                    modifiers.shift,
                ) {
                    cx.notify();
                }
                return true;
            }
            return true;
        }
        if modifiers.alt || modifiers.platform {
            return true;
        }
        match keystroke.key.as_str() {
            "backspace" | "bs" => {
                if text_edit::backspace(
                    &mut self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                ) {
                    self.shortcuts_dialog.selected = 0;
                    self.shortcuts_dialog.clamp_selection(&self.state.keymap);
                    cx.notify();
                }
                true
            }
            "delete" | "del" => {
                if text_edit::delete(
                    &mut self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                ) {
                    self.shortcuts_dialog.selected = 0;
                    self.shortcuts_dialog.clamp_selection(&self.state.keymap);
                    cx.notify();
                }
                true
            }
            "left" | "arrowleft" | "arrow_left" => {
                let _ = text_edit::move_caret(
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                    Motion::Left,
                    modifiers.shift,
                );
                cx.notify();
                true
            }
            "right" | "arrowright" | "arrow_right" => {
                let _ = text_edit::move_caret(
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                    Motion::Right,
                    modifiers.shift,
                );
                cx.notify();
                true
            }
            "home" => {
                let _ = text_edit::move_caret(
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                    Motion::Home,
                    modifiers.shift,
                );
                cx.notify();
                true
            }
            "end" => {
                let _ = text_edit::move_caret(
                    &self.shortcuts_dialog.query,
                    &mut self.shortcuts_dialog.query_caret,
                    Motion::End,
                    modifiers.shift,
                );
                cx.notify();
                true
            }
            _ => false,
        }
    }

    /// Keydown handler for the Keyboard Shortcuts tool window. Consumes every
    /// key while open (never leaks to main window/terminal).
    pub(crate) fn handle_shortcuts_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.shortcuts_dialog.open {
            return false;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();
        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;

        // 1) Recording: Esc cancels, the next valid chord is recorded.
        if self.shortcuts_dialog.recording.is_some() {
            if plain && matches!(key, "escape" | "esc") {
                self.shortcuts_dialog.recording = None;
                cx.notify();
                return true;
            }
            if let Some(chord) = recorded_chord(ev) {
                self.shortcuts_record_chord(chord, window, cx);
            }
            return true;
        }

        // 2) Conflict confirmation: Esc cancels, Enter/Space replaces.
        if self.shortcuts_dialog.pending_conflict.is_some() {
            if plain && matches!(key, "escape" | "esc") {
                self.shortcuts_dialog.pending_conflict = None;
                cx.notify();
            } else if plain && matches!(key, "enter" | "return" | "space") {
                self.shortcuts_confirm_replace(window, cx);
            }
            return true;
        }

        // 3) Reset-all inline confirmation: Esc cancels, Enter/Space confirms.
        if self.shortcuts_dialog.reset_confirm {
            if plain && matches!(key, "escape" | "esc") {
                self.shortcuts_dialog.reset_confirm = false;
                cx.notify();
            } else if plain && matches!(key, "enter" | "return" | "space") {
                self.shortcuts_dialog.reset_confirm = false;
                self.shortcuts_dispatch_reset_all(window, cx);
            }
            return true;
        }

        // IME / platform committed text only edits the search field.
        if keystroke.key == "ime-commit" {
            if let (ShortcutsFocus::Search, Some(text)) =
                (self.shortcuts_dialog.focus, keystroke.key_char.as_deref())
            {
                self.shortcuts_insert_search_text(text, cx);
            }
            return true;
        }
        // Dead keys / compose starts follow the other text fields: AltGr
        // appends only a produced character; other compose starts are swallowed.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let (Some(text), ShortcutsFocus::Search) = (text, self.shortcuts_dialog.focus) {
                self.shortcuts_insert_search_text(text, cx);
            }
            return true;
        }

        // Global modal keys first: Tab cycles focus; Esc closes.
        if plain && key == "tab" {
            self.shortcuts_dialog
                .step_focus(&self.state.keymap, !modifiers.shift);
            cx.notify();
            return true;
        }
        if plain && matches!(key, "escape" | "esc") {
            self.close_shortcuts_dialog(cx);
            return true;
        }

        match self.shortcuts_dialog.focus {
            ShortcutsFocus::Search => {
                if self.shortcuts_edit_key(ev, cx) {
                    return true;
                }
                let printable = keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|text| !text.is_empty());
                if !modifiers.control && !modifiers.alt && !modifiers.platform {
                    if let Some(text) = keystroke.key_char.as_deref() {
                        if !text.is_empty() {
                            self.shortcuts_insert_search_text(text, cx);
                            return true;
                        }
                    }
                    if keystroke.key.chars().count() == 1 && !printable {
                        let ch = keystroke.key.chars().next().unwrap_or_default();
                        let text = if modifiers.shift {
                            ch.to_ascii_uppercase().to_string()
                        } else {
                            ch.to_string()
                        };
                        self.shortcuts_insert_search_text(&text, cx);
                        return true;
                    }
                }
                // Remaining keys are swallowed while the window owns input.
                true
            }
            ShortcutsFocus::Filter => {
                if plain && matches!(key, "left" | "arrowleft" | "arrow_left") {
                    self.shortcuts_step_filter(false, cx);
                } else if plain && matches!(key, "right" | "arrowright" | "arrow_right") {
                    self.shortcuts_step_filter(true, cx);
                } else if plain && matches!(key, "home") {
                    self.shortcuts_dialog
                        .set_filter(ShortcutsFilter::ALL[0], &self.state.keymap);
                    cx.notify();
                } else if plain && matches!(key, "end") {
                    self.shortcuts_dialog.set_filter(
                        ShortcutsFilter::ALL[ShortcutsFilter::ALL.len() - 1],
                        &self.state.keymap,
                    );
                    cx.notify();
                } else if plain && matches!(key, "enter" | "return" | "space") {
                    self.shortcuts_step_filter(true, cx);
                }
                true
            }
            ShortcutsFocus::List => {
                if plain {
                    match key {
                        "up" | "arrowup" | "arrow_up" => {
                            self.shortcuts_dialog.move_selection(&self.state.keymap, -1);
                            cx.notify();
                            return true;
                        }
                        "down" | "arrowdown" | "arrow_down" => {
                            self.shortcuts_dialog.move_selection(&self.state.keymap, 1);
                            cx.notify();
                            return true;
                        }
                        "home" => {
                            self.shortcuts_dialog
                                .move_selection_to(&self.state.keymap, 0);
                            cx.notify();
                            return true;
                        }
                        "end" => {
                            let last = self
                                .shortcuts_dialog
                                .visible_count(&self.state.keymap)
                                .saturating_sub(1);
                            self.shortcuts_dialog
                                .move_selection_to(&self.state.keymap, last);
                            cx.notify();
                            return true;
                        }
                        "pageup" | "page_up" => {
                            self.shortcuts_dialog.move_selection(&self.state.keymap, -8);
                            cx.notify();
                            return true;
                        }
                        "pagedown" | "page_down" => {
                            self.shortcuts_dialog.move_selection(&self.state.keymap, 8);
                            cx.notify();
                            return true;
                        }
                        "enter" | "return" => {
                            self.shortcuts_start_recording(cx);
                            return true;
                        }
                        "space" => {
                            self.shortcuts_start_recording(cx);
                            return true;
                        }
                        _ => {}
                    }
                }
                let printable = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && (keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|text| !text.is_empty())
                        || keystroke.key.chars().count() == 1);
                if printable {
                    self.shortcuts_dialog.focus = ShortcutsFocus::Search;
                    if let Some(text) = keystroke.key_char.as_deref().filter(|t| !t.is_empty()) {
                        self.shortcuts_insert_search_text(text, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let ch = keystroke.key.chars().next().unwrap_or_default();
                        let text = if modifiers.shift {
                            ch.to_ascii_uppercase().to_string()
                        } else {
                            ch.to_string()
                        };
                        self.shortcuts_insert_search_text(&text, cx);
                    }
                }
                true
            }
            ShortcutsFocus::Record
            | ShortcutsFocus::Clear
            | ShortcutsFocus::Restore
            | ShortcutsFocus::ResetAll => {
                if plain && matches!(key, "enter" | "return" | "space") {
                    self.activate_shortcuts_focus(window, cx);
                }
                true
            }
        }
    }

    /// Render the full-bleed native tool-window content (native titlebar is the
    /// only titlebar). `None` while closed.
    pub(crate) fn shortcuts_dialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.shortcuts_dialog.open {
            return None;
        }
        let keymap = self.state.keymap.clone();
        let query = self.shortcuts_dialog.query.clone();
        let caret = self.shortcuts_dialog.query_caret;
        let filter = self.shortcuts_dialog.filter;
        let focus = self.shortcuts_dialog.focus;
        let selected = self.shortcuts_dialog.selected;
        let visible = self.shortcuts_dialog.visible_indices(&keymap);
        let selected_binding = self.shortcuts_dialog.selected_binding(&keymap).cloned();
        let recording_id = self.shortcuts_dialog.recording.clone();
        let pending_conflict = self.shortcuts_dialog.pending_conflict.clone();
        let reset_confirm = self.shortcuts_dialog.reset_confirm;
        let query_focused = focus == ShortcutsFocus::Search;

        // --- Header: title + count ------------------------------------------
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(i18n::t("Keyboard Shortcuts")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(format!(
                        "{} / {}",
                        visible.len(),
                        keymap.bindings().len()
                    ))),
            );

        // --- Filter pills ----------------------------------------------------
        let mut filters = div()
            .id("shortcuts-filter-row")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .w_full()
            .flex_none();
        for candidate in ShortcutsFilter::ALL {
            let active = candidate == filter;
            let filter_focused = focus == ShortcutsFocus::Filter && active;
            filters = filters.child(
                div()
                    .id(SharedString::from(format!(
                        "shortcuts-filter-{}",
                        candidate.label()
                    )))
                    .role(Role::Button)
                    .aria_label(i18n::t(candidate.label()))
                    .h(px(24.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(if filter_focused {
                        theme.focus_ring
                    } else if active {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .bg(if active {
                        theme.accent_soft
                    } else {
                        theme.control_bg
                    })
                    .text_xs()
                    .text_color(if active {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.control_hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.shortcuts_dialog.focus = ShortcutsFocus::Filter;
                            this.shortcuts_dialog
                                .set_filter(candidate, &this.state.keymap);
                            cx.notify();
                        }),
                    )
                    .child(i18n::t(candidate.label())),
            );
        }

        // --- Search field ----------------------------------------------------
        let placeholder = i18n::t("Search commands or keys");
        let field = div()
            .id("shortcuts-search")
            .role(Role::TextInput)
            .aria_label(i18n::t("Search commands or keys"))
            .aria_placeholder(placeholder)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .min_h(px(30.0))
            .px_3()
            .rounded_md()
            .bg(theme.input_bg)
            .border_1()
            .border_color(if query_focused {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.shortcuts_dialog.focus = ShortcutsFocus::Search;
                    this.shortcuts_dialog.query_caret = Caret::end_of(&this.shortcuts_dialog.query);
                    cx.notify();
                }),
            )
            .child(icons::icon("search", icons::ICON_SM, theme.text_muted))
            .child(if query.is_empty() {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(placeholder)
            } else if query_focused {
                text_edit::line_with_caret(
                    &query,
                    caret,
                    13.5,
                    theme.text_primary,
                    theme.accent,
                    gpui::Rgba {
                        a: 0.32,
                        ..theme.accent
                    },
                )
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(query.clone()))
            });

        // --- List rows -------------------------------------------------------
        let list_scroll = self.shortcuts_dialog.scroll.clone();
        let mut list = div()
            .id("shortcuts-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h_0()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_y_scroll()
            .track_scroll(&list_scroll);

        if visible.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(i18n::t("No matching commands")),
            );
        } else {
            for (row_index, binding_index) in visible.iter().enumerate() {
                let Some(binding) = keymap.bindings().get(*binding_index) else {
                    continue;
                };
                let label = command_label(binding);
                let scope_label = i18n::t(binding.spec.scope.label());
                let chord = chord_text(binding);
                let status = binding_status(binding, &keymap);
                let is_selected = row_index == selected.min(visible.len() - 1);
                let list_focused = focus == ShortcutsFocus::List;
                let recording_here = recording_id.as_deref() == Some(binding.spec.id);
                let status_color = if status == i18n::t("Conflict") {
                    theme.critical
                } else if status == i18n::t("Inactive in terminal") {
                    theme.caution
                } else {
                    theme.text_muted
                };
                let aria = SharedString::from(format!("{label}, {scope_label}, {chord}, {status}"));
                let row = div()
                    .id(SharedString::from(format!("shortcut-row-{binding_index}")))
                    .role(Role::ListItem)
                    .aria_label(aria)
                    .aria_selected(is_selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .h(px(30.0))
                    .px_2()
                    .rounded_sm()
                    .when(is_selected, |el| el.bg(theme.accent_soft))
                    .when(is_selected && list_focused, |el| {
                        el.border_1().border_color(theme.focus_ring)
                    })
                    .when(!is_selected, |el| {
                        el.hover(|style| style.bg(theme.hover_bg))
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.shortcuts_dialog.focus = ShortcutsFocus::List;
                            this.shortcuts_dialog
                                .move_selection_to(&this.state.keymap, row_index);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(theme.text_primary)
                            .child(SharedString::from(label)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(170.0))
                            .truncate()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(scope_label.to_owned())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(140.0))
                            .text_xs()
                            .text_color(if binding.chord.is_some() {
                                theme.text_secondary
                            } else {
                                theme.text_muted
                            })
                            .child(SharedString::from(if recording_here {
                                format!("{}...", i18n::t("Press keys"))
                            } else {
                                chord
                            })),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(104.0))
                            .truncate()
                            .text_xs()
                            .text_color(status_color)
                            .child(SharedString::from(status)),
                    );
                list = list.child(row);
            }
        }

        // --- Bottom action bar ----------------------------------------------
        let selected_recordable = selected_binding
            .as_ref()
            .is_some_and(|binding| binding.spec.recordable);
        let can_clear = selected_binding
            .as_ref()
            .is_some_and(|binding| binding.chord.is_some());
        let can_restore = selected_binding.as_ref().is_some_and(|binding| {
            matches!(binding.state, BindingState::Custom | BindingState::Cleared)
        });
        let any_overrides = self.shortcuts_dialog.has_overrides(&keymap);

        // Left side: normal actions OR substate text/buttons.
        let mut left_actions = div().flex().flex_row().items_center().gap_2();
        let mut right_actions = div().flex().flex_row().items_center().gap_2();

        if recording_id.is_some() {
            left_actions = left_actions.child(
                div()
                    .text_sm()
                    .text_color(theme.text_secondary)
                    .child(i18n::t("Press a shortcut, Esc to cancel")),
            );
        } else if let Some(conflict) = &pending_conflict {
            let target_label = binding_spec(&conflict.target_binding_id)
                .and_then(|spec| command_spec(spec.command))
                .map(|spec| i18n::t(spec.label))
                .unwrap_or("?");
            let conflict_labels: Vec<String> = conflict
                .conflict_binding_ids
                .iter()
                .filter_map(|id| binding_spec(id))
                .filter_map(|spec| command_spec(spec.command))
                .map(|spec| i18n::t(spec.label).to_owned())
                .collect();
            let msg = format!(
                "{}: {} → {}. {}",
                i18n::t("Conflict"),
                conflict.chord.display(),
                target_label,
                conflict_labels.join(", ")
            );
            left_actions = left_actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .text_color(theme.critical)
                    .child(SharedString::from(msg)),
            );
            right_actions = right_actions
                .child(shortcuts_button(
                    "shortcuts-conflict-replace",
                    "Replace",
                    true,
                    true,
                    false,
                    theme,
                    cx,
                    |this, window, cx| this.shortcuts_confirm_replace(window, cx),
                ))
                .child(shortcuts_button(
                    "shortcuts-conflict-cancel",
                    "Cancel",
                    false,
                    true,
                    false,
                    theme,
                    cx,
                    |this, _window, cx| {
                        this.shortcuts_dialog.pending_conflict = None;
                        cx.notify();
                    },
                ));
        } else if reset_confirm {
            left_actions = left_actions.child(
                div()
                    .text_sm()
                    .text_color(theme.text_secondary)
                    .child(i18n::t("Reset all shortcuts to defaults?")),
            );
            right_actions = right_actions
                .child(shortcuts_button(
                    "shortcuts-reset-confirm",
                    "Reset All",
                    true,
                    true,
                    false,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.shortcuts_dialog.reset_confirm = false;
                        this.shortcuts_dispatch_reset_all(window, cx);
                    },
                ))
                .child(shortcuts_button(
                    "shortcuts-reset-cancel",
                    "Cancel",
                    false,
                    true,
                    false,
                    theme,
                    cx,
                    |this, _window, cx| {
                        this.shortcuts_dialog.reset_confirm = false;
                        cx.notify();
                    },
                ));
        } else {
            left_actions = left_actions
                .child(shortcuts_button(
                    "shortcuts-record",
                    "Record",
                    true,
                    selected_recordable,
                    focus == ShortcutsFocus::Record,
                    theme,
                    cx,
                    |this, _window, cx| this.shortcuts_start_recording(cx),
                ))
                .child(shortcuts_button(
                    "shortcuts-clear",
                    "Clear",
                    false,
                    can_clear,
                    focus == ShortcutsFocus::Clear,
                    theme,
                    cx,
                    |this, window, cx| this.shortcuts_clear_selected(window, cx),
                ))
                .child(shortcuts_button(
                    "shortcuts-restore",
                    "Restore Default",
                    false,
                    can_restore,
                    focus == ShortcutsFocus::Restore,
                    theme,
                    cx,
                    |this, window, cx| this.shortcuts_restore_selected(window, cx),
                ));
            right_actions = right_actions.child(shortcuts_button(
                "shortcuts-reset-all",
                "Reset All",
                false,
                any_overrides,
                focus == ShortcutsFocus::ResetAll,
                theme,
                cx,
                |this, _window, cx| {
                    this.shortcuts_dialog.reset_confirm = true;
                    cx.notify();
                },
            ));
        }

        let footer_note = div().text_xs().text_color(theme.text_muted).child(
            if let Some(binding) = &selected_binding {
                let chord = chord_text(binding);
                SharedString::from(format!("{} · {chord}", command_label(binding)))
            } else {
                SharedString::from("")
            },
        );

        let status_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .flex_none()
            .child(footer_note)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(left_actions)
                    .child(right_actions),
            );

        Some(
            div()
                .id("shortcuts-window")
                .size_full()
                .bg(theme.window_bg)
                .flex()
                .flex_col()
                .gap_2()
                .p(px(16.0))
                .child(header)
                .child(filters)
                .child(field)
                .child(list)
                .child(status_bar)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _window, cx| {
                        cx.stop_propagation();
                    }),
                ),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn shortcuts_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(i18n::t(label))
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(i18n::t(label));
    let base = if focused {
        base.border_1().border_color(theme.focus_ring)
    } else {
        base
    };
    if !enabled {
        return base
            .opacity(0.5)
            .text_color(theme.text_disabled)
            .cursor_not_allowed();
    }
    let button = if primary {
        base.bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover))
    } else {
        base.bg(theme.control_bg)
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
    };
    button.cursor_pointer().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, _ev, window, cx| {
            cx.stop_propagation();
            on_click(this, window, cx);
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::shortcuts::ResolvedKeymap;
    use std::collections::BTreeMap;
    use std::collections::BTreeSet;

    fn keymap() -> ResolvedKeymap {
        ResolvedKeymap::from_overrides(&BTreeMap::new())
    }

    #[test]
    fn filter_by_scope_and_unset() {
        let keymap = keymap();
        let app = visible_binding_indices(&keymap, "", ShortcutsFilter::Scope(ShortcutScope::App));
        assert!(app
            .iter()
            .any(|index| keymap.bindings()[*index].spec.id == "find.open@app"));
        assert!(app
            .iter()
            .all(|index| keymap.bindings()[*index].spec.scope == ShortcutScope::App));
        let terminal =
            visible_binding_indices(&keymap, "", ShortcutsFilter::Scope(ShortcutScope::Terminal));
        let ids: Vec<&str> = terminal
            .iter()
            .map(|index| keymap.bindings()[*index].spec.id)
            .collect();
        assert!(ids.contains(&"terminal.copy@terminal"));
        assert!(!ids.contains(&"find.open@app"));
        let unset = visible_binding_indices(&keymap, "", ShortcutsFilter::Unset);
        assert!(!unset.is_empty());
        assert!(unset
            .iter()
            .all(|index| keymap.bindings()[*index].chord.is_none()));
        let all = visible_binding_indices(&keymap, "", ShortcutsFilter::All);
        assert_eq!(all.len(), keymap.bindings().len());
    }

    #[test]
    fn search_matches_labels_ids_and_chords_case_insensitively() {
        let keymap = keymap();
        let by_label = visible_binding_indices(&keymap, "find", ShortcutsFilter::All);
        assert!(by_label
            .iter()
            .any(|index| keymap.bindings()[*index].spec.id == "find.open@app"));
        let by_chord = visible_binding_indices(&keymap, "ctrl+shift+f", ShortcutsFilter::All);
        assert!(by_chord
            .iter()
            .any(|index| keymap.bindings()[*index].spec.id == "find.open@app"));
        let by_id = visible_binding_indices(&keymap, "terminal.copy", ShortcutsFilter::All);
        assert_eq!(by_id.len(), 1);
        let multi = visible_binding_indices(&keymap, "terminal copy", ShortcutsFilter::All);
        assert_eq!(multi.len(), 1);
        assert!(visible_binding_indices(&keymap, "zzz-nope", ShortcutsFilter::All).is_empty());
    }

    #[test]
    fn selection_moves_clamp_and_filter_resets() {
        let mut state = ShortcutsWindowState::default();
        state.open();
        let keymap = keymap();
        let len = state.visible_count(&keymap);
        assert!(len > 3);
        state.selected = len - 1;
        state.move_selection(&keymap, 1);
        assert_eq!(state.selected, len - 1);
        state.move_selection(&keymap, -1);
        assert_eq!(state.selected, len - 2);
        state.move_selection_to(&keymap, 0);
        assert_eq!(state.selected, 0);
        state.move_selection(&keymap, -5);
        assert_eq!(state.selected, 0);
        state.set_query("zzz-nope".to_owned(), &keymap);
        assert_eq!(state.selected, 0);
        assert_eq!(state.visible_count(&keymap), 0);
        state.set_query(String::new(), &keymap);
        assert_eq!(state.visible_count(&keymap), len);
        let first = state.selected_binding(&keymap).expect("selection");
        assert!(first.spec.id.contains('@'));
    }

    #[test]
    fn focus_stops_skip_disabled_actions() {
        let mut state = ShortcutsWindowState::default();
        state.open();
        let keymap = keymap();
        // First row is an Alt+digit App binding with an active chord.
        let stops = state.focus_stops(&keymap);
        assert!(stops.contains(&ShortcutsFocus::Search));
        assert!(stops.contains(&ShortcutsFocus::List));
        assert!(stops.contains(&ShortcutsFocus::Record));
        assert!(stops.contains(&ShortcutsFocus::Clear));
        // No override yet: Restore/ResetAll are not stops.
        assert!(!stops.contains(&ShortcutsFocus::Restore));
        assert!(!stops.contains(&ShortcutsFocus::ResetAll));
        assert!(stops.contains(&ShortcutsFocus::Filter));
        state.focus = ShortcutsFocus::Search;
        state.step_focus(&keymap, true);
        assert_eq!(state.focus, ShortcutsFocus::List);
        state.step_focus(&keymap, false);
        assert_eq!(state.focus, ShortcutsFocus::Search);
        state.step_focus(&keymap, false);
        assert_eq!(state.focus, ShortcutsFocus::Filter);
    }

    #[test]
    fn explicit_clear_and_custom_enable_restore_and_reset_stops() {
        let mut overrides = BTreeMap::new();
        overrides.insert("find.open@window".to_owned(), String::new());
        overrides.insert("tools.logging.open@app".to_owned(), "ctrl-alt-l".to_owned());
        let keymap = ResolvedKeymap::from_overrides(&overrides);
        let mut state = ShortcutsWindowState::default();
        state.open();
        state.set_filter(ShortcutsFilter::All, &keymap);
        let indices = state.visible_indices(&keymap);
        let find_window = indices
            .iter()
            .position(|index| keymap.bindings()[*index].spec.id == "find.open@window")
            .expect("find window row");
        state.move_selection_to(&keymap, find_window);
        let binding = state.selected_binding(&keymap).unwrap();
        assert_eq!(binding.state, BindingState::Cleared);
        assert!(binding.chord.is_none());
        let stops = state.focus_stops(&keymap);
        assert!(stops.contains(&ShortcutsFocus::Restore));
        assert!(stops.contains(&ShortcutsFocus::ResetAll));
        assert!(!stops.contains(&ShortcutsFocus::Clear));
    }

    #[test]
    fn closing_clears_transient_edit_state() {
        let mut state = ShortcutsWindowState::default();
        state.open();
        state.recording = Some("find.open@app".to_owned());
        state.pending_conflict = Some(PendingConflict {
            target_binding_id: "find.open@app".to_owned(),
            chord: KeyChord::parse("ctrl-f").unwrap(),
            conflict_binding_ids: vec!["find.open@window".to_owned()],
        });
        state.reset_confirm = true;
        state.close();
        assert!(!state.open);
        assert!(state.recording.is_none());
        assert!(state.pending_conflict.is_none());
        assert!(!state.reset_confirm);
    }

    #[test]
    fn rows_are_stable_and_unique() {
        let keymap = keymap();
        let visible = visible_binding_indices(&keymap, "", ShortcutsFilter::All);
        let mut seen = BTreeSet::new();
        for index in visible {
            let id = keymap.bindings()[index].spec.id;
            assert!(seen.insert(id), "duplicate row id {id}");
        }
    }
}

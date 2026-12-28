//! Unified, app-local keyboard shortcut model.
//!
//! Design: `docs/design/shortcuts.md`. Everything here is pure data/logic (no
//! GPUI types) so the default keymap, Xshell 8 alignment, explicit clears,
//! conflict detection and terminal-first classification are unit-testable.
//!
//! The table is the single source of truth: the key router, menu shortcut
//! labels, tooltips/aria and the native Keyboard Shortcuts tool window all
//! derive from it. No OS-level hotkey registration or keyboard hook exists.

use std::collections::{BTreeMap, BTreeSet};

/// Pseudo chord for the plain Alt tap-and-release menu gesture.
pub const ALT_TAP: &str = "alt-tap";

/// A config override value: `""` means "explicitly cleared" (not "inherit").
pub const CLEARED_OVERRIDE: &str = "";

/// Stable scope ids used in config keys and bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShortcutScope {
    /// Per focused main window; only terminal-safe chords apply while the
    /// terminal owns the keyboard.
    App,
    /// Main window while the terminal is not the keyboard owner.
    Window,
    /// Terminal workspace with an active terminal leaf.
    Terminal,
    /// Focused SFTP / Transfers dock.
    Dock,
}

impl ShortcutScope {
    pub const ALL: [ShortcutScope; 4] = [
        ShortcutScope::App,
        ShortcutScope::Window,
        ShortcutScope::Terminal,
        ShortcutScope::Dock,
    ];

    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            ShortcutScope::App => "app",
            ShortcutScope::Window => "window",
            ShortcutScope::Terminal => "terminal",
            ShortcutScope::Dock => "dock",
        }
    }

    /// English msgid for i18n::t, also used as the value label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ShortcutScope::App => "Window (always)",
            ShortcutScope::Window => "Window (terminal not focused)",
            ShortcutScope::Terminal => "Terminal",
            ShortcutScope::Dock => "Focused panel",
        }
    }
}

/// Logical key + modifiers. `key` is normalized (`comma`, `bracketright`,
/// `pageup`, `f10`, …) so parsing, matching and display are platform-neutral.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl KeyChord {
    /// Parse a user/config chord (`ctrl-shift-f`, `alt-shift-n`, `ctrl-alt-]`,
    /// `shift-insert`, `alt-tap`, …). Returns `None` for invalid input.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        // Accept both canonical `ctrl-shift-f` and friendly `Ctrl+Shift+F`.
        let lower = trimmed.to_ascii_lowercase().replace('+', "-");
        if lower == ALT_TAP {
            return Some(Self {
                key: ALT_TAP.to_owned(),
                ctrl: false,
                shift: false,
                alt: false,
                meta: false,
            });
        }
        let (mut ctrl, mut shift, mut alt, mut meta) = (false, false, false, false);
        let mut key: Option<String> = None;
        for part in lower.split('-') {
            match part {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                "meta" | "cmd" | "command" | "super" | "win" | "platform" => meta = true,
                "" => return None,
                other => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(normalize_key(other)?);
                }
            }
        }
        let key = key?;
        Some(Self {
            key,
            ctrl,
            shift,
            alt,
            meta,
        })
    }

    /// Build from a GPUI-style key + raw modifier booleans. Pure modifier
    /// keydowns and unknown names return `None`.
    #[must_use]
    pub fn from_key(key: &str, ctrl: bool, shift: bool, alt: bool, meta: bool) -> Option<Self> {
        let key = normalize_key(key)?;
        Some(Self {
            key,
            ctrl,
            shift,
            alt,
            meta,
        })
    }

    /// Canonical config spelling. Modifier order is normalized so the same
    /// chord always persists as one string.
    #[must_use]
    pub fn canonical(&self) -> String {
        if self.key == ALT_TAP {
            return ALT_TAP.to_owned();
        }
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("ctrl");
        }
        if self.alt {
            parts.push("alt");
        }
        if self.shift {
            parts.push("shift");
        }
        if self.meta {
            parts.push("meta");
        }
        parts.push(&self.key);
        parts.join("-")
    }

    /// Human-readable label used by menus, aria and the tool window.
    #[must_use]
    pub fn display(&self) -> String {
        if self.key == ALT_TAP {
            return "Alt (tap)".to_owned();
        }
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.meta {
            parts.push("Win".to_owned());
        }
        parts.push(display_key(&self.key));
        parts.join("+")
    }

    /// Whether a binding in the `App` scope may fire while the terminal owns
    /// the keyboard. Plain `Ctrl+字母` stays with the terminal (except the
    /// documented quit exception); Xshell-style Alt access chords, function
    /// keys and `Ctrl+Shift` / `Ctrl+Alt` combinations are app-safe.
    #[must_use]
    pub fn is_terminal_safe(&self) -> bool {
        if self.key == ALT_TAP {
            return true;
        }
        if self.meta {
            return false;
        }
        let key = self.key.as_str();
        let is_function_key = function_key_number(key).is_some();
        if is_function_key && !self.ctrl && !self.alt {
            return true;
        }
        if self.ctrl && (self.shift || self.alt) {
            return true;
        }
        if self.alt && self.shift {
            return true;
        }
        if self.alt && !self.ctrl && !self.shift {
            return is_ascii_alnum(key) || key == "enter";
        }
        if self.ctrl && !self.alt && !self.shift {
            return matches!(key, "tab" | "comma" | "q");
        }
        false
    }

    /// A chord the recorder accepts: needs a non-modifier key and either a
    /// modifier or a function key. Plain letters/digits/Tab/Enter/Esc are
    /// typing/control keys and cannot become app shortcuts.
    #[must_use]
    pub fn is_recordable(&self) -> bool {
        if self.key == ALT_TAP {
            return false;
        }
        if self.ctrl || self.alt || self.shift || self.meta {
            return true;
        }
        function_key_number(&self.key).is_some()
    }
}

fn is_ascii_alnum(key: &str) -> bool {
    key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric()
}

fn function_key_number(key: &str) -> Option<u32> {
    let rest = key.strip_prefix('f')?;
    if rest.is_empty() || rest.len() > 2 || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u32 = rest.parse().ok()?;
    (1..=24).contains(&number).then_some(number)
}

fn normalize_key(key: &str) -> Option<String> {
    let lower = key.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let named = match lower.as_str() {
        "comma" | "," => "comma",
        "bracketright" | "]" | "bracket_right" => "bracketright",
        "bracketleft" | "[" | "bracket_left" => "bracketleft",
        "minus" | "-" => "minus",
        "plus" | "+" => "plus",
        "equals" | "=" => "equals",
        "period" | "." | "dot" => "period",
        "slash" | "/" => "slash",
        "semicolon" | ";" => "semicolon",
        "apostrophe" | "'" => "apostrophe",
        "backtick" | "`" | "grave" => "backtick",
        "backslash" | "\\" => "backslash",
        "tab" => "tab",
        "enter" | "return" => "enter",
        "escape" | "esc" => "escape",
        "space" | "spacebar" => "space",
        "up" | "arrowup" | "arrow_up" => "up",
        "down" | "arrowdown" | "arrow_down" => "down",
        "left" | "arrowleft" | "arrow_left" => "left",
        "right" | "arrowright" | "arrow_right" => "right",
        "home" => "home",
        "end" => "end",
        "pageup" | "page_up" | "pgup" => "pageup",
        "pagedown" | "page_down" | "pgdn" => "pagedown",
        "insert" | "ins" => "insert",
        "delete" | "del" => "delete",
        "backspace" | "bs" => "backspace",
        "pause" => "pause",
        "app" | "apps" | "contextmenu" => "apps",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    if lower.len() == 1 {
        let byte = lower.as_bytes()[0];
        if byte.is_ascii_alphanumeric() || byte.is_ascii_punctuation() {
            return Some(lower);
        }
        return None;
    }
    if function_key_number(&lower).is_some() {
        return Some(lower);
    }
    None
}

fn display_key(key: &str) -> String {
    let named = match key {
        "comma" => ",",
        "bracketright" => "]",
        "bracketleft" => "[",
        "minus" => "-",
        "plus" => "+",
        "equals" => "=",
        "period" => ".",
        "slash" => "/",
        "semicolon" => ";",
        "apostrophe" => "'",
        "backtick" => "`",
        "backslash" => "\\",
        "tab" => "Tab",
        "enter" => "Enter",
        "escape" => "Esc",
        "space" => "Space",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "insert" => "Insert",
        "delete" => "Delete",
        "backspace" => "Backspace",
        "pause" => "Pause",
        "apps" => "Apps",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    if key.len() == 1 || function_key_number(key).is_some() {
        return key.to_ascii_uppercase();
    }
    key.to_owned()
}

/// Command category for grouping in the tool window (English msgid).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCategory {
    Tabs,
    Session,
    Window,
    Panels,
    Terminal,
    Navigation,
    Tools,
}

impl CommandCategory {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            CommandCategory::Tabs => "Tabs",
            CommandCategory::Session => "Session",
            CommandCategory::Window => "Window",
            CommandCategory::Panels => "Panels",
            CommandCategory::Terminal => "Terminal",
            CommandCategory::Navigation => "Navigation",
            CommandCategory::Tools => "Tools",
        }
    }

    /// Display/sort order.
    #[must_use]
    pub fn order(self) -> u8 {
        match self {
            CommandCategory::Tabs => 0,
            CommandCategory::Session => 1,
            CommandCategory::Window => 2,
            CommandCategory::Panels => 3,
            CommandCategory::Terminal => 4,
            CommandCategory::Navigation => 5,
            CommandCategory::Tools => 6,
        }
    }
}

/// One assignable command. `label` is the English msgid for `i18n::t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub category: CommandCategory,
}

/// One editable binding slot: a command + scope + optional default chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingSpec {
    /// Stable override key in `[ui.keymap]`.
    pub id: &'static str,
    pub command: &'static str,
    pub scope: ShortcutScope,
    /// Default chord in canonical spelling; `None` = no default (assignable).
    pub default: Option<&'static str>,
    /// Whether the recorder may assign an arbitrary new chord. Only the plain
    /// Alt tap gesture is clear/reset-only.
    pub recordable: bool,
}

/// Every command exposed in the Keyboard Shortcuts tool window.
pub const COMMANDS: &[CommandSpec] = &[
    // Tabs
    CommandSpec {
        id: "tab.select.1",
        label: "Switch to Tab 1",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.2",
        label: "Switch to Tab 2",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.3",
        label: "Switch to Tab 3",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.4",
        label: "Switch to Tab 4",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.5",
        label: "Switch to Tab 5",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.6",
        label: "Switch to Tab 6",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.7",
        label: "Switch to Tab 7",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.8",
        label: "Switch to Tab 8",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.select.9",
        label: "Switch to Tab 9",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.next",
        label: "Next Tab",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.prev",
        label: "Previous Tab",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.new",
        label: "New Tab",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.close",
        label: "Close Tab",
        category: CommandCategory::Tabs,
    },
    CommandSpec {
        id: "tab.duplicate",
        label: "Duplicate Tab",
        category: CommandCategory::Tabs,
    },
    // Session
    CommandSpec {
        id: "session.new",
        label: "New Session...",
        category: CommandCategory::Session,
    },
    CommandSpec {
        id: "session.save",
        label: "Save Active Session",
        category: CommandCategory::Session,
    },
    CommandSpec {
        id: "session.disconnect",
        label: "Disconnect",
        category: CommandCategory::Session,
    },
    CommandSpec {
        id: "session.reconnect",
        label: "Reconnect",
        category: CommandCategory::Session,
    },
    CommandSpec {
        id: "sessions_manager.open",
        label: "Sessions Manager...",
        category: CommandCategory::Session,
    },
    CommandSpec {
        id: "saved.edit",
        label: "Edit Session...",
        category: CommandCategory::Session,
    },
    // Window
    CommandSpec {
        id: "window.new",
        label: "New Window",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "view.toggle_fullscreen",
        label: "Full Screen",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "view.focus_mode",
        label: "Focus Mode",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "view.split_right",
        label: "Split Right",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "view.split_down",
        label: "Split Down",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "view.close_pane",
        label: "Close Current Pane",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "settings.open",
        label: "Settings...",
        category: CommandCategory::Window,
    },
    CommandSpec {
        id: "app.quit",
        label: "Quit",
        category: CommandCategory::Window,
    },
    // Panels
    CommandSpec {
        id: "panel.sessions.toggle",
        label: "Sessions",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "panel.sessions.focus",
        label: "Focus Sessions Panel",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "panel.tunnels.toggle",
        label: "Tunnels",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "panel.sftp.toggle",
        label: "File Transfer (SFTP)",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "panel.transfers.toggle",
        label: "Transfers",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "panel.quick_commands.toggle",
        label: "Quick Commands",
        category: CommandCategory::Panels,
    },
    CommandSpec {
        id: "dock.refresh",
        label: "Refresh Panel",
        category: CommandCategory::Panels,
    },
    // Terminal
    CommandSpec {
        id: "terminal.new_local",
        label: "New Local Terminal",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.copy",
        label: "Copy",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.paste",
        label: "Paste",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.paste_bracketed",
        label: "Paste as Bracketed",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.select_all",
        label: "Select All",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.clear_screen",
        label: "Clear Screen",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.clear_scrollback",
        label: "Clear Scrollback",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.clear_screen_and_scrollback",
        label: "Clear Screen and Scrollback",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.line_up",
        label: "Scroll Up One Line",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.line_down",
        label: "Scroll Down One Line",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.page_up",
        label: "Scroll Up One Page",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.page_down",
        label: "Scroll Down One Page",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.top",
        label: "Scroll to Top",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "terminal.scroll.bottom",
        label: "Scroll to Bottom",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "find.open",
        label: "Find...",
        category: CommandCategory::Terminal,
    },
    CommandSpec {
        id: "link.open",
        label: "Open Link",
        category: CommandCategory::Terminal,
    },
    // Navigation
    CommandSpec {
        id: "nav.focus_next",
        label: "Focus Next Region",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "nav.focus_prev",
        label: "Focus Previous Region",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "nav.menu_arm_f10",
        label: "Activate Menu Bar",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "nav.menu_arm_alt_tap",
        label: "Activate Menu Bar (Alt Tap)",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.file",
        label: "Open File Menu",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.edit",
        label: "Open Edit Menu",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.session",
        label: "Open Session Menu",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.view",
        label: "Open View Menu",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.tools",
        label: "Open Tools Menu",
        category: CommandCategory::Navigation,
    },
    CommandSpec {
        id: "menu.help",
        label: "Open Help Menu",
        category: CommandCategory::Navigation,
    },
    // Tools / Help
    CommandSpec {
        id: "tools.known_hosts.open",
        label: "Known Hosts...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "tools.private_keys.open",
        label: "Private Keys...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "tools.proxies.open",
        label: "Proxies...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "tools.terminal_styles.open",
        label: "Terminal Styles...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "tools.logging.open",
        label: "Logging...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "tools.shortcuts.open",
        label: "Keyboard Shortcuts...",
        category: CommandCategory::Tools,
    },
    CommandSpec {
        id: "help.about.open",
        label: "About gTerm",
        category: CommandCategory::Tools,
    },
];

#[derive(Debug, Clone, Copy)]
struct LiveSlot {
    id: &'static str,
    command: &'static str,
    scope: ShortcutScope,
    default: Option<&'static str>,
    recordable: bool,
}

const fn slot(
    id: &'static str,
    command: &'static str,
    scope: ShortcutScope,
    default: &'static str,
) -> LiveSlot {
    LiveSlot {
        id,
        command,
        scope,
        default: Some(default),
        recordable: true,
    }
}

const fn slot_none(id: &'static str, command: &'static str, scope: ShortcutScope) -> LiveSlot {
    LiveSlot {
        id,
        command,
        scope,
        default: None,
        recordable: true,
    }
}

const fn slot_gesture(
    id: &'static str,
    command: &'static str,
    scope: ShortcutScope,
    default: &'static str,
) -> LiveSlot {
    LiveSlot {
        id,
        command,
        scope,
        default: Some(default),
        recordable: false,
    }
}

const LIVE_SLOTS: &[LiveSlot] = &[
    // --- Xshell 8 aligned defaults (docs/design/shortcuts.md §3.1) ---
    slot(
        "tab.select.1@app",
        "tab.select.1",
        ShortcutScope::App,
        "alt-1",
    ),
    slot(
        "tab.select.2@app",
        "tab.select.2",
        ShortcutScope::App,
        "alt-2",
    ),
    slot(
        "tab.select.3@app",
        "tab.select.3",
        ShortcutScope::App,
        "alt-3",
    ),
    slot(
        "tab.select.4@app",
        "tab.select.4",
        ShortcutScope::App,
        "alt-4",
    ),
    slot(
        "tab.select.5@app",
        "tab.select.5",
        ShortcutScope::App,
        "alt-5",
    ),
    slot(
        "tab.select.6@app",
        "tab.select.6",
        ShortcutScope::App,
        "alt-6",
    ),
    slot(
        "tab.select.7@app",
        "tab.select.7",
        ShortcutScope::App,
        "alt-7",
    ),
    slot(
        "tab.select.8@app",
        "tab.select.8",
        ShortcutScope::App,
        "alt-8",
    ),
    slot(
        "tab.select.9@app",
        "tab.select.9",
        ShortcutScope::App,
        "alt-9",
    ),
    slot("tab.next@app", "tab.next", ShortcutScope::App, "ctrl-tab"),
    slot(
        "tab.prev@app",
        "tab.prev",
        ShortcutScope::App,
        "ctrl-shift-tab",
    ),
    slot("tab.new@app", "tab.new", ShortcutScope::App, "alt-shift-n"),
    slot(
        "tab.close@app",
        "tab.close",
        ShortcutScope::App,
        "ctrl-shift-f4",
    ),
    slot(
        "tab.duplicate@app",
        "tab.duplicate",
        ShortcutScope::App,
        "alt-shift-t",
    ),
    slot(
        "session.new@app",
        "session.new",
        ShortcutScope::App,
        "alt-n",
    ),
    slot(
        "session.save@app",
        "session.save",
        ShortcutScope::App,
        "ctrl-shift-s",
    ),
    slot(
        "session.save@window",
        "session.save",
        ShortcutScope::Window,
        "ctrl-s",
    ),
    slot(
        "session.disconnect@app",
        "session.disconnect",
        ShortcutScope::App,
        "ctrl-alt-bracketright",
    ),
    slot(
        "session.disconnect@app.alt",
        "session.disconnect",
        ShortcutScope::App,
        "alt-c",
    ),
    slot(
        "session.reconnect@app",
        "session.reconnect",
        ShortcutScope::App,
        "ctrl-shift-r",
    ),
    slot(
        "window.new@app",
        "window.new",
        ShortcutScope::App,
        "ctrl-alt-n",
    ),
    slot(
        "view.toggle_fullscreen@app",
        "view.toggle_fullscreen",
        ShortcutScope::App,
        "alt-enter",
    ),
    slot(
        "terminal.new_local@app",
        "terminal.new_local",
        ShortcutScope::App,
        "ctrl-alt-t",
    ),
    slot(
        "panel.sftp.toggle@app",
        "panel.sftp.toggle",
        ShortcutScope::App,
        "ctrl-alt-f",
    ),
    slot(
        "panel.sessions.focus@app",
        "panel.sessions.focus",
        ShortcutScope::App,
        "alt-m",
    ),
    slot(
        "terminal.copy@terminal",
        "terminal.copy",
        ShortcutScope::Terminal,
        "ctrl-insert",
    ),
    slot(
        "terminal.paste@terminal",
        "terminal.paste",
        ShortcutScope::Terminal,
        "shift-insert",
    ),
    slot(
        "terminal.clear_screen_and_scrollback@app",
        "terminal.clear_screen_and_scrollback",
        ShortcutScope::App,
        "ctrl-shift-a",
    ),
    slot(
        "terminal.clear_scrollback@app",
        "terminal.clear_scrollback",
        ShortcutScope::App,
        "ctrl-shift-b",
    ),
    slot(
        "terminal.clear_screen@app",
        "terminal.clear_screen",
        ShortcutScope::App,
        "ctrl-shift-l",
    ),
    slot(
        "terminal.scroll.line_up@terminal",
        "terminal.scroll.line_up",
        ShortcutScope::Terminal,
        "shift-up",
    ),
    slot(
        "terminal.scroll.line_down@terminal",
        "terminal.scroll.line_down",
        ShortcutScope::Terminal,
        "shift-down",
    ),
    slot(
        "terminal.scroll.page_up@terminal",
        "terminal.scroll.page_up",
        ShortcutScope::Terminal,
        "shift-pageup",
    ),
    slot(
        "terminal.scroll.page_down@terminal",
        "terminal.scroll.page_down",
        ShortcutScope::Terminal,
        "shift-pagedown",
    ),
    slot(
        "terminal.scroll.top@terminal",
        "terminal.scroll.top",
        ShortcutScope::Terminal,
        "shift-home",
    ),
    slot(
        "terminal.scroll.bottom@terminal",
        "terminal.scroll.bottom",
        ShortcutScope::Terminal,
        "shift-end",
    ),
    // --- App supplements (docs/design/shortcuts.md §3.2) ---
    slot(
        "find.open@app",
        "find.open",
        ShortcutScope::App,
        "ctrl-shift-f",
    ),
    slot(
        "find.open@window",
        "find.open",
        ShortcutScope::Window,
        "ctrl-f",
    ),
    slot(
        "panel.sessions.toggle@window",
        "panel.sessions.toggle",
        ShortcutScope::Window,
        "ctrl-b",
    ),
    slot(
        "settings.open@app",
        "settings.open",
        ShortcutScope::App,
        "ctrl-comma",
    ),
    slot("app.quit@app", "app.quit", ShortcutScope::App, "ctrl-q"),
    slot(
        "link.open@app",
        "link.open",
        ShortcutScope::App,
        "ctrl-shift-o",
    ),
    slot(
        "dock.refresh@dock",
        "dock.refresh",
        ShortcutScope::Dock,
        "f5",
    ),
    slot(
        "nav.focus_next@app",
        "nav.focus_next",
        ShortcutScope::App,
        "f6",
    ),
    slot(
        "nav.focus_prev@app",
        "nav.focus_prev",
        ShortcutScope::App,
        "shift-f6",
    ),
    slot(
        "nav.menu_arm_f10@app",
        "nav.menu_arm_f10",
        ShortcutScope::App,
        "f10",
    ),
    slot_gesture(
        "nav.menu_arm_alt_tap@app",
        "nav.menu_arm_alt_tap",
        ShortcutScope::App,
        ALT_TAP,
    ),
    slot("menu.file@app", "menu.file", ShortcutScope::App, "alt-f"),
    slot("menu.edit@app", "menu.edit", ShortcutScope::App, "alt-e"),
    slot(
        "menu.session@app",
        "menu.session",
        ShortcutScope::App,
        "alt-s",
    ),
    slot("menu.view@app", "menu.view", ShortcutScope::App, "alt-v"),
    slot("menu.tools@app", "menu.tools", ShortcutScope::App, "alt-t"),
    slot("menu.help@app", "menu.help", ShortcutScope::App, "alt-h"),
    // --- Assignable commands without a default ---
    slot_none(
        "sessions_manager.open@app",
        "sessions_manager.open",
        ShortcutScope::App,
    ),
    slot_none("saved.edit@app", "saved.edit", ShortcutScope::App),
    slot_none("view.focus_mode@app", "view.focus_mode", ShortcutScope::App),
    slot_none(
        "view.split_right@app",
        "view.split_right",
        ShortcutScope::App,
    ),
    slot_none("view.split_down@app", "view.split_down", ShortcutScope::App),
    slot_none("view.close_pane@app", "view.close_pane", ShortcutScope::App),
    slot_none(
        "panel.tunnels.toggle@app",
        "panel.tunnels.toggle",
        ShortcutScope::App,
    ),
    slot_none(
        "panel.transfers.toggle@app",
        "panel.transfers.toggle",
        ShortcutScope::App,
    ),
    slot_none(
        "panel.quick_commands.toggle@app",
        "panel.quick_commands.toggle",
        ShortcutScope::App,
    ),
    slot_none(
        "terminal.paste_bracketed@terminal",
        "terminal.paste_bracketed",
        ShortcutScope::Terminal,
    ),
    slot_none(
        "terminal.select_all@terminal",
        "terminal.select_all",
        ShortcutScope::Terminal,
    ),
    slot_none(
        "tools.known_hosts.open@app",
        "tools.known_hosts.open",
        ShortcutScope::App,
    ),
    slot_none(
        "tools.private_keys.open@app",
        "tools.private_keys.open",
        ShortcutScope::App,
    ),
    slot_none(
        "tools.proxies.open@app",
        "tools.proxies.open",
        ShortcutScope::App,
    ),
    slot_none(
        "tools.terminal_styles.open@app",
        "tools.terminal_styles.open",
        ShortcutScope::App,
    ),
    slot_none(
        "tools.logging.open@app",
        "tools.logging.open",
        ShortcutScope::App,
    ),
    slot_none(
        "tools.shortcuts.open@app",
        "tools.shortcuts.open",
        ShortcutScope::App,
    ),
    slot_none("help.about.open@app", "help.about.open", ShortcutScope::App),
];

/// All editable binding slots in stable order.
#[must_use]
pub fn binding_specs() -> Vec<BindingSpec> {
    LIVE_SLOTS
        .iter()
        .map(|slot| BindingSpec {
            id: slot.id,
            command: slot.command,
            scope: slot.scope,
            default: slot.default,
            recordable: slot.recordable,
        })
        .collect()
}

/// Look up one command definition.
#[must_use]
pub fn command_spec(command_id: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|command| command.id == command_id)
}

/// Look up one binding slot.
#[must_use]
pub fn binding_spec(binding_id: &str) -> Option<BindingSpec> {
    LIVE_SLOTS
        .iter()
        .find(|slot| slot.id == binding_id)
        .map(|slot| BindingSpec {
            id: slot.id,
            command: slot.command,
            scope: slot.scope,
            default: slot.default,
            recordable: slot.recordable,
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingState {
    /// No user override; the default chord is active.
    Default,
    /// A valid user chord replaced the default.
    Custom,
    /// Explicit override `""`; inactive even if a default exists.
    Cleared,
    /// No default and no user chord ("未设置").
    Unset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBinding {
    pub spec: BindingSpec,
    pub chord: Option<KeyChord>,
    pub state: BindingState,
}

/// The effective keymap: defaults + persisted overrides/clears.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedKeymap {
    bindings: Vec<ResolvedBinding>,
}

impl ResolvedKeymap {
    /// Resolve `overrides` (`binding_id -> canonical chord or "" for cleared`).
    /// Unknown binding ids and invalid chord strings are ignored (the default
    /// stays active), so a future/edited config can never break dispatch.
    #[must_use]
    pub fn from_overrides(overrides: &BTreeMap<String, String>) -> Self {
        let bindings = LIVE_SLOTS
            .iter()
            .map(|slot| {
                let spec = BindingSpec {
                    id: slot.id,
                    command: slot.command,
                    scope: slot.scope,
                    default: slot.default,
                    recordable: slot.recordable,
                };
                let default_chord = slot.default.and_then(KeyChord::parse);
                let (chord, state) = match overrides.get(slot.id) {
                    Some(value) if value.trim().is_empty() => (None, BindingState::Cleared),
                    Some(value) => match KeyChord::parse(value) {
                        Some(parsed) if parsed.is_recordable() => {
                            (Some(parsed), BindingState::Custom)
                        }
                        _ => (
                            default_chord.clone(),
                            if slot.default.is_some() {
                                BindingState::Default
                            } else {
                                BindingState::Unset
                            },
                        ),
                    },
                    None => match default_chord {
                        Some(parsed) => (Some(parsed), BindingState::Default),
                        None => (None, BindingState::Unset),
                    },
                };
                ResolvedBinding { spec, chord, state }
            })
            .collect();
        Self { bindings }
    }

    #[must_use]
    pub fn bindings(&self) -> &[ResolvedBinding] {
        &self.bindings
    }

    #[must_use]
    pub fn binding_by_id(&self, binding_id: &str) -> Option<&ResolvedBinding> {
        self.bindings
            .iter()
            .find(|binding| binding.spec.id == binding_id)
    }

    /// Find the active binding for `chord` in exactly `scope`.
    #[must_use]
    pub fn lookup(&self, scope: ShortcutScope, chord: &KeyChord) -> Option<&ResolvedBinding> {
        self.bindings
            .iter()
            .find(|binding| binding.spec.scope == scope && binding.chord.as_ref() == Some(chord))
    }

    /// Lookup an App-scope binding that is allowed to fire while the terminal
    /// owns the keyboard. Non-safe chords are never returned here, so a user
    /// rebinding an app command to a plain `Ctrl+字母` cannot steal terminal
    /// input (docs/design/shortcuts.md §2.4).
    #[must_use]
    pub fn lookup_terminal_safe(&self, chord: &KeyChord) -> Option<&ResolvedBinding> {
        if !chord.is_terminal_safe() {
            return None;
        }
        self.lookup(ShortcutScope::App, chord)
    }

    /// Active chords for a command, in table order.
    pub fn chords_for_command(&self, command_id: &str) -> Vec<&ResolvedBinding> {
        self.bindings
            .iter()
            .filter(|binding| binding.spec.command == command_id && binding.chord.is_some())
            .collect()
    }

    /// First active chord displayed for a command (used by menus): prefer
    /// App, then Window, Terminal, Dock.
    #[must_use]
    pub fn primary_chord(&self, command_id: &str) -> Option<&KeyChord> {
        let mut best: Option<(&ResolvedBinding, u8)> = None;
        for binding in self
            .bindings
            .iter()
            .filter(|binding| binding.spec.command == command_id && binding.chord.is_some())
        {
            let rank = match binding.spec.scope {
                ShortcutScope::App => 0,
                ShortcutScope::Window => 1,
                ShortcutScope::Terminal => 2,
                ShortcutScope::Dock => 3,
            };
            if best.is_none_or(|(_, best_rank)| rank < best_rank) {
                best = Some((binding, rank));
            }
        }
        best.and_then(|(binding, _)| binding.chord.as_ref())
    }

    /// Menu/aria shortcut label for a command, or `None` when no active chord
    /// exists. Always derived from this table.
    #[must_use]
    pub fn primary_label(&self, command_id: &str) -> Option<String> {
        self.primary_chord(command_id).map(KeyChord::display)
    }

    /// All active bindings in the same scope already using `chord`, excluding
    /// `exclude_binding_id`. Cross-scope duplicates are allowed.
    pub fn conflicts(
        &self,
        scope: ShortcutScope,
        chord: &KeyChord,
        exclude_binding_id: &str,
    ) -> Vec<&'static str> {
        self.bindings
            .iter()
            .filter(|binding| {
                binding.spec.id != exclude_binding_id
                    && binding.spec.scope == scope
                    && binding.chord.as_ref() == Some(chord)
            })
            .map(|binding| binding.spec.id)
            .collect()
    }

    /// Conflicts for a binding id at a chord (same scope).
    pub fn conflicts_for(&self, binding_id: &str, chord: &KeyChord) -> Vec<&'static str> {
        let Some(binding) = self.binding_by_id(binding_id) else {
            return Vec::new();
        };
        self.conflicts(binding.spec.scope, chord, binding_id)
    }

    /// Whether binding text should be marked "terminal will ignore"? True for
    /// an App binding whose chord is not terminal-safe; only informative.
    #[must_use]
    pub fn inactive_in_terminal(&self, binding: &ResolvedBinding) -> bool {
        binding.spec.scope == ShortcutScope::App
            && binding
                .chord
                .as_ref()
                .is_some_and(|chord| !chord.is_terminal_safe())
    }
}

/// Validate an override table loaded from Host projection: canonicalize valid
/// chords, keep explicit clears, drop unknown ids/invalid values. Host is the
/// writer; this is a defensive read-side normalization.
#[must_use]
pub fn sanitize_overrides(overrides: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let known: BTreeSet<&str> = LIVE_SLOTS.iter().map(|slot| slot.id).collect();
    let mut out = BTreeMap::new();
    for (id, value) in overrides {
        if !known.contains(id.as_str()) {
            continue;
        }
        if value.trim().is_empty() {
            out.insert(id.clone(), CLEARED_OVERRIDE.to_owned());
            continue;
        }
        if let Some(chord) = KeyChord::parse(value) {
            if chord.is_recordable() {
                out.insert(id.clone(), chord.canonical());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(source: &str) -> KeyChord {
        KeyChord::parse(source).expect("chord parses")
    }

    #[test]
    fn chords_parse_canonicalize_and_display() {
        assert_eq!(chord("alt-shift-n").canonical(), "alt-shift-n");
        assert_eq!(chord("Shift+Alt+N").canonical(), "alt-shift-n");
        assert_eq!(chord("alt-shift-n").display(), "Shift+Alt+N");
        assert_eq!(chord("ctrl-alt-]").canonical(), "ctrl-alt-bracketright");
        assert_eq!(chord("ctrl-alt-]").display(), "Ctrl+Alt+]");
        assert_eq!(chord("ctrl-shift-alt-[").display(), "Ctrl+Shift+Alt+[");
        assert_eq!(chord("Shift+Insert").display(), "Shift+Insert");
        assert_eq!(chord("Ctrl+,").canonical(), "ctrl-comma");
        assert_eq!(chord("ctrl-,").display(), "Ctrl+,");
        assert_eq!(chord("Alt+Enter").display(), "Alt+Enter");
        assert_eq!(chord("alt-tap").canonical(), ALT_TAP);
        assert_eq!(chord("alt-tap").display(), "Alt (tap)");
        assert!(KeyChord::parse("").is_none());
        assert!(KeyChord::parse("ctrl").is_none());
        assert!(KeyChord::parse("ctrl-nope").is_none());
        assert!(KeyChord::from_key("control", true, false, false, false).is_none());
        assert_eq!(chord("alt-1").display(), "Alt+1");
        assert_eq!(chord("alt-f4").display(), "Alt+F4");
        assert_eq!(
            chord("ctrl-slash").display(),
            "Ctrl+/",
            "punctuation keys persist as names to keep the chord grammar unambiguous"
        );
        assert_eq!(chord("ctrl-minus").canonical(), "ctrl-minus");
        assert_eq!(chord("ctrl-plus").display(), "Ctrl++");
        assert_eq!(chord("ctrl-period").display(), "Ctrl+.");
        let from_key = KeyChord::from_key("/", true, false, false, false).unwrap();
        assert_eq!(from_key.canonical(), "ctrl-slash");
        assert_eq!(from_key.display(), "Ctrl+/");
    }

    #[test]
    fn terminal_safety_matches_the_design() {
        for safe in [
            "ctrl-shift-f",
            "ctrl-alt-f",
            "ctrl-alt-]",
            "alt-shift-n",
            "alt-n",
            "alt-c",
            "alt-1",
            "alt-enter",
            "alt-f",
            "f6",
            "f10",
            "shift-f6",
            "ctrl-tab",
            "ctrl-shift-tab",
            "ctrl-q",
            "ctrl-comma",
            "ctrl-shift-alt-[",
            "alt-tap",
        ] {
            assert!(
                chord(safe).is_terminal_safe(),
                "{safe} should be terminal-safe"
            );
        }
        for unsafe_chord in [
            "ctrl-f",
            "ctrl-s",
            "ctrl-b",
            "ctrl-c",
            "ctrl-v",
            "ctrl-d",
            "shift-tab",
            "alt-left",
            "alt-right",
            "shift-home",
            "ctrl-space",
            "i",
            "a",
            "ctrl-insert",
        ] {
            assert!(
                !chord(unsafe_chord).is_terminal_safe(),
                "{unsafe_chord} should stay terminal-first"
            );
        }
    }

    #[test]
    fn recording_rules_reject_typing_keys() {
        assert!(chord("ctrl-shift-f").is_recordable());
        assert!(chord("alt-shift-n").is_recordable());
        assert!(chord("f6").is_recordable());
        assert!(chord("f10").is_recordable());
        assert!(!chord("a").is_recordable());
        assert!(!chord("tab").is_recordable());
        assert!(!chord("enter").is_recordable());
        assert!(!chord("escape").is_recordable());
        assert!(!chord("alt-tap").is_recordable());
    }

    #[test]
    fn table_is_consistent_and_defaults_parse() {
        let specs = binding_specs();
        let mut ids = BTreeSet::new();
        for binding in &specs {
            assert!(
                ids.insert(binding.id),
                "duplicate binding id {}",
                binding.id
            );
            assert!(
                command_spec(binding.command).is_some(),
                "unknown command {} for {}",
                binding.command,
                binding.id
            );
            if let Some(default) = binding.default {
                let parsed = KeyChord::parse(default)
                    .unwrap_or_else(|| panic!("default {default} for {} parses", binding.id));
                if !binding.recordable {
                    assert_eq!(parsed, chord(ALT_TAP));
                }
            }
            if !binding.recordable {
                assert_eq!(binding.id, "nav.menu_arm_alt_tap@app");
            }
        }
        for command in COMMANDS {
            assert!(
                specs.iter().any(|binding| binding.command == command.id),
                "{} has no binding slot",
                command.id
            );
            assert!(command_spec(command.id).is_some());
        }
        assert_eq!(
            COMMANDS
                .iter()
                .map(|command| command.id)
                .collect::<BTreeSet<_>>()
                .len(),
            COMMANDS.len()
        );
    }

    #[test]
    fn default_bindings_are_unique_within_a_scope() {
        let keymap = ResolvedKeymap::from_overrides(&BTreeMap::new());
        let mut seen = BTreeSet::new();
        for binding in keymap.bindings() {
            if let Some(chord) = &binding.chord {
                assert!(
                    seen.insert((binding.spec.scope, chord.clone())),
                    "default chord collision: {} in {:?}",
                    binding.spec.id,
                    binding.spec.scope
                );
            }
        }
    }

    #[test]
    fn xshell_defaults_are_present() {
        let keymap = ResolvedKeymap::from_overrides(&BTreeMap::new());
        let expected: &[(&str, &str)] = &[
            ("tab.select.1", "Alt+1"),
            ("tab.next", "Ctrl+Tab"),
            ("tab.prev", "Ctrl+Shift+Tab"),
            ("tab.new", "Shift+Alt+N"),
            ("tab.close", "Ctrl+Shift+F4"),
            ("tab.duplicate", "Shift+Alt+T"),
            ("session.new", "Alt+N"),
            ("session.save", "Ctrl+Shift+S"),
            ("session.disconnect", "Ctrl+Alt+]"),
            ("session.reconnect", "Ctrl+Shift+R"),
            ("window.new", "Ctrl+Alt+N"),
            ("view.toggle_fullscreen", "Alt+Enter"),
            ("terminal.new_local", "Ctrl+Alt+T"),
            ("panel.sftp.toggle", "Ctrl+Alt+F"),
            ("panel.sessions.focus", "Alt+M"),
            ("terminal.copy", "Ctrl+Insert"),
            ("terminal.paste", "Shift+Insert"),
            ("terminal.clear_screen", "Ctrl+Shift+L"),
            ("terminal.clear_scrollback", "Ctrl+Shift+B"),
            ("terminal.clear_screen_and_scrollback", "Ctrl+Shift+A"),
            ("terminal.scroll.line_up", "Shift+Up"),
            ("terminal.scroll.top", "Shift+Home"),
        ];
        for (command, display) in expected {
            let label = keymap.primary_label(command);
            assert_eq!(
                label.as_deref(),
                Some(*display),
                "primary label for {command}"
            );
        }
        assert_eq!(
            keymap
                .binding_by_id("session.save@window")
                .and_then(|binding| binding.chord.as_ref())
                .map(KeyChord::display)
                .as_deref(),
            Some("Ctrl+S")
        );
        assert_eq!(
            keymap.primary_label("find.open").as_deref(),
            Some("Ctrl+Shift+F")
        );
        assert_eq!(
            keymap
                .lookup(ShortcutScope::Window, &chord("ctrl-f"))
                .map(|b| b.spec.id),
            Some("find.open@window")
        );
        assert_eq!(keymap.primary_label("app.quit").as_deref(), Some("Ctrl+Q"));
        assert_eq!(keymap.primary_label("dock.refresh").as_deref(), Some("F5"));
        // Xshell's not-adopted bindings must not be active.
        assert!(keymap
            .lookup(ShortcutScope::App, &chord("shift-tab"))
            .is_none());
        assert!(keymap
            .lookup(ShortcutScope::App, &chord("alt-left"))
            .is_none());
        assert!(keymap
            .lookup(ShortcutScope::App, &chord("ctrl-shift-t"))
            .is_none());
        assert!(keymap.lookup(ShortcutScope::App, &chord("f11")).is_none());
    }

    #[test]
    fn clearing_is_explicit_and_reversible() {
        let mut overrides = BTreeMap::new();
        overrides.insert("find.open@window".to_owned(), CLEARED_OVERRIDE.to_owned());
        overrides.insert("session.save@app".to_owned(), CLEARED_OVERRIDE.to_owned());
        overrides.insert("tools.logging.open@app".to_owned(), "ctrl-alt-l".to_owned());
        let keymap = ResolvedKeymap::from_overrides(&overrides);

        let cleared = keymap.binding_by_id("find.open@window").unwrap();
        assert_eq!(cleared.state, BindingState::Cleared);
        assert!(cleared.chord.is_none());
        assert!(keymap
            .lookup(ShortcutScope::Window, &chord("ctrl-f"))
            .is_none());
        // The App-scope Find binding stays active.
        assert!(keymap
            .lookup(ShortcutScope::App, &chord("ctrl-shift-f"))
            .is_some());

        let save = keymap.binding_by_id("session.save@app").unwrap();
        assert_eq!(save.state, BindingState::Cleared);
        assert!(save.chord.is_none());

        let assigned = keymap.binding_by_id("tools.logging.open@app").unwrap();
        assert_eq!(assigned.state, BindingState::Custom);
        assert_eq!(assigned.chord.as_ref().unwrap().display(), "Ctrl+Alt+L");

        // Removing the override restores the default.
        let restored = ResolvedKeymap::from_overrides(&BTreeMap::new());
        assert_eq!(
            restored.binding_by_id("find.open@window").unwrap().state,
            BindingState::Default
        );
        assert!(restored
            .binding_by_id("find.open@window")
            .unwrap()
            .chord
            .is_some());
    }

    #[test]
    fn invalid_and_unknown_overrides_fall_back_safely() {
        let mut overrides = BTreeMap::new();
        overrides.insert("no.such.binding".to_owned(), "ctrl-shift-z".to_owned());
        overrides.insert("find.open@app".to_owned(), "not-a-chord".to_owned());
        let keymap = ResolvedKeymap::from_overrides(&overrides);
        assert_eq!(
            keymap.primary_label("find.open").as_deref(),
            Some("Ctrl+Shift+F")
        );
        let clean = sanitize_overrides(&overrides);
        assert!(clean.is_empty());
    }

    #[test]
    fn conflicts_are_same_scope_only() {
        let keymap = ResolvedKeymap::from_overrides(&BTreeMap::new());
        // Ctrl+Tab is only on tab.next; recording it onto tab.prev conflicts.
        let conflicts = keymap.conflicts_for("tab.prev@app", &chord("ctrl-tab"));
        assert_eq!(conflicts, vec!["tab.next@app"]);
        // Cross-scope: Ctrl+F exists in Window (find); it can coexist with a
        // Terminal or App scope binding of the same chord.
        let cross = keymap.conflicts(ShortcutScope::Terminal, &chord("ctrl-f"), "x");
        assert!(cross.is_empty());
        assert!(keymap
            .conflicts(ShortcutScope::Window, &chord("ctrl-f"), "x")
            .contains(&"find.open@window"));
        // A binding does not conflict with itself.
        assert!(keymap
            .conflicts_for("find.open@window", &chord("ctrl-f"))
            .is_empty());
    }

    #[test]
    fn terminal_safe_lookup_never_returns_raw_conflicting_app_bindings() {
        let mut overrides = BTreeMap::new();
        overrides.insert("session.save@app".to_owned(), "ctrl-s".to_owned());
        let keymap = ResolvedKeymap::from_overrides(&overrides);
        // Session save is now a plain Ctrl+字母 App binding: terminal lookup
        // refuses it, while the non-terminal Window binding still works.
        assert!(keymap.lookup_terminal_safe(&chord("ctrl-s")).is_none());
        assert!(keymap
            .lookup(ShortcutScope::Window, &chord("ctrl-s"))
            .is_some());
        assert!(keymap
            .lookup_terminal_safe(&chord("ctrl-shift-f"))
            .is_some());
        assert!(keymap.lookup_terminal_safe(&chord("alt-m")).is_some());
        assert!(keymap.lookup_terminal_safe(&chord("ctrl-q")).is_some());
    }

    #[test]
    fn menu_labels_derive_from_the_table() {
        let mut overrides = BTreeMap::new();
        overrides.insert("find.open@app".to_owned(), "ctrl-alt-f".to_owned());
        let keymap = ResolvedKeymap::from_overrides(&overrides);
        assert_eq!(
            keymap.primary_label("find.open").as_deref(),
            Some("Ctrl+Alt+F")
        );
        assert_eq!(
            keymap.primary_label("session.reconnect").as_deref(),
            Some("Ctrl+Shift+R")
        );
        assert_eq!(
            keymap.primary_label("view.toggle_fullscreen").as_deref(),
            Some("Alt+Enter")
        );
        assert_eq!(keymap.primary_label("tools.shortcuts.open"), None);
        assert_eq!(
            keymap.primary_label("session.disconnect").as_deref(),
            Some("Ctrl+Alt+]")
        );
    }
}

//! Typed mirror of the Host Shell IPC terminal payload.
//!
//! Source of truth (read, not modified):
//! - `crates/yshell-app/src/host/shell_ipc.rs` (`WireTerminalSnapshot`,
//!   `WireTerminalCell`, `WireTerminalPalette`, `WireTerminalAppearance`,
//!   `WireSelection`, `WirePrimaryFont`, `WireFontSelection`).
//! - `crates/yshell-app/src/remote_shell.rs` (`render_wire_snapshot`).
//!
//! Compatibility notes:
//! - `selection`, `appearance`, `default_background`, `dim`, `reverse`,
//!   `hidden`, `strikethrough` and `wide_continuation` are `#[serde(default)]`
//!   so pre-appearance / pre-selection Host payloads still decode.
//! - `fg`/`bg` accept both the current semantic tagged form
//!   (`{"kind":"default"}` / `{"kind":"indexed","index":n}` /
//!   `{"kind":"rgb","red":r,"green":g,"blue":b}`) and the legacy `[r,g,b]`
//!   array form. Unknown fields are ignored.

use serde::{Deserialize, Serialize};

/// Semantic terminal color, mirroring `yshell_terminal::CellColor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SemanticColor {
    #[default]
    Default,
    Indexed {
        index: u8,
    },
    Rgb {
        red: u8,
        green: u8,
        blue: u8,
    },
}

/// Cell color on the wire: semantic tagged object or legacy `[r, g, b]` array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TerminalColor {
    Semantic(SemanticColor),
    LegacyRgb([u8; 3]),
}

impl Default for TerminalColor {
    fn default() -> Self {
        Self::Semantic(SemanticColor::Default)
    }
}

impl TerminalColor {
    /// The theme-default semantic color.
    pub const fn theme_default() -> Self {
        Self::Semantic(SemanticColor::Default)
    }

    /// Whether this is the theme-default semantic color.
    pub const fn is_theme_default(self) -> bool {
        matches!(self, Self::Semantic(SemanticColor::Default))
    }

    /// Fixed legacy RGB, if this color carries literal bytes.
    pub const fn legacy_rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::LegacyRgb(rgb) => Some(rgb),
            Self::Semantic(_) => None,
        }
    }
}

/// One terminal viewport cell. Mirrors `WireTerminalCell`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TerminalCell {
    pub grapheme: String,
    #[serde(default)]
    pub fg: TerminalColor,
    #[serde(default)]
    pub bg: TerminalColor,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub dim: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub strikethrough: bool,
    #[serde(default)]
    pub wide_continuation: bool,
    /// Index into [`TerminalSnapshot::hyperlinks`] for an OSC 8 hyperlink
    /// cell (`None` = plain text). Mirrors `WireTerminalCell::hyperlink_id`.
    #[serde(default)]
    pub hyperlink_id: Option<u32>,
}

/// Viewport-relative selection carried by a snapshot. `(column, row)` pairs,
/// already normalized by the host. Mirrors `WireSelection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SelectionRange {
    pub start: (u16, u16),
    pub end: (u16, u16),
}

impl SelectionRange {
    pub const fn new(start: (u16, u16), end: (u16, u16)) -> Self {
        Self { start, end }
    }

    pub const fn start_column(self) -> u16 {
        self.start.0
    }

    pub const fn start_row(self) -> u16 {
        self.start.1
    }

    pub const fn end_column(self) -> u16 {
        self.end.0
    }

    pub const fn end_row(self) -> u16 {
        self.end.1
    }
}

/// RGB palette carried by terminal appearance. Mirrors `WireTerminalPalette`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalPalette {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub selection: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

/// Primary terminal font on the wire. Mirrors `WirePrimaryFont`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrimaryFont {
    BundledDejaVu,
    Family {
        label: String,
        regular: String,
        #[serde(default)]
        bold: Option<String>,
        #[serde(default)]
        italic: Option<String>,
        #[serde(default)]
        bold_italic: Option<String>,
    },
    File {
        path: String,
    },
}

/// Font choice on the wire. Mirrors `WireFontSelection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontSelection {
    pub primary: PrimaryFont,
    #[serde(default)]
    pub fallback_files: Vec<String>,
}

impl Default for FontSelection {
    fn default() -> Self {
        Self {
            primary: PrimaryFont::BundledDejaVu,
            fallback_files: Vec::new(),
        }
    }
}

/// Frozen appearance for a snapshot's session. Mirrors
/// `WireTerminalAppearance`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalAppearance {
    pub font_size: f32,
    pub palette: TerminalPalette,
    pub font: FontSelection,
}

/// Typed mirror of `WireTerminalSnapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalSnapshot {
    pub session_key: String,
    pub frame_id: u64,
    pub columns: u16,
    pub rows: u16,
    pub cursor: Option<(u16, u16)>,
    pub cells: Vec<TerminalCell>,
    /// Visible selection in viewport coordinates.
    #[serde(default)]
    pub selection: Option<SelectionRange>,
    /// Frozen appearance of the snapshot's session.
    #[serde(default)]
    pub appearance: Option<Box<TerminalAppearance>>,
    /// Runtime-overridden default background color (e.g. OSC 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_background: Option<[u8; 3]>,
    /// OSC 8 hyperlink URI table referenced by `TerminalCell::hyperlink_id`.
    #[serde(default)]
    pub hyperlinks: Vec<String>,
}

impl TerminalSnapshot {
    /// Decode a snapshot from JSON text.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Decode a snapshot from an already parsed JSON value.
    pub fn from_value(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(value)
    }

    /// Decode a snapshot from JSON bytes.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }

    /// `render_wire_snapshot` treats zero columns/rows as "nothing to draw".
    pub const fn is_empty_dimensions(&self) -> bool {
        self.columns == 0 || self.rows == 0
    }

    /// Row-major cell lookup, matching the host's `row * columns + column`
    /// packing. Returns `None` for out-of-range coordinates or short payloads.
    pub fn cell(&self, column: u16, row: u16) -> Option<&TerminalCell> {
        if column >= self.columns || row >= self.rows {
            return None;
        }
        let index = usize::from(row) * usize::from(self.columns) + usize::from(column);
        self.cells.get(index)
    }

    /// Contiguous cells of one row, or `None` when the payload is short.
    pub fn row_cells(&self, row: u16) -> Option<&[TerminalCell]> {
        if row >= self.rows {
            return None;
        }
        let width = usize::from(self.columns);
        let start = usize::from(row) * width;
        self.cells.get(start..start + width)
    }
}

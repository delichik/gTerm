//! Terminal model independent from Slint rendering.

pub mod cell;
pub mod color;
pub mod cwd;
pub mod grid;
pub mod input;
pub mod keys;
pub mod palette;
pub mod parser;
pub mod png;
pub mod render;
pub mod search;
pub mod selection;

pub use cell::{CellStyle, TerminalCell};
pub use color::{CellColor, TerminalColor};
pub use cwd::{normalize_reported_cwd, parse_osc7_cwd, parse_osc9_9_cwd};
pub use grid::{
    normalize_line_width, TerminalGrid, TerminalModes, DEFAULT_SCROLLBACK_LINES,
    DEFAULT_SCROLLBACK_MAX_CELLS,
};
pub use input::{ControlKey, TerminalInputEvent};
pub use keys::{encode_key, encode_key_with_mode, encode_named_key, KeyMode};
pub use palette::TerminalPalette;
pub use parser::TerminalParser;
pub use render::{
    resolve_fonts_dir, snapshot_to_ansi, FontFace, FontFaceError, FontFaceStyle, FontFamilyFaces,
    FontLineMetrics, FontSelection, GlyphSource, GlyphStyle, PrimaryFont, ResolvedFace,
    TerminalFontSet, TerminalFontStack, TerminalFrame, TerminalRenderer, TerminalSnapshot,
    DEFAULT_BACKGROUND, DEFAULT_CURSOR, DEFAULT_FONT_SIZE, DEFAULT_FOREGROUND,
    DEFAULT_SCALE_FACTOR,
};
pub use search::{SearchMatch, SearchQuery};
pub use selection::{GridPoint, SelectionRange};

//! Terminal screen cell model.

use std::sync::Arc;

use crate::color::CellColor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCell {
    pub grapheme: String,
    pub foreground: CellColor,
    pub background: CellColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub reverse: bool,
    pub hidden: bool,
    pub strikethrough: bool,
    pub wide_continuation: bool,
    /// OSC 8 hyperlink URI active when this cell was printed (`None` = plain
    /// text). The URI is shared between every cell of one hyperlink run so
    /// cloning / snapshotting cells stays cheap.
    pub hyperlink: Option<Arc<str>>,
}

impl TerminalCell {
    #[must_use]
    pub fn blank_with_style(style: &CellStyle) -> Self {
        Self {
            grapheme: " ".to_owned(),
            foreground: style.foreground,
            background: style.background,
            bold: style.bold,
            dim: style.dim,
            italic: style.italic,
            underline: style.underline,
            reverse: style.reverse,
            hidden: style.hidden,
            strikethrough: style.strikethrough,
            wide_continuation: false,
            hyperlink: None,
        }
    }
}

impl Default for TerminalCell {
    fn default() -> Self {
        Self::blank_with_style(&CellStyle::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStyle {
    pub foreground: CellColor,
    pub background: CellColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub reverse: bool,
    pub hidden: bool,
    pub strikethrough: bool,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            foreground: CellColor::Default,
            background: CellColor::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            reverse: false,
            hidden: false,
            strikethrough: false,
        }
    }
}

//! Terminal screen cell model.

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

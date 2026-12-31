//! ANSI/VT terminal parser backed by the `vte` state machine.

use std::sync::Arc;

use unicode_width::UnicodeWidthChar;
use vte::{Params, Perform};

use crate::{
    cell::CellStyle,
    color::{CellColor, TerminalColor},
    grid::TerminalGrid,
    input::{ControlKey, TerminalInputEvent},
};

pub struct TerminalParser {
    vte: vte::Parser,
    style: CellStyle,
    last_printed: Option<char>,
    g0_line_drawing: bool,
    pending_responses: Vec<Vec<u8>>,
    /// OSC 8 hyperlink currently open in the output stream. Persists across
    /// `advance` calls because the opening OSC, the link text and the closing
    /// OSC routinely arrive in different chunks.
    current_hyperlink: Option<Arc<str>>,
}

impl std::fmt::Debug for TerminalParser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalParser")
            .field("style", &self.style)
            .field("last_printed", &self.last_printed)
            .field("g0_line_drawing", &self.g0_line_drawing)
            .field("pending_responses", &self.pending_responses.len())
            .finish()
    }
}

impl Default for TerminalParser {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalParser {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vte: vte::Parser::new(),
            style: CellStyle::default(),
            last_printed: None,
            g0_line_drawing: false,
            pending_responses: Vec::new(),
            current_hyperlink: None,
        }
    }

    #[must_use]
    pub const fn style(&self) -> CellStyle {
        self.style
    }

    pub fn advance(&mut self, grid: &mut TerminalGrid, bytes: &[u8]) {
        let mut performer = Performer {
            grid,
            style: &mut self.style,
            last_printed: &mut self.last_printed,
            g0_line_drawing: &mut self.g0_line_drawing,
            pending_responses: &mut self.pending_responses,
            current_hyperlink: &mut self.current_hyperlink,
        };
        self.vte.advance(&mut performer, bytes);
    }

    pub fn take_responses(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pending_responses)
    }

    pub fn apply_input(&mut self, grid: &mut TerminalGrid, event: &TerminalInputEvent) {
        match event {
            TerminalInputEvent::PrintableText { text } => self.advance(grid, text.as_bytes()),
            TerminalInputEvent::ControlKey { key } => match key {
                ControlKey::Enter => self.advance(grid, b"\r\n"),
                ControlKey::Backspace => self.advance(grid, b"\x08"),
                ControlKey::Tab => self.advance(grid, b"\t"),
                ControlKey::Escape => self.advance(grid, b"\x1b"),
                ControlKey::Delete => {}
            },
            TerminalInputEvent::Paste { bytes, .. } => self.advance(grid, bytes),
            TerminalInputEvent::Resize { columns, rows } => {
                grid.resize(*columns, *rows);
            }
            TerminalInputEvent::NavigationKey { .. }
            | TerminalInputEvent::FunctionKey { .. }
            | TerminalInputEvent::ModifiedKey { .. } => {}
        }
    }
}

struct Performer<'a> {
    grid: &'a mut TerminalGrid,
    style: &'a mut CellStyle,
    last_printed: &'a mut Option<char>,
    g0_line_drawing: &'a mut bool,
    pending_responses: &'a mut Vec<Vec<u8>>,
    current_hyperlink: &'a mut Option<Arc<str>>,
}

impl Perform for Performer<'_> {
    fn print(&mut self, c: char) {
        let ch = if *self.g0_line_drawing {
            map_dec_special_graphics(c)
        } else {
            c
        };
        match UnicodeWidthChar::width(ch) {
            Some(0) | None => {
                self.grid.append_combining_char(ch);
            }
            Some(width) => {
                self.grid.write_grapheme(ch.to_string(), width, self.style);
                *self.last_printed = Some(ch);
            }
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x08 => self.grid.backspace(),
            0x09 => self.grid.tab_forward(1),
            0x0a..=0x0c => self.grid.linefeed(self.style),
            0x0d => self.grid.carriage_return(),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(code_bytes) = params.first() else {
            return;
        };
        let Ok(code) = std::str::from_utf8(code_bytes) else {
            return;
        };
        match code.trim() {
            // OSC 8 ; params ; URI ST — opens (non-empty URI) or closes (empty
            // URI) a hyperlink. The params field is ignored (ids/grouping are
            // not rendered); cells printed while the URI is open carry it.
            "8" => {
                let uri = params
                    .get(2..)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|part| std::str::from_utf8(part).ok())
                    .collect::<Vec<_>>()
                    .join(";");
                let next = if uri.is_empty() {
                    None
                } else {
                    Some(Arc::<str>::from(uri.as_str()))
                };
                *self.current_hyperlink = next;
                self.grid
                    .set_active_hyperlink(self.current_hyperlink.clone());
            }
            "11" => {
                if let Some(spec_bytes) = params.get(1) {
                    if let Ok(spec) = std::str::from_utf8(spec_bytes) {
                        if let Some(color) = parse_osc_color(spec) {
                            self.grid.set_default_background(Some(color));
                        }
                    }
                }
            }
            "111" => self.grid.set_default_background(None),
            // OSC 7 ; file://<host>/<path> ST — shell working directory.
            "7" => {
                let uri = params
                    .get(1..)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|part| std::str::from_utf8(part).ok())
                    .collect::<Vec<_>>()
                    .join(";");
                if let Some(cwd) = crate::cwd::parse_osc7_cwd(&uri) {
                    self.grid.set_reported_cwd(Some(cwd));
                }
            }
            // OSC 9 ; 9 ; <path> ST — Windows Terminal / PowerShell cwd report.
            // Other OSC 9 subcommands (notifications, ConEmu progress) are
            // ignored.
            "9" if params.get(1).is_some_and(|part| *part == b"9".as_slice()) => {
                let path = params
                    .get(2..)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|part| std::str::from_utf8(part).ok())
                    .collect::<Vec<_>>()
                    .join(";");
                if let Some(cwd) = crate::cwd::parse_osc9_9_cwd(&path) {
                    self.grid.set_reported_cwd(Some(cwd));
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        match (intermediates, byte) {
            ([], b'7') => self.grid.save_cursor(*self.style),
            ([], b'8') => {
                if let Some(restored) = self.grid.restore_cursor() {
                    *self.style = restored;
                }
            }
            ([], b'D') => self.grid.linefeed(self.style),
            ([], b'E') => self.grid.newline(self.style),
            ([], b'M') => self.grid.reverse_index(self.style),
            ([], b'c') => {
                self.grid.reset();
                *self.style = CellStyle::default();
                *self.g0_line_drawing = false;
                *self.last_printed = None;
                *self.current_hyperlink = None;
                self.grid.set_active_hyperlink(None);
            }
            ([b'('], b'0') => *self.g0_line_drawing = true,
            ([b'('], b'B') => *self.g0_line_drawing = false,
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let items: Vec<&[u16]> = params.iter().collect();

        if intermediates == b"?" && matches!(action, 'h' | 'l') {
            let set = action == 'h';
            for sub in items {
                let mode = sub.first().copied().unwrap_or(0);
                self.set_dec_private_mode(mode, set);
            }
            return;
        }

        if intermediates == b">" && action == 'c' {
            self.pending_responses.push(b"\x1b[>0;276;0c".to_vec());
            return;
        }

        if intermediates == b"!" && action == 'p' {
            let modes = self.grid.modes_mut();
            modes.cursor_visible = true;
            modes.origin_mode = false;
            modes.auto_wrap = true;
            modes.application_cursor = false;
            self.grid.set_scroll_region(0, 0);
            *self.style = CellStyle::default();
            return;
        }

        // DECSCUSR (cursor shape) is consumed cleanly without leaking `q` (D16).
        if intermediates == b" " && action == 'q' {
            return;
        }

        if !intermediates.is_empty() {
            return;
        }

        match action {
            'm' => self.apply_sgr(&items),
            'H' | 'f' => {
                let row = csi_param(&items, 0, 1).saturating_sub(1);
                let column = csi_param(&items, 1, 1).saturating_sub(1);
                self.grid.set_cursor_origin_aware(column, row);
            }
            'A' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor_in_scroll_region(-count);
            }
            'B' | 'e' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor_in_scroll_region(count);
            }
            'C' | 'a' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor(count, 0);
            }
            'D' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor(-count, 0);
            }
            'E' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor_in_scroll_region(count);
                self.grid.carriage_return();
            }
            'F' => {
                let count = i32::from(csi_param(&items, 0, 1));
                self.grid.move_cursor_in_scroll_region(-count);
                self.grid.carriage_return();
            }
            'G' | '`' => {
                let column = csi_param(&items, 0, 1).saturating_sub(1);
                self.grid.set_cursor(column, self.grid.cursor_row);
            }
            'd' => {
                let row = csi_param(&items, 0, 1).saturating_sub(1);
                self.grid
                    .set_cursor_origin_aware(self.grid.cursor_column, row);
            }
            'J' => {
                let mode = csi_param_raw(&items, 0, 0);
                self.grid.erase_in_display(mode, self.style);
            }
            'K' => {
                let mode = csi_param_raw(&items, 0, 0);
                self.grid.erase_in_line(mode, self.style);
            }
            'L' => {
                let count = csi_param(&items, 0, 1);
                self.grid.insert_lines(count, self.style);
            }
            'M' => {
                let count = csi_param(&items, 0, 1);
                self.grid.delete_lines(count, self.style);
            }
            '@' => {
                let count = csi_param(&items, 0, 1);
                self.grid.insert_chars(count, self.style);
            }
            'P' => {
                let count = csi_param(&items, 0, 1);
                self.grid.delete_chars(count, self.style);
            }
            'X' => {
                let count = csi_param(&items, 0, 1);
                self.grid.erase_chars(count, self.style);
            }
            'S' => {
                let count = csi_param(&items, 0, 1);
                self.grid.scroll_region_up(count, self.style);
            }
            'T' => {
                let count = csi_param(&items, 0, 1);
                self.grid.scroll_region_down(count, self.style);
            }
            'r' => {
                let top = csi_param_raw(&items, 0, 0);
                let bottom = csi_param_raw(&items, 1, 0);
                self.grid.set_scroll_region(top, bottom);
            }
            's' => self.grid.save_cursor(*self.style),
            'u' => {
                if let Some(restored) = self.grid.restore_cursor() {
                    *self.style = restored;
                }
            }
            'I' => self.grid.tab_forward(csi_param(&items, 0, 1)),
            'Z' => self.grid.tab_backward(csi_param(&items, 0, 1)),
            'b' => {
                if let Some(ch) = *self.last_printed {
                    let max_repeat = self.grid.columns.max(1);
                    let count = csi_param(&items, 0, 1).min(max_repeat);
                    for _ in 0..count {
                        self.print(ch);
                    }
                }
            }
            'h' | 'l' => {
                let set = action == 'h';
                for sub in items {
                    if sub.first().copied() == Some(20) {
                        self.grid.modes_mut().newline_mode = set;
                    }
                }
            }
            'n' => match csi_param_raw(&items, 0, 0) {
                5 => self.pending_responses.push(b"\x1b[0n".to_vec()),
                6 => {
                    let row = self.grid.cursor_row.saturating_add(1);
                    let col = self.grid.cursor_column.saturating_add(1);
                    self.pending_responses
                        .push(format!("\x1b[{row};{col}R").into_bytes());
                }
                _ => {}
            },
            'c' if csi_param_raw(&items, 0, 0) == 0 => {
                self.pending_responses.push(b"\x1b[?62;c".to_vec());
            }
            _ => {}
        }
    }
}

impl Performer<'_> {
    fn set_dec_private_mode(&mut self, mode: u16, set: bool) {
        match mode {
            1 => self.grid.modes_mut().application_cursor = set,
            6 => {
                self.grid.modes_mut().origin_mode = set;
                self.grid.set_cursor_origin_aware(0, 0);
            }
            7 => self.grid.modes_mut().auto_wrap = set,
            25 => self.grid.modes_mut().cursor_visible = set,
            47 | 1047 => {
                if set {
                    self.grid.enter_alternate_screen(false, false, self.style);
                } else {
                    let _ = self.grid.leave_alternate_screen(false);
                }
            }
            1048 => {
                if set {
                    self.grid.save_cursor(*self.style);
                } else if let Some(restored) = self.grid.restore_cursor() {
                    *self.style = restored;
                }
            }
            1049 => {
                if set {
                    self.grid.enter_alternate_screen(true, true, self.style);
                } else if let Some(restored) = self.grid.leave_alternate_screen(true) {
                    *self.style = restored;
                }
            }
            2004 => self.grid.modes_mut().bracketed_paste = set,
            _ => {}
        }
    }

    fn apply_sgr(&mut self, items: &[&[u16]]) {
        if items.is_empty() {
            *self.style = CellStyle::default();
            return;
        }
        let mut index = 0;
        while index < items.len() {
            let sub = items[index];
            let code = sub.first().copied().unwrap_or(0);
            if sub.len() > 1 {
                match code {
                    4 => {
                        self.style.underline = sub[1] != 0;
                    }
                    38 => {
                        if let Some(color) = parse_colon_color(sub) {
                            self.style.foreground = color;
                        }
                    }
                    48 => {
                        if let Some(color) = parse_colon_color(sub) {
                            self.style.background = color;
                        }
                    }
                    _ => {}
                }
                index += 1;
                continue;
            }
            match code {
                0 => *self.style = CellStyle::default(),
                1 => self.style.bold = true,
                2 => self.style.dim = true,
                3 => self.style.italic = true,
                4 | 21 => self.style.underline = true,
                7 => self.style.reverse = true,
                8 => self.style.hidden = true,
                9 => self.style.strikethrough = true,
                22 => {
                    self.style.bold = false;
                    self.style.dim = false;
                }
                23 => self.style.italic = false,
                24 => self.style.underline = false,
                27 => self.style.reverse = false,
                28 => self.style.hidden = false,
                29 => self.style.strikethrough = false,
                30..=37 => self.style.foreground = CellColor::ansi((code - 30) as u8),
                38 => {
                    if let Some((color, consumed)) = parse_semicolon_color(items, index) {
                        self.style.foreground = color;
                        index += consumed;
                    }
                }
                39 => self.style.foreground = CellColor::Default,
                40..=47 => self.style.background = CellColor::ansi((code - 40) as u8),
                48 => {
                    if let Some((color, consumed)) = parse_semicolon_color(items, index) {
                        self.style.background = color;
                        index += consumed;
                    }
                }
                49 => self.style.background = CellColor::Default,
                90..=97 => self.style.foreground = CellColor::ansi((code - 90 + 8) as u8),
                100..=107 => self.style.background = CellColor::ansi((code - 100 + 8) as u8),
                _ => {}
            }
            index += 1;
        }
    }
}

fn csi_param(items: &[&[u16]], idx: usize, default: u16) -> u16 {
    items
        .get(idx)
        .and_then(|sub| sub.first().copied())
        .filter(|&value| value != 0)
        .unwrap_or(default)
}

fn csi_param_raw(items: &[&[u16]], idx: usize, default: u16) -> u16 {
    items
        .get(idx)
        .and_then(|sub| sub.first().copied())
        .unwrap_or(default)
}

fn scale_osc_hex_channel(hex: &str) -> Option<u8> {
    if hex.is_empty() || hex.len() > 4 {
        return None;
    }
    let val = u16::from_str_radix(hex, 16).ok()?;
    Some(match hex.len() {
        1 => (val * 0x11) as u8,
        2 => val as u8,
        3 => (val >> 4) as u8,
        4 => (val >> 8) as u8,
        _ => return None,
    })
}

fn parse_osc_color(spec: &str) -> Option<TerminalColor> {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "?" || !trimmed.is_ascii() {
        return None;
    }
    if trimmed.len() >= 4 && trimmed[..4].eq_ignore_ascii_case("rgb:") {
        let mut parts = trimmed[4..].split('/');
        let r = scale_osc_hex_channel(parts.next()?)?;
        let g = scale_osc_hex_channel(parts.next()?)?;
        let b = scale_osc_hex_channel(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return Some(TerminalColor::rgb(r, g, b));
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        let step = match hex.len() {
            3 => 1,
            6 => 2,
            9 => 3,
            12 => 4,
            _ => return None,
        };
        let r = scale_osc_hex_channel(&hex[..step])?;
        let g = scale_osc_hex_channel(&hex[step..2 * step])?;
        let b = scale_osc_hex_channel(&hex[2 * step..3 * step])?;
        return Some(TerminalColor::rgb(r, g, b));
    }
    None
}

fn parse_colon_color(sub: &[u16]) -> Option<CellColor> {
    let mode = *sub.get(1)?;
    match mode {
        5 => {
            let idx = *sub.get(2)?;
            Some(CellColor::indexed(idx.min(255) as u8))
        }
        2 => {
            // Supports both `38:2::R:G:B` (6 subparams) and `38:2:R:G:B` (5 subparams).
            let (r, g, b) = if sub.len() >= 6 {
                (sub[3], sub[4], sub[5])
            } else if sub.len() >= 5 {
                (sub[2], sub[3], sub[4])
            } else {
                return None;
            };
            Some(CellColor::rgb(
                r.min(255) as u8,
                g.min(255) as u8,
                b.min(255) as u8,
            ))
        }
        _ => None,
    }
}

fn parse_semicolon_color(items: &[&[u16]], start: usize) -> Option<(CellColor, usize)> {
    let mode = csi_param_raw(items, start + 1, 0);
    match mode {
        5 if start + 2 < items.len() => {
            let idx = csi_param_raw(items, start + 2, 0).min(255) as u8;
            Some((CellColor::indexed(idx), 2))
        }
        2 if start + 4 < items.len() => {
            let r = csi_param_raw(items, start + 2, 0).min(255) as u8;
            let g = csi_param_raw(items, start + 3, 0).min(255) as u8;
            let b = csi_param_raw(items, start + 4, 0).min(255) as u8;
            Some((CellColor::rgb(r, g, b), 4))
        }
        _ => None,
    }
}

fn map_dec_special_graphics(c: char) -> char {
    match c {
        '`' => '◆',
        'a' => '▒',
        'f' => '°',
        'g' => '±',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_printable_controls_and_scrollback() {
        let mut grid = TerminalGrid::with_scrollback_limit(4, 2, 8);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"abcd\r\nef\rg\x08h\r\nijkl");

        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text(0), "hf");
        assert_eq!(grid.line_text(1), "ijkl");
    }

    #[test]
    fn parses_sgr_and_clear_screen() {
        let mut grid = TerminalGrid::new(8, 2);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"\x1b[1;31;44mA\x1b[0mB");

        let red_bold = grid.cell(0, 0).expect("cell exists");
        assert_eq!(red_bold.grapheme, "A");
        assert_eq!(red_bold.foreground, CellColor::ansi(1));
        assert_eq!(red_bold.background, CellColor::ansi(4));
        assert!(red_bold.bold);
        assert_eq!(
            grid.cell(1, 0).expect("cell exists").foreground,
            CellColor::Default
        );

        // CSI 2 J clears screen without homing the cursor.
        parser.advance(&mut grid, b"\x1b[2J");
        assert_eq!(grid.visible_lines(), vec!["", ""]);
        assert_eq!((grid.cursor_column, grid.cursor_row), (2, 0));
    }

    #[test]
    fn consumes_osc_window_title_without_printing_it() {
        let mut grid = TerminalGrid::new(40, 2);
        let mut parser = TerminalParser::new();

        parser.advance(
            &mut grid,
            b"\x1b]0;tester@host: ~\x07prompt$ \x1b]0;second title\x1b\\done",
        );

        assert_eq!(grid.line_text(0), "prompt$ done");
    }

    #[test]
    fn consumes_dcs_and_apc_sequences() {
        let mut grid = TerminalGrid::new(40, 2);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"a\x1bP1$r0m\x1b\\b\x1b_apc payload\x1b\\c");

        assert_eq!(grid.line_text(0), "abc");
    }

    #[test]
    fn wide_char_occupies_continuation_cell_without_panicking() {
        let mut grid = TerminalGrid::new(4, 1);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, "好a".as_bytes());

        assert_eq!(grid.cell(0, 0).expect("wide").grapheme, "好");
        assert!(grid.cell(1, 0).expect("continuation").wide_continuation);
        assert_eq!(grid.cell(2, 0).expect("a").grapheme, "a");
    }

    #[test]
    fn cup_and_erase_in_line_paint_like_htop() {
        let mut grid = TerminalGrid::new(8, 3);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"AAAAAAAA\r\nBBBBBBBB\r\nCCCCCCCC");
        parser.advance(&mut grid, b"\x1b[2;3HXY\x1b[K");

        assert_eq!(grid.cursor_column, 4);
        assert_eq!(grid.cursor_row, 1);
        assert_eq!(grid.line_text(0), "AAAAAAAA");
        assert_eq!(grid.line_text(1), "BBXY");
        assert_eq!(grid.line_text(2), "CCCCCCCC");
    }

    #[test]
    fn relative_cursor_moves_and_cha() {
        let mut grid = TerminalGrid::new(10, 4);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"\x1b[3;5H\x1b[2A\x1b[3C\x1b[1D");
        assert_eq!((grid.cursor_column, grid.cursor_row), (6, 0));

        parser.advance(&mut grid, b"\x1b[4G");
        assert_eq!(grid.cursor_column, 3);
    }

    #[test]
    fn indexed_256_color_sgr() {
        let mut grid = TerminalGrid::new(4, 1);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"\x1b[38;5;196mX");
        let cell = grid.cell(0, 0).expect("cell");
        assert_eq!(cell.grapheme, "X");
        assert_eq!(cell.foreground, CellColor::indexed(196));
    }

    #[test]
    fn consumes_charset_designate_without_printing_b() {
        let mut grid = TerminalGrid::new(40, 2);
        let mut parser = TerminalParser::new();

        parser.advance(
            &mut grid,
            b"1 \x1b(B[\x1b(B||\x1b(B  4.3%]\x1b(B Mem\x1b(B\x1b)0#\x1b(B",
        );

        assert_eq!(grid.line_text(0), "1 [||  4.3%] Mem#");
    }

    #[test]
    fn dec_special_graphics_maps_box_drawing_when_selected() {
        let mut grid = TerminalGrid::new(10, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b(0lqqk\x1b(Bx");
        assert_eq!(grid.line_text(0), "┌──┐x");
    }

    #[test]
    fn alternate_screen_preserves_main_buffer_scrollback_and_cursor() {
        let mut grid = TerminalGrid::with_scrollback_limit(10, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"main0\r\nmain1\r\nmain2");
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!((grid.cursor_column, grid.cursor_row), (5, 1));

        parser.advance(&mut grid, b"\x1b[?1049h\x1b[1;1Halt-top");
        assert!(grid.modes().alternate_screen);
        assert_eq!(grid.visible_lines(), vec!["alt-top", ""]);
        // Alternate screen scrolling/resizing must not pollute main scrollback.
        parser.advance(&mut grid, b"\r\nalt-1\r\nalt-2");
        assert_eq!(grid.scrollback_len(), 1);

        parser.advance(&mut grid, b"\x1b[?1049l");
        assert!(!grid.modes().alternate_screen);
        assert_eq!(grid.visible_lines(), vec!["main1", "main2"]);
        assert_eq!((grid.cursor_column, grid.cursor_row), (5, 1));
    }

    #[test]
    fn scroll_region_insert_and_delete_lines_stay_inside_margins() {
        let mut grid = TerminalGrid::new(6, 5);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"row0\r\nrow1\r\nrow2\r\nrow3\r\nrow4");

        // Set scroll region rows 2..=4 (1-based), go to row 2, scroll up, insert/delete lines.
        parser.advance(&mut grid, b"\x1b[2;4r\x1b[4;1H\r\nnew4");
        assert_eq!(
            grid.visible_lines(),
            vec!["row0", "row2", "row3", "new4", "row4"]
        );

        parser.advance(&mut grid, b"\x1b[2;1H\x1b[1Lins");
        assert_eq!(
            grid.visible_lines(),
            vec!["row0", "ins", "row2", "row3", "row4"]
        );

        parser.advance(&mut grid, b"\x1b[2;1H\x1b[1M");
        assert_eq!(
            grid.visible_lines(),
            vec!["row0", "row2", "row3", "", "row4"]
        );
    }

    #[test]
    fn split_utf8_and_combining_marks_work_across_advance_calls() {
        let mut grid = TerminalGrid::new(8, 1);
        let mut parser = TerminalParser::new();

        let bytes = "好e\u{0301}".as_bytes();
        parser.advance(&mut grid, &bytes[..2]);
        parser.advance(&mut grid, &bytes[2..]);

        assert_eq!(grid.cell(0, 0).expect("wide").grapheme, "好");
        assert!(grid.cell(1, 0).expect("cont").wide_continuation);
        assert_eq!(grid.cell(2, 0).expect("combined").grapheme, "e\u{0301}");
    }

    #[test]
    fn consumes_decscusr_without_printing_q() {
        let mut grid = TerminalGrid::new(16, 1);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"hi\x1b[4 q!");
        assert_eq!(grid.line_text(0), "hi!");
    }

    #[test]
    fn dsr_queues_cursor_position_report() {
        let mut grid = TerminalGrid::new(20, 5);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"\x1b[3;7H\x1b[6n\x1b[5n");
        assert_eq!(
            parser.take_responses(),
            vec![b"\x1b[3;7R".to_vec(), b"\x1b[0n".to_vec()]
        );
        assert!(parser.take_responses().is_empty());
    }

    #[test]
    fn sgr_attributes_and_colon_rgb_colors_are_captured() {
        let mut grid = TerminalGrid::new(8, 1);
        let mut parser = TerminalParser::new();

        parser.advance(
            &mut grid,
            b"\x1b[2;7;8;9;38:2::10:20:30;48:5:200mZ\x1b[22;27;28;29mW",
        );

        let z = grid.cell(0, 0).expect("z");
        assert!(z.dim);
        assert!(z.reverse);
        assert!(z.hidden);
        assert!(z.strikethrough);
        assert_eq!(z.foreground, CellColor::rgb(10, 20, 30));
        assert_eq!(z.background, CellColor::indexed(200));

        let w = grid.cell(1, 0).expect("w");
        assert!(!w.dim);
        assert!(!w.reverse);
        assert!(!w.hidden);
        assert!(!w.strikethrough);
    }

    #[test]
    fn tab_does_not_overwrite_and_lf_keeps_column() {
        let mut grid = TerminalGrid::new(16, 2);
        let mut parser = TerminalParser::new();

        parser.advance(&mut grid, b"0123456789\r\x1b[C\x09X\nY");
        assert_eq!(grid.line_text(0), "01234567X9");
        assert_eq!(grid.line_text(1), "         Y");
    }

    #[test]
    fn deferred_wrap_and_wide_char_overwrite_clean_orphans() {
        let mut grid = TerminalGrid::new(4, 2);
        let mut parser = TerminalParser::new();

        // Writing 4 chars fills row 0 and triggers deferred wrap; CUP cancels pending wrap.
        parser.advance(&mut grid, b"abcd\r\n");
        assert_eq!(grid.line_text(0), "abcd");
        assert_eq!(grid.line_text(1), "");

        parser.advance(&mut grid, "你!".as_bytes());
        parser.advance(&mut grid, b"\x1b[2;1Hx");
        assert_eq!(grid.cell(0, 1).expect("left").grapheme, "x");
        assert_eq!(grid.cell(1, 1).expect("right cleared").grapheme, " ");
        assert!(!grid.cell(1, 1).expect("not cont").wide_continuation);
    }

    #[test]
    fn apply_input_resize_preserves_content_and_wrap_on_resize() {
        let mut grid = TerminalGrid::new(16, 3);
        grid.set_wrap_on_resize(true);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"hello world\r\nsecond");

        parser.apply_input(
            &mut grid,
            &TerminalInputEvent::Resize {
                columns: 20,
                rows: 4,
            },
        );

        assert!(grid.wrap_on_resize());
        assert_eq!(grid.columns, 20);
        assert_eq!(grid.rows, 4);
        assert_eq!(grid.line_text(0), "hello world");
        assert_eq!(grid.line_text(1), "second");
    }

    #[test]
    fn osc_11_and_111_manage_default_background() {
        let mut grid = TerminalGrid::new(10, 2);
        let mut parser = TerminalParser::new();

        assert_eq!(grid.default_background(), None);

        parser.advance(&mut grid, b"\x1b]11;rgb:1e/2e/3e\x07");
        assert_eq!(
            grid.default_background(),
            Some(TerminalColor::rgb(0x1e, 0x2e, 0x3e))
        );

        parser.advance(&mut grid, b"\x1b]11;rgb:1a2b/3c4d/5e6f\x1b\\");
        assert_eq!(
            grid.default_background(),
            Some(TerminalColor::rgb(0x1a, 0x3c, 0x5e))
        );

        parser.advance(&mut grid, b"\x1b]11;#112233\x07");
        assert_eq!(
            grid.default_background(),
            Some(TerminalColor::rgb(0x11, 0x22, 0x33))
        );

        parser.advance(&mut grid, b"\x1b]11;#abc\x07");
        assert_eq!(
            grid.default_background(),
            Some(TerminalColor::rgb(0xaa, 0xbb, 0xcc))
        );

        // Query `?` or malformed spec preserves existing background.
        parser.advance(&mut grid, b"\x1b]11;?\x07\x1b]11;not-a-color\x07");
        assert_eq!(
            grid.default_background(),
            Some(TerminalColor::rgb(0xaa, 0xbb, 0xcc))
        );

        // OSC 111 resets default background.
        parser.advance(&mut grid, b"\x1b]111\x07");
        assert_eq!(grid.default_background(), None);

        // Full reset (RIS) also clears default background.
        parser.advance(&mut grid, b"\x1b]11;#445566\x07\x1bc");
        assert_eq!(grid.default_background(), None);
    }
}

#[cfg(test)]
mod osc8_tests {
    use super::*;
    use crate::TerminalGrid;

    fn cell_uri(grid: &TerminalGrid, column: u16, row: u16) -> Option<String> {
        grid.cell(column, row)
            .and_then(|cell| cell.hyperlink.as_deref())
            .map(str::to_owned)
    }

    #[test]
    fn osc8_stamps_cells_between_open_and_close_and_clears_on_close() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(
            &mut grid,
            b"\x1b]8;id=7;https://example.test/a?b=1\x1b\\go \x1b]8;;\x07plain",
        );
        // "go " at columns 0..=2 is the hyperlink; "plain" at 3..=7 is not.
        assert_eq!(
            cell_uri(&grid, 0, 0).as_deref(),
            Some("https://example.test/a?b=1")
        );
        assert_eq!(
            cell_uri(&grid, 2, 0).as_deref(),
            Some("https://example.test/a?b=1")
        );
        assert_eq!(cell_uri(&grid, 3, 0), None);
        assert_eq!(cell_uri(&grid, 7, 0), None);
        assert_eq!(parser.style(), CellStyle::default());
        assert_eq!(grid.line_text(0), "go plain");
    }

    #[test]
    fn osc8_state_survives_chunk_boundaries_and_spans_rows_while_open() {
        let mut grid = TerminalGrid::new(8, 3);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]8;;https://example.test/x\x07ab");
        // Next chunk: text, hard newline, more text (hyperlink still open).
        parser.advance(&mut grid, b"cd\r\nef");
        assert_eq!(
            cell_uri(&grid, 0, 0).as_deref(),
            Some("https://example.test/x")
        );
        assert_eq!(
            cell_uri(&grid, 3, 0).as_deref(),
            Some("https://example.test/x")
        );
        assert_eq!(
            cell_uri(&grid, 0, 1).as_deref(),
            Some("https://example.test/x")
        );
        assert_eq!(
            cell_uri(&grid, 1, 1).as_deref(),
            Some("https://example.test/x")
        );
        assert_eq!(cell_uri(&grid, 2, 1), None);
        // Closing OSC in a third chunk stops stamping.
        parser.advance(&mut grid, b"\x1b]8;;\x1b\\gh");
        assert_eq!(
            cell_uri(&grid, 1, 1).as_deref(),
            Some("https://example.test/x")
        );
        assert_eq!(cell_uri(&grid, 2, 1), None);
        assert_eq!(cell_uri(&grid, 3, 1), None);
        assert_eq!(cell_uri(&grid, 4, 1), None);
    }

    #[test]
    fn osc8_hyperlink_survives_scrollback_and_reflow_round_trip() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 2, 16);
        let mut parser = TerminalParser::new();
        // Open a link, print 3 lines (row 0 scrolls into scrollback), close it.
        parser.advance(
            &mut grid,
            b"\x1b]8;;https://scrollback.test/\x1b\\one\r\ntwo\r\nthree\x1b]8;;\x07 tail",
        );
        assert_eq!(grid.scrollback_len(), 2);
        let scroll = grid.line_cells(0).expect("scrollback line");
        assert_eq!(
            scroll[0].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert!(scroll[1].hyperlink.as_deref() == Some("https://scrollback.test/"));
        assert!(scroll[2].hyperlink.as_deref() == Some("https://scrollback.test/"));
        // Row 1 of the scrollback ("two") is fully linked too.
        let second = grid.line_cells(1).expect("second scrollback line");
        assert_eq!(
            second[0].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert_eq!(
            second[2].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert!(second[3].hyperlink.is_none());
        // Visible lines keep their link; " tail" after the close does not.
        let visible = grid.line_cells(2).expect("first visible line");
        assert_eq!(
            visible[0].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert_eq!(
            visible[4].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert!(visible[5].hyperlink.is_none());
        assert!(visible[6].hyperlink.is_none());
        // Existing cells not covered by the link stay plain.
        assert!(scroll[7].hyperlink.is_none());

        // Resize reflow (wrap_on_resize) rebuilds the compressed lines and keeps
        // the hyperlink metadata on the wrapped chunks.
        grid.set_wrap_on_resize(true);
        grid.resize(4, 4);
        assert!(grid.scrollback_len() >= 1);
        let scroll_len = grid.scrollback_len();
        let mut linked = 0usize;
        for absolute in 0..grid.total_lines() {
            let cells = grid.line_cells(absolute).expect("reambled line");
            for cell in cells {
                if cell.hyperlink.as_deref() == Some("https://scrollback.test/") {
                    linked += 1;
                }
            }
        }
        assert!(linked > 0, "hyperlinks survive scrollback reflow");
        // "three ta" reflows to "thre" + "e ta"; the continuation row keeps the
        // hyperlink on the linked cell and leaves the plain tail unlinked.
        let continuation = grid
            .line_cells(scroll_len + 2)
            .expect("wrapped continuation");
        assert_eq!(
            continuation[0].hyperlink.as_deref(),
            Some("https://scrollback.test/")
        );
        assert!(continuation[3].hyperlink.is_none());
    }

    #[test]
    fn osc8_does_not_leak_into_erased_cells_or_through_ris() {
        let mut grid = TerminalGrid::new(10, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]8;;https://e.test/\x07abc\x1b[K");
        // EL erases from the cursor to the end; the printed cells stay linked.
        assert!(grid.cell(0, 0).unwrap().hyperlink.is_some());
        assert!(grid.cell(9, 0).unwrap().hyperlink.is_none());
        // RIS resets the open hyperlink: text after it is plain.
        parser.advance(&mut grid, b"\x1bcxy");
        assert_eq!(grid.line_text(0), "xy");
        assert!(grid.cell(0, 0).unwrap().hyperlink.is_none());
        assert!(grid.active_hyperlink().is_none());
    }
}

#[cfg(test)]
mod cwd_tests {
    use super::*;

    #[test]
    fn osc7_reports_cwd_with_bel_and_st_terminators() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]7;file://host/home/user\x07");
        assert_eq!(grid.reported_cwd(), Some("/home/user"));
        parser.advance(&mut grid, b"\x1b]7;file://host/var/log\x1b\\");
        assert_eq!(grid.reported_cwd(), Some("/var/log"));
        // OSC 7 must not print its payload or change the default background.
        assert_eq!(grid.line_text(0), "");
        assert_eq!(grid.default_background(), None);
    }

    #[test]
    fn osc7_reports_survive_chunk_boundaries_and_percent_encoding() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]7;file://host/home/my%20user");
        assert_eq!(grid.reported_cwd(), None);
        parser.advance(&mut grid, b"\x07");
        assert_eq!(grid.reported_cwd(), Some("/home/my user"));
    }

    #[test]
    fn osc9_9_reports_windows_and_unix_cwd() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]9;9;C:\\Users\\name\x07");
        assert_eq!(grid.reported_cwd(), Some("C:/Users/name"));
        parser.advance(&mut grid, b"\x1b]9;9;/srv/app\x1b\\");
        assert_eq!(grid.reported_cwd(), Some("/srv/app"));
        // Other OSC 9 subcommands are not cwd reports.
        parser.advance(&mut grid, b"\x1b]9;0;build finished\x07");
        assert_eq!(grid.reported_cwd(), Some("/srv/app"));
    }

    #[test]
    fn invalid_cwd_reports_are_ignored_and_keep_the_last_value() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]7;file://host/home/user\x07");
        parser.advance(&mut grid, b"\x1b]7;http://host/home/user\x07");
        parser.advance(&mut grid, b"\x1b]7;file://host\x07");
        parser.advance(&mut grid, b"\x1b]9;9;relative\\path\x07");
        parser.advance(&mut grid, b"\x1b]9;0;notification\x07");
        assert_eq!(grid.reported_cwd(), Some("/home/user"));
    }

    #[test]
    fn ris_clears_reported_cwd_but_alternate_screen_keeps_it() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"\x1b]7;file://host/home/user\x07");
        parser.advance(&mut grid, b"\x1b[?1049h\x1b[2J\x1b[Hfullscreen");
        assert!(grid.modes().alternate_screen);
        assert_eq!(grid.reported_cwd(), Some("/home/user"));
        // A report emitted while the alternate screen is active still applies.
        parser.advance(&mut grid, b"\x1b]7;file://host/home/other\x07");
        assert_eq!(grid.reported_cwd(), Some("/home/other"));
        parser.advance(&mut grid, b"\x1b[?1049l");
        assert!(!grid.modes().alternate_screen);
        assert_eq!(grid.reported_cwd(), Some("/home/other"));
        // RIS resets the terminal state, including the reported directory.
        parser.advance(&mut grid, b"\x1bc");
        assert_eq!(grid.reported_cwd(), None);
    }
}

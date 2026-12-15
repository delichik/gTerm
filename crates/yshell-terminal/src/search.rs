//! Terminal search helpers.

use regex::{Regex, RegexBuilder};

use crate::{grid::TerminalGrid, selection::GridPoint};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub start: GridPoint,
    pub end: GridPoint,
}

impl SearchQuery {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            case_sensitive: false,
            whole_word: false,
            regex: false,
        }
    }

    #[must_use]
    pub const fn case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self
    }

    #[must_use]
    pub const fn whole_word(mut self, whole_word: bool) -> Self {
        self.whole_word = whole_word;
        self
    }

    #[must_use]
    pub const fn regex(mut self, regex: bool) -> Self {
        self.regex = regex;
        self
    }

    /// Search visible lines. Invalid regex returns `Err` with a short reason.
    pub fn try_find_in_grid(&self, grid: &TerminalGrid) -> Result<Vec<SearchMatch>, String> {
        if self.text.is_empty() {
            return Ok(Vec::new());
        }

        if self.regex {
            return self.find_regex_in_grid(grid);
        }

        Ok(self.find_literal_in_grid(grid))
    }

    #[must_use]
    pub fn find_in_grid(&self, grid: &TerminalGrid) -> Vec<SearchMatch> {
        self.try_find_in_grid(grid).unwrap_or_default()
    }

    fn find_literal_in_grid(&self, grid: &TerminalGrid) -> Vec<SearchMatch> {
        let needle = if self.case_sensitive {
            self.text.clone()
        } else {
            self.text.to_lowercase()
        };
        if needle.is_empty() {
            return Vec::new();
        }
        let whole_word = self.whole_word;

        (0..grid.rows)
            .flat_map(|row_index| {
                let row = SearchRow::from_grid(grid, row_index);
                let (haystack, byte_cols) = if self.case_sensitive {
                    (row.text, row.byte_cols)
                } else {
                    row.into_lowercased()
                };
                let mut offset = 0;
                let mut matches = Vec::new();
                while let Some(found) = haystack[offset..].find(&needle) {
                    let start_byte = offset + found;
                    let end_byte = start_byte + needle.len();
                    if !whole_word || is_whole_word_boundary(&haystack, start_byte, end_byte) {
                        if let (Some(&(start_col, _)), Some(&(_, end_col))) = (
                            byte_cols.get(start_byte),
                            end_byte.checked_sub(1).and_then(|idx| byte_cols.get(idx)),
                        ) {
                            matches.push(SearchMatch {
                                start: GridPoint {
                                    column: start_col,
                                    row: row_index,
                                },
                                end: GridPoint {
                                    column: end_col,
                                    row: row_index,
                                },
                            });
                        }
                    }
                    offset = end_byte;
                }
                matches
            })
            .collect()
    }

    fn find_regex_in_grid(&self, grid: &TerminalGrid) -> Result<Vec<SearchMatch>, String> {
        let pattern = RegexBuilder::new(&self.text)
            .case_insensitive(!self.case_sensitive)
            .build()
            .map_err(|error| format!("Invalid regex: {error}"))?;
        let whole_word = self.whole_word;

        Ok((0..grid.rows)
            .flat_map(|row_index| {
                let row = SearchRow::from_grid(grid, row_index);
                regex_matches_on_line(&pattern, &row, row_index, whole_word)
            })
            .collect())
    }
}

struct SearchRow {
    text: String,
    byte_cols: Vec<(u16, u16)>,
}

impl SearchRow {
    fn from_grid(grid: &TerminalGrid, row: u16) -> Self {
        let Some(cells) = grid.visible_cells(row) else {
            return Self {
                text: String::new(),
                byte_cols: Vec::new(),
            };
        };
        let mut text = String::new();
        let mut byte_cols = Vec::new();
        for (column, cell) in cells.iter().enumerate() {
            if cell.wide_continuation {
                continue;
            }
            let lead_col = column as u16;
            let end_col = if cells
                .get(column + 1)
                .is_some_and(|next| next.wide_continuation)
            {
                lead_col.saturating_add(1)
            } else {
                lead_col
            };
            let grapheme = cell.grapheme.as_str();
            text.push_str(grapheme);
            for _ in 0..grapheme.len() {
                byte_cols.push((lead_col, end_col));
            }
        }
        let trimmed_len = text.trim_end().len();
        text.truncate(trimmed_len);
        byte_cols.truncate(trimmed_len);
        Self { text, byte_cols }
    }

    fn into_lowercased(self) -> (String, Vec<(u16, u16)>) {
        let mut text = String::with_capacity(self.text.len());
        let mut byte_cols = Vec::with_capacity(self.byte_cols.len());
        let mut buf = [0u8; 4];
        for (byte_index, ch) in self.text.char_indices() {
            let cols = self.byte_cols[byte_index];
            for lower in ch.to_lowercase() {
                let encoded = lower.encode_utf8(&mut buf);
                text.push_str(encoded);
                for _ in 0..encoded.len() {
                    byte_cols.push(cols);
                }
            }
        }
        (text, byte_cols)
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_whole_word_boundary(line: &str, start_byte: usize, end_byte: usize) -> bool {
    let before_ok = line[..start_byte]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_word_char(ch));
    let after_ok = line[end_byte..]
        .chars()
        .next()
        .is_none_or(|ch| !is_word_char(ch));
    before_ok && after_ok
}

fn regex_matches_on_line(
    pattern: &Regex,
    row_data: &SearchRow,
    row: u16,
    whole_word: bool,
) -> Vec<SearchMatch> {
    let line = row_data.text.as_str();
    pattern
        .find_iter(line)
        .filter_map(|found| {
            let start_byte = found.start();
            let end_byte = found.end();
            if start_byte >= end_byte {
                return None;
            }
            if whole_word && !is_whole_word_boundary(line, start_byte, end_byte) {
                return None;
            }
            let &(start_col, _) = row_data.byte_cols.get(start_byte)?;
            let &(_, end_col) = row_data.byte_cols.get(end_byte.checked_sub(1)?)?;
            Some(SearchMatch {
                start: GridPoint {
                    column: start_col,
                    row,
                },
                end: GridPoint {
                    column: end_col,
                    row,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{parser::TerminalParser, TerminalGrid};

    use super::*;

    #[test]
    fn searches_visible_lines_case_insensitively() {
        let mut grid = TerminalGrid::new(20, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"Prompt> Secret\r\nsecret again");

        let matches = SearchQuery::new("secret").find_in_grid(&grid);

        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].start, GridPoint { column: 8, row: 0 });
        assert_eq!(matches[1].start, GridPoint { column: 0, row: 1 });
    }

    #[test]
    fn searches_visible_lines_with_regex() {
        let mut grid = TerminalGrid::new(24, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"id=42 name=yshell");

        let matches = SearchQuery::new(r"id=\d+")
            .regex(true)
            .try_find_in_grid(&grid)
            .expect("valid regex");

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start, GridPoint { column: 0, row: 0 });
        assert_eq!(matches[0].end, GridPoint { column: 4, row: 0 });
    }

    #[test]
    fn invalid_regex_returns_error() {
        let grid = TerminalGrid::new(8, 1);
        let error = SearchQuery::new("[")
            .regex(true)
            .try_find_in_grid(&grid)
            .expect_err("invalid regex");
        assert!(error.contains("Invalid regex"));
    }

    #[test]
    fn case_insensitive_search_handles_expanding_unicode_without_panicking() {
        let mut grid = TerminalGrid::new(16, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "İa".as_bytes());

        let matches = SearchQuery::new("a").find_in_grid(&grid);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start, GridPoint { column: 1, row: 0 });
        assert_eq!(matches[0].end, GridPoint { column: 1, row: 0 });
    }

    #[test]
    fn search_columns_account_for_wide_cjk_glyphs() {
        let mut grid = TerminalGrid::new(16, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "你好secret".as_bytes());

        let cjk = SearchQuery::new("你好").find_in_grid(&grid);
        assert_eq!(cjk.len(), 1);
        assert_eq!(cjk[0].start, GridPoint { column: 0, row: 0 });
        assert_eq!(cjk[0].end, GridPoint { column: 3, row: 0 });

        let literal = SearchQuery::new("secret").find_in_grid(&grid);
        assert_eq!(literal.len(), 1);
        assert_eq!(literal[0].start, GridPoint { column: 4, row: 0 });
        assert_eq!(literal[0].end, GridPoint { column: 9, row: 0 });

        let regex = SearchQuery::new("你好secret")
            .regex(true)
            .try_find_in_grid(&grid)
            .expect("valid regex");
        assert_eq!(regex.len(), 1);
        assert_eq!(regex[0].start, GridPoint { column: 0, row: 0 });
        assert_eq!(regex[0].end, GridPoint { column: 9, row: 0 });

        let regex_ascii = SearchQuery::new("secret")
            .regex(true)
            .try_find_in_grid(&grid)
            .expect("valid regex");
        assert_eq!(regex_ascii.len(), 1);
        assert_eq!(regex_ascii[0].start, GridPoint { column: 4, row: 0 });
        assert_eq!(regex_ascii[0].end, GridPoint { column: 9, row: 0 });
    }
}

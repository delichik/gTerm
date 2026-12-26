//! Terminal selection primitives.

use crate::grid::TerminalGrid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPoint {
    pub column: u16,
    pub row: u16,
}

impl Ord for GridPoint {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.row, self.column).cmp(&(other.row, other.column))
    }
}

impl PartialOrd for GridPoint {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRange {
    pub start: GridPoint,
    pub end: GridPoint,
}

impl SelectionRange {
    #[must_use]
    pub fn normalized(self) -> Self {
        if self.start <= self.end {
            self
        } else {
            Self {
                start: self.end,
                end: self.start,
            }
        }
    }

    /// Number of display (grid) rows covered by the normalized range.
    ///
    /// The range is inclusive at both ends, so a single-row selection counts
    /// `1`. Blank rows and each soft-wrapped row are display rows too and are
    /// counted individually; the content of the rows does not matter. Empty
    /// selections are represented by `None` at the callers, not by a range.
    #[must_use]
    pub fn display_line_count(self) -> usize {
        let range = self.normalized();
        usize::from(range.end.row - range.start.row) + 1
    }

    /// True when the normalized range covers the cell.
    #[must_use]
    pub fn contains(self, column: u16, row: u16) -> bool {
        let range = self.normalized();
        if row < range.start.row || row > range.end.row {
            return false;
        }
        let start = if row == range.start.row {
            range.start.column
        } else {
            0
        };
        let end = if row == range.end.row {
            range.end.column
        } else {
            u16::MAX
        };
        column >= start && column <= end
    }

    #[must_use]
    pub fn copy_text(self, grid: &TerminalGrid) -> String {
        let range = self.normalized();
        let mut lines = Vec::new();
        for row in range.start.row..=range.end.row {
            let mut start_column = if row == range.start.row {
                range.start.column
            } else {
                0
            };
            if start_column > 0
                && grid
                    .cell(start_column, row)
                    .is_some_and(|cell| cell.wide_continuation)
            {
                start_column -= 1;
            }
            let end_column = if row == range.end.row {
                range.end.column
            } else {
                grid.columns.saturating_sub(1)
            };
            let line = (start_column..=end_column.min(grid.columns.saturating_sub(1)))
                .filter_map(|column| grid.cell(column, row))
                .filter(|cell| !cell.wide_continuation)
                .map(|cell| cell.grapheme.as_str())
                .collect::<String>()
                .trim_end()
                .to_owned();
            lines.push(line);
        }
        lines.join("\n")
    }

    /// Copy a range whose rows are absolute lines (scrollback aware).
    ///
    /// Soft-wrapped rows inside the range are joined without a newline: a
    /// logical line that wrapped over several rows copies back as the single
    /// line the program printed.
    #[must_use]
    pub fn copy_text_absolute(self, grid: &TerminalGrid) -> String {
        let range = self.normalized();
        let mut lines: Vec<String> = Vec::new();
        for row in range.start.row..=range.end.row {
            let Some(cells) = grid.line_cells(usize::from(row)) else {
                break;
            };
            let mut start_column = if row == range.start.row {
                usize::from(range.start.column)
            } else {
                0
            };
            if start_column > 0
                && cells
                    .get(start_column)
                    .is_some_and(|cell| cell.wide_continuation)
            {
                start_column -= 1;
            }
            let end_column = if row == range.end.row {
                usize::from(range.end.column)
            } else {
                cells.len().saturating_sub(1)
            };
            let raw = cells
                .iter()
                .enumerate()
                .filter(|(column, cell)| {
                    *column >= start_column && *column <= end_column && !cell.wide_continuation
                })
                .map(|(_, cell)| cell.grapheme.as_str())
                .collect::<String>();
            // Keep the full width of a row that continues into the next row of
            // this selection (the next row's text follows directly); trim the
            // trailing blanks only where the logical line ends.
            let continues = row < range.end.row && grid.line_wraps_from_prev(usize::from(row) + 1);
            let joined_to_previous =
                row > range.start.row && grid.line_wraps_from_prev(usize::from(row));
            if joined_to_previous {
                if let Some(previous) = lines.last_mut() {
                    previous.push_str(&raw);
                    if !continues {
                        let trimmed = previous.trim_end().to_owned();
                        *previous = trimmed;
                    }
                }
            } else {
                let line = if continues {
                    raw
                } else {
                    raw.trim_end().to_owned()
                };
                lines.push(line);
            }
        }
        lines.join("\n")
    }

    /// A selection covering every addressable line.
    #[must_use]
    pub fn select_all(grid: &TerminalGrid) -> Option<Self> {
        if grid.columns == 0 || grid.total_lines() == 0 {
            return None;
        }
        Some(Self {
            start: GridPoint { column: 0, row: 0 },
            end: GridPoint {
                column: grid.columns.saturating_sub(1),
                row: u16::try_from(grid.total_lines() - 1).unwrap_or(u16::MAX),
            },
        })
    }

    /// Expand a point into the word around it on its absolute line.
    ///
    /// Word characters are anything that is neither whitespace nor ASCII
    /// punctuation; returns `None` when the point is not on a word.
    #[must_use]
    pub fn word_at(grid: &TerminalGrid, point: GridPoint) -> Option<Self> {
        let cells = grid.line_cells(usize::from(point.row))?;
        if usize::from(point.column) >= cells.len() {
            return None;
        }
        let characters = cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| !cell.wide_continuation)
            .map(|(column, cell)| (column as u16, cell.grapheme.chars().next().unwrap_or(' ')))
            .collect::<Vec<_>>();
        let index = characters
            .iter()
            .enumerate()
            .filter(|(_, (column, _))| *column <= point.column)
            .map(|(index, _)| index)
            .next_back()?;
        if !is_word_character(characters[index].1) {
            return None;
        }
        let mut start = index;
        while start > 0 && is_word_character(characters[start - 1].1) {
            start -= 1;
        }
        let mut end = index;
        while end + 1 < characters.len() && is_word_character(characters[end + 1].1) {
            end += 1;
        }
        let mut end_column = characters[end].0;
        if cells
            .get(usize::from(end_column) + 1)
            .is_some_and(|next| next.wide_continuation)
        {
            end_column = end_column.saturating_add(1);
        }
        Some(Self {
            start: GridPoint {
                column: characters[start].0,
                row: point.row,
            },
            end: GridPoint {
                column: end_column,
                row: point.row,
            },
        })
    }

    /// Select the whole logical line under a point on its absolute line.
    ///
    /// This is the triple-click gesture: the range starts at column 0 of the
    /// first row of the logical line and ends at the last grid column of its
    /// last row. A soft-wrapped logical line is merged: all rows that continue
    /// the line above (and the rows the line continues into) are included, so
    /// `copy_text_absolute` yields the full logical text with wrapped rows
    /// joined and trailing blanks trimmed. Returns `None` when the grid has no
    /// columns or the row is not addressable (out of range / zero-size grid).
    #[must_use]
    pub fn line_at(grid: &TerminalGrid, point: GridPoint) -> Option<Self> {
        if grid.columns == 0 {
            return None;
        }
        let row = usize::from(point.row);
        if row >= grid.total_lines() {
            return None;
        }
        let mut first = row;
        while first > 0 && grid.line_wraps_from_prev(first) {
            first -= 1;
        }
        let mut last = row;
        while last + 1 < grid.total_lines() && grid.line_wraps_from_prev(last + 1) {
            last += 1;
        }
        Some(Self {
            start: GridPoint {
                column: 0,
                row: u16::try_from(first).unwrap_or(u16::MAX),
            },
            end: GridPoint {
                column: grid.columns.saturating_sub(1),
                row: u16::try_from(last).unwrap_or(u16::MAX),
            },
        })
    }
}

fn is_word_character(character: char) -> bool {
    !character.is_whitespace() && !character.is_ascii_punctuation()
}

#[cfg(test)]
mod tests {
    use crate::{parser::TerminalParser, TerminalGrid};

    use super::*;

    #[test]
    fn copies_multiline_selection() {
        let mut grid = TerminalGrid::new(5, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"hello\r\nworld");

        let selection = SelectionRange {
            start: GridPoint { column: 1, row: 0 },
            end: GridPoint { column: 2, row: 1 },
        };

        assert_eq!(selection.copy_text(&grid), "ello\nwor");
    }

    #[test]
    fn normalizes_reverse_selections() {
        let selection = SelectionRange {
            start: GridPoint { column: 4, row: 3 },
            end: GridPoint { column: 1, row: 1 },
        }
        .normalized();

        assert_eq!(selection.start, GridPoint { column: 1, row: 1 });
        assert_eq!(selection.end, GridPoint { column: 4, row: 3 });
        assert!(selection.contains(2, 2));
        assert!(!selection.contains(5, 3));
    }

    #[test]
    fn display_line_count_counts_inclusive_rows_for_single_multi_and_reversed_ranges() {
        let single = SelectionRange {
            start: GridPoint { column: 2, row: 4 },
            end: GridPoint { column: 7, row: 4 },
        };
        assert_eq!(single.display_line_count(), 1);
        // A one-cell selection is still one row.
        let cell = SelectionRange {
            start: GridPoint { column: 2, row: 4 },
            end: GridPoint { column: 2, row: 4 },
        };
        assert_eq!(cell.display_line_count(), 1);

        let multi = SelectionRange {
            start: GridPoint { column: 9, row: 1 },
            end: GridPoint { column: 0, row: 4 },
        };
        assert_eq!(multi.display_line_count(), 4);
        // Reversed drags count the same normalized rows.
        let reversed = SelectionRange {
            start: multi.end,
            end: multi.start,
        };
        assert_eq!(reversed.display_line_count(), 4);
        // The widest representable range must not overflow `u16`.
        let widest = SelectionRange {
            start: GridPoint { column: 0, row: 0 },
            end: GridPoint {
                column: 0,
                row: u16::MAX,
            },
        };
        assert_eq!(widest.display_line_count(), usize::from(u16::MAX) + 1);
    }

    #[test]
    fn display_line_count_includes_blank_rows_and_soft_wrapped_rows() {
        // 8 columns, 4 rows: "one", a blank row, "three", then an unused row.
        let mut grid = TerminalGrid::new(8, 4);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\n\r\nthree");

        // Selecting the text row, the blank row and the next text row covers
        // three display rows even though the copied text has an empty middle
        // line and trailing blanks are trimmed.
        let rows = SelectionRange {
            start: GridPoint { column: 0, row: 0 },
            end: GridPoint { column: 5, row: 2 },
        };
        assert_eq!(rows.copy_text_absolute(&grid), "one\n\nthree");
        assert_eq!(rows.display_line_count(), 3);

        // Selecting only blank rows still counts them as display rows.
        let blank = SelectionRange {
            start: GridPoint { column: 0, row: 1 },
            end: GridPoint { column: 7, row: 1 },
        };
        assert_eq!(blank.copy_text_absolute(&grid), "");
        assert_eq!(blank.display_line_count(), 1);

        // A soft-wrapped logical line spans two display rows; triple-click's
        // `line_at` merges both rows into the range and both are counted.
        let mut wrapped_grid = TerminalGrid::new(8, 4);
        let mut wrapped_parser = TerminalParser::new();
        wrapped_parser.advance(&mut wrapped_grid, b"abcdefghij");
        let wrapped = SelectionRange::line_at(&wrapped_grid, GridPoint { column: 3, row: 1 })
            .expect("wrapped logical line");
        assert_eq!(wrapped.display_line_count(), 2);
        assert_eq!(wrapped.copy_text_absolute(&wrapped_grid), "abcdefghij");
    }

    #[test]
    fn copies_absolute_range_across_scrollback() {
        let mut grid = TerminalGrid::with_scrollback_limit(10, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour");

        assert_eq!(grid.scrollback_len(), 2);
        let selection = SelectionRange {
            start: GridPoint { column: 1, row: 0 },
            end: GridPoint { column: 2, row: 3 },
        };

        assert_eq!(selection.copy_text_absolute(&grid), "ne\ntwo\nthree\nfou");
    }

    #[test]
    fn select_all_covers_scrollback_and_screen() {
        let mut grid = TerminalGrid::with_scrollback_limit(5, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"aa\r\nbb\r\ncc");

        let selection = SelectionRange::select_all(&grid).expect("selection");
        assert_eq!(selection.start, GridPoint { column: 0, row: 0 });
        assert_eq!(selection.end, GridPoint { column: 4, row: 2 });
        assert_eq!(selection.copy_text_absolute(&grid), "aa\nbb\ncc");

        let empty = TerminalGrid::new(0, 0);
        assert!(SelectionRange::select_all(&empty).is_none());
    }

    #[test]
    fn word_at_expands_on_whitespace_and_punctuation_boundaries() {
        let mut grid = TerminalGrid::new(32, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"git commit -m message.txt");

        let word = SelectionRange::word_at(&grid, GridPoint { column: 1, row: 0 })
            .expect("word under cursor");
        assert_eq!(word.start, GridPoint { column: 0, row: 0 });
        assert_eq!(word.end, GridPoint { column: 2, row: 0 });
        assert_eq!(word.copy_text_absolute(&grid), "git");

        let flag = SelectionRange::word_at(&grid, GridPoint { column: 5, row: 0 })
            .expect("word under cursor");
        assert_eq!(flag.copy_text_absolute(&grid), "commit");

        let path = SelectionRange::word_at(&grid, GridPoint { column: 14, row: 0 })
            .expect("word under cursor");
        assert_eq!(path.copy_text_absolute(&grid), "message");

        assert!(SelectionRange::word_at(&grid, GridPoint { column: 3, row: 0 }).is_none());
        assert!(SelectionRange::word_at(&grid, GridPoint { column: 1, row: 5 }).is_none());
    }

    #[test]
    fn word_at_reads_compressed_scrollback_lines() {
        let mut grid = TerminalGrid::with_scrollback_limit(16, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"git commit -m message\r\nsecond\r\nthird");

        assert_eq!(grid.scrollback_len(), 2);
        let word = SelectionRange::word_at(&grid, GridPoint { column: 6, row: 0 })
            .expect("word on a scrollback line");
        assert_eq!(word.start, GridPoint { column: 4, row: 0 });
        assert_eq!(word.end, GridPoint { column: 9, row: 0 });
        assert_eq!(word.copy_text_absolute(&grid), "commit");
    }

    #[test]
    fn normalizes_downward_left_and_upward_right_multiline_selections() {
        let mut grid = TerminalGrid::new(8, 3);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"abcdefgh\r\nijklmnop\r\nqrstuvwx");

        // Downward-left: row 0 col 5 -> row 1 col 2
        let down_left = SelectionRange {
            start: GridPoint { column: 5, row: 0 },
            end: GridPoint { column: 2, row: 1 },
        };
        let norm_dl = down_left.normalized();
        assert_eq!(norm_dl.start, GridPoint { column: 5, row: 0 });
        assert_eq!(norm_dl.end, GridPoint { column: 2, row: 1 });
        assert_eq!(down_left.copy_text(&grid), "fgh\nijk");

        // Upward-right: row 2 col 1 -> row 0 col 6
        let up_right = SelectionRange {
            start: GridPoint { column: 1, row: 2 },
            end: GridPoint { column: 6, row: 0 },
        };
        let norm_ur = up_right.normalized();
        assert_eq!(norm_ur.start, GridPoint { column: 6, row: 0 });
        assert_eq!(norm_ur.end, GridPoint { column: 1, row: 2 });
        assert_eq!(up_right.copy_text(&grid), "gh\nijklmnop\nqr");
    }

    #[test]
    fn word_at_wide_char_includes_continuation_and_ignores_past_row_end() {
        let mut grid = TerminalGrid::new(10, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "你好世界".as_bytes());

        // Past row end should return None instead of picking the last cell
        assert!(SelectionRange::word_at(&grid, GridPoint { column: 25, row: 0 }).is_none());

        let word = SelectionRange::word_at(&grid, GridPoint { column: 3, row: 0 })
            .expect("word at wide continuation");
        assert_eq!(word.start, GridPoint { column: 0, row: 0 });
        assert_eq!(word.end, GridPoint { column: 7, row: 0 });
        assert_eq!(word.copy_text_absolute(&grid), "你好世界");
    }

    #[test]
    fn copy_text_from_wide_continuation_includes_wide_char() {
        let mut grid = TerminalGrid::new(10, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "a你好b".as_bytes());

        // '你' occupies columns 1..=2, '好' occupies 3..=4, 'b' occupies 5.
        let range = SelectionRange {
            start: GridPoint { column: 2, row: 0 },
            end: GridPoint { column: 5, row: 0 },
        };
        assert_eq!(range.copy_text(&grid), "你好b");
        assert_eq!(range.copy_text_absolute(&grid), "你好b");
    }

    #[test]
    fn line_at_selects_the_whole_absolute_row_including_scrollback() {
        let mut grid = TerminalGrid::with_scrollback_limit(16, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"first line\r\nsecond row\r\nthird");
        assert_eq!(grid.scrollback_len(), 1);

        let scrollback = SelectionRange::line_at(&grid, GridPoint { column: 4, row: 0 })
            .expect("scrollback line");
        assert_eq!(scrollback.start, GridPoint { column: 0, row: 0 });
        assert_eq!(scrollback.end, GridPoint { column: 15, row: 0 });
        assert_eq!(scrollback.copy_text_absolute(&grid), "first line");

        let live =
            SelectionRange::line_at(&grid, GridPoint { column: 7, row: 2 }).expect("live row");
        assert_eq!(live.start, GridPoint { column: 0, row: 2 });
        assert_eq!(live.end, GridPoint { column: 15, row: 2 });
        assert_eq!(live.copy_text_absolute(&grid), "third");

        let second = SelectionRange::line_at(&grid, GridPoint { column: 0, row: 1 })
            .expect("second live row");
        assert_eq!(second.copy_text_absolute(&grid), "second row");

        // Out-of-range rows and zero-column grids never produce a range.
        assert!(SelectionRange::line_at(&grid, GridPoint { column: 0, row: 9 }).is_none());
        let empty = TerminalGrid::new(0, 0);
        assert!(SelectionRange::line_at(&empty, GridPoint { column: 0, row: 0 }).is_none());
    }

    #[test]
    fn line_at_keeps_wide_characters_whole_and_trims_trailing_blanks() {
        let mut grid = TerminalGrid::new(8, 1);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "你好 abc".as_bytes());
        let line = SelectionRange::line_at(&grid, GridPoint { column: 4, row: 0 })
            .expect("line under cursor");
        assert_eq!(line.start, GridPoint { column: 0, row: 0 });
        assert_eq!(line.end, GridPoint { column: 7, row: 0 });
        assert_eq!(line.copy_text_absolute(&grid), "你好 abc");
    }

    #[test]
    fn line_at_merges_a_soft_wrapped_logical_line_across_visible_and_scrollback_rows() {
        // 10 columns, 3 rows: 25 chars fill row 0, 1 and half of row 2, then
        // CRLF scrolls row 0 ("abcdefghij") into scrollback and leaves the
        // wrapped tail ("klmnopqrst" + "uvwxy") on the visible screen.
        let mut grid = TerminalGrid::new(10, 3);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"abcdefghijklmnopqrstuvwxy\r\ntail");
        assert_eq!(grid.scrollback_len(), 1);
        assert!(!grid.line_wraps_from_prev(0));
        assert!(grid.line_wraps_from_prev(1));
        assert!(grid.line_wraps_from_prev(2));
        assert!(!grid.line_wraps_from_prev(3));
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("abcdefghij"));
        assert_eq!(grid.line_text_absolute(1).as_deref(), Some("klmnopqrst"));
        assert_eq!(grid.line_text_absolute(2).as_deref(), Some("uvwxy"));
        assert_eq!(grid.line_text_absolute(3).as_deref(), Some("tail"));

        // The wrapped logical line starts on the scrollback row and continues
        // through visible rows 0..=1: triple-clicking any of its rows selects
        // absolute rows 0..=2, and copying joins the wrapped rows without a
        // newline.
        let logical = SelectionRange::line_at(&grid, GridPoint { column: 3, row: 2 })
            .expect("logical line under the visible wrapped row");
        assert_eq!(logical.start, GridPoint { column: 0, row: 0 });
        assert_eq!(logical.end, GridPoint { column: 9, row: 2 });
        assert_eq!(
            logical.copy_text_absolute(&grid),
            "abcdefghijklmnopqrstuvwxy"
        );

        let from_visible_middle = SelectionRange::line_at(&grid, GridPoint { column: 0, row: 1 })
            .expect("logical line from a middle wrapped row");
        assert_eq!(from_visible_middle, logical);
        let from_scrollback = SelectionRange::line_at(&grid, GridPoint { column: 4, row: 0 })
            .expect("logical line from its scrollback head row");
        assert_eq!(from_scrollback, logical);

        // The trailing "tail" line starts after a CRLF: it is a separate logical
        // line and is never merged into the wrapped one.
        let tail =
            SelectionRange::line_at(&grid, GridPoint { column: 1, row: 3 }).expect("tail line");
        assert_eq!(tail.start, GridPoint { column: 0, row: 3 });
        assert_eq!(tail.end, GridPoint { column: 9, row: 3 });
        assert_eq!(tail.copy_text_absolute(&grid), "tail");
    }

    #[test]
    fn wrapped_logical_line_kept_in_scrollback_is_still_merged() {
        // 5 columns, 2 rows: 12 chars wrap row 0 -> row 1 -> row 1 again after
        // the scroll; the wrapped head sits in scrollback.
        let mut grid = TerminalGrid::new(5, 2);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"abcdefghijkl");
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("abcde"));
        assert_eq!(grid.line_text_absolute(1).as_deref(), Some("fghij"));
        assert_eq!(grid.line_text_absolute(2).as_deref(), Some("kl"));
        assert!(grid.line_wraps_from_prev(1));
        assert!(grid.line_wraps_from_prev(2));

        let logical = SelectionRange::line_at(&grid, GridPoint { column: 0, row: 2 })
            .expect("wrapped line reaching into scrollback");
        assert_eq!(logical.start, GridPoint { column: 0, row: 0 });
        assert_eq!(logical.end, GridPoint { column: 4, row: 2 });
        assert_eq!(logical.copy_text_absolute(&grid), "abcdefghijkl");
    }
}

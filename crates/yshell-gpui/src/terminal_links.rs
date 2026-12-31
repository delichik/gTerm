//! Link regions over a rendered terminal snapshot: OSC 8 hyperlinks and
//! plain-text http(s) URLs.
//!
//! Two sources are merged:
//!
//! * **OSC 8** — the terminal core stamps every cell printed while a hyperlink
//!   is open with its URI. The wire snapshot carries a per-snapshot URI table
//!   (`hyperlinks`) and a `hyperlink_id` per cell, so the Shell can hit-test
//!   OSC 8 links without re-parsing output. Every cell of an OSC 8 region is
//!   clickable, whatever its visible text is; rows scrolled out of the
//!   viewport are not in the snapshot (the Host re-renders the visible slice
//!   from scrollback, so scrolling a link back into view restores it).
//! * **Plain text** — visible `http://` / `https://` URLs in cells that do
//!   *not* belong to an OSC 8 hyperlink are detected directly from the cell
//!   graphemes, as before. A plain URL never spans rows (a URL that wraps is
//!   only clickable up to the row end); OSC 8 regions cover wrapped rows.
//!
//! Activation: Ctrl+click (Cmd+click as `platform`) on a link cell opens the
//! URL in the system browser through GPUI's `App::open_url`; the terminal
//! context menu prepends "Open Link" when the right-click landed on a link
//! cell; the Shell keyboard shortcut opens the hovered link (or a selected
//! URL). Everything here is pure and unit-tested without a window.
//!
//! Only `http://` and `https://` URIs are treated as openable links; other
//! OSC 8 payloads (`file:`, custom schemes, …) are ignored on purpose so a
//! terminal program cannot make the Shell launch arbitrary protocol handlers.
//! Detection of plain text stays conservative: non-empty host, RFC 3986 ASCII
//! subset, trailing punctuation / unbalanced closing brackets trimmed, and a
//! scheme glued to a preceding word character (`xhttp://`) is not a link.

use yshell_gpui_host::WireTerminalCell;

/// One detected link region occupying cells `start_col..=end_col` on one
/// viewport `row`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    /// Viewport row (`0` = top visible row).
    pub row: u16,
    /// First cell column of the link (inclusive).
    pub start_col: u16,
    /// Last cell column of the link (inclusive; a wide character's continuation
    /// cell is included).
    pub end_col: u16,
    /// The URL to open (OSC 8 URI verbatim, or the plain-text URL as it appears
    /// in the cells with scheme preserved).
    pub url: String,
    /// `true` when the region came from OSC 8 hyperlink metadata, `false` for
    /// a plain-text URL detected from the visible graphemes.
    pub osc8: bool,
}

impl LinkSpan {
    /// Whether `(column, row)` is inside this link.
    #[must_use]
    pub fn contains(&self, column: u16, row: u16) -> bool {
        row == self.row && column >= self.start_col && column <= self.end_col
    }
}

/// The link at a viewport cell, if any. OSC 8 regions are listed before
/// plain-text ones, so an OSC 8 hyperlink wins when both cover a cell.
#[must_use]
pub fn link_at(links: &[LinkSpan], column: u16, row: u16) -> Option<&LinkSpan> {
    links.iter().find(|link| link.contains(column, row))
}

/// Whether `uri` is an openable http(s) URL (case-insensitive scheme, some
/// non-empty host part after `://`).
#[must_use]
pub fn is_openable_url(uri: &str) -> bool {
    let bytes = uri.as_bytes();
    let rest = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        &bytes[8..]
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        &bytes[7..]
    } else {
        return false;
    };
    let host_end = rest
        .iter()
        .position(|byte| matches!(byte, b'/' | b'?' | b'#'))
        .unwrap_or(rest.len());
    !rest.is_empty()
        && !rest.starts_with(b"/")
        && rest[..host_end]
            .iter()
            .any(|byte| byte.is_ascii_alphanumeric())
        && !uri
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
}

/// Characters allowed inside an http(s) URL body (RFC 3986 ASCII subset; no
/// whitespace, quotes, angle brackets or backslash).
fn is_url_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(character)
}

/// Validate a complete URL string (for example a terminal selection) with the
/// same rules as plain-text detection: http(s) only, no whitespace, a host.
/// Returns the trimmed URL when it is openable.
#[must_use]
pub fn url_from_text(text: &str) -> Option<String> {
    let candidate = text.trim();
    if candidate.is_empty() || candidate.len() > 4096 {
        return None;
    }
    let characters: Vec<char> = candidate.chars().collect();
    let lower: Vec<char> = characters
        .iter()
        .map(|character| character.to_ascii_lowercase())
        .collect();
    let prefix_len = if lower.starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/']) {
        8
    } else if lower.starts_with(&['h', 't', 't', 'p', ':', '/', '/']) {
        7
    } else {
        return None;
    };
    if candidates_end(&characters, prefix_len) != characters.len() {
        return None;
    }
    let candidate: String = characters.iter().collect();
    is_openable_url(&candidate).then_some(candidate)
}

/// End index of a plain-text URL starting at 0 in `characters` (after trimming
/// punctuation and unbalanced closing brackets), or `None` when no valid host
/// follows the scheme.
fn candidates_end(characters: &[char], prefix_len: usize) -> usize {
    if characters.len() < prefix_len {
        return 0;
    }
    let mut end = prefix_len;
    while end < characters.len() && is_url_char(characters[end]) {
        end += 1;
    }
    end = trim_url_end(characters, 0, end, prefix_len);
    let host_present = end > prefix_len
        && characters[prefix_len] != '/'
        && characters[prefix_len..end]
            .iter()
            .any(|character| character.is_ascii_alphanumeric());
    if host_present {
        end
    } else {
        0
    }
}

const TRAILING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];

/// Trim trailing sentence punctuation and unbalanced closing brackets from a
/// candidate URL end index (`chars[start..end]`).
fn trim_url_end(chars: &[char], start: usize, mut end: usize, prefix_len: usize) -> usize {
    loop {
        if end <= start + prefix_len {
            break;
        }
        let last = chars[end - 1];
        if TRAILING_PUNCTUATION.contains(&last) {
            end -= 1;
            continue;
        }
        let closing = match last {
            ')' => Some(('(', ')')),
            ']' => Some(('[', ']')),
            '}' => Some(('{', '}')),
            _ => None,
        };
        if let Some((open, close)) = closing {
            let opens = chars[start..end]
                .iter()
                .filter(|character| **character == open)
                .count();
            let closes = chars[start..end]
                .iter()
                .filter(|character| **character == close)
                .count();
            if closes > opens {
                end -= 1;
                continue;
            }
        }
        break;
    }
    end
}

/// OSC 8 regions: consecutive cells (wide continuations included) carrying the
/// same openable hyperlink id become one [`LinkSpan`] on that row.
fn detect_osc8_links(
    columns: usize,
    rows: u16,
    cells: &[WireTerminalCell],
    hyperlinks: &[String],
) -> Vec<LinkSpan> {
    let mut links = Vec::new();
    for row in 0..rows {
        let start = usize::from(row) * columns;
        if start >= cells.len() {
            break;
        }
        let end = start.saturating_add(columns).min(cells.len());
        let row_cells = &cells[start..end];
        let mut index = 0usize;
        while index < row_cells.len() {
            let Some(id) = row_cells[index].hyperlink_id else {
                index += 1;
                continue;
            };
            let uri = hyperlinks
                .get(id as usize)
                .map(String::as_str)
                .unwrap_or("");
            let start_col = index;
            while index < row_cells.len() && row_cells[index].hyperlink_id == Some(id) {
                index += 1;
            }
            if !is_openable_url(uri) {
                continue;
            }
            links.push(LinkSpan {
                row,
                start_col: u16::try_from(start_col).unwrap_or(u16::MAX),
                end_col: u16::try_from(index - 1).unwrap_or(u16::MAX),
                url: uri.to_owned(),
                osc8: true,
            });
        }
    }
    links
}

/// Detect link regions in a wire snapshot's cells.
///
/// `cells` is row-major (`row * columns + column`), the same layout
/// `TerminalPainter` renders. Missing trailing rows/cells are simply not
/// scanned. `wide_continuation` cells contribute no character but still count
/// as the second column of the preceding wide grapheme, so a link's `end_col`
/// covers the whole glyph. `hyperlinks` is the snapshot's OSC 8 URI table
/// (empty for plain terminals / older Host payloads); cells with a hyperlink id
/// are excluded from plain-text detection so a hyperlink's visible label (which
/// may be arbitrary text or another URL) is never double-reported.
#[must_use]
pub fn detect_links(
    columns: u16,
    rows: u16,
    cells: &[WireTerminalCell],
    hyperlinks: &[String],
) -> Vec<LinkSpan> {
    let columns = usize::from(columns);
    if columns == 0 {
        return Vec::new();
    }
    let mut links = detect_osc8_links(columns, rows, cells, hyperlinks);
    // Reused across rows: a viewport frame can be 40+ rows tall, and the
    // previous per-row scratch allocations (four Vecs and a lowercase copy)
    // were paid on every link pass.
    let mut characters: Vec<char> = Vec::with_capacity(columns);
    let mut columns_of: Vec<u16> = Vec::with_capacity(columns);
    let mut widths: Vec<u16> = Vec::with_capacity(columns);
    let mut lower: Vec<char> = Vec::with_capacity(columns);
    for row in 0..rows {
        let start = usize::from(row) * columns;
        if start >= cells.len() {
            break;
        }
        let end = start.saturating_add(columns).min(cells.len());
        let row_cells = &cells[start..end];
        characters.clear();
        // Column of each character and the number of cells its grapheme spans
        // (1 or 2 for a wide glyph continuation).
        columns_of.clear();
        widths.clear();
        for (index, cell) in row_cells.iter().enumerate() {
            if cell.wide_continuation {
                continue;
            }
            let wide = row_cells
                .get(index + 1)
                .is_some_and(|next| next.wide_continuation);
            let width = if wide { 2 } else { 1 };
            if cell.hyperlink_id.is_some() {
                // OSC 8 cell: a separator keeps plain-text URLs from spanning
                // into or across the hyperlink's visible label.
                characters.push(' ');
                columns_of.push(u16::try_from(index).unwrap_or(u16::MAX));
                widths.push(width);
                continue;
            }
            for character in cell.grapheme.chars() {
                characters.push(character);
                columns_of.push(u16::try_from(index).unwrap_or(u16::MAX));
                widths.push(width);
            }
        }
        if characters.is_empty() {
            continue;
        }
        lower.clear();
        lower.extend(
            characters
                .iter()
                .map(|character| character.to_ascii_lowercase()),
        );
        let mut index = 0;
        'scan: while index < characters.len() {
            let prefix_len =
                if lower[index..].starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/']) {
                    8
                } else if lower[index..].starts_with(&['h', 't', 't', 'p', ':', '/', '/']) {
                    7
                } else {
                    index += 1;
                    continue;
                };
            // Do not cut a longer word in half: `xhttp://` is not a link.
            if index > 0
                && (characters[index - 1].is_ascii_alphanumeric() || characters[index - 1] == '_')
            {
                index += 1;
                continue;
            }
            let mut end = index + prefix_len;
            while end < characters.len() && is_url_char(characters[end]) {
                end += 1;
            }
            end = trim_url_end(&characters, index, end, prefix_len);
            // Require a non-empty host: at least one alphanumeric after the
            // scheme and not a bare `http:///path`.
            let host_present = end > index + prefix_len
                && characters[index + prefix_len] != '/'
                && characters[index + prefix_len..end]
                    .iter()
                    .any(|character| character.is_ascii_alphanumeric());
            if !host_present {
                index += 1;
                continue;
            }
            let start_col = columns_of[index];
            let last = end - 1;
            let end_col = columns_of[last].saturating_add(widths[last].saturating_sub(1));
            links.push(LinkSpan {
                row,
                start_col,
                end_col,
                url: characters[index..end].iter().collect(),
                osc8: false,
            });
            index = end;
            continue 'scan;
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use yshell_terminal::CellColor;

    fn cell(grapheme: &str, wide_continuation: bool) -> WireTerminalCell {
        WireTerminalCell {
            grapheme: grapheme.to_owned(),
            fg: CellColor::Default,
            bg: CellColor::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            reverse: false,
            hidden: false,
            strikethrough: false,
            wide_continuation,
            hyperlink_id: None,
        }
    }

    /// Build one row per line, ASCII only, padded to `columns` with spaces.
    fn grid(lines: &[&str], columns: u16) -> Vec<WireTerminalCell> {
        let mut cells = Vec::new();
        for line in lines {
            let mut row: Vec<WireTerminalCell> = line
                .chars()
                .map(|character| cell(&character.to_string(), false))
                .collect();
            while row.len() < usize::from(columns) {
                row.push(cell(" ", false));
            }
            row.truncate(usize::from(columns));
            cells.extend(row);
        }
        cells
    }

    /// Mark `columns[start..end)` on `row` as an OSC 8 hyperlink `id`.
    fn link_cells(
        cells: &mut [WireTerminalCell],
        columns: u16,
        row: u16,
        start: u16,
        end: u16,
        id: u32,
    ) {
        let width = usize::from(columns);
        for column in start..=end {
            cells[usize::from(row) * width + usize::from(column)].hyperlink_id = Some(id);
        }
    }

    #[test]
    fn detects_a_single_url_with_exact_viewport_span() {
        let text = "see https://example.test/a?x=1 now";
        let columns = text.len() as u16;
        let cells = grid(&[text], columns);
        let links = detect_links(columns, 1, &cells, &[]);
        assert_eq!(links.len(), 1);
        let link = &links[0];
        assert_eq!(link.row, 0);
        assert_eq!(link.url, "https://example.test/a?x=1");
        assert!(!link.osc8);
        let start = text.find("https").unwrap() as u16;
        assert_eq!(link.start_col, start);
        assert_eq!(link.end_col, start + link.url.len() as u16 - 1);
        // Hit testing covers every cell of the URL and nothing outside.
        assert_eq!(link_at(&links, link.start_col, 0), Some(link));
        assert_eq!(link_at(&links, link.end_col, 0), Some(link));
        assert_eq!(link_at(&links, link.start_col - 1, 0), None);
        assert_eq!(link_at(&links, link.end_col + 1, 0), None);
        assert_eq!(link_at(&links, link.start_col, 1), None);
    }

    #[test]
    fn detects_multiple_urls_and_http_on_separate_rows() {
        let cells = grid(
            &[
                "a http://one.test b https://two.test/x",
                "nothing here",
                "go http://three.test:8080/p#frag!",
            ],
            40,
        );
        let links = detect_links(40, 3, &cells, &[]);
        let urls: Vec<&str> = links.iter().map(|link| link.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "http://one.test",
                "https://two.test/x",
                "http://three.test:8080/p#frag"
            ]
        );
        assert_eq!((links[0].row, links[1].row, links[2].row), (0, 0, 2));
    }

    #[test]
    fn trims_sentence_punctuation_and_unbalanced_brackets_only() {
        let cases = [
            ("see https://example.test/a.", "https://example.test/a"),
            ("(https://example.test/a)", "https://example.test/a"),
            ("[https://example.test/a],", "https://example.test/a"),
            (
                "https://en.wikipedia.test/wiki/Foo_(bar)",
                "https://en.wikipedia.test/wiki/Foo_(bar)",
            ),
            (
                "https://example.test/a?x=1&y=2;",
                "https://example.test/a?x=1&y=2",
            ),
            ("<https://example.test/a>", "https://example.test/a"),
        ];
        for (text, expected) in cases {
            let columns = text.len() as u16;
            let cells = grid(&[text], columns);
            let links = detect_links(columns, 1, &cells, &[]);
            assert_eq!(links.len(), 1, "text {text:?}");
            assert_eq!(links[0].url, expected, "text {text:?}");
        }
    }

    #[test]
    fn ignores_words_scheme_only_and_non_http_schemes() {
        for text in [
            "xhttps://example.test",
            "https://",
            "http:///path-only",
            "ftp://example.test/file",
            "example.test/path",
            "https:// not a link",
            "plain words",
        ] {
            let columns = text.len() as u16;
            let cells = grid(&[text], columns);
            let links = detect_links(columns, 1, &cells, &[]);
            assert!(links.is_empty(), "text {text:?} produced {links:?}");
        }
    }

    #[test]
    fn scheme_is_case_insensitive_and_url_is_preserved_verbatim() {
        let text = "HTTPS://Example.Test/Case";
        let columns = text.len() as u16;
        let cells = grid(&[text], columns);
        let links = detect_links(columns, 1, &cells, &[]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "HTTPS://Example.Test/Case");
        assert_eq!((links[0].start_col, links[0].end_col), (0, 24));
    }

    #[test]
    fn wide_glyphs_before_a_url_shift_columns_and_continuation_is_covered() {
        // Cells: 'a'(0) '你'(1) ''(2, continuation) ' '(3) 'h'(4) ... URL.
        let mut cells = vec![
            cell("a", false),
            cell("你", false),
            cell("", true),
            cell(" ", false),
        ];
        let ascii = "http://x.test";
        for character in ascii.chars() {
            cells.push(cell(&character.to_string(), false));
        }
        while cells.len() < 20 {
            cells.push(cell(" ", false));
        }
        let links = detect_links(20, 1, &cells, &[]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, ascii);
        // 'h' is at column 4, the URL is 13 chars -> columns 4..=16.
        assert_eq!(links[0].start_col, 4);
        assert_eq!(links[0].end_col, 16);
        assert!(link_at(&links, 4, 0).is_some());

        // A wide grapheme inside the URL body ends the URL before it, and the
        // last ASCII char before it still maps to its real column.
        let mut wide = Vec::new();
        for character in "http://x.t".chars() {
            wide.push(cell(&character.to_string(), false));
        }
        wide.push(cell("你", false));
        wide.push(cell("", true));
        while wide.len() < 20 {
            wide.push(cell(" ", false));
        }
        let links = detect_links(20, 1, &wide, &[]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "http://x.t");
        assert_eq!((links[0].start_col, links[0].end_col), (0, 9));
    }

    #[test]
    fn truncated_or_empty_snapshots_never_panic_and_find_nothing() {
        assert!(detect_links(0, 3, &[], &[]).is_empty());
        assert!(detect_links(10, 0, &[], &[]).is_empty());
        // Only the first row was delivered; the URL at the row end still works.
        let cells = grid(&["https://a.test"], 14);
        let links = detect_links(14, 5, &cells, &[]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "https://a.test");
        // Short/partial cells: a URL cut at the last cell is detected as that
        // truncated text; no out-of-bounds access for the missing tail.
        let mut partial = grid(&["https://a.test"], 14);
        partial.truncate(9);
        let links = detect_links(14, 1, &partial, &[]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "https://a");
        assert_eq!(link_at(&[], 0, 0), None);
    }

    // ---- OSC 8 ------------------------------------------------------------

    #[test]
    fn osc8_hyperlink_regions_are_detected_whatever_their_visible_label_is() {
        // Visible text "click here" on row 0 columns 5..=14, and an OSC 8
        // link whose label looks like another URL on row 1.
        let mut cells = grid(
            &[
                "see  click here   ",
                "go http://label.test/x",
                "plain http://plain.test",
            ],
            32,
        );
        link_cells(&mut cells, 32, 0, 5, 14, 0);
        link_cells(&mut cells, 32, 1, 3, 24, 1);
        let hyperlinks = vec![
            "https://example.test/osc8?a=1".to_owned(),
            "https://label-target.test/".to_owned(),
        ];
        let links = detect_links(32, 3, &cells, &hyperlinks);
        assert_eq!(links.len(), 3, "links: {links:?}");
        assert!(links[0].osc8);
        assert_eq!(
            (links[0].row, links[0].start_col, links[0].end_col),
            (0, 5, 14)
        );
        assert_eq!(links[0].url, "https://example.test/osc8?a=1");
        // Every cell of the region (including the spaces inside the label) is
        // hit-testable; the surrounding cells are not.
        assert!(link_at(&links, 5, 0).is_some_and(|link| link.url == links[0].url));
        assert!(link_at(&links, 9, 0).is_some_and(|link| link.osc8));
        assert!(link_at(&links, 14, 0).is_some_and(|link| link.osc8));
        assert!(link_at(&links, 4, 0).is_none());
        assert!(link_at(&links, 15, 0).is_none());
        // Row 1 is an OSC 8 link whose label is itself a URL: only the OSC 8
        // target is reported (no plain-text duplicate for the label).
        assert!(links[1].osc8);
        assert_eq!(links[1].url, "https://label-target.test/");
        assert_eq!(
            (links[1].row, links[1].start_col, links[1].end_col),
            (1, 3, 24)
        );
        // Row 2 has no OSC 8 metadata: plain-text detection still works.
        assert!(!links[2].osc8);
        assert_eq!(links[2].url, "http://plain.test");
        assert_eq!(links[2].row, 2);
    }

    #[test]
    fn osc8_regions_split_when_the_uri_changes_and_cover_wide_glyphs() {
        // Columns 0..=3 link id 0, 4..=7 link id 1, wide glyph at 8..=9 id 1.
        let mut cells = grid(&["aaaa bbbb 你好  "], 16);
        link_cells(&mut cells, 16, 0, 0, 3, 0);
        link_cells(&mut cells, 16, 0, 4, 9, 1);
        let hyperlinks = vec![
            "https://one.test/".to_owned(),
            "https://two.test/".to_owned(),
        ];
        let links = detect_links(16, 1, &cells, &hyperlinks);
        assert_eq!(links.len(), 2);
        assert_eq!(
            (links[0].start_col, links[0].end_col, links[0].url.as_str()),
            (0, 3, "https://one.test/")
        );
        assert_eq!(
            (links[1].start_col, links[1].end_col, links[1].url.as_str()),
            (4, 9, "https://two.test/")
        );
        assert!(link_at(&links, 9, 0).is_some_and(|link| link.osc8));
        assert!(link_at(&links, 10, 0).is_none());
    }

    #[test]
    fn osc8_links_survive_wrapping_across_visible_rows() {
        // A long OSC 8 link wrapped over two rows (same id on both rows).
        let mut cells = grid(
            &[
                "prefix https://example.test/a/very/long/pa",
                "th/that-wraps  tail",
            ],
            40,
        );
        link_cells(&mut cells, 40, 0, 7, 39, 0);
        link_cells(&mut cells, 40, 1, 0, 17, 0);
        let hyperlinks = vec!["https://example.test/a/very/long/path/that-wraps".to_owned()];
        let links = detect_links(40, 2, &cells, &hyperlinks);
        assert_eq!(links.len(), 2);
        assert!(links.iter().all(|link| link.osc8));
        assert!(links.iter().all(|link| link.url == hyperlinks[0]));
        assert_eq!(
            (links[0].row, links[0].start_col, links[0].end_col),
            (0, 7, 39)
        );
        assert_eq!(
            (links[1].row, links[1].start_col, links[1].end_col),
            (1, 0, 17)
        );
        assert!(link_at(&links, 39, 0).is_some());
        assert!(link_at(&links, 0, 1).is_some());
        assert!(link_at(&links, 17, 1).is_some());
        assert!(link_at(&links, 18, 1).is_none());
    }

    #[test]
    fn non_http_osc8_uris_and_unresolved_ids_are_not_openable() {
        let mut cells = grid(&["aaaa bbbb cccc"], 16);
        link_cells(&mut cells, 16, 0, 0, 3, 0);
        link_cells(&mut cells, 16, 0, 5, 8, 1);
        link_cells(&mut cells, 16, 0, 10, 13, 2);
        let hyperlinks = vec![
            "file:///C:/Windows/System32/calc.exe".to_owned(),
            "mailto:someone@example.test".to_owned(),
            "https://".to_owned(),
        ];
        assert!(detect_links(16, 1, &cells, &hyperlinks).is_empty());
        // Id with no table entry: ignored, never a panic.
        let links = detect_links(16, 1, &cells, &[]);
        assert!(links.is_empty());
    }

    #[test]
    fn url_from_text_accepts_only_clean_http_urls() {
        assert_eq!(
            url_from_text("  https://example.test/a?b=1  ").as_deref(),
            Some("https://example.test/a?b=1")
        );
        assert_eq!(
            url_from_text("http://example.test").as_deref(),
            Some("http://example.test")
        );
        for bad in [
            "",
            "not a url",
            "ftp://example.test",
            "https://",
            "https://example.test extra",
            "xhttps://example.test",
            "file:///C:/x",
        ] {
            assert_eq!(url_from_text(bad), None, "text {bad:?}");
        }
    }

    #[test]
    fn is_openable_url_requires_http_scheme_and_host() {
        for good in [
            "http://a.test",
            "https://a.test/path?q=1#f",
            "HTTPS://A.TEST",
            "http://127.0.0.1:8080",
        ] {
            assert!(is_openable_url(good), "{good:?}");
        }
        for bad in [
            "https://",
            "https:///only/path",
            "http://?q=1",
            "https://a.test/with space",
            "javascript:alert(1)",
            "file:///C:/x",
        ] {
            assert!(!is_openable_url(bad), "{bad:?}");
        }
    }
}

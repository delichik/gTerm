//! Contract tests for the terminal wire types.
//!
//! Fixtures mirror the existing Host Shell IPC tests in
//! `crates/yshell-app/src/host/shell_ipc.rs` so the GPUI wire crate stays
//! byte-compatible with what the host actually emits and accepts.

use serde_json::json;
use yshell_gpui_wire::terminal::{
    FontSelection, PrimaryFont, SelectionRange, SemanticColor, TerminalAppearance, TerminalCell,
    TerminalColor, TerminalPalette, TerminalSnapshot,
};

fn default_palette() -> TerminalPalette {
    TerminalPalette {
        foreground: [0xd8, 0xde, 0xe9],
        background: [0x1e, 0x1e, 0x2e],
        cursor: [0xf5, 0xe0, 0xdc],
        selection: [0x58, 0x5b, 0x70],
        ansi: [[0x11, 0x22, 0x33]; 16],
    }
}

#[test]
fn legacy_snapshot_without_new_optional_fields_decodes() {
    // Same shape as `terminal_snapshot_selection_is_backward_compatible`.
    let legacy = json!({
        "session_key": "s1",
        "frame_id": 7,
        "columns": 2,
        "rows": 1,
        "cursor": [1, 0],
        "cells": [
            {
                "grapheme": "a",
                "fg": [1, 2, 3],
                "bg": [4, 5, 6],
                "bold": false,
                "italic": false,
                "underline": false,
                "wide_continuation": false
            }
        ]
    });
    let snapshot = TerminalSnapshot::from_value(legacy).expect("legacy snapshot decodes");
    assert_eq!(snapshot.session_key, "s1");
    assert_eq!(snapshot.frame_id, 7);
    assert_eq!((snapshot.columns, snapshot.rows), (2, 1));
    assert_eq!(snapshot.cursor, Some((1, 0)));
    assert_eq!(snapshot.selection, None);
    assert_eq!(snapshot.appearance, None);
    assert_eq!(snapshot.default_background, None);
    let cell = snapshot.cell(0, 0).expect("first cell");
    assert_eq!(cell.grapheme, "a");
    assert_eq!(cell.fg, TerminalColor::LegacyRgb([1, 2, 3]));
    assert_eq!(cell.bg, TerminalColor::LegacyRgb([4, 5, 6]));
    assert!(!cell.bold && !cell.dim && !cell.italic && !cell.underline);
    assert!(!cell.reverse && !cell.hidden && !cell.strikethrough);
    assert!(!cell.wide_continuation);
    assert!(snapshot.cell(1, 0).is_none(), "short row is not invented");
    assert!(snapshot.cell(2, 0).is_none());
    assert!(snapshot.cell(0, 1).is_none());
}

#[test]
fn semantic_cell_color_matches_host_wire_shape() {
    let semantic = json!({
        "session_key": "",
        "frame_id": 1,
        "columns": 3,
        "rows": 1,
        "cursor": null,
        "cells": [
            {"grapheme": "x", "fg": {"kind": "default"}, "bg": {"kind": "default"},
             "bold": true, "italic": false, "underline": false, "wide_continuation": false},
            {"grapheme": "y", "fg": {"kind": "indexed", "index": 4}, "bg": {"kind": "default"},
             "bold": false, "dim": true, "italic": false, "underline": false,
             "reverse": true, "hidden": true, "strikethrough": true, "wide_continuation": false},
            {"grapheme": "z", "fg": {"kind": "rgb", "red": 1, "green": 2, "blue": 3},
             "bg": [4, 5, 6], "bold": false, "italic": true, "underline": true,
             "wide_continuation": false}
        ]
    });
    let snapshot = TerminalSnapshot::from_value(semantic).expect("semantic snapshot decodes");
    let row = snapshot.row_cells(0).expect("row 0");
    assert_eq!(row.len(), 3);
    assert_eq!(row[0].fg, TerminalColor::Semantic(SemanticColor::Default));
    assert!(row[0].bold);
    assert_eq!(
        row[1].fg,
        TerminalColor::Semantic(SemanticColor::Indexed { index: 4 })
    );
    assert!(row[1].dim && row[1].reverse && row[1].hidden && row[1].strikethrough);
    assert_eq!(
        row[2].fg,
        TerminalColor::Semantic(SemanticColor::Rgb {
            red: 1,
            green: 2,
            blue: 3
        })
    );
    assert_eq!(row[2].bg, TerminalColor::LegacyRgb([4, 5, 6]));
    assert!(row[2].italic && row[2].underline);

    // Re-serializing the parsed cells keeps the host's tagged shape.
    let encoded = serde_json::to_value(row[1].fg).expect("serialize indexed color");
    assert_eq!(encoded, json!({"kind": "indexed", "index": 4}));
    let encoded = serde_json::to_value(row[2].bg).expect("serialize legacy rgb");
    assert_eq!(encoded, json!([4, 5, 6]));
    let encoded = serde_json::to_value(row[0].fg).expect("serialize default color");
    assert_eq!(encoded, json!({"kind": "default"}));
}

#[test]
fn selection_and_default_background_round_trip() {
    // Mirrors `terminal_snapshot_selection_round_trips`.
    let snapshot = TerminalSnapshot {
        session_key: "s1".into(),
        frame_id: 3,
        columns: 4,
        rows: 2,
        cursor: None,
        cells: Vec::new(),
        selection: Some(SelectionRange::new((1, 0), (3, 1))),
        appearance: None,
        default_background: Some([0x11, 0x22, 0x33]),
        hyperlinks: Vec::new(),
    };
    let encoded = serde_json::to_value(&snapshot).expect("serialize snapshot");
    assert_eq!(
        encoded["selection"],
        json!({"start": [1, 0], "end": [3, 1]})
    );
    assert_eq!(encoded["default_background"], json!([0x11, 0x22, 0x33]));
    assert_eq!(encoded["appearance"], serde_json::Value::Null);
    let decoded = TerminalSnapshot::from_value(encoded).expect("decode snapshot");
    assert_eq!(decoded, snapshot);
    let selection = decoded.selection.expect("selection");
    assert_eq!(
        (
            selection.start_column(),
            selection.start_row(),
            selection.end_column(),
            selection.end_row()
        ),
        (1, 0, 3, 1)
    );

    // `default_background` is omitted when absent, like the host.
    let bare = TerminalSnapshot {
        default_background: None,
        ..snapshot
    };
    let encoded = serde_json::to_value(&bare).expect("serialize bare snapshot");
    assert!(encoded.get("default_background").is_none());
}

#[test]
fn appearance_with_family_and_default_fonts_round_trips() {
    // Mirrors `terminal_snapshot_appearance_round_trips` with a family primary.
    let appearance = TerminalAppearance {
        font_size: 18.5,
        palette: default_palette(),
        font: FontSelection {
            primary: PrimaryFont::Family {
                label: "JetBrains Mono".into(),
                regular: "C:/fonts/JetBrainsMono-Regular.ttf".into(),
                bold: Some("C:/fonts/JetBrainsMono-Bold.ttf".into()),
                italic: None,
                bold_italic: None,
            },
            fallback_files: vec!["C:/fonts/fallback.ttf".into()],
        },
    };
    let snapshot = TerminalSnapshot {
        session_key: "s1".into(),
        frame_id: 9,
        columns: 1,
        rows: 1,
        cursor: None,
        cells: Vec::new(),
        selection: None,
        appearance: Some(Box::new(appearance.clone())),
        default_background: None,
        hyperlinks: Vec::new(),
    };
    let text = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let decoded = TerminalSnapshot::from_json(&text).expect("decode snapshot");
    assert_eq!(decoded, snapshot);
    let decoded_appearance = decoded.appearance.expect("appearance");
    assert_eq!(*decoded_appearance, appearance);
    assert_eq!(
        decoded_appearance.font.primary,
        PrimaryFont::Family {
            label: "JetBrains Mono".into(),
            regular: "C:/fonts/JetBrainsMono-Regular.ttf".into(),
            bold: Some("C:/fonts/JetBrainsMono-Bold.ttf".into()),
            italic: None,
            bold_italic: None,
        }
    );

    // Bundled default and file primary serialize with the host tags.
    let bundled = FontSelection::default();
    let encoded = serde_json::to_value(&bundled).expect("serialize bundled font");
    assert_eq!(
        encoded,
        json!({"primary": {"kind": "bundled_deja_vu"}, "fallback_files": []})
    );
    let decoded: FontSelection = serde_json::from_value(encoded).expect("decode bundled font");
    assert_eq!(decoded, bundled);

    let file = FontSelection {
        primary: PrimaryFont::File {
            path: "C:/fonts/x.ttf".into(),
        },
        fallback_files: Vec::new(),
    };
    let encoded = serde_json::to_value(&file).expect("serialize file font");
    assert_eq!(
        encoded["primary"],
        json!({"kind": "file", "path": "C:/fonts/x.ttf"})
    );
    let decoded: FontSelection = serde_json::from_value(encoded).expect("decode file font");
    assert_eq!(decoded, file);

    // Missing `fallback_files` defaults to empty.
    let decoded: FontSelection =
        serde_json::from_value(json!({"primary": {"kind": "bundled_deja_vu"}}))
            .expect("fallback_files default");
    assert!(decoded.fallback_files.is_empty());
}

#[test]
fn snapshot_helpers_and_empty_dimensions() {
    let snapshot = TerminalSnapshot {
        session_key: "s".into(),
        frame_id: 0,
        columns: 2,
        rows: 2,
        cursor: Some((0, 0)),
        cells: vec![TerminalCell {
            grapheme: "A".into(),
            ..Default::default()
        }],
        selection: None,
        appearance: None,
        default_background: None,
        hyperlinks: Vec::new(),
    };
    assert!(!snapshot.is_empty_dimensions());
    assert_eq!(snapshot.cell(0, 0).map(|c| c.grapheme.as_str()), Some("A"));
    assert!(
        snapshot.cell(1, 0).is_none(),
        "short payload is not padded here"
    );
    assert!(
        snapshot.row_cells(1).is_none(),
        "short row is not fabricated"
    );
    let empty = TerminalSnapshot {
        columns: 0,
        rows: 0,
        ..snapshot
    };
    assert!(empty.is_empty_dimensions());
    assert!(empty.row_cells(0).is_none());
    assert!(empty.cell(0, 0).is_none());
}

//! Wire types for the existing Host ↔ Shell IPC (`host-bridge.json` + NDJSON).
//!
//! These mirror the public wire surface in
//! `crates/yshell-app/src/host/shell_ipc.rs` and `.../bridge.rs` without
//! depending on `yshell-app` (which links Slint and the whole backend). The
//! JSON field names, tag values and optional-field defaults are kept identical
//! so a GPUI Shell can talk to the unmodified Host process.

use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use yshell_terminal::{
    CellColor, FontFamilyFaces, FontSelection, PrimaryFont, TerminalColor, TerminalPalette,
};

/// File name the Host publishes its loopback bridge coordinates in.
pub const HOST_BRIDGE_FILE_NAME: &str = "host-bridge.json";

/// Contents of `{config_dir}/host-bridge.json`.
///
/// `Debug` redacts the auth token so it cannot leak through logs.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BridgeInfo {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub generation: u64,
}

impl std::fmt::Debug for BridgeInfo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BridgeInfo")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("token", &"<redacted>")
            .field("generation", &self.generation)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireCellColorCompat {
    Semantic(CellColor),
    LegacyRgb([u8; 3]),
}

fn deserialize_wire_cell_color<'de, D>(deserializer: D) -> Result<CellColor, D::Error>
where
    D: Deserializer<'de>,
{
    match WireCellColorCompat::deserialize(deserializer)? {
        WireCellColorCompat::Semantic(color) => Ok(color),
        WireCellColorCompat::LegacyRgb([red, green, blue]) => Ok(CellColor::rgb(red, green, blue)),
    }
}

/// One terminal cell in a wire snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTerminalCell {
    pub grapheme: String,
    #[serde(deserialize_with = "deserialize_wire_cell_color")]
    pub fg: CellColor,
    #[serde(deserialize_with = "deserialize_wire_cell_color")]
    pub bg: CellColor,
    pub bold: bool,
    #[serde(default)]
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub strikethrough: bool,
    pub wide_continuation: bool,
    /// Index into [`WireTerminalSnapshot::hyperlinks`] for an OSC 8 hyperlink
    /// cell (`None` = plain text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hyperlink_id: Option<u32>,
}

/// Viewport-relative selection carried by [`WireTerminalSnapshot`].
///
/// Coordinates are `(column, row)` in viewport space (row `0` is the top
/// visible row), exactly like `yshell_terminal::TerminalSnapshot::selection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSelection {
    pub start: (u16, u16),
    pub end: (u16, u16),
}

impl WireSelection {
    #[must_use]
    pub const fn new(start: (u16, u16), end: (u16, u16)) -> Self {
        Self { start, end }
    }

    /// Rebuild the renderer's selection type (viewport coordinates).
    #[must_use]
    pub const fn to_selection_range(self) -> yshell_terminal::SelectionRange {
        yshell_terminal::SelectionRange {
            start: yshell_terminal::GridPoint {
                column: self.start.0,
                row: self.start.1,
            },
            end: yshell_terminal::GridPoint {
                column: self.end.0,
                row: self.end.1,
            },
        }
    }
}

/// Terminal snapshot as captured by the Host for one window (active or split pane).
///
/// Unknown JSON fields are ignored, so a newer Host adding fields does not
/// break an older Shell. The `#[serde(default)]` fields mirror the compatibility
/// rules of the existing Shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireTerminalSnapshot {
    pub session_key: String,
    pub frame_id: u64,
    pub columns: u16,
    pub rows: u16,
    pub cursor: Option<(u16, u16)>,
    pub cells: Vec<WireTerminalCell>,
    #[serde(default)]
    pub selection: Option<WireSelection>,
    /// Frozen appearance of the snapshot's session; present on Host captures,
    /// absent on older payloads.
    #[serde(default)]
    pub appearance: Option<Box<WireTerminalAppearance>>,
    /// Runtime-overridden default background color (e.g. OSC 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_background: Option<[u8; 3]>,
    /// OSC 8 hyperlink URI table referenced by `WireTerminalCell::hyperlink_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<String>,
}

impl WireTerminalSnapshot {
    /// Advisory structural check: the Host always emits exactly
    /// `rows * columns` cells (each row normalized to the widest row).
    ///
    /// Not enforced during decoding so forward-compatible payloads are not
    /// rejected; renderers should check this before indexing `cells`.
    ///
    /// # Errors
    ///
    /// Returns a short reason when `rows * columns` overflows or does not equal
    /// `cells.len()`.
    pub fn validate_dimensions(&self) -> Result<(), &'static str> {
        let expected = usize::from(self.rows)
            .checked_mul(usize::from(self.columns))
            .ok_or("snapshot dimensions overflow")?;
        if expected != self.cells.len() {
            return Err("snapshot cell count does not match rows * columns");
        }
        Ok(())
    }
}

/// Serializable color palette for a Shell-side `yshell_terminal::TerminalRenderer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTerminalPalette {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub selection: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

fn wire_color(color: TerminalColor) -> [u8; 3] {
    [color.red, color.green, color.blue]
}

fn terminal_color([red, green, blue]: [u8; 3]) -> TerminalColor {
    TerminalColor::rgb(red, green, blue)
}

impl WireTerminalPalette {
    #[must_use]
    pub fn from_palette(palette: TerminalPalette) -> Self {
        Self {
            foreground: wire_color(palette.foreground),
            background: wire_color(palette.background),
            cursor: wire_color(palette.cursor),
            selection: wire_color(palette.selection),
            ansi: palette.ansi.map(wire_color),
        }
    }

    #[must_use]
    pub fn to_palette(self) -> TerminalPalette {
        TerminalPalette {
            foreground: terminal_color(self.foreground),
            background: terminal_color(self.background),
            cursor: terminal_color(self.cursor),
            selection: terminal_color(self.selection),
            ansi: self.ansi.map(terminal_color),
        }
    }
}

/// Serializable primary terminal font (mirrors `yshell_terminal::PrimaryFont`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WirePrimaryFont {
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

/// Serializable font choice (primary face + user fallback files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireFontSelection {
    pub primary: WirePrimaryFont,
    #[serde(default)]
    pub fallback_files: Vec<String>,
}

impl WireFontSelection {
    #[must_use]
    pub fn from_font_selection(selection: &FontSelection) -> Self {
        let primary = match &selection.primary {
            PrimaryFont::BundledDejaVu => WirePrimaryFont::BundledDejaVu,
            PrimaryFont::Family(faces) => WirePrimaryFont::Family {
                label: faces.label.clone(),
                regular: faces.regular.display().to_string(),
                bold: faces.bold.as_ref().map(|path| path.display().to_string()),
                italic: faces.italic.as_ref().map(|path| path.display().to_string()),
                bold_italic: faces
                    .bold_italic
                    .as_ref()
                    .map(|path| path.display().to_string()),
            },
            PrimaryFont::File(path) => WirePrimaryFont::File {
                path: path.display().to_string(),
            },
        };
        Self {
            primary,
            fallback_files: selection
                .fallback_files
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
        }
    }

    #[must_use]
    pub fn to_font_selection(&self) -> FontSelection {
        let primary = match &self.primary {
            WirePrimaryFont::BundledDejaVu => PrimaryFont::BundledDejaVu,
            WirePrimaryFont::Family {
                label,
                regular,
                bold,
                italic,
                bold_italic,
            } => PrimaryFont::Family(FontFamilyFaces {
                label: label.clone(),
                regular: PathBuf::from(regular),
                bold: bold.as_ref().map(PathBuf::from),
                italic: italic.as_ref().map(PathBuf::from),
                bold_italic: bold_italic.as_ref().map(PathBuf::from),
            }),
            WirePrimaryFont::File { path } => PrimaryFont::File(PathBuf::from(path)),
        };
        FontSelection {
            primary,
            fallback_files: self.fallback_files.iter().map(PathBuf::from).collect(),
        }
    }
}

/// Frozen terminal appearance of one window's active session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireTerminalAppearance {
    pub font_size: f32,
    pub palette: WireTerminalPalette,
    pub font: WireFontSelection,
}

impl WireTerminalAppearance {
    /// Inputs for `yshell_terminal::TerminalRenderer::apply_appearance`.
    #[must_use]
    pub fn renderer_inputs(&self) -> (TerminalPalette, FontSelection) {
        (self.palette.to_palette(), self.font.to_font_selection())
    }
}

/// Shell → Host requests (NDJSON, one JSON object per line).
///
/// Identical to `yshell_app::host::shell_ipc::ShellToHost`; exposed so tests
/// can drive a local socket fixture and tooling can inspect the wire shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShellToHost {
    Attach {
        pid: u32,
        window_count: u32,
    },
    Detach {
        pid: u32,
    },
    SetWindowCount {
        count: u32,
    },
    Heartbeat {
        pid: u32,
        window_count: u32,
    },
    UiCall {
        id: u64,
        method: String,
        args: Value,
    },
    HostTick {
        id: u64,
    },
    GetProjection {
        id: u64,
        window_id: u64,
    },
    GetTerminalSnapshot {
        id: u64,
        window_id: u64,
        secondary: bool,
    },
    /// Stage F (Q7): one split leaf's own terminal snapshot (by pane id).
    GetPaneTerminalSnapshot {
        id: u64,
        window_id: u64,
        pane_id: u64,
    },
}

impl ShellToHost {
    /// Request id used to pair a reply; `None` for one-way notifications.
    #[must_use]
    pub fn request_id(&self) -> Option<u64> {
        match self {
            Self::UiCall { id, .. }
            | Self::HostTick { id }
            | Self::GetProjection { id, .. }
            | Self::GetTerminalSnapshot { id, .. }
            | Self::GetPaneTerminalSnapshot { id, .. } => Some(*id),
            Self::Attach { .. }
            | Self::Detach { .. }
            | Self::SetWindowCount { .. }
            | Self::Heartbeat { .. } => None,
        }
    }
}

/// Host → Shell replies and asynchronous events.
///
/// Identical to `yshell_app::host::shell_ipc::HostToShell`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostToShell {
    Attached {
        generation: u64,
        host_pid: u32,
    },
    UiCallResult {
        id: u64,
        ok: bool,
        #[serde(default)]
        value: Value,
        #[serde(default)]
        error: Option<String>,
    },
    HostTickResult {
        id: u64,
        /// Aggregate dirty (`ui_dirty || terminal_dirty`); kept for older Shells.
        dirty: bool,
        /// UI/runtime state changed. Optional: an older Host only sends `dirty`
        /// (decodes as `None`, consumers fall back to `dirty`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ui_dirty: Option<bool>,
        /// Terminal output changed. Optional: same compatibility as `ui_dirty`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal_dirty: Option<bool>,
        window_count: u32,
        shutdown: bool,
    },
    Projection {
        id: u64,
        window_id: u64,
        projection: Value,
    },
    TerminalSnapshot {
        id: u64,
        snapshot: Option<WireTerminalSnapshot>,
    },
    /// Stage F (Q7): reply to `GetPaneTerminalSnapshot`; `pane_id` is echoed
    /// back and `snapshot` is that leaf's own active-tab terminal frame.
    PaneTerminalSnapshot {
        id: u64,
        pane_id: u64,
        snapshot: Option<WireTerminalSnapshot>,
    },
    OpenWindow,
    Err {
        message: String,
    },
}

impl HostToShell {
    /// Request id this reply answers; `None` for asynchronous events.
    #[must_use]
    pub fn request_id(&self) -> Option<u64> {
        match self {
            Self::UiCallResult { id, .. }
            | Self::HostTickResult { id, .. }
            | Self::Projection { id, .. }
            | Self::TerminalSnapshot { id, .. }
            | Self::PaneTerminalSnapshot { id, .. } => Some(*id),
            Self::Attached { .. } | Self::OpenWindow | Self::Err { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn legacy_cell(fg: Value, bg: Value) -> Value {
        json!({
            "grapheme": "a",
            "fg": fg,
            "bg": bg,
            "bold": false,
            "italic": false,
            "underline": false,
            "wide_continuation": false
        })
    }

    #[test]
    fn snapshot_accepts_semantic_and_legacy_colors_and_defaults() {
        let snapshot: WireTerminalSnapshot = serde_json::from_value(json!({
            "session_key": "s1",
            "frame_id": 7,
            "columns": 3,
            "rows": 1,
            "cursor": [1, 0],
            "cells": [
                legacy_cell(json!([1, 2, 3]), json!([4, 5, 6])),
                legacy_cell(json!({"kind": "default"}), json!({"kind": "indexed", "index": 4})),
                legacy_cell(
                    json!({"kind": "rgb", "red": 9, "green": 8, "blue": 7}),
                    json!({"kind": "default"})
                )
            ],
            "future_unknown_field": {"ignored": true}
        }))
        .expect("legacy snapshot decodes");

        assert_eq!(snapshot.selection, None);
        assert_eq!(snapshot.default_background, None);
        assert_eq!(snapshot.appearance, None);
        assert_eq!(snapshot.cells[0].fg, CellColor::rgb(1, 2, 3));
        assert_eq!(snapshot.cells[0].bg, CellColor::rgb(4, 5, 6));
        assert!(!snapshot.cells[0].dim);
        assert!(!snapshot.cells[0].reverse);
        assert!(!snapshot.cells[0].hidden);
        assert!(!snapshot.cells[0].strikethrough);
        assert_eq!(snapshot.cells[1].fg, CellColor::Default);
        assert_eq!(snapshot.cells[1].bg, CellColor::indexed(4));
        assert_eq!(
            snapshot.cells[2].fg,
            CellColor::Rgb {
                red: 9,
                green: 8,
                blue: 7
            }
        );
        assert_eq!(snapshot.validate_dimensions(), Ok(()));
    }

    #[test]
    fn snapshot_round_trips_selection_appearance_and_background() {
        let wire = WireTerminalSnapshot {
            session_key: "s1".into(),
            frame_id: 3,
            columns: 1,
            rows: 1,
            cursor: None,
            cells: vec![WireTerminalCell {
                grapheme: "x".into(),
                fg: CellColor::rgb(1, 2, 3),
                bg: CellColor::Default,
                bold: true,
                dim: true,
                italic: false,
                underline: false,
                reverse: true,
                hidden: false,
                strikethrough: true,
                wide_continuation: false,
                hyperlink_id: Some(0),
            }],
            selection: Some(WireSelection::new((0, 0), (1, 0))),
            appearance: Some(Box::new(WireTerminalAppearance {
                font_size: 15.5,
                palette: WireTerminalPalette::from_palette(TerminalPalette::DEFAULT),
                font: WireFontSelection {
                    primary: WirePrimaryFont::File {
                        path: "C:\\fonts\\custom.ttf".into(),
                    },
                    fallback_files: vec!["C:\\fonts\\fallback.ttf".into()],
                },
            })),
            default_background: Some([0x1e, 0x1e, 0x2e]),
            hyperlinks: vec!["https://example.test/".into()],
        };
        let encoded = serde_json::to_value(&wire).expect("encodes");
        let decoded: WireTerminalSnapshot = serde_json::from_value(encoded).expect("decodes");
        assert_eq!(decoded, wire);
        assert_eq!(
            decoded.selection.unwrap().to_selection_range().start.column,
            0
        );
        let (palette, font) = decoded.appearance.as_ref().unwrap().renderer_inputs();
        assert_eq!(palette, TerminalPalette::DEFAULT);
        assert_eq!(
            font,
            FontSelection {
                primary: PrimaryFont::File(PathBuf::from("C:\\fonts\\custom.ttf")),
                fallback_files: vec![PathBuf::from("C:\\fonts\\fallback.ttf")],
            }
        );
    }

    #[test]
    fn font_variants_and_palette_round_trip_through_renderer_inputs() {
        // Pin the serde tag names the Host emits so a rename cannot drift silently.
        assert_eq!(
            serde_json::to_value(WirePrimaryFont::BundledDejaVu).unwrap(),
            json!({"kind": "bundled_deja_vu"})
        );
        assert_eq!(
            serde_json::to_value(WirePrimaryFont::Family {
                label: "Consolas".into(),
                regular: "consola.ttf".into(),
                bold: Some("consolab.ttf".into()),
                italic: None,
                bold_italic: None,
            })
            .unwrap(),
            json!({
                "kind": "family",
                "label": "Consolas",
                "regular": "consola.ttf",
                "bold": "consolab.ttf",
                "italic": null,
                "bold_italic": null
            })
        );

        let family = FontSelection {
            primary: PrimaryFont::Family(FontFamilyFaces {
                label: "Consolas".into(),
                regular: PathBuf::from("C:\\Windows\\Fonts\\consola.ttf"),
                bold: Some(PathBuf::from("C:\\Windows\\Fonts\\consolab.ttf")),
                italic: None,
                bold_italic: None,
            }),
            fallback_files: vec![PathBuf::from("C:\\fonts\\fallback.ttf")],
        };
        let wire = WireFontSelection::from_font_selection(&family);
        let encoded = serde_json::to_value(&wire).expect("font encodes");
        let decoded: WireFontSelection = serde_json::from_value(encoded).expect("font decodes");
        assert_eq!(decoded.to_font_selection(), family);

        let bundled = FontSelection::default();
        let wire = WireFontSelection::from_font_selection(&bundled);
        let decoded: WireFontSelection =
            serde_json::from_value(serde_json::to_value(&wire).unwrap()).unwrap();
        assert_eq!(decoded.to_font_selection(), bundled);

        let palette = WireTerminalPalette::from_palette(TerminalPalette::DEFAULT);
        assert_eq!(palette.to_palette(), TerminalPalette::DEFAULT);
    }

    #[test]
    fn protocol_messages_match_existing_wire_shape() {
        let attach = serde_json::to_value(ShellToHost::Attach {
            pid: 7,
            window_count: 1,
        })
        .unwrap();
        assert_eq!(
            attach,
            json!({"type": "attach", "pid": 7, "window_count": 1})
        );
        assert_eq!(
            serde_json::to_value(ShellToHost::SetWindowCount { count: 2 }).unwrap(),
            json!({"type": "set_window_count", "count": 2})
        );
        assert_eq!(
            serde_json::to_value(ShellToHost::GetTerminalSnapshot {
                id: 9,
                window_id: 0,
                secondary: true,
            })
            .unwrap(),
            json!({"type": "get_terminal_snapshot", "id": 9, "window_id": 0, "secondary": true})
        );
        // Stage F (Q7): per-split-leaf snapshot request/reply round-trips and
        // echoes the pane id (so stale/other-pane replies can be rejected).
        let pane_request = ShellToHost::GetPaneTerminalSnapshot {
            id: 11,
            window_id: 0,
            pane_id: 3,
        };
        assert_eq!(pane_request.request_id(), Some(11));
        let encoded = serde_json::to_value(&pane_request).unwrap();
        assert_eq!(
            encoded,
            json!({"type": "get_pane_terminal_snapshot", "id": 11, "window_id": 0, "pane_id": 3})
        );
        let decoded: ShellToHost = serde_json::from_value(encoded).expect("pane request decodes");
        assert!(matches!(
            decoded,
            ShellToHost::GetPaneTerminalSnapshot {
                id: 11,
                window_id: 0,
                pane_id: 3
            }
        ));
        let pane_reply: HostToShell = serde_json::from_value(json!({
            "type": "pane_terminal_snapshot",
            "id": 11,
            "pane_id": 3,
            "snapshot": null
        }))
        .expect("pane reply decodes");
        assert_eq!(pane_reply.request_id(), Some(11));
        assert!(matches!(
            pane_reply,
            HostToShell::PaneTerminalSnapshot {
                id: 11,
                pane_id: 3,
                snapshot: None
            }
        ));

        let open: HostToShell =
            serde_json::from_value(json!({"type": "open_window"})).expect("open window");
        assert!(matches!(open, HostToShell::OpenWindow));
        assert_eq!(open.request_id(), None);

        let attached: HostToShell =
            serde_json::from_value(json!({"type": "attached", "generation": 3, "host_pid": 42}))
                .expect("attached");
        assert!(matches!(
            attached,
            HostToShell::Attached {
                generation: 3,
                host_pid: 42
            }
        ));

        let result: HostToShell = serde_json::from_value(json!({
            "type": "ui_call_result",
            "id": 5,
            "ok": true,
            "value": {"x": 1},
            "error": null
        }))
        .expect("ui_call_result");
        assert_eq!(result.request_id(), Some(5));
    }

    #[test]
    fn host_tick_result_split_dirty_fields_are_optional() {
        let legacy: HostToShell = serde_json::from_value(json!({
            "type": "host_tick_result",
            "id": 3,
            "dirty": true,
            "window_count": 1,
            "shutdown": false
        }))
        .expect("legacy tick decodes");
        assert!(matches!(
            legacy,
            HostToShell::HostTickResult {
                dirty: true,
                ui_dirty: None,
                terminal_dirty: None,
                window_count: 1,
                shutdown: false,
                ..
            }
        ));

        let split = HostToShell::HostTickResult {
            id: 4,
            dirty: true,
            ui_dirty: Some(false),
            terminal_dirty: Some(true),
            window_count: 1,
            shutdown: false,
        };
        let encoded = serde_json::to_value(&split).expect("split tick encodes");
        assert_eq!(encoded["dirty"], json!(true));
        assert_eq!(encoded["ui_dirty"], json!(false));
        assert_eq!(encoded["terminal_dirty"], json!(true));
        let decoded: HostToShell = serde_json::from_value(encoded).expect("split tick decodes");
        match decoded {
            HostToShell::HostTickResult {
                ui_dirty,
                terminal_dirty,
                ..
            } => {
                assert_eq!(ui_dirty, Some(false));
                assert_eq!(terminal_dirty, Some(true));
            }
            other => panic!("unexpected reply: {other:?}"),
        }

        let legacy_shape = serde_json::to_value(HostToShell::HostTickResult {
            id: 5,
            dirty: false,
            ui_dirty: None,
            terminal_dirty: None,
            window_count: 1,
            shutdown: false,
        })
        .expect("legacy-shape tick encodes");
        assert!(legacy_shape.get("ui_dirty").is_none());
        assert!(legacy_shape.get("terminal_dirty").is_none());
    }

    #[test]
    fn bridge_info_debug_redacts_token() {
        let info = BridgeInfo {
            host: "127.0.0.1".into(),
            port: 1234,
            token: "super-secret-token".into(),
            generation: 1,
        };
        let debug = format!("{info:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("super-secret-token"));
    }
}

//! D40 dock-panel re-slot via the tool-stripe visibility button (B3, corrected).
//!
//! User correction before the Stage B freeze: **PANEs are not draggable**. Only
//! the D40 tool-stripe *visibility button* (the 28×28 toggle icon) can be
//! dragged, and the old positional "where you release decides the pane's size
//! ratio" rule is retired. The GPUI shell therefore does **not** use the Host's
//! old positional drag protocol (its start / move / drop / cancel calls and
//! area-resize reporting are all gone), and it never renders the Host layout's
//! positional drag-indicator rectangle.
//!
//! # Gesture rules
//!
//! * Only a left press on a 28×28 tool-stripe visibility button arms a
//!   candidate ([`PanelDragState`]); dock panel headers, panel bodies and
//!   dock edges are not drag sources and no resize handles exist. Moving less
//!   than [`PANEL_DRAG_THRESHOLD`] keeps the press a click: releasing a stripe
//!   press still toggles the panel (Host `toggle_panel_visible`, exactly as
//!   before).
//! * No Host call is made while dragging. Targets are slot targets: every
//!   rendered visibility button in the six slots, plus a same-size placeholder
//!   at the canonical stripe-button position of a slot that has no button
//!   right now (default: `LeftBottom`). The 28×28 buttons ([`VisibilityTarget`],
//!   [`STRIPE_BUTTON_SIZE`]) are the drag origin and remain exact drop targets,
//!   while the **whole previewed slot region** is also a drop target. A target
//!   is valid only when its slot differs from the source panel's slot.
//! * While the pointer is over a valid target the overlay previews the
//!   **whole target slot's region** — the rectangle the panel will occupy once
//!   it opens — with a translucent `theme.accent` fill and a 2 px accent
//!   border. The slot region is computed from the same layout the shell
//!   renders (dock widths, bottom height, paired split ratios, and the current
//!   visibility of the sibling slot). While the pointer is on a 28×28
//!   visibility button it still gets its small accent outline; in the rest of
//!   the slot body only the whole-slot preview is painted. A floating chip
//!   with the panel icon/title follows the pointer. The overlay paints only
//!   and owns no hitbox.
//! * Release over a valid target sends the Host
//!   `panel_action([source_panel_id, "move-<slot>"])` — `move-left-top`,
//!   `move-left-bottom`, `move-bottom-left`, `move-right-top`,
//!   `move-right-bottom`, `move-bottom-right` — the same intent as the panel
//!   menu's Move-to-slot rows. The Host moves the panel and persists the
//!   layout; the view never moves or resizes anything optimistically.
//!   Release elsewhere or on the source slot itself is a no-op. Esc (or a
//!   move reporting the left button released) cancels with no Host call and
//!   no change.
//! * Header right-click menu, × hide, stripe left-click toggle, menu/keyboard
//!   Move-to actions and persisted dock widths are unchanged.
//!
//! # Target geometry
//!
//! Targets are computed from the same flex layout `ShellView::tool_stripe`
//! paints (36 px stripe, `py_2` = 8 px padding, 28 px buttons, 4 px gaps,
//! separator 1 px + 4 px vertical margins, top group at the top, bottom group
//! above the separator/corner group, corner group at the bottom). Coordinates
//! are relative to the body (panel-area logical px); the body origin/size is
//! measured by [`ShellView::panel_drag_probe`] and only used to convert GPUI
//! window pointer coordinates into that body-relative space. A slot with
//! several assigned panels yields one target per rendered button, all mapping
//! to that slot.

use gpui::prelude::*;
use gpui::{
    canvas, div, px, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Stateful, Window,
};

use super::dock_resize::{clamp_split_ratio, DOCK_HANDLE_THICKNESS, SPLIT_HANDLE_THICKNESS};
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{DockPanel, DockSlot, HostArg, ShellAction, ShellState};
use super::theme::Theme;

/// Pointer travel (logical px, window coordinates) required before a press on
/// a tool-stripe visibility button becomes a drag.
pub(crate) const PANEL_DRAG_THRESHOLD: f32 = 5.0;

/// Side length of a D40 tool-stripe visibility button. The drag target frame is
/// exactly this size (same-size blue outline, border only).
pub(crate) const STRIPE_BUTTON_SIZE: f32 = 28.0;

/// Tool-stripe width, vertical padding and gaps, mirrored from
/// `ShellView::tool_stripe` (`w(36)`, `py_2`, `gap_1`).
const STRIPE_WIDTH: f32 = 36.0;
const STRIPE_PAD_Y: f32 = 8.0;
const BUTTON_GAP: f32 = 4.0;
/// Pitch between two buttons in one group: 28 px button + 4 px gap.
const BUTTON_PITCH: f32 = STRIPE_BUTTON_SIZE + BUTTON_GAP;
/// Vertical space the separator occupies inside the stripe: 1 px rule +
/// `my_1` (4 px top + 4 px bottom). `gap_1` is added separately around it.
const SEPARATOR_BOX: f32 = 9.0;

/// Width of the optional floating drag chip; used only to keep it inside the
/// body when the pointer is near the right edge.
const DRAG_CHIP_WIDTH: f32 = 168.0;
const DRAG_CHIP_HEIGHT: f32 = 28.0;

/// View-local state of a press/drag that started on a 28×28 tool-stripe
/// visibility button. Coordinates are window-space logical px.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelDragState {
    /// The dock panel whose visibility button was pressed.
    pub panel: DockPanel,
    pub start_x: f32,
    pub start_y: f32,
    pub current_x: f32,
    pub current_y: f32,
    /// True once the threshold was crossed: the press is a drag now, not a
    /// toggle click. No Host call is sent until release.
    pub active: bool,
}

impl PanelDragState {
    pub fn new(panel: DockPanel, x: f32, y: f32) -> Self {
        Self {
            panel,
            start_x: x,
            start_y: y,
            current_x: x,
            current_y: y,
            active: false,
        }
    }

    /// Feed a pointer move into an armed candidate. Returns `true` exactly
    /// once: on the move that crosses [`PANEL_DRAG_THRESHOLD`]. Non-finite
    /// coordinates never arm.
    pub fn press_moved_to(&mut self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        self.current_x = x;
        self.current_y = y;
        if self.active {
            return false;
        }
        let dx = x - self.start_x;
        let dy = y - self.start_y;
        if dx * dx + dy * dy >= PANEL_DRAG_THRESHOLD * PANEL_DRAG_THRESHOLD {
            self.active = true;
            true
        } else {
            false
        }
    }

    /// Track the pointer of an active drag (drives the target hit-test and the
    /// floating chip). Non-finite coordinates are ignored.
    pub fn update_pointer(&mut self, x: f32, y: f32) {
        if x.is_finite() && y.is_finite() {
            self.current_x = x;
            self.current_y = y;
        }
    }
}

/// One button-sized drop target: a rendered 28×28 tool-stripe visibility
/// button, or a same-size placeholder for an empty slot at its canonical
/// stripe-button position. Rect coordinates are body-relative logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibilityTarget {
    pub slot: DockSlot,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// True when the slot currently renders no button and the outline is
    /// painted at the canonical placeholder position.
    pub placeholder: bool,
}

impl VisibilityTarget {
    /// Center point (body-relative logical px); used by tests and for
    /// readable assertions on the 28×28 geometry.
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.size * 0.5, self.y + self.size * 0.5)
    }

    /// Hit test in body-relative logical px: the full 28×28 button square.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.size && y >= self.y && y < self.y + self.size
    }
}

/// Host `panel_action` move name for one of the six slots. These names are the
/// rows `build_panel_context_menu` already emits (and `runtime_dispatch`
/// handles via `move_panel_to_slot`, persisted by the Host).
pub(crate) const fn slot_host_action(slot: DockSlot) -> &'static str {
    match slot {
        DockSlot::LeftTop => "move-left-top",
        DockSlot::LeftBottom => "move-left-bottom",
        DockSlot::BottomLeft => "move-bottom-left",
        DockSlot::RightTop => "move-right-top",
        DockSlot::RightBottom => "move-right-bottom",
        DockSlot::BottomRight => "move-bottom-right",
    }
}

/// `panel_action([source_panel_id, "move-<slot>"])`: the Host-owned move +
/// persist intent for a visibility-button drop. This is the only Host call the
/// drag gesture emits; there is no positional drag call.
pub(crate) fn panel_move_action_call(panel: DockPanel, slot: DockSlot) -> ShellAction {
    ShellAction::HostUiCall {
        method: "panel_action",
        args: vec![
            HostArg::Str(panel.host_id().to_owned()),
            HostArg::Str(slot_host_action(slot).to_owned()),
        ],
    }
}

fn slot_index(slot: DockSlot) -> usize {
    match slot {
        DockSlot::LeftTop => 0,
        DockSlot::LeftBottom => 1,
        DockSlot::BottomLeft => 2,
        DockSlot::RightTop => 3,
        DockSlot::RightBottom => 4,
        DockSlot::BottomRight => 5,
    }
}

/// Append the button targets for one tool stripe (left or right) given how
/// many panels are currently assigned to its top / bottom / corner slot.
///
/// Mirrors `ShellView::tool_stripe` + `stripe_button`: top group from the
/// top padding down; the bottom group just above the separator/corner block;
/// the corner group at the very bottom. An empty slot gets one same-size
/// placeholder at its canonical position (top slot: first top position; bottom
/// slot: above the separator/corner block; corner slot: the bottom-most
/// position).
fn push_stripe_targets(
    out: &mut Vec<VisibilityTarget>,
    left: bool,
    body_width: f32,
    body_height: f32,
    top_slot: DockSlot,
    bottom_slot: DockSlot,
    corner_slot: DockSlot,
    top_count: usize,
    bottom_count: usize,
    corner_count: usize,
) {
    let inset_x = (STRIPE_WIDTH - STRIPE_BUTTON_SIZE) * 0.5;
    let x = if left {
        inset_x
    } else {
        body_width - STRIPE_WIDTH + inset_x
    };
    let inner_bottom = body_height - STRIPE_PAD_Y;

    // Top group: rendered from the top padding down; an empty top slot gets a
    // placeholder at the first canonical position.
    for index in 0..top_count.max(1) {
        out.push(VisibilityTarget {
            slot: top_slot,
            x,
            y: STRIPE_PAD_Y + index as f32 * BUTTON_PITCH,
            size: STRIPE_BUTTON_SIZE,
            placeholder: top_count == 0,
        });
    }

    // Corner group is the last group at the bottom of the stripe.
    if corner_count > 0 {
        let corner_top =
            inner_bottom - STRIPE_BUTTON_SIZE - (corner_count as f32 - 1.0) * BUTTON_PITCH;
        for index in 0..corner_count {
            out.push(VisibilityTarget {
                slot: corner_slot,
                x,
                y: corner_top + index as f32 * BUTTON_PITCH,
                size: STRIPE_BUTTON_SIZE,
                placeholder: false,
            });
        }
    } else {
        out.push(VisibilityTarget {
            slot: corner_slot,
            x,
            y: inner_bottom - STRIPE_BUTTON_SIZE,
            size: STRIPE_BUTTON_SIZE,
            placeholder: true,
        });
    }

    // Canonical bottom-group slot: above the separator + corner block. The
    // placeholder position stays stable even when the corner slot is empty
    // (as if the corner placeholder were present).
    let corner_block_top = if corner_count > 0 {
        inner_bottom - STRIPE_BUTTON_SIZE - (corner_count as f32 - 1.0) * BUTTON_PITCH
    } else {
        inner_bottom - STRIPE_BUTTON_SIZE
    };
    let above_corner_top = corner_block_top - BUTTON_GAP - SEPARATOR_BOX - BUTTON_GAP;
    if bottom_count > 0 {
        let group_height =
            bottom_count as f32 * STRIPE_BUTTON_SIZE + (bottom_count as f32 - 1.0) * BUTTON_GAP;
        // With a rendered corner group the separator sits between the bottom
        // group and the corner group; without any corner button the bottom
        // group is the last stripe child.
        let group_bottom = if corner_count > 0 {
            above_corner_top
        } else {
            inner_bottom
        };
        let group_top = group_bottom - group_height;
        for index in 0..bottom_count {
            out.push(VisibilityTarget {
                slot: bottom_slot,
                x,
                y: group_top + index as f32 * BUTTON_PITCH,
                size: STRIPE_BUTTON_SIZE,
                placeholder: false,
            });
        }
    } else {
        out.push(VisibilityTarget {
            slot: bottom_slot,
            x,
            y: above_corner_top - STRIPE_BUTTON_SIZE,
            size: STRIPE_BUTTON_SIZE,
            placeholder: true,
        });
    }
}

/// Every button-sized drop target for the current six-slot assignment:
/// rendered visibility buttons plus same-size placeholders for empty slots.
/// `body_width`/`body_height` are the measured panel-area logical size; a
/// non-finite/non-positive size yields no targets (nothing is hit-tested until
/// the body probe has painted).
pub fn visibility_targets(
    state: &ShellState,
    body_width: f32,
    body_height: f32,
) -> Vec<VisibilityTarget> {
    if !(body_width.is_finite() && body_height.is_finite() && body_width > 0.0 && body_height > 0.0)
    {
        return Vec::new();
    }
    let mut counts = [0usize; 6];
    for panel in DockPanel::ALL {
        counts[slot_index(state.panel_slot(panel))] += 1;
    }
    let mut targets = Vec::with_capacity(6);
    // Left stripe: LeftTop / LeftBottom / BottomLeft.
    push_stripe_targets(
        &mut targets,
        true,
        body_width,
        body_height,
        DockSlot::LeftTop,
        DockSlot::LeftBottom,
        DockSlot::BottomLeft,
        counts[0],
        counts[1],
        counts[2],
    );
    // Right stripe: RightTop / RightBottom / BottomRight.
    push_stripe_targets(
        &mut targets,
        false,
        body_width,
        body_height,
        DockSlot::RightTop,
        DockSlot::RightBottom,
        DockSlot::BottomRight,
        counts[3],
        counts[4],
        counts[5],
    );
    targets
}

/// All six dock slots in stable visual order (left column top → bottom, bottom
/// row left → right, right column top → bottom). Used only to resolve the
/// whole-slot drop regions in a deterministic order.
const DROP_HIT_SLOTS: [DockSlot; 6] = [
    DockSlot::LeftTop,
    DockSlot::LeftBottom,
    DockSlot::RightTop,
    DockSlot::RightBottom,
    DockSlot::BottomLeft,
    DockSlot::BottomRight,
];

/// The valid drop target under a body-relative pointer position.
///
/// A slot differs from `source_slot`'s slot and the pointer is either:
/// * directly over one of its 28×28 tool-stripe buttons / empty placeholders
///   (these exact hits win so the visibility-button affordance never changes),
///   or
/// * anywhere inside the slot's [`slot_preview_rect`] (the whole highlighted
///   region is droppable).
///
/// When whole-slot previews overlap (for example the visible Top pane previews
/// the full column while its hidden Bottom sibling only previews the lower
/// half), the **smaller, more specific** region wins. Two equally sized
/// closed-slot previews choose the slot whose canonical stripe button is
/// nearest, so the left/right or top/bottom half still maps to the expected
/// slot. `None` when the pointer is elsewhere or only over the source slot.
pub fn visibility_drop_target(
    state: &ShellState,
    body_width: f32,
    body_height: f32,
    pointer_x: f32,
    pointer_y: f32,
    source_slot: DockSlot,
) -> Option<VisibilityTarget> {
    if !pointer_x.is_finite() || !pointer_y.is_finite() {
        return None;
    }
    let targets = visibility_targets(state, body_width, body_height);
    if targets.is_empty() {
        return None;
    }
    // Exact button wins before the broad slot region; a rendered button is
    // preferred over a same-position empty-slot placeholder (possible when the
    // corner slot is empty while the bottom group is populated).
    if let Some(target) = targets
        .iter()
        .find(|target| {
            target.slot != source_slot
                && !target.placeholder
                && target.contains(pointer_x, pointer_y)
        })
        .or_else(|| {
            targets
                .iter()
                .find(|target| target.slot != source_slot && target.contains(pointer_x, pointer_y))
        })
    {
        return Some(*target);
    }
    let mut best: Option<(f32, f32, VisibilityTarget)> = None;
    for slot in DROP_HIT_SLOTS {
        if slot == source_slot {
            continue;
        }
        let Some(rect) = slot_preview_rect(state, body_width, body_height, slot) else {
            continue;
        };
        if !rect.contains(pointer_x, pointer_y) {
            continue;
        }
        // The slot preview is the full open region; the returned target still
        // names the slot and its nearest canonical button (for the small
        // button cue, which is only painted when the pointer is on it).
        let Some(&target) = targets
            .iter()
            .filter(|target| target.slot == slot)
            .min_by(|a, b| {
                let (ax, ay) = a.center();
                let (bx, by) = b.center();
                let da = (ax - pointer_x).powi(2) + (ay - pointer_y).powi(2);
                let db = (bx - pointer_x).powi(2) + (by - pointer_y).powi(2);
                da.total_cmp(&db)
            })
        else {
            continue;
        };
        let area = rect.width * rect.height;
        let (tx, ty) = target.center();
        let distance = (tx - pointer_x).powi(2) + (ty - pointer_y).powi(2);
        let better = match best {
            None => true,
            Some((best_area, best_distance, _)) => {
                area < best_area - 1e-4
                    || ((area - best_area).abs() <= 1e-4 && distance < best_distance - 1e-4)
            }
        };
        if better {
            best = Some((area, distance, target));
        }
    }
    best.map(|(_, _, target)| target)
}

/// Rectangle a target slot will occupy once the dragged panel is opened there,
/// in body-relative logical px. The overlay paints it, and the drop hit-test
/// accepts the whole rectangle (with the 28×28 visibility buttons taking
/// precedence and overlapping previews resolved by specificity).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotPreviewRect {
    pub slot: DockSlot,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SlotPreviewRect {
    /// Whether a body-relative point lies inside the preview rectangle.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// Compute where `slot` lands after opening, mirroring the shell render:
///
/// * tool stripes are 36 px each and hidden in focus mode (no targets then);
/// * side columns are `left_dock_width.max(160)` / `right_dock_width.max(180)`
///   plus their 5 px dock resize strip; the bottom row is
///   `bottom_dock_height.max(120)` tall inside the center column;
/// * when the **sibling slot on the same side is already visible**, the target
///   takes its split share (`left_split_ratio` / `right_split_ratio` Top share;
///   `bottom_split_ratio` BottomLeft share) minus the 5 px split divider.
///   Otherwise (target already solo, or dock currently closed) it takes the
///   whole column / bottom row — exactly what opening it would produce.
///
/// Ratios are clamped to the Host 0.20..0.80 range. A target whose dock is
/// currently hidden still gets its future rect: the column width / bottom
/// height come from the persisted layout widths and the center span uses the
/// currently visible side columns.
pub fn slot_preview_rect(
    state: &ShellState,
    body_width: f32,
    body_height: f32,
    slot: DockSlot,
) -> Option<SlotPreviewRect> {
    if state.focus_mode
        || !(body_width.is_finite()
            && body_height.is_finite()
            && body_width > 0.0
            && body_height > 0.0)
    {
        return None;
    }
    let layout = state.layout();
    let left = layout.left_panels();
    let right = layout.right_panels();
    let bottom = layout.bottom_panels();
    let left_visible = !left.is_empty();
    let right_visible = !right.is_empty();
    let left_top_visible = layout.left_top.is_some_and(|panel| left.contains(&panel));
    let left_bottom_visible = layout
        .left_bottom
        .is_some_and(|panel| left.contains(&panel));
    let right_top_visible = layout.right_top.is_some_and(|panel| right.contains(&panel));
    let right_bottom_visible = layout
        .right_bottom
        .is_some_and(|panel| right.contains(&panel));
    let bottom_left_visible = layout
        .bottom_left
        .is_some_and(|panel| bottom.contains(&panel));
    let bottom_right_visible = layout
        .bottom_right
        .is_some_and(|panel| bottom.contains(&panel));

    let left_w = state.left_dock_width.max(160.0);
    let right_w = state.right_dock_width.max(180.0);
    let bottom_h = state.bottom_dock_height.max(120.0);
    let left_x = STRIPE_WIDTH;
    let right_x = (body_width - STRIPE_WIDTH - right_w).max(0.0);
    let left_block = if left_visible {
        left_w + DOCK_HANDLE_THICKNESS
    } else {
        0.0
    };
    let right_block = if right_visible {
        right_w + DOCK_HANDLE_THICKNESS
    } else {
        0.0
    };
    let center_x = STRIPE_WIDTH + left_block;
    let center_w = (body_width - 2.0 * STRIPE_WIDTH - left_block - right_block).max(0.0);

    // A column split leaves `body_height - 5` px to share between the panes;
    // the bottom row leaves `center_w - 5` px.
    let column_avail = (body_height - SPLIT_HANDLE_THICKNESS).max(0.0);
    let row_avail = (center_w - SPLIT_HANDLE_THICKNESS).max(0.0);
    let left_ratio = clamp_split_ratio(state.left_split_ratio, 0.5);
    let right_ratio = clamp_split_ratio(state.right_split_ratio, 0.5);
    let bottom_ratio = clamp_split_ratio(state.bottom_split_ratio, 0.62);
    let left_top_h = column_avail * left_ratio;
    let right_top_h = column_avail * right_ratio;
    let bottom_left_w = row_avail * bottom_ratio;
    let bottom_y = (body_height - bottom_h).max(0.0);

    let rect = |x: f32, y: f32, width: f32, height: f32| {
        Some(SlotPreviewRect {
            slot,
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        })
    };
    match slot {
        DockSlot::LeftTop => {
            // Only takes a share when the bottom sibling is already visible;
            // otherwise opening this slot leaves it as the solo full-height pane.
            let height = if left_bottom_visible {
                left_top_h
            } else {
                body_height
            };
            rect(left_x, 0.0, left_w, height)
        }
        DockSlot::LeftBottom => {
            if left_top_visible {
                rect(
                    left_x,
                    left_top_h + SPLIT_HANDLE_THICKNESS,
                    left_w,
                    column_avail - left_top_h,
                )
            } else {
                rect(left_x, 0.0, left_w, body_height)
            }
        }
        DockSlot::RightTop => {
            let height = if right_bottom_visible {
                right_top_h
            } else {
                body_height
            };
            rect(right_x, 0.0, right_w, height)
        }
        DockSlot::RightBottom => {
            if right_top_visible {
                rect(
                    right_x,
                    right_top_h + SPLIT_HANDLE_THICKNESS,
                    right_w,
                    column_avail - right_top_h,
                )
            } else {
                rect(right_x, 0.0, right_w, body_height)
            }
        }
        DockSlot::BottomLeft => {
            // BottomLeft gets the left share only when BottomRight is already
            // visible (the only bottom sibling in the six-slot model).
            let width = if bottom_right_visible {
                bottom_left_w
            } else {
                center_w
            };
            rect(center_x, bottom_y, width, bottom_h)
        }
        DockSlot::BottomRight => {
            if bottom_left_visible {
                rect(
                    center_x + bottom_left_w + SPLIT_HANDLE_THICKNESS,
                    bottom_y,
                    row_avail - bottom_left_w,
                    bottom_h,
                )
            } else {
                rect(center_x, bottom_y, center_w, bottom_h)
            }
        }
    }
}

/// Body-relative position of the optional floating drag chip for a body-relative
/// pointer: offset by (14, 14) and clamped inside the measured body.
pub(crate) fn drag_chip_position(
    pointer_x: f32,
    pointer_y: f32,
    body_width: f32,
    body_height: f32,
) -> (f32, f32) {
    let x = (pointer_x + 14.0).clamp(0.0, (body_width - DRAG_CHIP_WIDTH - 8.0).max(0.0));
    let y = (pointer_y + 14.0).clamp(0.0, (body_height - DRAG_CHIP_HEIGHT - 4.0).max(0.0));
    (x, y)
}

/// Convert window-space logical pointer coordinates into the body-relative
/// space the button targets are computed in (`pointer - body origin`).
pub(crate) fn panel_area_point(pointer_x: f32, pointer_y: f32, origin: (f32, f32)) -> (f32, f32) {
    (pointer_x - origin.0, pointer_y - origin.1)
}

/// Escape/esc spelling used by GPUI key events.
pub(crate) fn is_escape_key(ev: &gpui::KeyDownEvent) -> bool {
    ev.keystroke.key == "escape" || ev.keystroke.key == "esc"
}

impl ShellView {
    /// Measured body origin in window coordinates (recorded by the probe).
    fn measured_panel_origin(&self) -> Option<(f32, f32)> {
        *self.panel_area_origin.borrow()
    }

    /// Measured body logical size, when usable.
    fn measured_panel_size(&self) -> Option<(f32, f32)> {
        match *self.panel_area_size.borrow() {
            Some((width, height))
                if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 =>
            {
                Some((width, height))
            }
            _ => None,
        }
    }

    /// Window-space pointer -> body-relative coordinates, when the probe has
    /// measured the body origin.
    fn panel_area_point_of(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let origin = self.measured_panel_origin()?;
        Some(panel_area_point(x, y, origin))
    }

    /// True while a visibility-button drag gesture is armed or active. Drives
    /// the Esc ownership in [`ShellView::on_key_down`] and the overlay.
    pub fn panel_gesture_active(&self) -> bool {
        self.panel_drag.is_some()
    }

    /// Left press on a tool-stripe visibility button: arm a drag candidate.
    /// This is the **only** drag source in the shell; nothing is sent to the
    /// Host until release over a valid target. A sub-threshold release stays
    /// the existing toggle click.
    pub(crate) fn on_panel_pointer_down(
        &mut self,
        panel: DockPanel,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.panel_drag = Some(PanelDragState::new(
            panel,
            ev.position.x.as_f32(),
            ev.position.y.as_f32(),
        ));
        cx.notify();
    }

    /// Window capture-phase pointer move: arms a candidate after the 5 px
    /// threshold and tracks the pointer while active (target hit-test + chip).
    /// Makes no Host call. A move reporting the left button released without a
    /// release event cancels the gesture silently.
    pub(crate) fn on_panel_pointer_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.panel_drag.take() else {
            return;
        };
        cx.stop_propagation();
        let x = ev.position.x.as_f32();
        let y = ev.position.y.as_f32();
        if ev.pressed_button != Some(MouseButton::Left) {
            // Lost the button (release outside the window / focus loss):
            // cancel, never toggle and never move.
            cx.notify();
            return;
        }
        if !drag.active {
            // `press_moved_to` updates `current_*`; once it crosses the
            // threshold the press is a drag and no longer a toggle click.
            drag.press_moved_to(x, y);
        } else {
            drag.update_pointer(x, y);
        }
        self.panel_drag = Some(drag);
        cx.notify();
    }

    /// Window capture-phase left-button release: finishes a drag with Host
    /// `panel_action([source, "move-<slot>"])` when over a valid target of a
    /// different slot — a 28×28 button/placeholder or anywhere inside its
    /// previewed slot region; otherwise a no-op. A sub-threshold release is the
    /// existing visibility toggle (`TogglePanel` -> Host
    /// `toggle_panel_visible`).
    pub(crate) fn on_panel_pointer_up(
        &mut self,
        ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.panel_drag.take() else {
            return;
        };
        cx.stop_propagation();
        if drag.active {
            let x = ev.position.x.as_f32();
            let y = ev.position.y.as_f32();
            let source_slot = self.state.panel_slot(drag.panel);
            if let (Some((rel_x, rel_y)), Some((body_width, body_height))) =
                (self.panel_area_point_of(x, y), self.measured_panel_size())
            {
                if let Some(target) = visibility_drop_target(
                    &self.state,
                    body_width,
                    body_height,
                    rel_x,
                    rel_y,
                    source_slot,
                ) {
                    // The Host owns the move + persistence; controls/widths do
                    // not change locally and nothing is applied optimistically.
                    self.emit_host_ui_call(
                        panel_move_action_call(drag.panel, target.slot),
                        window,
                        cx,
                    );
                }
            }
            // Elsewhere / same slot: no-op. No positional drag call is emitted.
        } else {
            // Click (below threshold): same intent as the old press-time
            // toggle — local chrome apply + Host `toggle_panel_visible`.
            self.dispatch(ShellAction::TogglePanel(drag.panel), window, cx);
        }
        cx.notify();
    }

    /// Esc / lost-button cancel for any armed or active visibility-button drag:
    /// clears the local gesture. No Host call and no state change (the Host was
    /// never told about the drag).
    pub(crate) fn cancel_panel_gesture(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.panel_drag = None;
        cx.notify();
    }

    /// Size/origin probe + window pointer-capture listener painted inside the
    /// body. Records the body's window-space origin and logical size (used
    /// only to convert pointer positions into body-relative target space) and
    /// for the frame listens in the capture phase for moves/releases anywhere
    /// in the window while a gesture is armed/in flight. Paints nothing and
    /// owns no hitbox. Unlike the old positional model it reports nothing to
    /// the Host.
    pub(crate) fn panel_drag_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let origin = self.panel_area_origin.clone();
        let size = self.panel_area_size.clone();
        let entity_for_move = entity.clone();
        let entity_for_up = entity;
        canvas(
            move |bounds, _window, _cx| {
                let width = bounds.size.width.as_f32();
                let height = bounds.size.height.as_f32();
                let origin_x = bounds.origin.x.as_f32();
                let origin_y = bounds.origin.y.as_f32();
                if width.is_finite()
                    && height.is_finite()
                    && origin_x.is_finite()
                    && origin_y.is_finite()
                {
                    *origin.borrow_mut() = Some((origin_x, origin_y));
                    *size.borrow_mut() = Some((width, height));
                }
            },
            move |_bounds, _size, window, _cx| {
                let entity = entity_for_move.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| {
                        this.on_panel_pointer_move(ev, window, cx);
                    });
                });
                let entity = entity_for_up.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| {
                        this.on_panel_pointer_up(ev, window, cx);
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Drag overlay painted inside the body after every other child: (a) the
    /// **whole target slot region** the dragged panel will occupy once opened
    /// (translucent accent fill + 2 px accent border), (b) the same-size 28×28
    /// accent outline only when the pointer is actually on the visibility
    /// button / empty-slot placeholder, and (c) the small floating chip with
    /// the dragged panel's icon/title following the pointer. Pure paint: no
    /// hitbox, no Host state is touched while dragging.
    pub(crate) fn panel_drag_overlay(
        &self,
        theme: &Theme,
        state: &ShellState,
        _viewport_width: f32,
        _cx: &mut Context<Self>,
    ) -> Option<Div> {
        let drag = self.panel_drag.as_ref().filter(|drag| drag.active)?;
        let (body_width, body_height) = self.measured_panel_size()?;
        let origin = self.measured_panel_origin().unwrap_or((0.0, 0.0));
        let (rel_x, rel_y) = panel_area_point(drag.current_x, drag.current_y, origin);
        let source_slot = state.panel_slot(drag.panel);
        let target =
            visibility_drop_target(state, body_width, body_height, rel_x, rel_y, source_slot);

        let mut layer = div().absolute().inset_0();
        if let Some(target) = target {
            // Where the panel will land: the complete target DockSlot region
            // (half of the column/row when its sibling pane is visible, the
            // full region when it opens solo). Translucent wash + 2 px accent
            // border, no hitbox.
            if let Some(rect) = slot_preview_rect(state, body_width, body_height, target.slot) {
                layer = layer.child(
                    div()
                        .id("panel-drag-slot-preview")
                        .absolute()
                        .left(px(rect.x))
                        .top(px(rect.y))
                        .w(px(rect.width))
                        .h(px(rect.height))
                        .rounded_md()
                        .bg(theme.accent.opacity(0.14))
                        .border_2()
                        .border_color(theme.accent),
                );
            }
            // Keep the button-sized cue only while the pointer is on that
            // button; elsewhere the whole-slot preview is the drop affordance.
            if target.contains(rel_x, rel_y) {
                layer = layer.child(
                    div()
                        .id("panel-drag-target-frame")
                        .absolute()
                        .left(px(target.x))
                        .top(px(target.y))
                        .w(px(target.size))
                        .h(px(target.size))
                        .rounded_md()
                        .border_2()
                        .border_color(theme.accent),
                );
            }
        }
        let (chip_x, chip_y) = drag_chip_position(rel_x, rel_y, body_width, body_height);
        layer = layer.child(Self::panel_drag_chip(theme, drag.panel, chip_x, chip_y));
        Some(layer)
    }

    /// Optional small floating drag chip: the panel icon + localized title
    /// following the pointer, clamped inside the measured body.
    fn panel_drag_chip(theme: &Theme, panel: DockPanel, x: f32, y: f32) -> Stateful<Div> {
        div()
            .id("panel-drag-chip")
            .absolute()
            .left(px(x))
            .top(px(y))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.accent)
            .bg(theme.surface_bg)
            .text_xs()
            .text_color(theme.text_primary)
            .child(icons::icon(
                ShellView::stripe_icon(panel),
                icons::ICON_MD,
                theme.accent,
            ))
            .child(i18n::t(panel.title()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_method(action: &ShellAction) -> (&'static str, Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        }
    }

    /// Default fixed-slot assignment (no Host `panel_slots` yet): Sessions
    /// LeftTop, Plugins LeftBottom, SFTP BottomLeft, Transfers BottomRight,
    /// Tunnels RightTop, Quick Commands RightBottom.
    fn default_state() -> ShellState {
        let mut state = ShellState::default();
        state.panel_slots.clear();
        state
    }

    fn target_for_slot(targets: &[VisibilityTarget], slot: DockSlot) -> VisibilityTarget {
        *targets
            .iter()
            .find(|target| target.slot == slot)
            .unwrap_or_else(|| panic!("no target for {slot:?}: {targets:?}"))
    }

    #[test]
    fn only_stripe_press_arms_and_below_threshold_stays_a_click() {
        // A press on the visibility button below the 5 px threshold never
        // becomes a drag: the release path in `on_panel_pointer_up` sends the
        // existing TogglePanel intent.
        let mut drag = PanelDragState::new(DockPanel::Sessions, 100.0, 40.0);
        assert!(!drag.press_moved_to(102.0, 42.0));
        assert!(!drag.active);
        assert_eq!((drag.current_x, drag.current_y), (102.0, 42.0));
        // Exactly the threshold distance (3-4-5 triangle) arms the drag once.
        assert!(drag.press_moved_to(103.0, 44.0));
        assert!(drag.active);
        assert!(!drag.press_moved_to(140.0, 140.0));
        assert_eq!((drag.current_x, drag.current_y), (140.0, 140.0));
        // Non-finite coordinates never arm and never move an active drag.
        let mut bad = PanelDragState::new(DockPanel::Sftp, 0.0, 0.0);
        assert!(!bad.press_moved_to(f32::NAN, 30.0));
        assert!(!bad.active);
        bad.update_pointer(f32::INFINITY, 30.0);
        assert_eq!((bad.current_x, bad.current_y), (0.0, 0.0));
        // The old drag origins are gone: PanelDragState has no header/resize
        // variant, only the visibility button's panel.
        assert_eq!(
            PanelDragState::new(DockPanel::QuickCommands, 1.0, 2.0).panel,
            DockPanel::QuickCommands
        );
    }

    #[test]
    fn visibility_targets_are_28px_buttons_for_all_six_slots() {
        // Body 1280x746 (the E2E client: 800 - menu 30 - status 24).
        let state = default_state();
        let targets = visibility_targets(&state, 1280.0, 746.0);
        // All six dockable panels have a stripe button (Plugins fills LeftBottom).
        assert_eq!(targets.len(), 6);
        // Every target is exactly a 28x28 button-sized rect.
        for target in &targets {
            assert_eq!(target.size, STRIPE_BUTTON_SIZE);
            assert_eq!(target.size, 28.0);
        }
        // Left stripe x = (36-28)/2 = 4; right stripe x = 1280-36+4 = 1248.
        let lt = target_for_slot(&targets, DockSlot::LeftTop);
        assert!(!lt.placeholder);
        assert_eq!((lt.x, lt.y), (4.0, 8.0));
        let lb = target_for_slot(&targets, DockSlot::LeftBottom);
        assert!(!lb.placeholder, "default LeftBottom is the Plugins button");
        assert_eq!((lb.x, lb.y), (4.0, 746.0 - 81.0));
        let bl = target_for_slot(&targets, DockSlot::BottomLeft);
        assert!(!bl.placeholder);
        assert_eq!((bl.x, bl.y), (4.0, 746.0 - 36.0));
        let rt = target_for_slot(&targets, DockSlot::RightTop);
        assert_eq!((rt.x, rt.y), (1248.0, 8.0));
        let rb = target_for_slot(&targets, DockSlot::RightBottom);
        assert!(!rb.placeholder);
        assert_eq!((rb.x, rb.y), (1248.0, 665.0));
        let br = target_for_slot(&targets, DockSlot::BottomRight);
        assert_eq!((br.x, br.y), (1248.0, 710.0));
        // The canonical positions do not overlap one another.
        for (i, a) in targets.iter().enumerate() {
            for b in &targets[i + 1..] {
                let overlap_x = a.x < b.x + b.size && b.x < a.x + a.size;
                let overlap_y = a.y < b.y + b.size && b.y < a.y + a.size;
                assert!(!(overlap_x && overlap_y), "targets overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn targets_follow_assignment_and_canonical_placeholder_positions() {
        // After moving SFTP to RightTop: RightTop group has two buttons
        // (SFTP first in `DockPanel::ALL` order, then Tunnels), the LeftBottom
        // slot still has no panel (placeholder), BottomLeft is now empty so
        // its placeholder is the bottom-most left position.
        let mut state = default_state();
        state.panel_slots = vec![
            crate::view::PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::LeftTop,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Sftp,
                slot: DockSlot::RightTop,
                active: false,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Transfers,
                slot: DockSlot::BottomRight,
                active: false,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Tunnels,
                slot: DockSlot::RightTop,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::QuickCommands,
                slot: DockSlot::RightBottom,
                active: false,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Plugins,
                slot: DockSlot::RightBottom,
                active: false,
            },
        ];
        let targets = visibility_targets(&state, 1280.0, 746.0);
        let right_top: Vec<_> = targets
            .iter()
            .filter(|target| target.slot == DockSlot::RightTop)
            .collect();
        // One target per rendered button in the slot group: 28 px pitch.
        assert_eq!(right_top.len(), 2);
        assert_eq!((right_top[0].x, right_top[0].y), (1248.0, 8.0));
        assert_eq!((right_top[1].x, right_top[1].y), (1248.0, 40.0));
        assert!(right_top.iter().all(|target| !target.placeholder));
        // Empty corner (BottomLeft) -> same-size placeholder at the bottom.
        let bl = target_for_slot(&targets, DockSlot::BottomLeft);
        assert!(bl.placeholder);
        assert_eq!((bl.x, bl.y), (4.0, 710.0));
        // Empty bottom (LeftBottom) -> placeholder above the canonical corner
        // position, regardless of which groups are populated.
        let lb = target_for_slot(&targets, DockSlot::LeftBottom);
        assert!(lb.placeholder);
        assert_eq!((lb.x, lb.y), (4.0, 665.0));
        // A populated bottom group with two panels stacks at 32 px pitch just
        // above the separator/corner block; the group shifts up as a whole.
        let mut stacked = default_state();
        stacked.panel_slots = vec![
            crate::view::PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::LeftBottom,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Sftp,
                slot: DockSlot::LeftBottom,
                active: false,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Transfers,
                slot: DockSlot::BottomLeft,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Tunnels,
                slot: DockSlot::RightTop,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::QuickCommands,
                slot: DockSlot::RightBottom,
                active: true,
            },
            crate::view::PanelSlot {
                panel: DockPanel::Plugins,
                slot: DockSlot::RightBottom,
                active: false,
            },
        ];
        let targets = visibility_targets(&stacked, 1280.0, 746.0);
        let left_bottom: Vec<_> = targets
            .iter()
            .filter(|target| target.slot == DockSlot::LeftBottom)
            .collect();
        assert_eq!(left_bottom.len(), 2);
        assert_eq!((left_bottom[0].y, left_bottom[1].y), (633.0, 665.0));
        // LeftTop is empty now -> placeholder at the top.
        let lt = target_for_slot(&targets, DockSlot::LeftTop);
        assert!(lt.placeholder);
        assert_eq!((lt.x, lt.y), (4.0, 8.0));
        // The corner slot has one button (Transfers, BottomLeft): bottom-most.
        let bl = target_for_slot(&targets, DockSlot::BottomLeft);
        assert!(!bl.placeholder);
        assert_eq!((bl.x, bl.y), (4.0, 710.0));
    }

    #[test]
    fn drop_hit_testing_accepts_the_whole_slot_preview_and_keeps_button_hits() {
        let state = default_state();
        let (w, h) = (1280.0, 746.0);
        let source = DockSlot::LeftTop;
        let targets = visibility_targets(&state, w, h);
        let rt = target_for_slot(&targets, DockSlot::RightTop);
        let lt = target_for_slot(&targets, DockSlot::LeftTop);
        let lb = target_for_slot(&targets, DockSlot::LeftBottom);

        // Exact button centers still hit their own slot first.
        let (cx, cy) = rt.center();
        assert_eq!(
            visibility_drop_target(&state, w, h, cx, cy, source).map(|t| t.slot),
            Some(DockSlot::RightTop)
        );
        let (cx, cy) = lb.center();
        assert_eq!(
            visibility_drop_target(&state, w, h, cx, cy, source).map(|t| (t.slot, t.placeholder)),
            Some((DockSlot::LeftBottom, false))
        );
        let (cx, cy) = lt.center();
        assert_eq!(visibility_drop_target(&state, w, h, cx, cy, source), None);

        // Points inside the highlighted slot region are now droppable even
        // when they are not on a 28×28 button. RightTop's visible pane previews
        // its own top half (RightBottom is also visible), so its center targets
        // RightTop; a point in RightBottom's lower half targets RightBottom.
        let rt_rect = slot_preview_rect(&state, w, h, DockSlot::RightTop).expect("rt rect");
        let rt_body = (
            rt_rect.x + rt_rect.width * 0.5,
            rt_rect.y + rt_rect.height * 0.5,
        );
        assert_eq!(
            visibility_drop_target(&state, w, h, rt_body.0, rt_body.1, source).map(|t| t.slot),
            Some(DockSlot::RightTop)
        );
        let rb_rect = slot_preview_rect(&state, w, h, DockSlot::RightBottom).expect("rb rect");
        let rb_body = (
            rb_rect.x + rb_rect.width * 0.5,
            rb_rect.y + rb_rect.height * 0.5,
        );
        assert_eq!(
            visibility_drop_target(&state, w, h, rb_body.0, rb_body.1, source).map(|t| t.slot),
            Some(DockSlot::RightBottom)
        );

        // Overlap rule: LeftTop is the visible top pane (its solo preview covers
        // the whole column) and LeftBottom is closed (preview = bottom half).
        // The smaller, more specific bottom region wins there; the top half is
        // still LeftTop. Use a RightBottom source so neither is the source slot.
        let overlap_source = DockSlot::RightBottom;
        let lt_rect = slot_preview_rect(&state, w, h, DockSlot::LeftTop).expect("lt rect");
        let lb_rect = slot_preview_rect(&state, w, h, DockSlot::LeftBottom).expect("lb rect");
        let top_point = (lt_rect.x + lt_rect.width * 0.5, lt_rect.y + 20.0);
        let bottom_point = (
            lb_rect.x + lb_rect.width * 0.5,
            lb_rect.y + lb_rect.height * 0.5,
        );
        assert_eq!(
            visibility_drop_target(&state, w, h, top_point.0, top_point.1, overlap_source)
                .map(|t| t.slot),
            Some(DockSlot::LeftTop)
        );
        assert_eq!(
            visibility_drop_target(&state, w, h, bottom_point.0, bottom_point.1, overlap_source)
                .map(|t| t.slot),
            Some(DockSlot::LeftBottom)
        );

        // Both bottom slots are closed, so both future previews cover the same
        // bottom row. The nearest canonical stripe button picks the left or
        // right half deterministically.
        let bottom_rect =
            slot_preview_rect(&state, w, h, DockSlot::BottomLeft).expect("bottom rect");
        let bottom_left_point = (
            bottom_rect.x + bottom_rect.width * 0.25,
            bottom_rect.y + bottom_rect.height * 0.5,
        );
        let bottom_right_point = (
            bottom_rect.x + bottom_rect.width * 0.75,
            bottom_rect.y + bottom_rect.height * 0.5,
        );
        assert_eq!(
            visibility_drop_target(
                &state,
                w,
                h,
                bottom_left_point.0,
                bottom_left_point.1,
                source
            )
            .map(|t| t.slot),
            Some(DockSlot::BottomLeft)
        );
        assert_eq!(
            visibility_drop_target(
                &state,
                w,
                h,
                bottom_right_point.0,
                bottom_right_point.1,
                source
            )
            .map(|t| t.slot),
            Some(DockSlot::BottomRight)
        );

        // The source slot's own region is still never a valid target.
        assert_eq!(
            visibility_drop_target(&state, w, h, top_point.0, top_point.1, DockSlot::LeftTop),
            None
        );

        // Points outside every slot preview and every 28×28 button still miss:
        // workspace center, the side stripes between buttons, the old band
        // midpoints, and just-outside-button points.
        for (px, py) in [
            (640.0, 390.0),
            (18.0, 390.0),
            (1262.0, 390.0),
            (lt.x - 1.0, lt.y + 14.0),
            (lt.x + 14.0, lt.y - 1.0),
            (rt.x + rt.size + 0.5, rt.y + 14.0),
            (rt.x + 14.0, rt.y + rt.size + 0.5),
            (f32::NAN, 10.0),
        ] {
            assert_eq!(
                visibility_drop_target(&state, w, h, px, py, source),
                None,
                "({px},{py}) must not be a drop target"
            );
        }
        // Slot identity decides validity, not which panel is there: pointing
        // at LeftTop's button with a RightBottom source is a valid LeftTop
        // move (the same button with a LeftTop source was a no-op above).
        assert_eq!(
            visibility_drop_target(&state, w, h, cx, cy, DockSlot::RightBottom),
            Some(lt),
            "pointing at LeftTop's button with a RightBottom source targets LeftTop"
        );
        let rt_center = rt.center();
        assert_eq!(
            visibility_drop_target(
                &state,
                w,
                h,
                rt_center.0,
                rt_center.1,
                DockSlot::RightBottom
            )
            .map(|t| t.slot),
            Some(DockSlot::RightTop)
        );
        // No measured body -> no targets at all.
        assert!(visibility_targets(&state, f32::NAN, h).is_empty());
        assert!(visibility_targets(&state, w, 0.0).is_empty());
        assert_eq!(
            visibility_drop_target(&state, 0.0, 0.0, 10.0, 10.0, source),
            None
        );
        assert_eq!(
            visibility_drop_target(&state, w, h, f32::NAN, 10.0, source),
            None
        );
    }

    #[test]
    fn drop_emits_host_panel_action_move_for_the_target_slot_only() {
        // Every slot maps to the exact Host `panel_action` move string that
        // `runtime_dispatch` -> `move_panel_to_slot` handles and persists.
        let expected = [
            (DockSlot::LeftTop, "move-left-top"),
            (DockSlot::LeftBottom, "move-left-bottom"),
            (DockSlot::BottomLeft, "move-bottom-left"),
            (DockSlot::RightTop, "move-right-top"),
            (DockSlot::RightBottom, "move-right-bottom"),
            (DockSlot::BottomRight, "move-bottom-right"),
        ];
        for (slot, action) in expected {
            assert_eq!(slot_host_action(slot), action);
            let call = panel_move_action_call(DockPanel::Sessions, slot);
            assert_eq!(
                strip_method(&call),
                (
                    "panel_action",
                    vec![
                        HostArg::Str("sessions".to_owned()),
                        HostArg::Str(action.to_owned())
                    ]
                )
            );
        }
        // Wire ids of every draggable panel stay the Host `PanelId::as_str()`
        // values (`panel_action` decodes arg 0 with `panel_id_from_str`).
        for (panel, id) in [
            (DockPanel::Sessions, "sessions"),
            (DockPanel::Sftp, "sftp"),
            (DockPanel::Transfers, "transfers"),
            (DockPanel::Tunnels, "tunnels"),
            (DockPanel::QuickCommands, "quick_commands"),
            (DockPanel::Plugins, "plugins"),
        ] {
            let (method, args) = strip_method(&panel_move_action_call(panel, DockSlot::BottomLeft));
            assert_eq!(method, "panel_action");
            assert_eq!(args[0], HostArg::Str(id.to_owned()));
            assert_eq!(args[1], HostArg::Str("move-bottom-left".to_owned()));
        }
        // `panel_action` move strings match the existing panel context-menu
        // rows (keyboard/menu equivalents remain the same Host intents).
        let state = default_state();
        let menu_actions: Vec<String> =
            super::super::menu::build_panel_context_menu(DockPanel::Sessions, &state)
                .into_iter()
                .filter_map(|item| match item.action {
                    Some(ShellAction::HostUiCall {
                        method: "panel_action",
                        args,
                    }) => match args.get(1) {
                        Some(HostArg::Str(action)) => Some(action.clone()),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
        for (_, action) in expected {
            assert!(
                menu_actions.iter().any(|menu| menu == action),
                "panel menu must keep the same Host move intent {action}; got {menu_actions:?}"
            );
        }
    }

    #[test]
    fn no_host_positional_drag_calls_or_slot_sized_indicator_remain() {
        // Regression guard for the user correction: the GPUI drag module must
        // not build any of the old Host positional drag/area calls. The names
        // are assembled from pieces so this test's own source does not match.
        let source = include_str!("panel_drag.rs");
        for name in [
            concat!("panel", "_drag_start"),
            concat!("panel", "_drag_move"),
            concat!("panel", "_drag_drop"),
            concat!("panel", "_drag_cancel"),
            concat!("panel", "_area_resized"),
            concat!("panel", "_width_preview"),
            concat!("panel", "_width_commit"),
            concat!("panel", "_split_preview"),
            concat!("panel", "_split_commit"),
            concat!("layout", ".drag_indicator"),
        ] {
            assert!(
                !source.contains(name),
                "obsolete positional drag protocol must stay out of panel_drag.rs: {name}"
            );
        }
    }

    #[test]
    fn body_relative_pointer_and_chip_are_clamped() {
        // Window pointer -> body-relative (body origin is menu-bar bottom).
        assert_eq!(panel_area_point(400.0, 160.0, (0.0, 30.0)), (400.0, 130.0));
        // Chip follows the pointer +14/+14, clamped inside the measured body.
        assert_eq!(
            drag_chip_position(100.0, 100.0, 1280.0, 746.0),
            (114.0, 114.0)
        );
        assert_eq!(
            drag_chip_position(1270.0, 100.0, 1280.0, 746.0),
            (1280.0 - DRAG_CHIP_WIDTH - 8.0, 114.0)
        );
        assert_eq!(
            drag_chip_position(100.0, 745.0, 1280.0, 746.0),
            (114.0, 746.0 - DRAG_CHIP_HEIGHT - 4.0)
        );
        assert_eq!(drag_chip_position(-50.0, -50.0, 200.0, 120.0), (0.0, 0.0));
    }

    #[test]
    fn escape_spelling_helper_accepts_both_platform_key_names() {
        // GPUI/Win32 reports `escape`; some synthetic/test paths use `esc`.
        let ev = |key: &str| gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: gpui::Modifiers::default(),
                key: key.to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        assert!(is_escape_key(&ev("escape")));
        assert!(is_escape_key(&ev("esc")));
        assert!(!is_escape_key(&ev("enter")));
    }

    #[test]
    fn slot_action_names_cover_every_slot_once() {
        // Every target slot has a Host move action; the six names are unique
        // and none is a bare side-only `move-left/right/bottom` legacy call.
        let slots = [
            DockSlot::LeftTop,
            DockSlot::LeftBottom,
            DockSlot::BottomLeft,
            DockSlot::RightTop,
            DockSlot::RightBottom,
            DockSlot::BottomRight,
        ];
        let mut actions: Vec<&'static str> =
            slots.iter().map(|slot| slot_host_action(*slot)).collect();
        actions.sort_unstable();
        actions.dedup();
        assert_eq!(actions.len(), 6);
        for action in actions {
            assert!(action.starts_with("move-"));
            assert_ne!(action, "move-left");
            assert_ne!(action, "move-right");
            assert_ne!(action, "move-bottom");
        }
    }

    fn assert_preview(
        rect: Option<SlotPreviewRect>,
        slot: DockSlot,
        expected: (f32, f32, f32, f32),
    ) {
        let rect = rect.unwrap_or_else(|| panic!("no preview rect for {slot:?}"));
        assert_eq!(rect.slot, slot);
        let (x, y, width, height) = expected;
        for (actual, want, name) in [
            (rect.x, x, "x"),
            (rect.y, y, "y"),
            (rect.width, width, "width"),
            (rect.height, height, "height"),
        ] {
            assert!(
                (actual - want).abs() < 0.01,
                "{slot:?} {name}: got {actual}, want {want} (rect {rect:?})"
            );
        }
    }

    #[test]
    fn slot_preview_uses_dock_widths_and_the_visible_sibling_share() {
        // Legacy default layout: Sessions is the only left pane; Tunnels and
        // Quick Commands are both visible on the right; no bottom row.
        let state = default_state();
        let (w, h) = (1280.0, 746.0);
        let left_w = state.left_dock_width.max(160.0);
        let right_w = state.right_dock_width.max(180.0);
        assert_eq!((left_w, right_w), (240.0, 260.0));
        let right_x = w - 36.0 - right_w;
        let split_gap = SPLIT_HANDLE_THICKNESS;
        let dock_gap = DOCK_HANDLE_THICKNESS;
        let column_avail = h - split_gap;
        // Left top is already solo -> full column height.
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::LeftTop),
            DockSlot::LeftTop,
            (36.0, 0.0, left_w, h),
        );
        // Left bottom is hidden: opening it pairs with LeftTop at 50 %, so the
        // preview is the bottom half (not a 28×28 button, not the whole column).
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::LeftBottom),
            DockSlot::LeftBottom,
            (
                36.0,
                column_avail * 0.5 + split_gap,
                left_w,
                column_avail * 0.5,
            ),
        );
        // Right has both panes already visible -> each gets its 50 % share.
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::RightTop),
            DockSlot::RightTop,
            (right_x, 0.0, right_w, column_avail * 0.5),
        );
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::RightBottom),
            DockSlot::RightBottom,
            (
                right_x,
                column_avail * 0.5 + split_gap,
                right_w,
                column_avail * 0.5,
            ),
        );
        // Bottom row is closed: opening either corner is solo -> whole center
        // span between the visible left/right columns (36 + 240 + 5 ..).
        let center_x = 36.0 + left_w + dock_gap;
        let center_w = w - 72.0 - (left_w + dock_gap) - (right_w + dock_gap);
        assert_eq!((center_x, center_w), (281.0, 698.0));
        let bottom_y = h - state.bottom_dock_height.max(120.0);
        assert_eq!(bottom_y, 526.0);
        for slot in [DockSlot::BottomLeft, DockSlot::BottomRight] {
            assert_preview(
                slot_preview_rect(&state, w, h, slot),
                slot,
                (center_x, bottom_y, center_w, 220.0),
            );
        }
        // Every value in between the 28×28 visibility button is inside the
        // preview: the preview is the slot region, not the button.
        let preview = slot_preview_rect(&state, w, h, DockSlot::BottomLeft).expect("rect");
        assert!(preview.contains(center_x + 300.0, bottom_y + 100.0));
        assert!(!preview.contains(center_x - 1.0, bottom_y + 100.0));
    }

    #[test]
    fn bottom_split_preview_splits_by_bottom_ratio_when_both_corners_are_visible() {
        let mut state = default_state();
        // SFTP + Transfers shown on the bottom row (legacy fixed-slot fallback
        // mirrors SFTP into left-bottom, but `left_panels()` filters it out).
        state.docks.sftp = true;
        state.docks.transfers = true;
        state.docks.quick_commands = false;
        let (w, h) = (1280.0, 746.0);
        let layout = state.layout();
        assert_eq!(layout.bottom_panels().len(), 2);
        let left_w = state.left_dock_width.max(160.0);
        let right_w = state.right_dock_width.max(180.0);
        let dock_gap = DOCK_HANDLE_THICKNESS;
        let split_gap = SPLIT_HANDLE_THICKNESS;
        let center_x = 36.0 + left_w + dock_gap;
        let center_w = w - 72.0 - (left_w + dock_gap) - (right_w + dock_gap);
        let avail = center_w - split_gap;
        let left_w = avail * 0.62;
        let right_w = avail - left_w;
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::BottomLeft),
            DockSlot::BottomLeft,
            (center_x, h - 220.0, left_w, 220.0),
        );
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::BottomRight),
            DockSlot::BottomRight,
            (center_x + left_w + split_gap, h - 220.0, right_w, 220.0),
        );
        // Right dock now shows only RightTop: opening RightBottom would split
        // the right column at the right ratio.
        let right_x = w - 36.0 - state.right_dock_width.max(180.0);
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::RightBottom),
            DockSlot::RightBottom,
            (
                right_x,
                (h - split_gap) * 0.5 + split_gap,
                260.0,
                (h - split_gap) * 0.5,
            ),
        );
    }

    #[test]
    fn slot_preview_follows_custom_split_ratios_and_returns_none_in_focus_mode() {
        use crate::view::PanelSlot;
        let mut state = default_state();
        state.panel_slots = vec![
            PanelSlot {
                panel: DockPanel::Sessions,
                slot: DockSlot::LeftTop,
                active: true,
            },
            PanelSlot {
                panel: DockPanel::Sftp,
                slot: DockSlot::LeftBottom,
                active: true,
            },
            PanelSlot {
                panel: DockPanel::Transfers,
                slot: DockSlot::BottomRight,
                active: false,
            },
            PanelSlot {
                panel: DockPanel::Tunnels,
                slot: DockSlot::RightTop,
                active: true,
            },
            PanelSlot {
                panel: DockPanel::QuickCommands,
                slot: DockSlot::RightBottom,
                active: true,
            },
        ];
        state.docks.sftp = true;
        state.left_split_ratio = 0.30;
        state.right_split_ratio = 0.70;
        state.bottom_split_ratio = 0.40;
        let (w, h) = (1280.0, 746.0);
        let layout = state.layout();
        assert_eq!(layout.left_panels().len(), 2);
        assert_eq!(layout.right_panels().len(), 2);
        assert!(layout.bottom_panels().is_empty());
        let split_gap = SPLIT_HANDLE_THICKNESS;
        let avail = h - split_gap;
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::LeftTop),
            DockSlot::LeftTop,
            (36.0, 0.0, 240.0, avail * 0.30),
        );
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::LeftBottom),
            DockSlot::LeftBottom,
            (36.0, avail * 0.30 + split_gap, 240.0, avail * 0.70),
        );
        let right_x = w - 36.0 - 260.0;
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::RightTop),
            DockSlot::RightTop,
            (right_x, 0.0, 260.0, avail * 0.70),
        );
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::RightBottom),
            DockSlot::RightBottom,
            (right_x, avail * 0.70 + split_gap, 260.0, avail * 0.30),
        );
        // Bottom row stays hidden here; opening BottomLeft would fill the
        // center span (281..979 in this layout).
        assert_preview(
            slot_preview_rect(&state, w, h, DockSlot::BottomLeft),
            DockSlot::BottomLeft,
            (281.0, 526.0, 698.0, 220.0),
        );
        // Unusable measurements or focus mode (no stripes / handles) -> None.
        assert!(slot_preview_rect(&state, 0.0, h, DockSlot::LeftTop).is_none());
        assert!(slot_preview_rect(&state, w, f32::NAN, DockSlot::LeftTop).is_none());
        state.focus_mode = true;
        for slot in [
            DockSlot::LeftTop,
            DockSlot::LeftBottom,
            DockSlot::RightTop,
            DockSlot::RightBottom,
            DockSlot::BottomLeft,
            DockSlot::BottomRight,
        ] {
            assert!(slot_preview_rect(&state, w, h, slot).is_none());
        }
    }
}

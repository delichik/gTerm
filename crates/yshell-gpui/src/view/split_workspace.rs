//! Real workspace split panes for the GPUI shell: Host-projected split state,
//! pure geometry/ratio helpers and the shared limits.
//!
//! Everything here is derived from the Host projection
//! (`ShellProjection.workspace_split`):
//!
//! * leaves carry normalized (`0..=1`) rectangles inside the split workspace,
//!   their own tab strip rows (`tabs`, `active` relative to that leaf), and the
//!   focused flag;
//! * splitters carry the opaque `split_id`, a normalized parent rectangle and
//!   `ratio`; dragging a handle converts the pointer position into a new ratio
//!   and commits it to the Host through `set_split_ratio([split_id, ratio])`.
//!
//! The view never fabricates split state: with no active Host split (or fewer
//! than two laid-out leaves) [`SplitWorkspaceState::is_split`] is false and the
//! normal single-pane workspace is rendered. Terminal bitmaps for the focused
//! leaf come from the primary Host snapshot; every non-focused leaf shows the
//! Host's secondary-pane snapshot (the same `window_secondary_terminal_*`
//! approximation the Slint UI uses when more than two leaves exist).

use yshell_gpui_wire::projection::SftpPaneProjection;
use yshell_gpui_wire::{ShellProjection, WorkspacePaneLeaf, WorkspaceSplitter};

/// Host `SplitNode::set_split_ratio` clamps every ratio into `0.2..=0.8`.
pub const SPLIT_RATIO_MIN: f32 = 0.2;
/// See [`SPLIT_RATIO_MIN`].
pub const SPLIT_RATIO_MAX: f32 = 0.8;
/// `ratio * 1000` as carried by [`crate::view::ShellAction::SetSplitRatio`]:
/// `i32` keeps `ShellAction` `Eq` and avoids a float in action equality.
pub const SPLIT_RATIO_PERMILLE_MIN: i32 = 200;
/// See [`SPLIT_RATIO_PERMILLE_MIN`].
pub const SPLIT_RATIO_PERMILLE_MAX: i32 = 800;
/// Host `WorkspaceSplit::MAX_LEAVES` (10).
pub const SPLIT_MAX_LEAVES: usize = 10;
/// Dynamic label for a tab context-menu "Move to Pane" row.
///
/// `ordinal` is the target leaf's Host layout ordinal (pane 0 is the first
/// leaf), `title` the target pane's active tab title from the Host projection.
/// The label always carries the real pane number (`ordinal + 1`) and appends
/// the title when one is reported, so every row names the pane it moves the
/// tab into instead of a static list. Localized with the active i18n catalog.
#[must_use]
pub fn move_to_pane_label(ordinal: usize, title: &str) -> String {
    let number = (ordinal.min(SPLIT_MAX_LEAVES.saturating_sub(1)) + 1).to_string();
    let title = title.trim();
    // Host default title for a fresh tab: localize it so the menu entry reads
    // `Move to Pane 2 — 新标签` in zh-CN (custom names stay verbatim).
    let title = if title == "New Tab" {
        crate::view::i18n::t("New Tab")
    } else {
        title
    };
    if title.is_empty() {
        crate::view::i18n::t("Move to Pane {0}").replace("{0}", &number)
    } else {
        crate::view::i18n::t("Move to Pane {0} — {1}")
            .replace("{0}", &number)
            .replace("{1}", title)
    }
}
/// Tab bar height inside one split leaf (same as the single-pane tab strip).
pub const SPLIT_TABBAR_H: f32 = 34.0;
/// Focus ring / leaf outline thickness; the content rectangle is inset by it.
pub const SPLIT_LEAF_BORDER: f32 = 2.0;
/// Minimum pointer target (logical px) for a split handle, along its axis.
pub const SPLIT_HANDLE_MIN_HIT: f32 = 6.0;

/// One split leaf, mirrored from a Host `WorkspacePaneLeaf` plus its tab rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SplitLeaf {
    pub pane_id: i32,
    /// Normalized geometry inside the split workspace (`0..=1`; Host values).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The Host reports no active tab for this pane.
    pub empty: bool,
    /// This leaf is the Host's focused pane.
    pub focused: bool,
    /// Active tab id of this leaf (empty when the leaf is empty).
    pub tab_id: String,
    /// Display title of the active tab (Host `title_text`).
    pub title_text: String,
    /// `new` / `terminal` / `sftp` (Host `mode_text`).
    pub mode_text: String,
    pub sync_member: bool,
    pub sync_eligible: bool,
    /// Per-leaf scrollbar geometry from the Host projection (`scroll_offset`,
    /// `scrollback_lines`, `viewport_rows`); all zero for non-terminal leaves
    /// or when the Host has no session for the leaf.
    pub scroll_offset: u64,
    pub scrollback_lines: i32,
    pub viewport_rows: i32,
    /// Per-leaf SFTP tool state mirrored from the Host
    /// (`WorkspacePaneLeaf.sftp`); default for non-SFTP leaves and older
    /// payloads. The split SFTP leaf renders this leaf's own real projection.
    pub sftp: SftpPaneProjection,
    /// Per-leaf tab strip rows (`tabs`; `active` is relative to this leaf).
    pub tabs: Vec<SplitTab>,
}

impl SplitLeaf {
    /// Normalized geometry clamped into the unit square so a malformed Host
    /// rectangle cannot paint outside the workspace. Host layout is already
    /// normalized and disjoint; this is defensive only.
    pub fn normalized_rect(&self) -> SplitRect {
        let x = clamp_unit(self.x);
        let y = clamp_unit(self.y);
        let w = clamp_unit(self.w).min(1.0 - x).max(0.0);
        let h = clamp_unit(self.h).min(1.0 - y).max(0.0);
        SplitRect { x, y, w, h }
    }

    pub fn is_terminal(&self) -> bool {
        self.mode_text == "terminal"
    }

    pub fn is_new_tab(&self) -> bool {
        self.mode_text == "new"
    }

    pub fn is_sftp(&self) -> bool {
        self.mode_text == "sftp"
    }

    /// The tab strip rows to paint for this leaf: Host `tabs` when present,
    /// otherwise a single row built from the leaf's own Host fields (older
    /// projections that omit `tabs` still name the active tab and title).
    /// Returns nothing for an empty leaf.
    pub fn tab_rows(&self) -> Vec<SplitTab> {
        if !self.tabs.is_empty() {
            return self.tabs.clone();
        }
        if self.tab_id.is_empty() {
            return Vec::new();
        }
        vec![SplitTab {
            id: self.tab_id.clone(),
            title: self.title_text.clone(),
            mode_text: self.mode_text.clone(),
            connected: false,
            connection_badge: String::new(),
            local_shell_fallback: false,
            active: true,
            sync_role_text: String::new(),
            icon_name: String::new(),
            ai_origin: false,
            unread: 0,
        }]
    }

    /// Whether this leaf's tab strip contains `tab_id`.
    pub fn contains_tab(&self, tab_id: &str) -> bool {
        if self.tab_id == tab_id {
            return true;
        }
        self.tabs.iter().any(|tab| tab.id == tab_id)
    }
}

/// One row of a split leaf's own tab strip.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SplitTab {
    pub id: String,
    pub title: String,
    /// `new` / `terminal` / `sftp`.
    pub mode_text: String,
    pub connected: bool,
    /// Host `TabData.connection_badge`: `connected` / `disconnected` /
    /// `failed` / empty (same value the main tab strip renders).
    pub connection_badge: String,
    /// Host `TabData.local_shell_fallback`: a local shell replaced a remote
    /// terminal after disconnect/failure (same marker as the main strip).
    pub local_shell_fallback: bool,
    /// Active relative to the owning leaf (Host `TabData.active`).
    pub active: bool,
    /// N9 sync membership badge text (`"sync"` or empty).
    pub sync_role_text: String,
    /// Host-projected icon asset name (`TabData.icon_name`); empty falls back
    /// to `terminal` in the leaf tab strip.
    pub icon_name: String,
    pub ai_origin: bool,
    pub unread: u32,
}

impl SplitTab {
    pub fn is_new_tab(&self) -> bool {
        self.mode_text == "new"
    }

    /// Whether this leaf tab reads as a local shell, matching the main tab
    /// strip rule: a disconnect fallback always does, and a `new` tab does
    /// whenever the Quick Connect layer is not covering the active tab.
    pub fn shows_local_shell(&self, overlay_visible: bool) -> bool {
        self.local_shell_fallback || (self.is_new_tab() && !(self.active && overlay_visible))
    }

    /// Whether this leaf tab carries the disconnected badge.
    pub fn shows_disconnected(&self) -> bool {
        self.connection_badge == "disconnected"
    }

    /// Display label: the Host title, falling back to the Host tab id.
    pub fn label(&self) -> &str {
        if self.title.is_empty() {
            &self.id
        } else {
            &self.title
        }
    }

    /// Localized display label: the Host default `New Tab` title follows the
    /// active language for a `new` tab; custom titles / id fallback are kept.
    #[must_use]
    pub fn display_label(&self) -> String {
        crate::view::i18n::tab_display_label(&self.title, &self.id, self.is_new_tab())
    }
}

/// One draggable split handle, mirrored from Host `WorkspaceSplitterProjection`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SplitHandle {
    pub split_id: i32,
    /// `true` = vertical bar (left/right split); `false` = horizontal bar.
    pub vertical: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub parent_x: f32,
    pub parent_y: f32,
    pub parent_w: f32,
    pub parent_h: f32,
    pub ratio: f32,
}

impl SplitHandle {
    /// Normalized rectangle of the handle inside the split workspace.
    pub fn normalized_rect(&self) -> SplitRect {
        SplitRect {
            x: self.x,
            y: self.y,
            w: self.w.max(0.0),
            h: self.h.max(0.0),
        }
    }
}

/// Normalized (0..=1) rectangle inside the split workspace.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplitRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Logical-pixel rectangle in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplitArea {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// State of an in-flight splitter drag. Owned by the view; created on mouse
/// down on a handle and consumed by capture-phase mouse move / up listeners.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitDragState {
    pub split_id: i32,
    pub vertical: bool,
    pub parent_x: f32,
    pub parent_y: f32,
    pub parent_w: f32,
    pub parent_h: f32,
    /// Last ratio permille sent to the Host; avoids flooding identical calls.
    pub last_permille: Option<i32>,
}

impl SplitDragState {
    pub fn from_handle(handle: &SplitHandle) -> Self {
        Self {
            split_id: handle.split_id,
            vertical: handle.vertical,
            parent_x: handle.parent_x,
            parent_y: handle.parent_y,
            parent_w: handle.parent_w,
            parent_h: handle.parent_h,
            last_permille: None,
        }
    }

    /// Ratio permille for a pointer position (window logical pixels) inside the
    /// split workspace `area`, clamped to the Host's `0.2..=0.8` range.
    pub fn permille_at(&self, pointer_x: f32, pointer_y: f32, area: SplitArea) -> Option<i32> {
        ratio_from_pointer(
            self.vertical,
            self.parent_x,
            self.parent_y,
            self.parent_w,
            self.parent_h,
            pointer_x,
            pointer_y,
            area,
        )
        .map(ratio_to_permille)
    }
}

/// A "Move to Pane N" target for the tab context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveToPaneTarget {
    /// Leaf ordinal (0-based) → static label index and pane display number.
    pub ordinal: usize,
    /// Host pane id passed to `move_tab_to_pane([tab_id, pane_id])`.
    pub pane_id: i32,
}

/// Host-projected split workspace state (mapped from
/// `ShellProjection.workspace_split`; never locally invented).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SplitWorkspaceState {
    pub active: bool,
    /// Root split orientation text (`horizontal` = left/right, `vertical` =
    /// up/down), for hints only; rendering uses leaf/splitter rectangles.
    pub orientation_text: String,
    /// Root split ratio (compatibility field from the Host projection).
    pub ratio: f32,
    pub focused_pane: i32,
    pub pane_count: i32,
    pub can_split: bool,
    pub can_close_pane: bool,
    pub leaves: Vec<SplitLeaf>,
    pub splitters: Vec<SplitHandle>,
}

impl SplitWorkspaceState {
    /// Map the Host `workspace_split` projection into view state.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        let split = &projection.workspace_split;
        let leaves = split.leaves.iter().map(map_leaf).collect::<Vec<_>>();
        let splitters = split.splitters.iter().map(map_handle).collect::<Vec<_>>();
        Self {
            active: split.active,
            orientation_text: split.orientation_text.clone(),
            ratio: split.ratio,
            focused_pane: split.focused_pane,
            pane_count: split.pane_count,
            can_split: split.can_split,
            can_close_pane: split.can_close_pane,
            leaves,
            splitters,
        }
    }

    /// A real multi-pane layout is shown only when the Host reports an active
    /// split **and** sent at least two laid-out leaves. Partial/legacy payloads
    /// fall back to the normal single-pane workspace.
    pub fn is_split(&self) -> bool {
        self.active && self.leaves.len() > 1
    }

    /// The focused leaf: the Host's `focused` flag first, then the leaf whose
    /// `pane_id` matches `focused_pane`.
    pub fn focused_leaf(&self) -> Option<&SplitLeaf> {
        self.leaves.iter().find(|leaf| leaf.focused).or_else(|| {
            self.leaves
                .iter()
                .find(|leaf| leaf.pane_id == self.focused_pane)
        })
    }

    /// The first non-focused leaf: the Host renders this pane's session into
    /// the secondary terminal snapshot (`window_secondary_terminal_*`). Like
    /// the Slint split view, every non-focused leaf displays this snapshot when
    /// more than two leaves exist.
    pub fn secondary_leaf(&self) -> Option<&SplitLeaf> {
        self.leaves
            .iter()
            .find(|leaf| !leaf.focused && leaf.pane_id != self.focused_pane)
            .or_else(|| self.leaves.iter().find(|leaf| !leaf.focused))
    }

    pub fn leaf(&self, pane_id: i32) -> Option<&SplitLeaf> {
        self.leaves.iter().find(|leaf| leaf.pane_id == pane_id)
    }

    pub fn leaf_ordinal(&self, pane_id: i32) -> Option<usize> {
        self.leaves.iter().position(|leaf| leaf.pane_id == pane_id)
    }

    /// The leaf that currently owns `tab_id` (by its active tab or its tab
    /// strip rows).
    pub fn leaf_containing_tab(&self, tab_id: &str) -> Option<&SplitLeaf> {
        if tab_id.is_empty() {
            return None;
        }
        self.leaves
            .iter()
            .find(|leaf| leaf.tab_id == tab_id)
            .or_else(|| self.leaves.iter().find(|leaf| leaf.contains_tab(tab_id)))
    }

    /// The pane a "Close Current Pane" action for the tab context menu should
    /// close: the pane that owns the right-clicked tab, else the focused pane.
    pub fn close_pane_for_tab(&self, tab_id: &str) -> Option<i32> {
        self.leaf_containing_tab(tab_id)
            .map(|leaf| leaf.pane_id)
            .or_else(|| self.focused_leaf().map(|leaf| leaf.pane_id))
            .or_else(|| self.leaf(self.focused_pane).map(|leaf| leaf.pane_id))
    }

    /// Focused pane id, when a leaf exists for it.
    pub fn focused_pane_id(&self) -> Option<i32> {
        self.focused_leaf().map(|leaf| leaf.pane_id)
    }

    /// "Move to Pane N" targets for `tab_id`: every leaf that does not already
    /// own the tab. Empty when not split (a single pane has nowhere to move to).
    pub fn move_to_pane_targets(&self, tab_id: &str) -> Vec<MoveToPaneTarget> {
        if !self.is_split() || tab_id.is_empty() {
            return Vec::new();
        }
        self.leaves
            .iter()
            .enumerate()
            .filter(|(_, leaf)| !leaf.contains_tab(tab_id))
            .take(SPLIT_MAX_LEAVES)
            .map(|(ordinal, leaf)| MoveToPaneTarget {
                ordinal,
                pane_id: leaf.pane_id,
            })
            .collect()
    }

    /// Whether the tab context menu should offer a "Close Current Pane" row:
    /// Host `tab_menu_close_pane_enabled` / `can_close_pane` and at least two
    /// laid-out leaves.
    pub fn can_close_pane_for_menu(&self, host_flag: bool) -> bool {
        host_flag && self.is_split() && self.can_close_pane
    }

    /// Whether the View/tab-context "Split Right / Split Down" rows are
    /// enabled: the Host `tab_menu_split_enabled` gate is authoritative.
    ///
    /// The Host computes it as `!active_tab.is_empty() && (!workspace_split.active
    /// || workspace_split.can_split)`. With no active split the default Host
    /// projection reports `can_split = false`, so an unsplit layout must NOT be
    /// gated on `self.can_split`; when a split *is* rendered, require the
    /// Host's `can_split` and stay below the Host leaf limit.
    pub fn can_split_for_menu(&self, host_flag: bool) -> bool {
        if !host_flag {
            return false;
        }
        if self.is_split() {
            self.can_split && self.leaves.len() < SPLIT_MAX_LEAVES
        } else {
            true
        }
    }
}

fn map_leaf(leaf: &WorkspacePaneLeaf) -> SplitLeaf {
    SplitLeaf {
        pane_id: leaf.pane_id,
        x: leaf.x,
        y: leaf.y,
        w: leaf.w,
        h: leaf.h,
        empty: leaf.empty,
        focused: leaf.focused,
        tab_id: leaf.tab_id.clone(),
        title_text: leaf.title_text.clone(),
        mode_text: leaf.mode_text.clone(),
        sync_member: leaf.sync_member,
        sync_eligible: leaf.sync_eligible,
        scroll_offset: leaf.scroll_offset,
        scrollback_lines: leaf.scrollback_lines,
        viewport_rows: leaf.viewport_rows,
        sftp: leaf.sftp.clone(),
        tabs: leaf
            .tabs
            .iter()
            .map(|tab| SplitTab {
                id: tab.id.clone(),
                title: tab.title.clone(),
                mode_text: tab.mode_text.clone(),
                connected: tab.connected,
                connection_badge: tab.connection_badge.clone(),
                local_shell_fallback: tab.local_shell_fallback,
                active: tab.active,
                sync_role_text: tab.sync_role_text.clone(),
                icon_name: tab.icon_name.clone(),
                ai_origin: tab.ai_origin,
                unread: tab.unread,
            })
            .collect(),
    }
}

fn map_handle(handle: &WorkspaceSplitter) -> SplitHandle {
    SplitHandle {
        split_id: handle.split_id,
        vertical: handle.vertical,
        x: handle.x,
        y: handle.y,
        w: handle.w,
        h: handle.h,
        parent_x: handle.parent_x,
        parent_y: handle.parent_y,
        parent_w: handle.parent_w,
        parent_h: handle.parent_h,
        ratio: handle.ratio,
    }
}

/// Clamp a ratio to the Host's accepted `0.2..=0.8`; non-finite values fall
/// back to an even split.
pub fn clamp_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
    } else {
        0.5
    }
}

/// Quantize a ratio into the `i32` permille sent to the Host.
pub fn ratio_to_permille(ratio: f32) -> i32 {
    let clamped = clamp_split_ratio(ratio);
    (clamped * 1000.0).round() as i32
}

/// Convert a Host-bound permille back to a ratio (clamped to the Host range).
pub fn permille_to_ratio(permille: i32) -> f32 {
    clamp_split_ratio(permille as f32 / 1000.0)
}

/// Convert a pointer position (window logical pixels) inside the split
/// workspace `area` into a normalized split ratio.
///
/// Mirrors the Slint splitter drag formula:
/// `((pointer - workspace_origin) / workspace_size - parent_origin) / parent_size`
/// along the handle's axis (`x` for a vertical bar, `y` for a horizontal bar).
/// Returns `None` when the area or parent extent is degenerate (nothing to
/// drag against). The result is clamped to the Host's `0.2..=0.8`.
pub fn ratio_from_pointer(
    vertical: bool,
    parent_x: f32,
    parent_y: f32,
    parent_w: f32,
    parent_h: f32,
    pointer_x: f32,
    pointer_y: f32,
    area: SplitArea,
) -> Option<f32> {
    if !(area.w > 0.0) || !(area.h > 0.0) {
        return None;
    }
    let (pointer, origin, size, parent_origin, parent_size) = if vertical {
        (pointer_x, area.x, area.w, parent_x, parent_w)
    } else {
        (pointer_y, area.y, area.h, parent_y, parent_h)
    };
    if !pointer.is_finite() || !origin.is_finite() || !size.is_finite() {
        return None;
    }
    if !parent_size.is_finite() || parent_size <= 0.000_001 {
        return None;
    }
    let normalized = (pointer - origin) / size;
    let ratio = (normalized - parent_origin) / parent_size;
    if !ratio.is_finite() {
        return None;
    }
    Some(clamp_split_ratio(ratio))
}

/// Outer normalized rectangle of `leaf` inside the split workspace.
pub fn leaf_rect(leaf: &SplitLeaf) -> SplitRect {
    leaf.normalized_rect()
}

/// Outer logical-pixel rectangle of `leaf` inside the split workspace `area`.
pub fn leaf_rect_px(leaf: &SplitLeaf, area: SplitArea) -> SplitArea {
    let rect = leaf_rect(leaf);
    SplitArea {
        x: area.x + rect.x * area.w,
        y: area.y + rect.y * area.h,
        w: rect.w * area.w,
        h: rect.h * area.h,
    }
}

/// Logical-pixel terminal content rectangle of `leaf`: below its own tab strip
/// and inside the leaf outline. The primary/secondary terminal viewport sync
/// and pointer→grid mapping use this rectangle for the focused/secondary leaf.
pub fn leaf_content_area(leaf: &SplitLeaf, area: SplitArea, tabbar_h: f32) -> SplitArea {
    let outer = leaf_rect_px(leaf, area);
    let inset = SPLIT_LEAF_BORDER;
    SplitArea {
        x: outer.x + inset,
        y: outer.y + inset + tabbar_h,
        w: (outer.w - inset * 2.0).max(1.0),
        h: (outer.h - inset * 2.0 - tabbar_h).max(1.0),
    }
}

/// [`leaf_content_area`] minus an additional per-leaf banner strip painted
/// between the tab strip and the terminal (Stage F per-leaf Sync Input banner,
/// see [`crate::view::sync_input::leaf_banner_height`]). `banner_h <= 0`
/// yields exactly [`leaf_content_area`]; the result keeps a positive height.
pub fn leaf_content_area_with_banner(
    leaf: &SplitLeaf,
    area: SplitArea,
    tabbar_h: f32,
    banner_h: f32,
) -> SplitArea {
    let base = leaf_content_area(leaf, area, tabbar_h);
    let banner_h = if banner_h.is_finite() {
        banner_h.max(0.0)
    } else {
        0.0
    };
    SplitArea {
        x: base.x,
        y: base.y + banner_h,
        w: base.w,
        h: (base.h - banner_h).max(1.0),
    }
}

/// Normalized-pixel size of one split handle's pointer target: the handle rect,
/// widened to [`SPLIT_HANDLE_MIN_HIT`] on its drag axis.
pub fn handle_hit_rect_px(handle: &SplitHandle, area: SplitArea) -> SplitArea {
    let rect = handle.normalized_rect();
    let mut x = area.x + rect.x * area.w;
    let mut y = area.y + rect.y * area.h;
    let mut w = rect.w * area.w;
    let mut h = rect.h * area.h;
    if handle.vertical {
        let target_w = w.max(SPLIT_HANDLE_MIN_HIT);
        x -= (target_w - w) / 2.0;
        w = target_w;
        h = h.max(SPLIT_HANDLE_MIN_HIT);
    } else {
        let target_h = h.max(SPLIT_HANDLE_MIN_HIT);
        y -= (target_h - h) / 2.0;
        h = target_h;
        w = w.max(SPLIT_HANDLE_MIN_HIT);
    }
    SplitArea { x, y, w, h }
}

/// Overlay scrollbar geometry for one split leaf's terminal content, in
/// coordinates relative to that content rectangle (the same convention as the
/// single-pane scrollbar, which is relative to the workspace).
///
/// `content` is [`leaf_content_area`] in window logical pixels; the leaf's
/// Host-projected scroll state (`viewport_rows`, `scrollback_lines`,
/// `scroll_offset`) feeds [`crate::terminal_scrollbar::scrollbar_geometry`].
/// Non-terminal leaves (New Tab / SFTP / empty) and leaves without scrollback
/// return `None` and draw no scrollbar.
#[must_use]
pub fn leaf_scrollbar_geometry(
    leaf: &SplitLeaf,
    content: SplitArea,
) -> Option<crate::terminal_scrollbar::ScrollbarGeometry> {
    if !leaf.is_terminal() || leaf.empty {
        return None;
    }
    crate::terminal_scrollbar::scrollbar_geometry(
        (content.w, content.h),
        leaf.viewport_rows,
        leaf.scrollback_lines,
        leaf.scroll_offset,
    )
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use yshell_gpui_wire::ShellProjection;

    fn two_pane_projection(active: bool, leaves: serde_json::Value) -> ShellProjection {
        ShellProjection::from_value(json!({
            "active_tab_id": "t-a",
            "tabs": [
                {"id": "t-a", "title": "A", "mode_text": "terminal", "connected": true, "active": true},
                {"id": "t-b", "title": "B", "mode_text": "terminal", "connected": true, "active": false},
                {"id": "t-c", "title": "C", "mode_text": "terminal", "connected": false, "active": false}
            ],
            "workspace_split": {
                "active": active,
                "orientation_text": "horizontal",
                "ratio": 0.45,
                "focused_pane": 0,
                "pane_count": 2,
                "can_split": true,
                "can_close_pane": true,
                "leaves": leaves,
                "splitters": [
                    {"split_id": 3, "vertical": true, "x": 0.45, "y": 0.0, "w": 0.006, "h": 1.0,
                     "parent_x": 0.0, "parent_y": 0.0, "parent_w": 1.0, "parent_h": 1.0,
                     "ratio": 0.45}
                ]
            }
        }))
        .expect("split projection decodes")
    }

    fn two_leaves() -> serde_json::Value {
        json!([
            {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.45, "h": 1.0, "focused": true,
             "tab_id": "t-a", "title_text": "A", "mode_text": "terminal",
             "tabs": [
                 {"id": "t-a", "title": "A", "mode_text": "terminal", "connected": true, "connection_badge": "connected", "icon_name": "session-server", "active": true, "sync_role_text": "sync"},
                 {"id": "t-c", "title": "C", "mode_text": "terminal", "connected": false, "connection_badge": "disconnected", "local_shell_fallback": true, "active": false}
             ]},
            {"pane_id": 1, "x": 0.45, "y": 0.0, "w": 0.55, "h": 1.0, "focused": false,
             "tab_id": "t-b", "title_text": "B", "mode_text": "terminal",
             "tabs": [{"id": "t-b", "title": "B", "mode_text": "terminal", "connected": true, "active": true}]}
        ])
    }

    #[test]
    fn empty_projection_is_not_split_and_has_no_targets() {
        let state = SplitWorkspaceState::default();
        assert!(!state.is_split());
        assert!(state.focused_leaf().is_none());
        assert!(state.secondary_leaf().is_none());
        assert!(state.move_to_pane_targets("t-a").is_empty());
        assert_eq!(state.close_pane_for_tab("t-a"), None);
        // No rendered split: the Host `tab_menu_split_enabled` flag is the only
        // split gate (the default projection reports `can_split=false`); Close
        // Current Pane is never offered without a real split.
        assert!(state.can_split_for_menu(true));
        assert!(!state.can_split_for_menu(false));
        assert!(!state.can_close_pane_for_menu(true));

        let empty = ShellProjection::from_value(json!({})).unwrap();
        let mapped = SplitWorkspaceState::from_projection(&empty);
        assert_eq!(mapped, SplitWorkspaceState::default());
        assert!(!mapped.is_split());
    }

    #[test]
    fn maps_host_leaves_tabs_splitters_focus_and_move_targets() {
        let projection = two_pane_projection(true, two_leaves());
        let state = SplitWorkspaceState::from_projection(&projection);
        assert!(state.is_split());
        assert_eq!(state.pane_count, 2);
        assert_eq!(state.focused_pane, 0);
        assert_eq!(state.orientation_text, "horizontal");
        assert_eq!(state.ratio, 0.45);
        assert!(state.can_split && state.can_close_pane);

        let focused = state.focused_leaf().expect("focused leaf");
        assert_eq!(focused.pane_id, 0);
        assert!(focused.is_terminal() && !focused.is_new_tab() && !focused.is_sftp());
        assert_eq!(focused.tab_rows().len(), 2);
        assert_eq!(focused.tab_rows()[0].id, "t-a");
        assert!(focused.tab_rows()[0].active);
        assert_eq!(focused.tab_rows()[0].sync_role_text, "sync");
        assert_eq!(focused.tab_rows()[0].connection_badge, "connected");
        assert!(!focused.tab_rows()[0].local_shell_fallback);
        assert_eq!(focused.tab_rows()[0].icon_name, "session-server");
        assert!(!focused.tab_rows()[1].active);
        assert!(!focused.tab_rows()[1].connected);
        assert_eq!(focused.tab_rows()[1].connection_badge, "disconnected");
        assert!(focused.tab_rows()[1].local_shell_fallback);
        assert!(focused.tab_rows()[1].shows_disconnected());
        assert!(focused.tab_rows()[1].shows_local_shell(true));
        let mut new_tab = SplitTab {
            id: "t-new".into(),
            mode_text: "new".into(),
            active: true,
            ..SplitTab::default()
        };
        // The active new tab under the visible layer still reads as plus/new;
        // hidden overlay (or a background/new fallback) reads as local shell.
        assert!(!new_tab.shows_local_shell(true));
        assert!(new_tab.shows_local_shell(false));
        new_tab.active = false;
        assert!(new_tab.shows_local_shell(true));
        new_tab.local_shell_fallback = true;
        new_tab.active = true;
        assert!(new_tab.shows_local_shell(true));
        assert!(focused.tab_rows()[0].label() == "A");

        let secondary = state.secondary_leaf().expect("secondary leaf");
        assert_eq!(secondary.pane_id, 1);
        assert!(!secondary.focused);
        assert_eq!(secondary.tab_rows()[0].id, "t-b");

        assert_eq!(state.splitters.len(), 1);
        let handle = &state.splitters[0];
        assert_eq!(handle.split_id, 3);
        assert!(handle.vertical);
        assert_eq!(handle.parent_w, 1.0);
        assert_eq!(handle.ratio, 0.45);

        // Tab ownership / close target.
        assert_eq!(state.leaf_containing_tab("t-c").map(|l| l.pane_id), Some(0));
        assert_eq!(state.leaf_containing_tab("t-b").map(|l| l.pane_id), Some(1));
        assert_eq!(state.leaf_containing_tab("missing"), None);
        assert_eq!(state.close_pane_for_tab("t-b"), Some(1));
        assert_eq!(state.close_pane_for_tab("t-c"), Some(0));
        assert_eq!(state.close_pane_for_tab("missing"), Some(0));
        assert_eq!(state.focused_pane_id(), Some(0));
        assert_eq!(state.leaf_ordinal(1), Some(1));

        // Move targets: every leaf that does not own the tab. t-c lives in
        // pane 0, so it can only move to pane 1; t-b lives in pane 1.
        assert_eq!(
            state.move_to_pane_targets("t-c"),
            vec![MoveToPaneTarget {
                ordinal: 1,
                pane_id: 1
            }]
        );
        assert_eq!(
            state.move_to_pane_targets("t-b"),
            vec![MoveToPaneTarget {
                ordinal: 0,
                pane_id: 0
            }]
        );
        // An unknown/foreign tab may move to either pane.
        assert_eq!(
            state.move_to_pane_targets("t-foreign"),
            vec![
                MoveToPaneTarget {
                    ordinal: 0,
                    pane_id: 0
                },
                MoveToPaneTarget {
                    ordinal: 1,
                    pane_id: 1
                }
            ]
        );
        assert!(state.move_to_pane_targets("").is_empty());

        // Host gates.
        assert!(state.can_split_for_menu(true));
        assert!(!state.can_split_for_menu(false));
        assert!(state.can_close_pane_for_menu(true));
        assert!(!state.can_close_pane_for_menu(false));
    }

    #[test]
    fn legacy_leaves_without_tabs_fall_back_to_their_host_active_tab() {
        let projection = ShellProjection::from_value(json!({
            "workspace_split": {
                "active": true, "pane_count": 2, "focused_pane": 1, "can_split": true,
                "can_close_pane": true,
                "leaves": [
                    {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0, "focused": false,
                     "tab_id": "t-a", "title_text": "Alpha", "mode_text": "terminal"},
                    {"pane_id": 1, "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0, "focused": true,
                     "tab_id": "t-new", "title_text": "New Tab", "mode_text": "new"}
                ]
            }
        }))
        .unwrap();
        let state = SplitWorkspaceState::from_projection(&projection);
        assert!(state.is_split());
        // No `focused` flag in this payload? It has one; also test fallback by
        // flipping flags below.
        let focused = state.focused_leaf().unwrap();
        assert_eq!(focused.pane_id, 1);
        assert!(focused.is_new_tab());
        let rows = focused.tab_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "t-new");
        assert_eq!(rows[0].label(), "New Tab");
        assert!(rows[0].active);
        let other = state.secondary_leaf().unwrap();
        assert_eq!(other.pane_id, 0);
        assert_eq!(other.tab_rows()[0].label(), "Alpha");
        assert!(state.splitters.is_empty());

        // `focused_pane` fallback when no leaf carries `focused: true`.
        let mut fallback = projection.clone();
        for leaf in &mut fallback.workspace_split.leaves {
            leaf.focused = false;
        }
        let state = SplitWorkspaceState::from_projection(&fallback);
        assert_eq!(state.focused_leaf().map(|l| l.pane_id), Some(1));
        assert_eq!(state.secondary_leaf().map(|l| l.pane_id), Some(0));
    }

    #[test]
    fn active_split_with_fewer_than_two_leaves_is_not_rendered_as_split() {
        let one = ShellProjection::from_value(json!({
            "workspace_split": {
                "active": true, "pane_count": 2, "focused_pane": 0,
                "leaves": [{"pane_id": 0, "tab_id": "t-a", "mode_text": "terminal"}]
            }
        }))
        .unwrap();
        let state = SplitWorkspaceState::from_projection(&one);
        assert!(!state.is_split());
        assert!(state.move_to_pane_targets("t-a").is_empty());
        assert!(state.can_split_for_menu(true));
        assert!(!state.can_split_for_menu(false));
        assert!(!state.can_close_pane_for_menu(true));

        let inactive = two_pane_projection(false, two_leaves());
        let state = SplitWorkspaceState::from_projection(&inactive);
        assert!(!state.is_split());
        assert_eq!(state.leaves.len(), 2);
        assert!(state.move_to_pane_targets("t-a").is_empty());
        // `active=false`: the layout is not rendered as a split, so the Host
        // `tab_menu_split_enabled` flag alone decides whether Split is offered.
        assert!(state.can_split_for_menu(true));
        assert!(!state.can_split_for_menu(false));
        assert!(!state.can_close_pane_for_menu(true));
    }

    #[test]
    fn ratio_from_pointer_matches_slint_formula_and_clamps() {
        let area = SplitArea {
            x: 200.0,
            y: 100.0,
            w: 800.0,
            h: 600.0,
        };
        // Vertical handle in root parent: pointer at 200+360 = middle -> 0.45.
        let ratio = ratio_from_pointer(true, 0.0, 0.0, 1.0, 1.0, 560.0, 999.0, area).unwrap();
        assert!((ratio - 0.45).abs() < 1e-6);
        // Horizontal handle in root parent: pointer y=100+300 -> 0.5.
        let ratio = ratio_from_pointer(false, 0.0, 0.0, 1.0, 1.0, 0.0, 400.0, area).unwrap();
        assert!((ratio - 0.5).abs() < 1e-6);
        // Nested horizontal parent (y 0.6..1.0, h 0.4): pointer at 100+480 = 0.8
        // normalized -> (0.8-0.6)/0.4 = 0.5.
        let ratio = ratio_from_pointer(false, 0.0, 0.6, 1.0, 0.4, 0.0, 580.0, area).unwrap();
        assert!((ratio - 0.5).abs() < 1e-6);
        // Nested vertical parent (x 0.5..1.0): pointer at normalized 0.65 ->
        // (0.65-0.5)/0.5 = 0.3.
        let ratio =
            ratio_from_pointer(true, 0.5, 0.0, 0.5, 1.0, 200.0 + 0.65 * 800.0, 0.0, area).unwrap();
        assert!((ratio - 0.3).abs() < 1e-6);
        // Clamp to Host 0.2..=0.8.
        assert_eq!(
            ratio_from_pointer(true, 0.0, 0.0, 1.0, 1.0, -5_000.0, 0.0, area),
            Some(SPLIT_RATIO_MIN)
        );
        assert_eq!(
            ratio_from_pointer(true, 0.0, 0.0, 1.0, 1.0, 50_000.0, 0.0, area),
            Some(SPLIT_RATIO_MAX)
        );
        // Degenerate inputs -> None (no call sent).
        assert_eq!(
            ratio_from_pointer(
                true,
                0.0,
                0.0,
                1.0,
                1.0,
                1.0,
                1.0,
                SplitArea {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 10.0
                }
            ),
            None
        );
        assert_eq!(
            ratio_from_pointer(true, 0.0, 0.0, 0.0, 1.0, 50.0, 0.0, area),
            None
        );
        assert_eq!(
            ratio_from_pointer(true, 0.0, 0.0, 1.0, 1.0, f32::NAN, 0.0, area),
            None
        );
    }

    #[test]
    fn permille_conversion_and_drag_state_are_clamped_and_stable() {
        assert_eq!(ratio_to_permille(0.45), 450);
        assert_eq!(ratio_to_permille(0.0), 200);
        assert_eq!(ratio_to_permille(1.0), 800);
        assert_eq!(ratio_to_permille(f32::NAN), 500);
        assert!((permille_to_ratio(450) - 0.45).abs() < 1e-6);
        assert_eq!(permille_to_ratio(50), 0.2);
        assert_eq!(permille_to_ratio(900), 0.8);

        let handle = SplitHandle {
            split_id: 7,
            vertical: true,
            x: 0.4,
            y: 0.0,
            w: 0.006,
            h: 1.0,
            parent_x: 0.0,
            parent_y: 0.0,
            parent_w: 1.0,
            parent_h: 1.0,
            ratio: 0.4,
        };
        let mut drag = SplitDragState::from_handle(&handle);
        assert_eq!(drag.split_id, 7);
        assert!(drag.vertical);
        assert_eq!(drag.last_permille, None);
        let area = SplitArea {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 500.0,
        };
        let first = drag.permille_at(500.0, 20.0, area).unwrap();
        assert_eq!(first, 500);
        drag.last_permille = Some(first);
        // Same pointer -> same permille (view suppresses duplicate calls).
        assert_eq!(drag.permille_at(500.0, 20.0, area), Some(500));
        assert_eq!(drag.permille_at(650.0, 20.0, area), Some(650));
        assert_eq!(drag.permille_at(9999.0, 20.0, area), Some(800));
    }

    #[test]
    fn leaf_and_content_geometry_follow_normalized_host_rects() {
        let leaf = SplitLeaf {
            pane_id: 1,
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
            focused: false,
            tab_id: "t-b".into(),
            title_text: "B".into(),
            mode_text: "terminal".into(),
            ..SplitLeaf::default()
        };
        let area = SplitArea {
            x: 100.0,
            y: 50.0,
            w: 800.0,
            h: 600.0,
        };
        let outer = leaf_rect_px(&leaf, area);
        assert_eq!(
            outer,
            SplitArea {
                x: 500.0,
                y: 50.0,
                w: 400.0,
                h: 600.0
            }
        );
        let content = leaf_content_area(&leaf, area, SPLIT_TABBAR_H);
        assert_eq!(content.x, 500.0 + SPLIT_LEAF_BORDER);
        assert_eq!(content.y, 50.0 + SPLIT_LEAF_BORDER + SPLIT_TABBAR_H);
        assert_eq!(content.w, 400.0 - SPLIT_LEAF_BORDER * 2.0);
        assert_eq!(content.h, 600.0 - SPLIT_LEAF_BORDER * 2.0 - SPLIT_TABBAR_H);

        // Up/down leaf: second leaf starts below the first; its content rect
        // still subtracts its own tab strip.
        let bottom = SplitLeaf {
            pane_id: 2,
            x: 0.0,
            y: 0.5,
            w: 1.0,
            h: 0.5,
            ..SplitLeaf::default()
        };
        let outer = leaf_rect_px(&bottom, area);
        assert_eq!(outer.x, 100.0);
        assert_eq!(outer.y, 350.0);
        assert_eq!(outer.w, 800.0);
        assert_eq!(outer.h, 300.0);
        let content = leaf_content_area(&bottom, area, SPLIT_TABBAR_H);
        assert_eq!(content.y, 350.0 + SPLIT_LEAF_BORDER + SPLIT_TABBAR_H);
        assert_eq!(content.h, 300.0 - SPLIT_LEAF_BORDER * 2.0 - SPLIT_TABBAR_H);

        // Degenerate outer rect still yields a positive content area.
        let tiny = SplitLeaf {
            pane_id: 3,
            x: 1.0,
            y: 1.0,
            w: 0.0,
            h: 0.0,
            ..SplitLeaf::default()
        };
        let content = leaf_content_area(&tiny, area, SPLIT_TABBAR_H);
        assert!(content.w >= 1.0 && content.h >= 1.0);

        // Malformed normalized values are clamped into the unit square.
        let bad = SplitLeaf {
            pane_id: 4,
            x: 0.8,
            y: -0.2,
            w: 0.9,
            h: f32::NAN,
            ..SplitLeaf::default()
        };
        let rect = bad.normalized_rect();
        assert_eq!(rect.x, 0.8);
        assert_eq!(rect.y, 0.0);
        assert!((rect.w - 0.2).abs() < 1e-6);
        assert_eq!(rect.h, 0.0);
    }

    #[test]
    fn handle_hit_rect_has_minimum_grab_area_on_the_drag_axis() {
        let area = SplitArea {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 800.0,
        };
        let vertical = SplitHandle {
            split_id: 1,
            vertical: true,
            x: 0.4,
            y: 0.0,
            w: 0.006,
            h: 1.0,
            parent_x: 0.0,
            parent_y: 0.0,
            parent_w: 1.0,
            parent_h: 1.0,
            ratio: 0.4,
        };
        let hit = handle_hit_rect_px(&vertical, area);
        assert_eq!(hit.w, SPLIT_HANDLE_MIN_HIT);
        assert!((hit.x - (400.0 - (SPLIT_HANDLE_MIN_HIT - 6.0) / 2.0)).abs() < 1e-3);
        assert_eq!(hit.h, 800.0);

        let horizontal = SplitHandle {
            split_id: 2,
            vertical: false,
            x: 0.0,
            y: 0.3,
            w: 1.0,
            h: 0.005,
            parent_x: 0.0,
            parent_y: 0.0,
            parent_w: 1.0,
            parent_h: 1.0,
            ratio: 0.3,
        };
        let hit = handle_hit_rect_px(&horizontal, area);
        assert_eq!(hit.h, SPLIT_HANDLE_MIN_HIT);
        assert!((hit.y - (240.0 - (SPLIT_HANDLE_MIN_HIT - 4.0) / 2.0)).abs() < 1e-3);
        assert_eq!(hit.w, 1000.0);
    }

    #[test]
    fn move_to_pane_labels_are_dynamic_and_follow_the_active_language() {
        use crate::view::i18n::{set_active_language, t};
        use crate::view::language::Language;

        set_active_language(Language::EnUs);
        assert_eq!(
            move_to_pane_label(0, "build-server"),
            "Move to Pane 1 — build-server"
        );
        assert_eq!(move_to_pane_label(2, "  logs  "), "Move to Pane 3 — logs");
        // No reported title: only the real pane number.
        assert_eq!(move_to_pane_label(1, ""), "Move to Pane 2");
        assert_eq!(move_to_pane_label(1, "   "), "Move to Pane 2");
        // Ordinals beyond the Host leaf limit clamp to the last pane number.
        assert_eq!(
            move_to_pane_label(SPLIT_MAX_LEAVES + 5, ""),
            format!("Move to Pane {SPLIT_MAX_LEAVES}")
        );

        set_active_language(Language::ZhCn);
        assert_eq!(t("Move to Pane {0}"), "移至窗格 {0}");
        assert_eq!(t("Move to Pane {0} — {1}"), "移至窗格 {0}：{1}");
        assert_eq!(
            move_to_pane_label(0, "build-server"),
            "移至窗格 1：build-server"
        );
        assert_eq!(move_to_pane_label(1, ""), "移至窗格 2");
        set_active_language(Language::ZhCn);
    }

    #[test]
    fn leaf_scrollbar_geometry_is_per_leaf_from_host_scroll_state() {
        use crate::terminal_scrollbar::{TRACK_RIGHT_INSET, TRACK_VERTICAL_INSET, TRACK_WIDTH};

        let base = SplitLeaf {
            pane_id: 2,
            x: 0.5,
            y: 0.0,
            w: 0.5,
            h: 1.0,
            focused: false,
            tab_id: "t-b".into(),
            title_text: "B".into(),
            mode_text: "terminal".into(),
            viewport_rows: 10,
            scrollback_lines: 50,
            scroll_offset: 20,
            ..SplitLeaf::default()
        };
        let area = SplitArea {
            x: 100.0,
            y: 50.0,
            w: 800.0,
            h: 600.0,
        };
        let content = leaf_content_area(&base, area, SPLIT_TABBAR_H);
        let bar = leaf_scrollbar_geometry(&base, content).expect("leaf scrollbar");
        // Geometry is relative to this leaf's content rectangle, not the
        // workspace: track on its right edge, vertical insets from its top.
        assert_eq!(bar.track_x, content.w - TRACK_RIGHT_INSET - TRACK_WIDTH);
        assert_eq!(bar.track_y, TRACK_VERTICAL_INSET);
        assert_eq!(bar.track_height, content.h - 2.0 * TRACK_VERTICAL_INSET);
        assert_eq!(bar.max_top_line, 40);
        assert_eq!(bar.top_line, 20);
        // Each leaf carries its own scroll state: another leaf at the live
        // bottom gets a different thumb (and position) from the same geometry.
        let other = SplitLeaf {
            scroll_offset: 0,
            ..base.clone()
        };
        let other_bar = leaf_scrollbar_geometry(&other, content).expect("other scrollbar");
        assert_eq!(other_bar.top_line, 40);
        assert!(other_bar.thumb_top > bar.thumb_top);
        // A leaf whose Host state has no scrollback draws nothing; so do
        // non-terminal leaves and empty leaves.
        let no_scrollback = SplitLeaf {
            scrollback_lines: 10,
            ..base.clone()
        };
        assert!(leaf_scrollbar_geometry(&no_scrollback, content).is_none());
        let sftp = SplitLeaf {
            mode_text: "sftp".into(),
            ..base.clone()
        };
        assert!(leaf_scrollbar_geometry(&sftp, content).is_none());
        let empty = SplitLeaf {
            empty: true,
            ..base.clone()
        };
        assert!(leaf_scrollbar_geometry(&empty, content).is_none());
        // Host payload mapping: leaf scroll fields reach SplitLeaf, older
        // payloads default them to zero (no scrollbar).
        let state = SplitWorkspaceState::from_projection(&two_pane_projection(true, two_leaves()));
        assert_eq!(
            (
                state.leaves[0].scroll_offset,
                state.leaves[0].scrollback_lines,
                state.leaves[0].viewport_rows,
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn default_new_tab_split_title_and_move_label_follow_language() {
        use crate::view::language::Language;
        let mut tab = SplitTab {
            id: "t-new".into(),
            title: "New Tab".into(),
            mode_text: "new".into(),
            active: true,
            ..SplitTab::default()
        };
        crate::view::i18n::set_active_language(Language::ZhCn);
        assert_eq!(tab.display_label(), "新标签");
        assert_eq!(move_to_pane_label(1, "New Tab"), "移至窗格 2：新标签");
        // Custom names and a terminal tab literally named `New Tab` stay raw.
        tab.title = "Release notes".into();
        assert_eq!(tab.display_label(), "Release notes");
        tab.title = "New Tab".into();
        tab.mode_text = "terminal".into();
        assert_eq!(tab.display_label(), "New Tab");
        crate::view::i18n::set_active_language(Language::EnUs);
        tab.mode_text = "new".into();
        assert_eq!(tab.display_label(), "New Tab");
        assert_eq!(move_to_pane_label(1, "New Tab"), "Move to Pane 2 — New Tab");
        crate::view::i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn maps_per_leaf_sftp_projection_and_defaults_for_other_leaves() {
        let leaves = json!([
            {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0, "focused": false,
             "tab_id": "t-a", "title_text": "A", "mode_text": "terminal",
             "sftp": {"path_text": "/ignored", "rows": [{"name": "not-sftp"}]}},
            {"pane_id": 1, "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0, "focused": true,
             "tab_id": "t-b", "title_text": "sftp", "mode_text": "sftp",
             "sftp": {
                 "path_text": "/srv/demo",
                 "connected": true,
                 "rows": [
                     {"name": "..", "is_parent": true, "is_dir": true},
                     {"name": "welcome.txt", "path_text": "/srv/demo/welcome.txt",
                      "kind_text": "file", "size_text": "12 B"}
                 ],
                 "crumbs": [{"label": "/", "path": "/"}, {"label": "srv", "path": "/srv"}],
                 "selected_index": 1, "item_count": 1, "dir_count": 0, "selected_count": 1,
                 "local_path_text": "C:\\work",
                 "local_rows": [{"name": "..", "is_parent": true, "is_dir": true}],
                 "local_collapsed": true, "column_ratio": 0.4
             }}
        ]);
        let state = SplitWorkspaceState::from_projection(&two_pane_projection(true, leaves));
        assert!(!state.leaves[0].is_sftp());
        assert_eq!(state.leaves[0].sftp.path_text, "/ignored");
        let leaf = &state.leaves[1];
        assert!(leaf.is_sftp());
        let sftp = &leaf.sftp;
        assert_eq!(sftp.path_text, "/srv/demo");
        assert!(sftp.connected);
        assert_eq!(sftp.rows.len(), 2);
        assert_eq!(sftp.rows[1].name, "welcome.txt");
        assert_eq!(sftp.crumbs[1].label, "srv");
        assert_eq!(sftp.selected_index, 1);
        assert_eq!(sftp.local_path_text, "C:\\work");
        assert!(sftp.local_collapsed);
        assert_eq!(sftp.column_ratio, 0.4);

        // Older payloads without `sftp` / without new fields decode to the
        // default (empty, not connected) projection instead of failing.
        let old = ShellProjection::from_value(json!({
            "workspace_split": {"active": true, "leaves": [
                {"pane_id": 0, "mode_text": "sftp"}, {"pane_id": 1}
            ]}
        }))
        .expect("old split payload decodes");
        let old_state = SplitWorkspaceState::from_projection(&old);
        assert_eq!(old_state.leaves[0].sftp, SftpPaneProjection::default());
        assert!(!old_state.leaves[0].sftp.connected);
        assert_eq!(old_state.leaves[1].sftp.path_text, "/");
    }
}

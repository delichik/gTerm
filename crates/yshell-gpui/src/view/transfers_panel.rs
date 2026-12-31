//! D40 Transfers dock panel (`DockPanel::Transfers`, default BottomRight).
//!
//! Real rows come only from the Host projection (`transfer_rows` + the
//! `transfer_*` counts). Nothing is fabricated, never patched optimistically:
//! every per-row / bulk control is a `HostUiCall` and the next projection is
//! the single source of truth for progress, status and `can_*` enablement.
//!
//! The compact action buttons in this module are shared with
//! [`super::sftp_panel`] so both bottom-dock panels use the same 22 px hit
//! targets, typography and disabled look.

use gpui::{
    div, prelude::*, px, relative, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role,
    SharedString, Stateful, Window,
};
use yshell_gpui_wire::projection::{ShellProjection, TransferRowData};

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{DockPanel, HostArg, ShellAction};
use super::theme::Theme;

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// Host-projected transfer queue. Every field is copied 1:1 from the wire
/// `ShellProjection`; rows are the Host's `TransferRowData` verbatim.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransfersView {
    /// `transfer_rows`: newest first.
    pub rows: Vec<TransferRowData>,
    /// `transfer_drawer_expanded`: the Host transfer drawer is expanded.
    pub drawer_expanded: bool,
    pub total_count: i32,
    pub active_count: i32,
    pub paused_count: i32,
    pub failed_count: i32,
    pub completed_count: i32,
    pub retryable_count: i32,
    pub queue_empty: bool,
    pub queue_rows_text: String,
}

impl TransfersView {
    /// Map the real Host projection fields into the transfer view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            rows: projection.transfer_rows.clone(),
            drawer_expanded: projection.transfer_drawer_expanded,
            total_count: projection.transfer_total_count,
            active_count: projection.transfer_active_count,
            paused_count: projection.transfer_paused_count,
            failed_count: projection.transfer_failed_count,
            completed_count: projection.transfer_completed_count,
            retryable_count: projection.transfer_retryable_count,
            queue_empty: projection.transfer_queue_empty,
            queue_rows_text: projection.transfer_queue_rows_text.clone(),
        }
    }

    /// Whether the queue has no rows. `transfer_rows` is authoritative; the
    /// Host's `transfer_queue_empty` flag agrees with it.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Localized queue summary (the same counts Slint's `TransferQueue`
    /// composes): total + active + paused + failed + completed, omitting zero
    /// counters. Empty queue -> the empty-state sentence.
    pub fn summary_text(&self) -> String {
        if self.is_empty() {
            return i18n::t("No transfer tasks yet").to_owned();
        }
        let total = self.total_count.max(self.rows.len() as i32);
        let total_text = total.to_string();
        let mut text = transfers_fmt(
            if total == 1 {
                "{0} transfer total"
            } else {
                "{0} transfers total"
            },
            &[total_text.as_str()],
        );
        if self.active_count > 0 {
            let count = self.active_count.to_string();
            text.push_str(&transfers_fmt(" · {0} active", &[count.as_str()]));
        }
        if self.paused_count > 0 {
            let count = self.paused_count.to_string();
            text.push_str(&transfers_fmt(" · {0} paused", &[count.as_str()]));
        }
        if self.failed_count > 0 {
            let count = self.failed_count.to_string();
            text.push_str(&transfers_fmt(" · {0} failed", &[count.as_str()]));
        }
        if self.completed_count > 0 {
            let count = self.completed_count.to_string();
            text.push_str(&transfers_fmt(" · {0} completed", &[count.as_str()]));
        }
        text
    }

    /// Slint `TransferQueue`: `Pause All` is enabled while `active_count > 0`
    /// (queued + running + paused, as the Host defines it).
    pub fn pause_all_enabled(&self) -> bool {
        self.active_count > 0
    }

    /// Slint `TransferQueue`: `Resume All` is enabled while `paused_count > 0`.
    pub fn resume_all_enabled(&self) -> bool {
        self.paused_count > 0
    }

    /// Slint `TransferQueue`: `Clear completed` is shown/enabled while
    /// `completed_count > 0`.
    pub fn clear_completed_enabled(&self) -> bool {
        self.completed_count > 0
    }
}

// ---------------------------------------------------------------------------
// Action mapping (pure; tested without a window)
// ---------------------------------------------------------------------------

/// Per-row transfer actions in display order (matches `transfer_queue.slint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferRowAction {
    Pause,
    Resume,
    Retry,
    Cancel,
    Remove,
}

impl TransferRowAction {
    pub const ALL: [TransferRowAction; 5] = [
        TransferRowAction::Pause,
        TransferRowAction::Resume,
        TransferRowAction::Retry,
        TransferRowAction::Cancel,
        TransferRowAction::Remove,
    ];

    /// Host `ui_call` method for this row action.
    pub fn method(self) -> &'static str {
        match self {
            TransferRowAction::Pause => "pause_sftp_transfer",
            TransferRowAction::Resume => "resume_sftp_transfer",
            TransferRowAction::Retry => "retry_sftp_transfer",
            TransferRowAction::Cancel => "cancel_sftp_transfer",
            TransferRowAction::Remove => "remove_sftp_transfer",
        }
    }

    /// Stable id fragment used in element ids / tests.
    pub fn id(self) -> &'static str {
        match self {
            TransferRowAction::Pause => "pause",
            TransferRowAction::Resume => "resume",
            TransferRowAction::Retry => "retry",
            TransferRowAction::Cancel => "cancel",
            TransferRowAction::Remove => "remove",
        }
    }

    /// Icon name (embedded `ui/icons/svg`).
    pub fn icon(self) -> &'static str {
        match self {
            TransferRowAction::Pause => "pause",
            TransferRowAction::Resume => "play",
            TransferRowAction::Retry => "refresh",
            TransferRowAction::Cancel => "close",
            TransferRowAction::Remove => "trash",
        }
    }

    /// Accessible label / tooltip (existing shared i18n catalog keys).
    pub fn label(self) -> &'static str {
        match self {
            TransferRowAction::Pause => "Pause transfer",
            TransferRowAction::Resume => "Resume transfer",
            TransferRowAction::Retry => "Retry transfer",
            TransferRowAction::Cancel => "Cancel transfer",
            TransferRowAction::Remove => "Remove transfer",
        }
    }

    /// Whether the Host reports this action as available for `row`
    /// (`can_pause` / `can_resume` / `can_retry` / `can_cancel` / `can_remove`).
    pub fn allowed(self, row: &TransferRowData) -> bool {
        match self {
            TransferRowAction::Pause => row.can_pause,
            TransferRowAction::Resume => row.can_resume,
            TransferRowAction::Retry => row.can_retry,
            TransferRowAction::Cancel => row.can_cancel,
            TransferRowAction::Remove => row.can_remove,
        }
    }
}

/// Actions the row actually shows: only those the Host enables via `can_*`,
/// exactly like Slint's `TransferQueue` (`if row.can-pause : WinIconButton`).
pub fn row_actions(row: &TransferRowData) -> Vec<TransferRowAction> {
    TransferRowAction::ALL
        .into_iter()
        .filter(|action| action.allowed(row))
        .collect()
}

/// One per-row action -> Host `ui_call` with the row's opaque transfer id.
pub fn row_action(action: TransferRowAction, row_id: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: action.method(),
        args: vec![HostArg::Str(row_id.to_owned())],
    }
}

/// `Pause all` bulk action. Host: `pause_all_sftp_transfers([])`.
pub fn pause_all_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "pause_all_sftp_transfers",
        args: Vec::new(),
    }
}

/// `Resume all` bulk action. Host: `resume_all_sftp_transfers([])`.
pub fn resume_all_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "resume_all_sftp_transfers",
        args: Vec::new(),
    }
}

/// `Clear completed` bulk action. Host: `clear_completed_sftp_transfers([])`.
pub fn clear_completed_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "clear_completed_sftp_transfers",
        args: Vec::new(),
    }
}

/// Clamp a Host percent for the progress bar fill (`-1` = unknown -> 0 fill).
pub fn clamp_progress(percent: i32) -> i32 {
    percent.clamp(0, 100)
}

/// Localize the Host `direction_id` (`upload` / `download`); unknown values
/// keep the Host `direction_text` (or the raw id when both are empty).
pub fn direction_label(row: &TransferRowData) -> String {
    let id = row.direction_id.trim();
    if id.eq_ignore_ascii_case("upload") {
        i18n::t("Upload").to_owned()
    } else if id.eq_ignore_ascii_case("download") {
        i18n::t("Download").to_owned()
    } else if !row.direction_text.trim().is_empty() {
        row.direction_text.trim().to_owned()
    } else {
        id.to_owned()
    }
}

/// Localize the Host `status_id` (`queued` / `running` / `paused` /
/// `completed` / `failed` / `cancelled`); unknown values keep `status_text`.
pub fn status_label(row: &TransferRowData) -> String {
    let id = row.status_id.trim();
    if id.eq_ignore_ascii_case("queued") {
        i18n::t("queued").to_owned()
    } else if id.eq_ignore_ascii_case("running") {
        i18n::t("running").to_owned()
    } else if id.eq_ignore_ascii_case("paused") {
        i18n::t("paused").to_owned()
    } else if id.eq_ignore_ascii_case("completed") {
        i18n::t("completed").to_owned()
    } else if id.eq_ignore_ascii_case("failed") {
        i18n::t("failed").to_owned()
    } else if id.eq_ignore_ascii_case("cancelled") || id.eq_ignore_ascii_case("canceled") {
        i18n::t("cancelled").to_owned()
    } else if !row.status_text.trim().is_empty() {
        row.status_text.trim().to_owned()
    } else {
        id.to_owned()
    }
}

/// The status/progress text at the right edge of a row's first line.
/// Failed rows show the status (`failed`), everything else shows
/// `<status> · <progress>` when the Host supplied progress.
pub fn row_trailing_text(row: &TransferRowData) -> String {
    let status = status_label(row);
    let progress = row.progress_text.trim();
    if row.is_failed || progress.is_empty() {
        status
    } else {
        format!("{status} · {progress}")
    }
}

/// Localized copy for strings that are not in the shared `view::i18n`
/// catalog. Catalog-backed strings fall back to `i18n::t`.
fn transfers_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Dynamic count templates: English msgids are natural sentences; the
        // zh-CN copy keeps the existing primary-language wording unchanged.
        "{0} transfer total" | "{0} transfers total" => "共 {0} 个任务",
        " · {0} active" => " · {0} 个活动",
        " · {0} paused" => " · {0} 个已暂停",
        " · {0} failed" => " · {0} 个失败",
        " · {0} completed" => " · {0} 个已完成",
        "Pause every active transfer." => "暂停所有活动的传输。",
        "Nothing to pause." => "没有可暂停的传输。",
        "Resume every paused transfer." => "继续所有已暂停的传输。",
        "Nothing is paused." => "没有已暂停的传输。",
        "Remove completed transfers from the list." => "从列表中移除已完成的传输。",
        "No completed transfers to clear." => "没有可清除的已完成传输。",
        "No transfer tasks yet" => "暂无传输任务",
        "Transfer progress" => "传输进度",
        "Transfer actions" => "传输操作",
        _ => i18n::t(en),
    }
}

/// Translate a local count template and fill `{0}` / `{1}` placeholders.
fn transfers_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = transfers_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

// ---------------------------------------------------------------------------
// Shared compact buttons (also used by the SFTP dock panel)
// ---------------------------------------------------------------------------

/// 22 px compact text button for the bottom-dock panels. Disabled buttons keep
/// their element id and accessible label/description (so the reason is
/// exposed) but carry no click handler; the Host is never called.
pub(crate) fn action_button(
    id: SharedString,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    action: ShellAction,
    focus: Option<DockPanel>,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    action_button_with(
        id,
        label,
        hint,
        theme,
        enabled,
        move |this, window, cx| {
            if let Some(panel) = focus {
                this.focus_dock_panel(panel, cx);
            }
            this.dispatch(action.clone(), window, cx);
        },
        cx,
    )
}

/// Same compact button, with an arbitrary click handler. Used by the SFTP
/// toolbar so a split leaf can focus its own pane before the real Host call.
#[allow(clippy::too_many_arguments)]
pub(crate) fn action_button_with(
    id: SharedString,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    // E4: disabled buttons stay in the accessibility tree with their reason,
    // and report a real AccessKit disabled state (UIA `IsEnabled=false`, no
    // Invoke/Toggle action) instead of only a visual grey look.
    let tooltip: SharedString = if enabled { label.clone() } else { hint.clone() };
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_description(hint)
        .aria_disabled(!enabled)
        .h(px(22.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_1p5()
        .rounded(px(4.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label);
    let button = if enabled {
        base.cursor_pointer()
            .bg(theme.control_bg)
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }))
    } else {
        base.cursor_not_allowed()
            .bg(theme.control_bg.opacity(0.5))
            .text_color(theme.text_disabled)
    };
    accessibility::with_tooltip(button, tooltip, theme)
}

/// 22 px compact icon-only button. `label` is the accessible name (rendered
/// as the aria label and, implicitly, the tooltip); `hint` is the accessible
/// description shown to assistive tech (and used by tests for disabled
/// reasons).
#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_action_button(
    id: SharedString,
    icon_name: &'static str,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    action: ShellAction,
    focus: Option<DockPanel>,
    cx: &mut Context<ShellView>,
    size: f32,
) -> Stateful<Div> {
    icon_action_button_with(
        id,
        icon_name,
        label,
        hint,
        theme,
        enabled,
        move |this, window, cx| {
            if let Some(panel) = focus {
                this.focus_dock_panel(panel, cx);
            }
            this.dispatch(action.clone(), window, cx);
        },
        cx,
        size,
    )
}

/// Same compact icon button, with an arbitrary click handler (see
/// [`action_button_with`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_action_button_with(
    id: SharedString,
    icon_name: &'static str,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
    cx: &mut Context<ShellView>,
    size: f32,
) -> Stateful<Div> {
    let icon_size = (size * 0.62).clamp(11.0, 15.0);
    let tooltip: SharedString = if enabled { label.clone() } else { hint.clone() };
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .aria_description(hint)
        .aria_disabled(!enabled)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(4.0))
        .child(icons::icon(
            icon_name,
            icon_size,
            if enabled {
                theme.text_secondary
            } else {
                theme.text_disabled
            },
        ));
    let button = if enabled {
        base.cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }))
    } else {
        base.cursor_not_allowed().opacity(0.55)
    };
    accessibility::with_tooltip(button, tooltip, theme)
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    /// Render the Transfers dock body (the dock header is painted by
    /// `ShellView::dock_panel`). `panel_width` is the estimated content width
    /// of this dock (used only to keep the toolbar compact in narrow slots).
    pub(crate) fn transfers_body(
        &mut self,
        theme: &Theme,
        panel_width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Read the frame's shared state through an O(1) handle instead of
        // deep-cloning the whole projected view (rows + strings) every frame.
        let state = self.state.clone();
        let view = &state.transfers;
        let compact = panel_width < 360.0;

        let body = div()
            .id("transfers-panel-body")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    if this.dock_focus != Some(DockPanel::Transfers) {
                        this.focus_dock_panel(DockPanel::Transfers, cx);
                    }
                }),
            );

        let pause_enabled = view.pause_all_enabled();
        let resume_enabled = view.resume_all_enabled();
        let clear_enabled = view.clear_completed_enabled();
        let pause_hint: SharedString = if pause_enabled {
            transfers_tr("Pause every active transfer.").into()
        } else {
            transfers_tr("Nothing to pause.").into()
        };
        let resume_hint: SharedString = if resume_enabled {
            transfers_tr("Resume every paused transfer.").into()
        } else {
            transfers_tr("Nothing is paused.").into()
        };
        let clear_hint: SharedString = if clear_enabled {
            transfers_tr("Remove completed transfers from the list.").into()
        } else {
            transfers_tr("No completed transfers to clear.").into()
        };

        let mut toolbar = div()
            .id("transfers-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .h(px(28.0))
            .flex_none()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .child(icons::icon("download", 12.0, theme.text_secondary));

        if !compact {
            toolbar = toolbar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(view.summary_text())),
            );
        } else {
            toolbar = toolbar.child(div().flex_1().min_w_0());
        }

        // Bulk controls keep text labels (they are the primary queue actions);
        // in a narrow slot only the icons would be ambiguous, so the toolbar
        // is allowed to scroll horizontally instead of silently dropping them.
        let bulk = div()
            .id("transfers-bulk-actions")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_none()
            .child(action_button(
                SharedString::from("transfers-pause-all"),
                SharedString::from(transfers_tr("Pause All")),
                pause_hint,
                theme,
                pause_enabled,
                pause_all_action(),
                Some(DockPanel::Transfers),
                cx,
            ))
            .child(action_button(
                SharedString::from("transfers-resume-all"),
                SharedString::from(transfers_tr("Resume All")),
                resume_hint,
                theme,
                resume_enabled,
                resume_all_action(),
                Some(DockPanel::Transfers),
                cx,
            ))
            .child(action_button(
                SharedString::from("transfers-clear-completed"),
                SharedString::from(transfers_tr("Clear completed")),
                clear_hint,
                theme,
                clear_enabled,
                clear_completed_action(),
                Some(DockPanel::Transfers),
                cx,
            ));
        toolbar = toolbar.child(bulk);

        if view.is_empty() {
            return body.child(toolbar).child(
                div()
                    .id("transfers-empty")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .px_3()
                    .child(icons::icon("download", 20.0, theme.text_muted))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(transfers_tr("No transfer tasks yet")),
                    ),
            );
        }

        let mut list = div()
            .id("transfers-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        for (index, row) in view.rows.iter().enumerate() {
            list = list.child(transfer_row(theme, index, row, cx));
        }
        body.child(toolbar).child(list)
    }
}

/// One transfer row: name + status/progress + progress bar (or error line) and
/// the Host-enabled per-row action buttons.
fn transfer_row(
    theme: &Theme,
    index: usize,
    row: &TransferRowData,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let direction = direction_label(row);
    let status = status_label(row);
    let trailing = row_trailing_text(row);
    let name: &str = if row.file_name_text.trim().is_empty() {
        row.source_text.as_str()
    } else {
        row.file_name_text.as_str()
    };
    let name_color = if row.is_failed {
        theme.critical
    } else {
        theme.text_primary
    };
    let route = if row.source_text.is_empty() && row.destination_text.is_empty() {
        String::new()
    } else {
        format!("{} → {}", row.source_text, row.destination_text)
    };
    let aria = format!("{name} · {direction} · {status}");

    let mut content = div().flex().flex_col().flex_1().min_w_0().gap_1().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .text_size(px(10.0))
                    .text_color(if row.is_failed {
                        theme.critical
                    } else {
                        theme.text_muted
                    })
                    .child(SharedString::from(direction)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(name_color)
                    .child(SharedString::from(name)),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(10.5))
                    .text_color(if row.is_failed {
                        theme.critical
                    } else {
                        theme.text_secondary
                    })
                    .child(SharedString::from(trailing)),
            ),
    );

    if row.is_failed && !row.error_text.trim().is_empty() {
        let error: SharedString = SharedString::from(row.error_text.as_str());
        content = content.child(accessibility::with_tooltip(
            div()
                .id(SharedString::from(format!("transfer-error-{index}")))
                .w_full()
                .min_w_0()
                .truncate()
                .text_size(px(10.5))
                .text_color(theme.critical)
                .child(error.clone()),
            error,
            theme,
        ));
    } else {
        let pct = clamp_progress(row.progress_percent);
        let mut bar = div()
            .id(SharedString::from(format!("transfer-progress-{index}")))
            .role(Role::ProgressIndicator)
            .aria_label(SharedString::from(format!(
                "{} {}%",
                transfers_tr("Transfer progress"),
                pct
            )))
            .h(px(4.0))
            .w_full()
            .rounded(px(2.0))
            .bg(theme.border)
            .overflow_hidden();
        if row.is_failed || pct >= 100 {
            bar = bar.opacity(0.35);
        }
        if !row.is_failed && pct > 0 {
            bar = bar.child(
                div()
                    .h_full()
                    .w(relative(pct as f32 / 100.0))
                    .rounded(px(2.0))
                    .bg(theme.accent),
            );
        }
        content = content.child(bar);
    }

    let mut actions = div().flex().flex_none().flex_row().items_center().gap_0p5();
    // Iterate the fixed action list directly: no per-row `Vec` allocation.
    for action in TransferRowAction::ALL
        .into_iter()
        .filter(|action| action.allowed(row))
    {
        let label = SharedString::from(i18n::t(action.label()));
        actions = actions.child(icon_action_button(
            SharedString::from(format!("transfer-{}-{}-{}", row.id, action.id(), index)),
            action.icon(),
            label.clone(),
            label,
            theme,
            true,
            row_action(action, &row.id),
            Some(DockPanel::Transfers),
            cx,
            20.0,
        ));
    }

    div()
        .id(SharedString::from(format!("transfer-row-{index}")))
        .role(Role::ListItem)
        .aria_label(SharedString::from(aria))
        .aria_description(SharedString::from(route))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(48.0))
        .flex_none()
        .px_2()
        .py_1p5()
        .border_b_1()
        .border_color(theme.border)
        .when(row.is_failed, |el| el.bg(theme.critical.opacity(0.08)))
        .child(icons::icon(
            if row.direction_id.trim().eq_ignore_ascii_case("upload") {
                "upload"
            } else {
                "download"
            },
            14.0,
            if row.is_failed {
                theme.critical
            } else {
                theme.text_secondary
            },
        ))
        .child(content)
        .child(actions)
}

impl ShellView {
    /// Keyboard routing while the Transfers dock owns the keyboard. The panel
    /// has no text fields; every key is consumed (Esc releases dock focus back
    /// to the terminal) so nothing leaks into the session behind it.
    pub(crate) fn handle_transfers_dock_key(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dock_focus != Some(DockPanel::Transfers) {
            return false;
        }
        if matches!(ev.keystroke.key.as_str(), "escape" | "esc") {
            self.dock_focus = None;
            cx.notify();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::language::Language;
    use crate::view::state::HostArg;
    use serde_json::json;

    /// Run `body` with the English catalog installed, then restore zh-CN.
    fn en<R>(body: impl FnOnce() -> R) -> R {
        i18n::set_active_language(Language::EnUs);
        let result = body();
        i18n::set_active_language(Language::ZhCn);
        result
    }

    fn projection_with_transfers() -> ShellProjection {
        ShellProjection::from_value(json!({
            "transfer_total_count": 4,
            "transfer_active_count": 2,
            "transfer_paused_count": 1,
            "transfer_failed_count": 1,
            "transfer_completed_count": 1,
            "transfer_retryable_count": 1,
            "transfer_queue_empty": false,
            "transfer_queue_rows_text": "2 queued · 1 running · 1 paused · 1 failed · 1 completed",
            "transfer_rows": [
                {
                    "id": "x-1", "direction_id": "upload", "direction_text": "upload",
                    "file_name_text": "a.txt", "source_text": "C:\\tmp\\a.txt",
                    "destination_text": "/srv/a.txt", "status_id": "running",
                    "status_text": "running", "progress_text": "42%", "progress_percent": 42,
                    "error_text": "", "retry_count": 0, "max_retries": 2,
                    "can_pause": true, "can_resume": false, "can_retry": false,
                    "can_cancel": true, "can_remove": true, "is_active": true,
                    "is_failed": false, "is_completed": false
                },
                {
                    "id": "x-2", "direction_id": "download", "direction_text": "download",
                    "file_name_text": "b.bin", "source_text": "/srv/b.bin",
                    "destination_text": "C:\\tmp\\b.bin", "status_id": "failed",
                    "status_text": "failed", "progress_text": "0%", "progress_percent": 0,
                    "error_text": "connection reset", "retry_count": 1, "max_retries": 3,
                    "can_pause": false, "can_resume": false, "can_retry": true,
                    "can_cancel": false, "can_remove": true, "is_active": false,
                    "is_failed": true, "is_completed": false
                }
            ]
        }))
        .expect("projection decodes")
    }

    #[test]
    fn transfers_view_maps_the_host_projection_verbatim() {
        let view = TransfersView::from_projection(&projection_with_transfers());
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.total_count, 4);
        assert_eq!(view.active_count, 2);
        assert_eq!(view.paused_count, 1);
        assert_eq!(view.failed_count, 1);
        assert_eq!(view.completed_count, 1);
        assert_eq!(view.retryable_count, 1);
        assert!(!view.queue_empty);
        assert!(!view.is_empty());
        assert_eq!(view.rows[0].id, "x-1");
        assert_eq!(view.rows[0].progress_percent, 42);
        assert_eq!(view.rows[1].error_text, "connection reset");
        assert_eq!(
            view.queue_rows_text,
            "2 queued · 1 running · 1 paused · 1 failed · 1 completed"
        );
    }

    #[test]
    fn empty_projection_is_an_honest_empty_queue() {
        let view = TransfersView::from_projection(&ShellProjection::default());
        assert!(view.is_empty());
        assert!(!view.pause_all_enabled());
        assert!(!view.resume_all_enabled());
        assert!(!view.clear_completed_enabled());
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(view.summary_text(), "暂无传输任务");
        en(|| assert_eq!(view.summary_text(), "No transfer tasks yet"));
    }

    #[test]
    fn summary_text_matches_the_host_counts() {
        let view = TransfersView::from_projection(&projection_with_transfers());
        i18n::set_active_language(Language::ZhCn);
        let summary = view.summary_text();
        assert!(summary.contains("共 4 个任务"), "{summary}");
        assert!(summary.contains("2 个活动"), "{summary}");
        assert!(summary.contains("1 个已暂停"), "{summary}");
        assert!(summary.contains("1 个失败"), "{summary}");
        assert!(summary.contains("1 个已完成"), "{summary}");
        assert!(view.pause_all_enabled());
        assert!(view.resume_all_enabled());
        assert!(view.clear_completed_enabled());

        let mut only_running = view.clone();
        only_running.paused_count = 0;
        only_running.failed_count = 0;
        only_running.completed_count = 0;
        assert_eq!(only_running.summary_text(), "共 4 个任务 · 2 个活动");
        assert!(!only_running.resume_all_enabled());
        assert!(!only_running.clear_completed_enabled());
        assert!(only_running.pause_all_enabled());

        // en-US: natural English counts with the same zero-omission rules.
        en(|| {
            assert_eq!(
                view.summary_text(),
                "4 transfers total · 2 active · 1 paused · 1 failed · 1 completed"
            );
            assert_eq!(only_running.summary_text(), "4 transfers total · 2 active");
            let mut single = only_running.clone();
            single.rows.truncate(1);
            single.total_count = 1;
            single.active_count = 1;
            assert_eq!(single.summary_text(), "1 transfer total · 1 active");
        });
        // And the primary zh-CN wording is unchanged afterwards.
        assert_eq!(view.summary_text(), summary);
    }

    #[test]
    fn row_actions_follow_can_flags_exactly() {
        let view = TransfersView::from_projection(&projection_with_transfers());
        let running = &view.rows[0];
        assert_eq!(
            row_actions(running),
            vec![
                TransferRowAction::Pause,
                TransferRowAction::Cancel,
                TransferRowAction::Remove
            ]
        );
        let failed = &view.rows[1];
        assert_eq!(
            row_actions(failed),
            vec![TransferRowAction::Retry, TransferRowAction::Remove]
        );

        let mut all = TransferRowData::default();
        all.can_pause = true;
        all.can_resume = true;
        all.can_retry = true;
        all.can_cancel = true;
        all.can_remove = true;
        assert_eq!(
            row_actions(&all),
            vec![
                TransferRowAction::Pause,
                TransferRowAction::Resume,
                TransferRowAction::Retry,
                TransferRowAction::Cancel,
                TransferRowAction::Remove
            ]
        );
        let none = TransferRowData::default();
        assert!(row_actions(&none).is_empty());
    }

    #[test]
    fn row_action_payloads_use_the_exact_host_methods_and_id() {
        let cases = [
            (TransferRowAction::Pause, "pause_sftp_transfer"),
            (TransferRowAction::Resume, "resume_sftp_transfer"),
            (TransferRowAction::Retry, "retry_sftp_transfer"),
            (TransferRowAction::Cancel, "cancel_sftp_transfer"),
            (TransferRowAction::Remove, "remove_sftp_transfer"),
        ];
        for (action, method) in cases {
            let call = row_action(action, "x-1");
            assert_eq!(
                call,
                ShellAction::HostUiCall {
                    method,
                    args: vec![HostArg::Str("x-1".to_owned())],
                }
            );
            assert_eq!(action.method(), method);
        }
    }

    #[test]
    fn bulk_action_payloads_have_no_arguments() {
        assert_eq!(
            pause_all_action(),
            ShellAction::HostUiCall {
                method: "pause_all_sftp_transfers",
                args: Vec::new(),
            }
        );
        assert_eq!(
            resume_all_action(),
            ShellAction::HostUiCall {
                method: "resume_all_sftp_transfers",
                args: Vec::new(),
            }
        );
        assert_eq!(
            clear_completed_action(),
            ShellAction::HostUiCall {
                method: "clear_completed_sftp_transfers",
                args: Vec::new(),
            }
        );
    }

    #[test]
    fn progress_clamps_unknown_and_out_of_range_values() {
        assert_eq!(clamp_progress(-1), 0);
        assert_eq!(clamp_progress(0), 0);
        assert_eq!(clamp_progress(42), 42);
        assert_eq!(clamp_progress(100), 100);
        assert_eq!(clamp_progress(250), 100);
    }

    #[test]
    fn direction_status_and_trailing_text_are_localized_without_hiding_unknowns() {
        let view = TransfersView::from_projection(&projection_with_transfers());
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(direction_label(&view.rows[0]), "上传");
        assert_eq!(direction_label(&view.rows[1]), "下载");
        assert_eq!(status_label(&view.rows[0]), "进行中");
        assert_eq!(status_label(&view.rows[1]), "失败");
        assert_eq!(row_trailing_text(&view.rows[0]), "进行中 · 42%");
        assert_eq!(row_trailing_text(&view.rows[1]), "失败");

        let mut unknown = TransferRowData::default();
        unknown.direction_id = "mirror".to_owned();
        unknown.direction_text = "mirror".to_owned();
        unknown.status_id = "paused".to_owned();
        assert_eq!(direction_label(&unknown), "mirror");
        assert_eq!(status_label(&unknown), "已暂停");
        assert_eq!(row_trailing_text(&unknown), "已暂停");
        unknown.status_id = "mystery".to_owned();
        unknown.status_text = "Mystery status".to_owned();
        unknown.progress_text = "—".to_owned();
        assert_eq!(status_label(&unknown), "Mystery status");
        assert_eq!(row_trailing_text(&unknown), "Mystery status · —");

        // Every covered status id follows the active language in both directions.
        for (status_id, zh, english) in [
            ("queued", "排队中", "queued"),
            ("running", "进行中", "running"),
            ("paused", "已暂停", "paused"),
            ("completed", "已完成", "completed"),
            ("failed", "失败", "failed"),
            ("cancelled", "已取消", "cancelled"),
            ("canceled", "已取消", "cancelled"),
        ] {
            let row = TransferRowData {
                status_id: status_id.to_owned(),
                status_text: "raw-fallback".to_owned(),
                ..TransferRowData::default()
            };
            i18n::set_active_language(Language::ZhCn);
            assert_eq!(status_label(&row), zh, "zh-CN status {status_id}");
            assert_eq!(row_trailing_text(&row), zh, "zh-CN trailing {status_id}");
            en(|| {
                assert_eq!(status_label(&row), english, "en-US status {status_id}");
                assert_eq!(
                    row_trailing_text(&row),
                    english,
                    "en-US trailing {status_id}"
                );
            });
            assert_eq!(status_label(&row), zh, "zh-CN restored for {status_id}");
        }

        en(|| {
            assert_eq!(direction_label(&view.rows[0]), "Upload");
            assert_eq!(direction_label(&view.rows[1]), "Download");
            assert_eq!(status_label(&view.rows[0]), "running");
            assert_eq!(status_label(&view.rows[1]), "failed");
            assert_eq!(row_trailing_text(&view.rows[0]), "running · 42%");
            assert_eq!(row_trailing_text(&view.rows[1]), "failed");
            // Unknown ids still keep the Host-supplied text verbatim in en-US.
            let mut unknown = TransferRowData::default();
            unknown.direction_id = "mirror".to_owned();
            unknown.direction_text = "mirror".to_owned();
            unknown.status_id = "paused".to_owned();
            assert_eq!(direction_label(&unknown), "mirror");
            assert_eq!(status_label(&unknown), "paused");
            unknown.status_id = "mystery".to_owned();
            unknown.status_text = "Mystery status".to_owned();
            assert_eq!(status_label(&unknown), "Mystery status");
        });
        assert_eq!(direction_label(&view.rows[0]), "上传");
    }
}

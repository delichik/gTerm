//! Shared Settings-style row/control helpers for the Session Editor and Folder
//! Editor. Mirrors the Settings dialog's tokens and layouts (label + short
//! description on the left, control on the right, same heights / radii /
//! colours / focus ring / selected state) without depending on Settings'
//! private state types.
//!
//! Every control is Host-owned: handlers only dispatch the caller's real
//! action; nothing here flips a value locally.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, Context, Div, FontWeight, MouseButton, Role, SharedString, Stateful,
    Toggled, Window,
};

use super::icons;
use super::shell::ShellView;
use super::theme::Theme;

/// Row click handler used by the shared controls.
pub(crate) type StyleClick = Rc<dyn Fn(&mut ShellView, &mut Window, &mut Context<ShellView>)>;
/// Choice handler receives the 0-based option index of the row.
pub(crate) type StyleChoiceClick =
    Rc<dyn Fn(&mut ShellView, usize, &mut Window, &mut Context<ShellView>)>;

/// One bordered surface that rows live in (same as Settings' group).
pub(crate) fn group(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_bg)
        .overflow_hidden()
}

/// Hairline divider between rows inside a group.
pub(crate) fn divider(theme: &Theme) -> Div {
    div().flex_none().h(px(1.0)).w_full().bg(theme.border)
}

/// Settings-style switch track (32x18, accent when on, knob right).
pub(crate) fn switch_control(theme: &Theme, on: bool) -> Div {
    div()
        .flex_none()
        .w(px(32.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .bg(if on { theme.accent } else { theme.control_bg })
        .border_1()
        .border_color(if on { theme.accent } else { theme.border })
        .flex()
        .flex_row()
        .items_center()
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .child(div().size(px(12.0)).rounded_full().bg(if on {
            theme.accent_text
        } else {
            theme.text_muted
        }))
}

/// Base row: label column on the left, control on the right. Callers append
/// the label column first and the control second through `.child(...)`.
pub(crate) fn base_row(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .text_color(theme.text_primary)
}

/// Left column: 13px title over an optional short description.
pub(crate) fn label_column(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    let description: SharedString = description.into();
    let mut col = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
        div()
            .text_size(px(13.0))
            .text_color(theme.text_primary)
            .child(title.into()),
    );
    if !description.is_empty() {
        col = col.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(description),
        );
    }
    col
}

/// Whole-row switch (Settings toggle row): `Role::Switch`, `aria_toggled`,
/// whole row clickable, focus ring on the row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn toggle_row(
    id: SharedString,
    aria_label: SharedString,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    on: bool,
    focused: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: StyleClick,
) -> Stateful<Div> {
    let mut row = div()
        .id(id)
        .role(Role::Switch)
        .aria_label(aria_label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label_column(title, description, theme))
        .child(switch_control(theme, on));
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    if enabled {
        row = row
            .cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        row = row.opacity(0.5).cursor_not_allowed();
    }
    row
}

/// Settings-style segmented track. `options` are `(label, selected)` in Host
/// order; clicking option `i` calls `on_select(this, i, window, cx)`.
pub(crate) fn choice_track(
    id_prefix: &str,
    options: &[(SharedString, bool)],
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_select: StyleChoiceClick,
) -> Div {
    let mut track = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_0p5()
        .flex_none()
        .p(px(2.0))
        .rounded_md()
        .bg(theme.control_bg);
    for (index, (label, selected)) in options.iter().enumerate() {
        let label = label.clone();
        let selected = *selected;
        let mut option = div()
            .id(SharedString::from(format!("{id_prefix}-option-{index}")))
            .role(Role::ListItem)
            .aria_label(label.clone())
            .aria_selected(selected)
            .flex()
            .items_center()
            .justify_center()
            .h(px(24.0))
            .px_2p5()
            .rounded(px(4.0))
            .text_xs()
            .text_color(if selected {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .when(selected, |el| {
                el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
            })
            .child(label);
        if enabled {
            let on_select = on_select.clone();
            option = option
                .cursor_pointer()
                .hover(move |style| style.text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        on_select(this, index, window, cx);
                    }),
                );
        } else {
            option = option.opacity(0.5).cursor_not_allowed();
        }
        track = track.child(option);
    }
    track
}

/// Row with label + description on the left and a segmented control on the
/// right (Settings choice row).
#[allow(clippy::too_many_arguments)]
pub(crate) fn choice_row(
    id_prefix: &str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    options: &[(SharedString, bool)],
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_select: StyleChoiceClick,
) -> Stateful<Div> {
    let track = choice_track(id_prefix, options, enabled, theme, cx, on_select);
    let mut row = div()
        .id(SharedString::from(format!("{id_prefix}-row")))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label_column(title, description, theme))
        .child(track);
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    row
}

/// Shared option pill styles for the segmented tracks (Settings tokens:
/// 24px high, 2.5 px x-padding, 4px radius, xs text; selected = accent_soft +
/// text_primary + SEMIBOLD, otherwise text_secondary, hover lifts only text).
fn choice_pill(
    id: SharedString,
    label: SharedString,
    selected: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: StyleClick,
) -> Stateful<Div> {
    let mut pill = div()
        .id(id)
        .role(Role::ListItem)
        .aria_label(label.clone())
        .aria_selected(selected)
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .h(px(24.0))
        .px_2p5()
        .rounded(px(4.0))
        .text_xs()
        .text_color(if selected {
            theme.text_primary
        } else {
            theme.text_secondary
        })
        .when(selected, |el| {
            el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
        })
        .child(div().min_w_0().truncate().child(label));
    if enabled {
        pill = pill
            .cursor_pointer()
            .hover(move |style| style.text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        pill = pill.opacity(0.5).cursor_not_allowed();
    }
    pill
}

/// Row whose right-hand control is a vertical segmented track of option pills
/// (used for longer option lists such as managed keys / proxy profiles, where
/// the same pill tokens stack instead of running off the row). Host owns the
/// selection; clicking option `i` calls `on_select(this, i, window, cx)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn choice_column_row(
    id_prefix: &str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    options: &[(SharedString, bool)],
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_select: StyleChoiceClick,
) -> Stateful<Div> {
    let mut track = div()
        .flex()
        .flex_col()
        .items_stretch()
        .gap_0p5()
        .flex_none()
        .max_w(px(300.0))
        .p(px(2.0))
        .rounded_md()
        .bg(theme.control_bg);
    for (index, (label, selected)) in options.iter().enumerate() {
        let on_select = on_select.clone();
        let click: StyleClick = Rc::new(move |this, window, cx| {
            on_select(this, index, window, cx);
        });
        track = track.child(choice_pill(
            SharedString::from(format!("{id_prefix}-option-{index}")),
            label.clone(),
            *selected,
            enabled,
            theme,
            cx,
            click,
        ));
    }
    let mut row = div()
        .id(SharedString::from(format!("{id_prefix}-row")))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label_column(title, description, theme))
        .child(track);
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    row
}

/// Square icon stepper button (Settings style). `None` renders a disabled
/// button without a click handler.
pub(crate) fn step_button(
    id: SharedString,
    icon_name: &'static str,
    aria_label: SharedString,
    click: Option<StyleClick>,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let enabled = click.is_some();
    let tint = if enabled {
        theme.text_primary
    } else {
        theme.text_disabled
    };
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .size(px(26.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(if focused && enabled {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.control_bg)
        .child(icons::icon(icon_name, icons::ICON_SM, tint));
    if let Some(click) = click {
        button = button
            .cursor_pointer()
            .hover(|style| style.bg(theme.control_hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    click(this, window, cx);
                }),
            );
    }
    button
}

/// Row with a title/description on the left and a bounded minus/value/plus
/// stepper on the right (Settings stepper row).
#[allow(clippy::too_many_arguments)]
pub(crate) fn stepper_row(
    id: &str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    display: impl Into<SharedString>,
    valid: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    minus: Option<StyleClick>,
    plus: Option<StyleClick>,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    let mut row = div()
        .id(SharedString::from(id.to_owned()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label_column(title.clone(), description, theme))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .flex_none()
                .child(step_button(
                    SharedString::from(format!("{id}-minus")),
                    "minus",
                    SharedString::from(format!("Decrease {title}")),
                    minus,
                    false,
                    theme,
                    cx,
                ))
                .child(
                    div()
                        .w(px(136.0))
                        .flex()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(if valid {
                            theme.text_primary
                        } else {
                            theme.text_muted
                        })
                        .child(display.into()),
                )
                .child(step_button(
                    SharedString::from(format!("{id}-plus")),
                    "plus",
                    SharedString::from(format!("Increase {title}")),
                    plus,
                    false,
                    theme,
                    cx,
                )),
        );
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    row
}

/// Settings-style labeled row with a caller-provided control on the right
/// (text inputs, dropdown triggers, read-only values). Keeps the right column
/// at a fixed width so inputs line up across rows.
#[allow(clippy::too_many_arguments)]
pub(crate) fn input_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    required: bool,
    control: impl IntoElement,
    focused: bool,
    theme: &Theme,
) -> Div {
    let title: SharedString = title.into();
    let description: SharedString = description.into();
    let mut title_row = div().flex().flex_row().items_center().gap_1().child(
        div()
            .text_size(px(13.0))
            .text_color(theme.text_primary)
            .child(title),
    );
    if required {
        title_row = title_row.child(div().text_xs().text_color(theme.critical).child("*"));
    }
    let mut left = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .flex_1()
        .min_w_0()
        .child(title_row);
    if !description.is_empty() {
        left = left.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(description),
        );
    }
    let mut row = base_row(theme).child(left).child(
        div()
            .flex_none()
            .w(px(300.0))
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .child(control),
    );
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    row
}

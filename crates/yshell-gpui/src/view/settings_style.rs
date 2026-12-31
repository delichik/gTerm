//! Shared form-page components for Settings, Session/Folder Editor and every
//! later settings/edit surface.
//!
//! The module keeps its historical name (`settings_style`) so existing view
//! modules do not churn imports, but it is the single visual vocabulary for
//! form pages: nav rail, page header, section cards, field rows, switches,
//! choice/input chrome, buttons and footer. It mirrors the `Ink & Paper`
//! tokens in `view::theme`; no module should re-invent these paddings/heights.
//!
//! Every control stays Host-owned: handlers only dispatch the caller's real
//! action; nothing here flips or persists a value locally.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, rgba, Context, Div, FontWeight, MouseButton, Role, SharedString, Stateful,
    Toggled, Window,
};

use super::icons;
use super::shell::ShellView;
use super::theme::Theme;

/// Width of the left navigation rail shared by all full-bleed form pages.
pub(crate) const FORM_NAV_WIDTH: f32 = 188.0;
/// Horizontal page padding for the header, scroll body and footer.
pub(crate) const FORM_PAGE_PAD_X: f32 = 28.0;
/// Control / button corner radius.
pub(crate) const FORM_RADIUS: f32 = 6.0;
/// Section card corner radius.
pub(crate) const FORM_CARD_RADIUS: f32 = 10.0;
/// Standard text/choice control height.
pub(crate) const FORM_CONTROL_H: f32 = 32.0;
/// Standard footer button height.
pub(crate) const FORM_BUTTON_H: f32 = 30.0;
/// Width of the right-hand control column on value rows.
pub(crate) const FORM_CONTROL_W: f32 = 280.0;

/// Row click handler used by the shared controls.
pub(crate) type StyleClick = Rc<dyn Fn(&mut ShellView, &mut Window, &mut Context<ShellView>)>;

/// One bordered section card: paper surface, hairline border, 10px radius.
pub(crate) fn group(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .rounded(px(FORM_CARD_RADIUS))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_bg)
        .overflow_hidden()
}

/// Hairline divider between rows inside a section card.
pub(crate) fn divider(theme: &Theme) -> Div {
    div().flex_none().h(px(1.0)).w_full().bg(theme.border)
}

/// Unified 36×20 switch track: accent when on, neutral control when off.
pub(crate) fn switch_control(theme: &Theme, on: bool) -> Div {
    switch_control_with_enabled(theme, on, true)
}

fn switch_control_with_enabled(theme: &Theme, on: bool, enabled: bool) -> Div {
    let (track, border, knob) = if !enabled {
        (theme.control_bg, theme.border, theme.text_disabled)
    } else if on {
        (theme.accent, theme.accent, theme.accent_text)
    } else {
        (theme.control_bg, theme.input_border, theme.text_muted)
    };
    div()
        .flex_none()
        .w(px(36.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded_full()
        .bg(track)
        .border_1()
        .border_color(border)
        .flex()
        .flex_row()
        .items_center()
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .child(div().size(px(14.0)).rounded_full().bg(knob))
}

/// Left label column: 13px title + optional single-line 12px muted helper.
fn label_column_colored(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    enabled: bool,
    theme: &Theme,
) -> Div {
    let description: SharedString = description.into();
    let mut col = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
        div()
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if enabled {
                theme.text_primary
            } else {
                theme.text_disabled
            })
            .child(title.into()),
    );
    if !description.is_empty() {
        col = col.child(
            div()
                .text_size(px(12.0))
                .text_color(if enabled {
                    theme.text_muted
                } else {
                    theme.text_disabled
                })
                .child(description),
        );
    }
    col
}

fn label_column(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    label_column_colored(title, description, true, theme)
}

/// Base row: label/helper left, control right, same padding everywhere.
fn base_row(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px(px(16.0))
        .py_2p5()
        .text_color(theme.text_primary)
}

/// Whole-row switch: `Role::Switch`, `aria_toggled`, row hit target and
/// focus border. Disabled rows use the disabled text tier and never hover.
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
        .aria_disabled(!enabled)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .flex_none()
        .px(px(16.0))
        .py_2p5()
        .child(label_column_colored(title, description, enabled, theme))
        .child(switch_control_with_enabled(theme, on, enabled));
    if focused {
        // The field control owns the focus box; the row only gets a soft wash
        // so focusing never draws a second rectangle around the same item.
        row = row.bg(theme.accent.opacity(0.06));
    }
    if enabled {
        row = row
            .cursor_pointer()
            .hover(move |style| style.bg(theme.hover_bg))
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
    } else {
        row = row.cursor_not_allowed();
    }
    row
}

/// Settings-style labeled row with a caller-provided control in a fixed
/// right-hand column. Inputs, selects, numeric fields and read-only values use
/// the same column so they line up across every page.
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
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(title),
    );
    if required {
        title_row = title_row.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.critical)
                .child("*"),
        );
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
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(description),
        );
    }
    let mut row = base_row(theme).child(left).child(
        div()
            .flex_none()
            .w(px(FORM_CONTROL_W))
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

/// Base of the 188px left rail shared by all form pages.
pub(crate) fn form_nav_rail(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(FORM_NAV_WIDTH))
        .h_full()
        .bg(theme.window_bg)
        .border_r_1()
        .border_color(theme.border)
        .px_3()
        .pt_4()
        .pb_3()
}

/// Rail header: one 16px semibold title with a muted icon. There is no
/// second page title inside the content area.
pub(crate) fn form_nav_header(
    title: impl Into<SharedString>,
    icon_name: &'static str,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .pb_4()
        .child(icons::icon(icon_name, icons::ICON_MD, theme.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.into()),
        )
}

/// Small group label above a cluster of nav items (应用 / 访问 / 系统).
pub(crate) fn form_nav_group_label(label: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .px_2()
        .pt_3()
        .pb_1()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(label.into())
}

/// One 34px nav item with a 2px accent marker when selected. Callers attach
/// the click handler; disabled items get the disabled tier and no hover.
#[allow(clippy::too_many_arguments)]
pub(crate) fn form_nav_item(
    id: SharedString,
    label: impl Into<SharedString>,
    icon_name: &'static str,
    selected: bool,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let icon_tint = if !enabled {
        theme.text_disabled
    } else if selected {
        theme.accent
    } else {
        theme.text_muted
    };
    let mut item =
        div()
            .id(id)
            .role(Role::ListItem)
            .aria_label(label.clone())
            .aria_selected(selected)
            .aria_disabled(!enabled)
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .w_full()
            .flex_none()
            .h(px(34.0))
            .mb(px(2.0))
            .px_2()
            .rounded(px(FORM_RADIUS))
            .text_size(px(13.0))
            .text_color(if !enabled {
                theme.text_disabled
            } else if selected {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .when(selected && enabled, |el| {
                el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
            })
            .child(div().w(px(2.0)).h(px(14.0)).flex_none().rounded_full().bg(
                if selected && enabled {
                    theme.accent
                } else {
                    rgba(0x00000000)
                },
            ))
            .child(icons::icon(icon_name, icons::ICON_SM, icon_tint))
            .child(div().flex_1().min_w_0().truncate().child(label));
    if !enabled {
        item = item.cursor_not_allowed();
    } else {
        let hover_bg = theme.hover_bg;
        let accent_soft = theme.accent_soft;
        let text_primary = theme.text_primary;
        item = item.cursor_pointer().hover(move |style| {
            style
                .bg(if selected { accent_soft } else { hover_bg })
                .text_color(text_primary)
        });
    }
    item
}

/// Page header for the right content column: 22px title, optional one-line
/// description, shared 28px page inset.
pub(crate) fn form_page_header(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    let description: SharedString = description.into();
    let mut header = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .flex_none()
        .w_full()
        .px(px(FORM_PAGE_PAD_X))
        .pt(px(24.0))
        .pb_4()
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title.into()),
        );
    if !description.is_empty() {
        header = header.child(
            div()
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child(description),
        );
    }
    header
}

/// Section heading outside a card + the card itself. Keeps every form page
/// on the same hierarchy: section label → card → rows.
pub(crate) fn form_section(
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    card: impl IntoElement,
    theme: &Theme,
) -> Div {
    let hint: SharedString = hint.into();
    let mut heading = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .flex_none()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(title.into()),
        );
    if !hint.is_empty() {
        heading = heading.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(theme.text_muted)
                .child(hint),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .flex_none()
        .child(heading)
        .child(card)
}

/// Scrollable page body: 28px inset, 16px gap between sections.
pub(crate) fn form_content_body(id: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_col()
        .gap_4()
        .flex_1()
        .min_h_0()
        .w_full()
        .px(px(FORM_PAGE_PAD_X))
        .pb_6()
        .overflow_y_scroll()
}

/// Bottom action bar shared by all form pages.
pub(crate) fn form_footer(theme: &Theme) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .w_full()
        .px(px(FORM_PAGE_PAD_X))
        .py(px(12.0))
        .border_t_1()
        .border_color(theme.border)
}

/// 32px-high framed control surface (inputs, dropdown triggers, read-only
/// value boxes). Callers attach id/role/listeners and their text children.
pub(crate) fn form_control_surface(theme: &Theme, focused: bool) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .h(px(FORM_CONTROL_H))
        .px(px(10.0))
        .rounded(px(FORM_RADIUS))
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .bg(theme.input_bg)
}

/// Visual tone of a shared form button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormButtonTone {
    Primary,
    Secondary,
    Danger,
}

/// Shared 30px form action button: primary accent fill, neutral secondary or
/// tonal danger. Disabled buttons keep the disabled text tier and no hover.
#[allow(clippy::too_many_arguments)]
pub(crate) fn form_button(
    id: SharedString,
    label: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    tone: FormButtonTone,
    focused: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let aria_label: SharedString = aria_label.into();
    let hover = theme.control_hover_bg;
    let hover_primary = theme.accent_hover;
    let hover_danger = theme.critical.opacity(0.2);
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .aria_disabled(!enabled)
        .h(px(FORM_BUTTON_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.0))
        .rounded(px(FORM_RADIUS))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label);
    if !enabled {
        button = button
            .bg(theme.control_bg)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text_disabled)
            .cursor_not_allowed();
        return button;
    }
    button = match tone {
        FormButtonTone::Primary => button
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(move |style| style.bg(hover_primary)),
        FormButtonTone::Secondary => button
            .bg(theme.control_bg)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text_secondary)
            .hover(move |style| style.bg(hover).text_color(theme.text_primary)),
        FormButtonTone::Danger => button
            .bg(theme.critical.opacity(0.12))
            .border_1()
            .border_color(theme.critical.opacity(0.45))
            .text_color(theme.critical)
            .hover(move |style| style.bg(hover_danger)),
    };
    if focused {
        button = button.border_1().border_color(theme.focus_ring);
    }
    button
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_click(cx.listener(move |this, _ev, window, cx| {
            cx.stop_propagation();
            on_click(this, window, cx);
        }))
}

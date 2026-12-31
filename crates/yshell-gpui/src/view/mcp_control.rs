//! MCP consent dialog + AI-control indicators for the GPUI shell.
//!
//! The Host owns the MCP control lock and the consent state
//! ([`crate::view::ShellState::mcp_controlling`] and
//! [`crate::view::ShellState::mcp_consent_visible`] are pure projections;
//! nothing here optimistically closes the dialog or invents Host state). This
//! module contributes:
//!
//! * the modal consent overlay (`mcp_consent_visible`): shows the requesting
//!   agent harness (name + icon), the exact target session, what allowing
//!   grants, and the Host-projected reuse/timeout policy on the shared Ink &
//!   Paper floating card (`view::dialog_style`): 12px radius, `overlay_bg`,
//!   `menu_border`, soft shadow, 24px padding, 34px agent badge, 19px title
//!   and 30px Reject/Allow actions. Safe default focus is **Reject**; Esc or a
//!   scrim click rejects, Enter/Space only activate the focused button (so
//!   Enter never grants by default), and Tab/Shift+Tab walk Reject ↔ Allow.
//!   There is no "Don't ask again" checkbox: approval reuse is session-scoped
//!   and governed by the Host policy. Granting sends the real Host
//!   `resolve_mcp_consent([accept, false])` call; the dialog stays until the
//!   Host projection drops `mcp_consent_visible`.
//! * the status-bar "{agent} controlling — Exit" chip (`mcp_controlling`): a
//!   22px neutral pill (14px avatar, close glyph, `focus_ring` when focused)
//!   that is a real button (also a chrome-ring stop so F6 + Enter exits without
//!   a mouse) and sends the Host `exit_mcp_control` call.
//! * the static terminal-workspace control indicator: a restrained top accent
//!   line plus a small top-right badge with the agent avatar/name. It is purely
//!   visual and pointer-transparent (single pane and split workspace); no
//!   gradients, no breathing animation and no occluder.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, px, AnyElement, Context, Div, FontWeight, IntoElement, MouseButton,
    ObjectFit, RenderImage, Role, SharedString, Stateful,
};

use crate::assets;

use super::accessibility;
use super::dialog_style;
use super::i18n;
use super::icons;
use super::settings_style;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::theme::Theme;

/// While a consent decision is in flight, repeated clicks/keys are ignored for
/// this long. The Host projection normally hides the dialog far sooner; the
/// timeout only exists so a failed Host UI call can never strand the dialog
/// with a permanently disabled button.
pub const CONSENT_RETRY_WINDOW: Duration = Duration::from_secs(2);

/// Only decode compact Host-provided avatars; reject huge payloads so a frame
/// can never spend unbounded time or memory on an icon.
const MAX_AGENT_ICON_DATA_BASE64_LEN: usize = 256 * 1024;

/// Upper bound of the thread-local decoded-avatar cache.
const MAX_AGENT_ICON_CACHE_ENTRIES: usize = 8;

/// Visual/keyboard focus of the consent dialog. The default is the safe
/// choice: **Reject**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum McpConsentFocus {
    #[default]
    Reject,
    Allow,
}

impl McpConsentFocus {
    /// Next control in Tab order: Reject ↔ Allow.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            McpConsentFocus::Reject => McpConsentFocus::Allow,
            McpConsentFocus::Allow => McpConsentFocus::Reject,
        }
    }

    /// Previous control in Tab order (Shift+Tab): Reject ↔ Allow.
    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            McpConsentFocus::Reject => McpConsentFocus::Allow,
            McpConsentFocus::Allow => McpConsentFocus::Reject,
        }
    }
}

/// View-local state of the Host-driven consent dialog (focus +
/// duplicate-submit guard). Reset whenever the Host reports the dialog closed,
/// so the next request always starts on Reject.
#[derive(Debug, Clone, Default)]
pub struct McpConsentUi {
    pub focus: McpConsentFocus,
    submitted_at: Option<Instant>,
}

impl McpConsentUi {
    /// Fresh dialog state (safe default: Reject focused).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Record that a decision was sent to the Host. Repeated activations inside
    /// [`CONSENT_RETRY_WINDOW`] are ignored.
    pub fn note_submitted(&mut self) {
        self.submitted_at = Some(Instant::now());
    }

    /// Whether a decision is currently in flight (duplicate-submit guard).
    #[must_use]
    pub fn submitting(&self, now: Instant) -> bool {
        self.submitted_at
            .is_some_and(|at| now.saturating_duration_since(at) < CONSENT_RETRY_WINDOW)
    }
}

/// What one keydown on the consent dialog means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpConsentKeyAction {
    /// Not a consent-dialog key (still swallowed while the dialog is visible).
    None,
    /// Esc, or Enter/Space on the focused Reject button.
    Reject,
    /// Enter/Space on the focused Allow button.
    Accept,
    /// Tab / Shift+Tab moved the focus ring.
    Focus(McpConsentFocus),
}

/// Pure key mapping for the consent dialog. Only unmodified keys (Shift is
/// allowed for Shift+Tab) are interpreted; everything else is swallowed by the
/// caller and never reaches the terminal/Quick Connect/menus behind it.
#[must_use]
pub fn consent_key_action(
    key: &str,
    control: bool,
    alt: bool,
    shift: bool,
    platform: bool,
    focus: McpConsentFocus,
) -> McpConsentKeyAction {
    if control || alt || platform {
        return McpConsentKeyAction::None;
    }
    match key {
        "escape" | "esc" => McpConsentKeyAction::Reject,
        "tab" => McpConsentKeyAction::Focus(if shift {
            focus.previous()
        } else {
            focus.next()
        }),
        "enter" | "return" | "space" => match focus {
            McpConsentFocus::Reject => McpConsentKeyAction::Reject,
            McpConsentFocus::Allow => McpConsentKeyAction::Accept,
        },
        _ => McpConsentKeyAction::None,
    }
}

/// Display-only information the Host projects for the current consent request.
/// Every value comes from [`crate::view::ShellState`]; nothing here invents
/// policy numbers or target identity.
#[derive(Debug, Clone, Copy)]
pub struct McpConsentPresentation<'a> {
    /// `"control"`, `"create"` or `"duplicate"`.
    pub kind: &'a str,
    pub agent_name: &'a str,
    pub agent_icon: &'a str,
    pub target_title: &'a str,
    pub target_detail: &'a str,
    pub grant_minutes: u32,
    pub timeout_secs: u32,
    pub timeout_allow: bool,
}

/// Localized fallback for an empty Host-projected agent name.
#[must_use]
pub fn consent_agent_name(agent_name: &str) -> String {
    let trimmed = agent_name.trim();
    if trimmed.is_empty() {
        i18n::t("AI agent").to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Localized label for the request kind (`control` / `create` / `duplicate`).
/// Unknown or empty values fall back to the generic control request.
#[must_use]
pub fn consent_kind_label(kind: &str) -> &'static str {
    match kind.trim() {
        "create" => i18n::t("Create session request"),
        "duplicate" => i18n::t("Duplicate session request"),
        _ => i18n::t("Control request"),
    }
}

/// Target-session heading; never empty (localized fallback).
#[must_use]
pub fn consent_target_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        i18n::t("This session").to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Target-session detail (`user@host:port`, or a local session); empty falls
/// back to the localized "Local" label.
#[must_use]
pub fn consent_target_detail(detail: &str) -> String {
    let trimmed = detail.trim();
    if trimmed.is_empty() {
        i18n::t("Local").to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Counted sentence with a localized prefix and suffix. English needs spaces
/// around the number; Chinese punctuation already carries its own spacing.
fn format_counted(prefix: &str, count: u32, suffix: &str) -> String {
    if i18n::is_english() {
        format!("{prefix} {count} {suffix}")
    } else {
        format!("{prefix}{count}{suffix}")
    }
}

/// Reuse rule text for the Host-projected `grant_minutes`.
#[must_use]
pub fn consent_reuse_copy(minutes: u32) -> String {
    format_counted(
        i18n::t("Approval reuse:"),
        minutes,
        i18n::t("minutes for this conversation and session, even after control is released."),
    )
}

/// Timeout rule text for the Host-projected seconds and auto-allow flag.
#[must_use]
pub fn consent_timeout_copy(seconds: u32, allow: bool) -> String {
    let suffix = if allow {
        i18n::t("seconds, the request is automatically allowed.")
    } else {
        i18n::t("seconds, the request is automatically rejected.")
    };
    format_counted(i18n::t("If no choice is made in"), seconds, suffix)
}

/// The two rule lines (reuse + timeout) shown under the capability note.
#[must_use]
pub fn consent_rules(presentation: &McpConsentPresentation<'_>) -> Vec<String> {
    vec![
        consent_reuse_copy(presentation.grant_minutes),
        consent_timeout_copy(presentation.timeout_secs, presentation.timeout_allow),
    ]
}

/// Corner-badge label: the agent's name when the Host projects one, otherwise
/// the generic "AI control" phrase.
#[must_use]
pub fn control_badge_label(agent_name: &str) -> String {
    let name = agent_name.trim();
    if name.is_empty() {
        i18n::t("AI control").to_owned()
    } else {
        name.to_owned()
    }
}

/// Status-bar label: `{agent} is controlling — Exit`, or the localized generic
/// fallback when the Host has no agent name.
#[must_use]
pub fn status_bar_label(agent_name: &str) -> String {
    let name = agent_name.trim();
    if name.is_empty() {
        format!("{} — {}", i18n::t("AI control"), i18n::t("Exit"))
    } else {
        format!(
            "{} {} — {}",
            name,
            i18n::t("is controlling"),
            i18n::t("Exit")
        )
    }
}

/// `[A-Za-z0-9_-]{1,32}`: the only icon names the Host may reference as an
/// embedded asset name.
fn simple_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn known_embedded_icon(name: &str) -> Option<&'static str> {
    if simple_icon_name(name) {
        assets::icon_names().find(|known| *known == name)
    } else {
        None
    }
}

/// Embedded icon fallback for a Host-projected icon name. Unknown names and
/// empty values use the existing embedded `code` glyph; no new SVG is added.
fn embedded_agent_icon_name(agent_icon: &str) -> &'static str {
    known_embedded_icon(agent_icon.trim()).unwrap_or("code")
}

/// Body of a `data:image/...;base64,` icon, if the URI is a compact image data
/// URI. Only local decoding happens; nothing is fetched.
fn agent_icon_data_uri(agent_icon: &str) -> Option<&str> {
    let trimmed = agent_icon.trim();
    let rest = trimmed.strip_prefix("data:")?;
    let (meta, body) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    let subtype = mime.strip_prefix("image/")?;
    if subtype.is_empty()
        || subtype.len() > 32
        || !subtype
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let body = body.trim();
    if body.is_empty() || body.len() > MAX_AGENT_ICON_DATA_BASE64_LEN {
        return None;
    }
    Some(body)
}

/// A bare base64 image payload (without the `data:` prefix), bounded in size.
/// Known embedded icon names win over base64 interpretation.
fn raw_base64_icon(agent_icon: &str) -> Option<&str> {
    let trimmed = agent_icon.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_AGENT_ICON_DATA_BASE64_LEN {
        return None;
    }
    if known_embedded_icon(trimmed).is_some() {
        return None;
    }
    if trimmed
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        Some(trimmed)
    } else {
        None
    }
}

thread_local! {
    /// Decoded Host avatars, keyed by the projected icon string. Failed
    /// decodes are cached as `None` too so a repaint never retries them.
    static AGENT_ICON_CACHE: RefCell<Vec<(String, Option<Arc<RenderImage>>)>> =
        const { RefCell::new(Vec::new()) };
}

fn cached_agent_image(agent_icon: &str, raw_base64: &str) -> Option<Arc<RenderImage>> {
    AGENT_ICON_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, image)) = cache.iter().find(|(key, _)| key.as_str() == agent_icon) {
            return image.clone();
        }
        let decoded = super::plugin_ui::decode_png_base64(raw_base64).ok();
        if cache.len() >= MAX_AGENT_ICON_CACHE_ENTRIES {
            cache.remove(0);
        }
        cache.push((agent_icon.to_owned(), decoded.clone()));
        decoded
    })
}

fn decoded_agent_image(agent_icon: &str) -> Option<Arc<RenderImage>> {
    let trimmed = agent_icon.trim();
    let raw = agent_icon_data_uri(trimmed).or_else(|| raw_base64_icon(trimmed))?;
    cached_agent_image(trimmed, raw)
}

/// Small avatar for the Host-projected agent icon: a data-URL/raw base64 image
/// decoded locally, a known embedded icon, or the `code` fallback. Images are
/// cached per thread so a repaint never decodes the same icon twice.
fn agent_avatar(theme: &Theme, agent_icon: &str, size: f32) -> AnyElement {
    let inner: AnyElement = if let Some(image) = decoded_agent_image(agent_icon) {
        img(image)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        let glyph = if size <= 16.0 { 10.0 } else { size * 0.6 };
        icons::icon(
            embedded_agent_icon_name(agent_icon),
            glyph,
            theme.text_secondary,
        )
        .into_any_element()
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded_md()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.control_bg)
        .border_1()
        .border_color(theme.border)
        .child(inner)
        .into_any_element()
}

/// 34px rounded agent badge for the consent header: the Host-projected avatar
/// (decoded data-URI/raw base64 image, known embedded icon or the `code`
/// fallback) on the accent-soft tile shared with the accent tone of
/// [`dialog_style::header_badge`]. Decoded images stay cached per thread.
fn consent_agent_badge(theme: &Theme, agent_icon: &str) -> AnyElement {
    let inner: AnyElement = if let Some(image) = decoded_agent_image(agent_icon) {
        img(image)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    } else {
        icons::icon(embedded_agent_icon_name(agent_icon), 16.0, theme.accent).into_any_element()
    };
    div()
        .flex_none()
        .size(px(34.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(theme.accent.opacity(0.28))
        .bg(theme.accent_soft)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

/// Modal Host-driven MCP consent dialog, painted last in the main window so it
/// covers every other overlay. Rendered as the shared Ink & Paper floating card
/// (`dialog_style::modal_card`: 12px radius, `overlay_bg`, `menu_border`,
/// `shadow_lg`, 24px padding) with a 34px agent badge, a 19px title, a 32px
/// target-session field and 30px Reject/Allow actions. Left-click on the scrim
/// takes the same safe path as Esc (Reject); right/middle clicks and wheel
/// input are swallowed. The caller gates on `state.mcp_consent_visible`.
pub fn consent_overlay(
    theme: &Theme,
    ui: &McpConsentUi,
    submitting: bool,
    presentation: &McpConsentPresentation<'_>,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let title = i18n::t("Allow AI control of this session");
    let focus = ui.focus;

    let agent_name = consent_agent_name(presentation.agent_name);
    let target_title = consent_target_title(presentation.target_title);
    let target_detail = consent_target_detail(presentation.target_detail);

    // Header: 34px agent badge + 19px title + `{agent} · {kind}` line, plus a
    // 24px ghost close on the right. Closing takes the same safe path as
    // Reject; it is mouse-only, so Tab still only walks Reject ↔ Allow.
    let close_button = div()
        .id("mcp-consent-close")
        .role(Role::Button)
        .aria_label(i18n::t("Reject this request"))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .text_color(theme.text_muted)
        .hover(|style| {
            style
                .bg(theme.control_hover_bg)
                .text_color(theme.text_primary)
        })
        .when(submitting, |el| el.opacity(0.6))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_submit(false, window, cx);
            }),
        )
        .child(icons::icon("close", 14.0, theme.text_muted));
    let close_button =
        accessibility::with_tooltip(close_button, i18n::t("Reject this request"), theme);

    let header = div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(consent_agent_badge(theme, presentation.agent_icon))
        .child(dialog_style::header_text(
            title,
            format!("{agent_name} · {}", consent_kind_label(presentation.kind)),
            theme,
        ))
        .child(close_button);

    // Target session: the shared 32px read-only control surface. Empty Host
    // values fall back to the localized defaults above.
    let target_field = settings_style::form_control_surface(theme, false)
        .child(icons::icon("terminal", 14.0, theme.text_muted))
        .child(
            div()
                .flex_none()
                .max_w(px(200.0))
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(SharedString::from(target_title)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(SharedString::from(target_detail)),
        );
    let target = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .w_full()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(i18n::t("Target session")),
        )
        .child(target_field);

    // Capability boundary + Host reuse/timeout policy share one quiet group.
    let capabilities = div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .w_full()
        .child(
            div()
                .flex_none()
                .mt(px(2.0))
                .child(icons::icon("shield", 14.0, theme.text_muted)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child(i18n::t(
                    "While allowed, the agent can view this terminal, type keys, and transfer files. It cannot fill passwords, confirm host keys, or control other sessions.",
                )),
        );

    let mut rules = div().flex().flex_col().gap_1().w_full();
    for rule in consent_rules(presentation) {
        rules = rules.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_1p5()
                .w_full()
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child("•"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(rule)),
                ),
        );
    }

    let info_group = settings_style::group(theme)
        .p(px(12.0))
        .gap_2()
        .child(capabilities)
        .child(settings_style::divider(theme))
        .child(rules);

    // "Reject" is the quiet tonal secondary action; "Allow" is the accent
    // primary. Both reuse the shared 30px `form_button` (6px radius, 13px
    // semibold, focus ring on the border) and keep the 2s duplicate-submit
    // guard in `mcp_consent_submit`; while a decision is in flight they only
    // dim, so a failed Host call can never strand the dialog.
    let reject_button = settings_style::form_button(
        SharedString::from("mcp-consent-reject"),
        i18n::t("Reject"),
        i18n::t("Reject"),
        settings_style::FormButtonTone::Secondary,
        focus == McpConsentFocus::Reject,
        true,
        theme,
        cx,
        |this, window, cx| this.mcp_consent_submit(false, window, cx),
    )
    .when(submitting, |el| el.opacity(0.6));
    let reject_button =
        accessibility::with_tooltip(reject_button, i18n::t("Reject this request"), theme);

    let allow_button = settings_style::form_button(
        SharedString::from("mcp-consent-allow"),
        i18n::t("Allow"),
        i18n::t("Allow"),
        settings_style::FormButtonTone::Primary,
        focus == McpConsentFocus::Allow,
        true,
        theme,
        cx,
        |this, window, cx| this.mcp_consent_submit(true, window, cx),
    )
    .when(submitting, |el| el.opacity(0.6));
    let allow_button =
        accessibility::with_tooltip(allow_button, i18n::t("Allow for this session"), theme);

    let footer = dialog_style::modal_actions()
        .child(reject_button)
        .child(allow_button);

    let card = dialog_style::modal_card(theme)
        .id("mcp-consent-card")
        .role(Role::Dialog)
        .aria_label(title)
        .occlude()
        .w(px(500.0))
        .max_w_full()
        .p(px(dialog_style::DIALOG_PAD))
        .gap_4()
        // Clicks inside the card never count as a scrim click (which rejects).
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .child(header)
        .child(target)
        .child(info_group)
        .child(footer);

    div()
        .id("mcp-consent-scrim")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme.scrim)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_submit(false, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_scroll(cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
        .child(card)
}

/// Status-bar chip while AI holds MCP control. The whole chip is a button that
/// sends the real Host `exit_mcp_control` call; it is also a chrome-ring stop
/// (`ChromeStop::StatusMcpExit`), so F6 + Enter exits via keyboard. It follows
/// the §24 status-bar language: a 22px neutral pill (`control_bg` + hairline
/// border, `focus_ring` when focused) with a 14px agent avatar, the
/// `{agent} is controlling — Exit` label and a trailing close glyph (no accent
/// wash or accent border).
pub fn status_bar_chip(
    theme: &Theme,
    focused: bool,
    agent_name: &str,
    agent_icon: &str,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let label = status_bar_label(agent_name);
    let aria = SharedString::from(i18n::t("End AI control"));
    let chip = div()
        .id("status-mcp-controlling")
        .role(Role::Button)
        .aria_label(aria.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .flex_none()
        .h(px(22.0))
        .px(px(8.0))
        .rounded_full()
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.control_bg)
        .text_size(px(11.5))
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(theme.control_hover_bg)
                .text_color(theme.text_primary)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.dispatch(
                    ShellAction::HostUiCall {
                        method: "exit_mcp_control",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
            }),
        )
        .child(agent_avatar(theme, agent_icon, 14.0))
        .child(SharedString::from(label))
        .child(icons::icon("close", 12.0, theme.text_secondary));
    accessibility::with_tooltip(chip, aria, theme)
}

/// Terminal-workspace AI-control indicator: a static 2px accent line along the
/// top edge plus a small top-right capsule with the agent avatar and name.
///
/// The outer element is a paint-only absolute overlay with no listeners, no
/// hover style and no occluder: pointer, wheel, IME and keyboard routing stay
/// exactly as they were. It sits inside the workspace (single pane) or the
/// split-workspace root, so both layouts get the same restrained indicator and
/// use distinct ids. No gradient and no animation are attached.
pub fn controlling_indicator(
    theme: &Theme,
    agent_name: &str,
    agent_icon: &str,
    split: bool,
) -> AnyElement {
    let id = if split {
        "mcp-control-indicator-split"
    } else {
        "mcp-control-indicator-single"
    };
    let badge_id = if split {
        "mcp-control-badge-split"
    } else {
        "mcp-control-badge-single"
    };

    let frame = div().id(id).absolute().inset_0().size_full().child(
        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .h(px(2.0))
            .bg(theme.accent)
            .opacity(0.55),
    );

    let badge = div()
        .id(badge_id)
        .role(Role::Status)
        .aria_label(i18n::t("AI is controlling a terminal"))
        .absolute()
        .top(px(8.0))
        .right(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .py(px(2.0))
        .px_2()
        .rounded_full()
        .bg(theme.overlay_bg)
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_primary)
        .child(agent_avatar(theme, agent_icon, 16.0))
        .child(SharedString::from(control_badge_label(agent_name)));

    div()
        .absolute()
        .inset_0()
        .size_full()
        .child(frame)
        .child(badge)
        .into_any_element()
}

/// The Host `resolve_mcp_consent` `HostArg`s for one decision.
///
/// The Host still accepts `[accept, dont_ask_again]`, but the dialog no longer
/// persists a global auto-approval: the second argument is always `false`, so
/// Reject is `[false, false]` and Allow is `[true, false]`. Session-scoped
/// reuse is governed by the Host grant/timeout policy instead.
#[must_use]
pub fn consent_host_args(accept: bool) -> Vec<HostArg> {
    vec![HostArg::Bool(accept), HostArg::Bool(false)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_presentation(timeout_allow: bool) -> McpConsentPresentation<'static> {
        McpConsentPresentation {
            kind: "control",
            agent_name: "Claude",
            agent_icon: "code",
            target_title: "prod-web",
            target_detail: "ops@example.com:22",
            grant_minutes: 45,
            timeout_secs: 20,
            timeout_allow,
        }
    }

    #[test]
    fn focus_cycles_between_reject_and_allow() {
        assert_eq!(McpConsentFocus::default(), McpConsentFocus::Reject);
        let mut f = McpConsentFocus::Reject;
        f = f.next();
        assert_eq!(f, McpConsentFocus::Allow);
        f = f.next();
        assert_eq!(f, McpConsentFocus::Reject);
        assert_eq!(McpConsentFocus::Reject.previous(), McpConsentFocus::Allow);
        assert_eq!(McpConsentFocus::Allow.previous(), McpConsentFocus::Reject);
    }

    #[test]
    fn escape_rejects_and_enter_only_activates_the_focused_button() {
        use McpConsentKeyAction as K;
        let key = |key: &str, shift: bool, focus: McpConsentFocus| {
            consent_key_action(key, false, false, shift, false, focus)
        };
        // Default focus: Enter/Space rejects, never grants.
        assert_eq!(key("enter", false, McpConsentFocus::Reject), K::Reject);
        assert_eq!(key("space", false, McpConsentFocus::Reject), K::Reject);
        assert_eq!(key("escape", false, McpConsentFocus::Allow), K::Reject);
        // Allow only grants after the user moved focus to it.
        assert_eq!(key("enter", false, McpConsentFocus::Allow), K::Accept);
        assert_eq!(key("space", false, McpConsentFocus::Allow), K::Accept);
        assert_eq!(
            key("tab", false, McpConsentFocus::Reject),
            K::Focus(McpConsentFocus::Allow)
        );
        assert_eq!(
            key("tab", true, McpConsentFocus::Reject),
            K::Focus(McpConsentFocus::Allow)
        );
        assert_eq!(
            key("tab", false, McpConsentFocus::Allow),
            K::Focus(McpConsentFocus::Reject)
        );
        assert_eq!(
            key("tab", true, McpConsentFocus::Allow),
            K::Focus(McpConsentFocus::Reject)
        );
        // Modified chords and printable typing never trigger an action.
        assert_eq!(key("s", false, McpConsentFocus::Allow), K::None);
        assert_eq!(
            consent_key_action("enter", true, false, false, false, McpConsentFocus::Allow),
            K::None
        );
        assert_eq!(
            consent_key_action("enter", false, true, false, false, McpConsentFocus::Allow),
            K::None
        );
    }

    #[test]
    fn host_args_never_persist_global_auto_approval() {
        assert_eq!(
            consent_host_args(true),
            vec![HostArg::Bool(true), HostArg::Bool(false)]
        );
        assert_eq!(
            consent_host_args(false),
            vec![HostArg::Bool(false), HostArg::Bool(false)]
        );
    }

    #[test]
    fn duplicate_submit_guard_expires_so_a_failed_call_can_retry() {
        let mut ui = McpConsentUi::default();
        assert!(!ui.submitting(Instant::now()));
        ui.note_submitted();
        assert!(ui.submitting(Instant::now()));
        assert!(ui.submitting(Instant::now() + CONSENT_RETRY_WINDOW / 2));
        assert!(!ui.submitting(Instant::now() + CONSENT_RETRY_WINDOW));
        ui.reset();
        assert!(!ui.submitting(Instant::now()));
        assert_eq!(ui.focus, McpConsentFocus::Reject);
    }

    #[test]
    fn agent_target_and_badge_labels_fall_back_to_localized_defaults() {
        assert_eq!(consent_agent_name("  "), i18n::t("AI agent"));
        assert_eq!(consent_agent_name(" Claude "), "Claude");
        assert_eq!(consent_target_title(""), i18n::t("This session"));
        assert_eq!(consent_target_title(" prod-web "), "prod-web");
        assert_eq!(consent_target_detail(""), i18n::t("Local"));
        assert_eq!(
            consent_target_detail("ops@example.com:22"),
            "ops@example.com:22"
        );
        assert_eq!(control_badge_label(""), i18n::t("AI control"));
        assert_eq!(control_badge_label(" Claude "), "Claude");
    }

    #[test]
    fn kind_labels_map_host_request_kinds() {
        assert_eq!(consent_kind_label("control"), i18n::t("Control request"));
        assert_eq!(
            consent_kind_label(" create "),
            i18n::t("Create session request")
        );
        assert_eq!(
            consent_kind_label("duplicate"),
            i18n::t("Duplicate session request")
        );
        assert_eq!(consent_kind_label(""), i18n::t("Control request"));
        assert_eq!(consent_kind_label("unknown"), i18n::t("Control request"));
    }

    #[test]
    fn rule_bullets_use_host_minutes_seconds_and_timeout_outcome() {
        let deny = sample_presentation(false);
        let rules = consent_rules(&deny);
        assert_eq!(rules.len(), 2);
        assert!(rules[0].contains("45"));
        assert!(rules[0].contains(i18n::t("Approval reuse:")));
        assert!(rules[0].contains(i18n::t(
            "minutes for this conversation and session, even after control is released."
        )));
        assert!(rules[1].contains("20"));
        assert!(rules[1].contains(i18n::t("seconds, the request is automatically rejected.")));
        assert!(!rules[1].contains(i18n::t("seconds, the request is automatically allowed.")));

        let allow = sample_presentation(true);
        let rules = consent_rules(&allow);
        assert!(rules[1].contains("20"));
        assert!(rules[1].contains(i18n::t("seconds, the request is automatically allowed.")));
        assert!(!rules[1].contains(i18n::t("seconds, the request is automatically rejected.")));
        assert_ne!(
            consent_timeout_copy(20, false),
            consent_timeout_copy(20, true)
        );
        assert!(consent_timeout_copy(7, false).contains("7"));
        assert!(consent_reuse_copy(90).contains("90"));
    }

    #[test]
    fn status_bar_label_uses_agent_name_or_generic_fallback() {
        let named = status_bar_label("Claude");
        assert!(named.contains("Claude"));
        assert!(named.contains(i18n::t("is controlling")));
        assert!(named.contains(i18n::t("Exit")));
        let fallback = status_bar_label("  ");
        assert!(fallback.contains(i18n::t("AI control")));
        assert!(fallback.contains(i18n::t("Exit")));
        assert!(!fallback.contains(i18n::t("is controlling")));
    }

    #[test]
    fn agent_icon_data_uri_is_extracted_and_bounded() {
        assert_eq!(
            agent_icon_data_uri("data:image/png;base64,QUJD"),
            Some("QUJD")
        );
        assert_eq!(
            agent_icon_data_uri("  data:image/webp;base64, QUJD  "),
            Some("QUJD")
        );
        assert_eq!(agent_icon_data_uri("QUJD"), None);
        assert_eq!(agent_icon_data_uri("data:text/plain;base64,QUJD"), None);
        assert_eq!(agent_icon_data_uri("data:image/png;base64,"), None);
        let huge = format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_AGENT_ICON_DATA_BASE64_LEN + 1)
        );
        assert_eq!(agent_icon_data_uri(&huge), None);
    }

    #[test]
    fn agent_icon_falls_back_to_embedded_code_icon() {
        assert_eq!(embedded_agent_icon_name("terminal"), "terminal");
        assert_eq!(embedded_agent_icon_name(" code "), "code");
        assert_eq!(embedded_agent_icon_name(""), "code");
        assert_eq!(embedded_agent_icon_name("not-a-real-icon"), "code");
        assert_eq!(embedded_agent_icon_name("bad icon!"), "code");
        let too_long = "a".repeat(33);
        assert_eq!(embedded_agent_icon_name(&too_long), "code");
        assert_eq!(raw_base64_icon("terminal"), None);
        assert_eq!(raw_base64_icon("QUJD"), Some("QUJD"));
        assert!(raw_base64_icon(&"A".repeat(MAX_AGENT_ICON_DATA_BASE64_LEN + 1)).is_none());
    }
}

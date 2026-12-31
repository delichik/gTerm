//! Shared motion layer for the GPUI shell (Stage E / task-88).
//!
//! One place for the motion tokens and the enter helpers used by every
//! in-shell surface (dock panels, popup/context menus, Quick Connect) and by
//! the native tool-window content host. The vocabulary is deliberately small
//! and fast:
//!
//! * **Open** — `160 ms` (`OPEN_MS`) for dialogs / tool-window content / dock
//!   panels, `140 ms` (`POPUP_MS`) for popup and context menus. Every open uses
//!   `ease_out_quint` (GPUI's built-in), i.e. fast start and a soft landing.
//!   No springs, no bounce, no overshoot, no looping.
//! * **Shape** — dialogs fade in while rising `+8 px` upward
//!   (`DIALOG_RISE_PX`); side/bottom dock panels fade in while sliding `6 px`
//!   inward from their dock edge (`PANEL_SLIDE_PX`). **Popups and context menus
//!   are a pure opacity fade**: no travel, no margin, no translate and no
//!   scale (`POPUP_RISE_PX == 0.0`). GPUI 0.3 `Div` styles have no `transform`
//!   property, so the dialog/panel offset is a transient margin on the
//!   animated element (dialogs are flex-centred cards and dock panels are flex
//!   items, so the offset never moves the terminal canvas or any other
//!   sibling's resting geometry). Menus never get such an offset at all.
//! * **Close** — menus and context menus fade out (opacity `1 → 0`, no
//!   travel) over `CLOSE_MS` (`110 ms`, [`close_duration`]) while the owner
//!   keeps painting the last snapshot of the closed menu. The logical close is
//!   immediate: the snapshot is not hit-testable and keyboard/pointer routing
//!   never waits for the fade. When the deadline passes the owner drops the
//!   snapshot (see [`fade_out`] / [`fade_popup_out`]). Other surfaces
//!   (dialogs, tool windows, dock panels) still close state-driven and
//!   unmount on the next frame.
//! * **Reduce motion** — when `[ui] reduce_motion` is on
//!   (`ShellState::settings.reduce_motion`, mirrored into
//!   `App::set_reduce_motion` by the Shell) every helper returns the element
//!   untouched: no animation is attached, the surface mounts fully opaque at
//!   its resting position, and no animation frames are scheduled. GPUI's own
//!   `with_animation` would also collapse a one-shot animation to its end
//!   state (`App::reduce_motion`); the explicit early return additionally
//!   makes reduce-motion behaviour observable in unit tests and keeps the
//!   animation element off the tree entirely.
//! * **No input delay / no per-frame leak** — the animation is purely visual:
//!   the element is mounted, hit-testable and keyed on its first frame at
//!   opacity 0; clicks and keys are routed normally. GPUI drops the
//!   `AnimationElement` state as soon as the surface unmounts (or the oneshot
//!   animation finishes), so repeated opens reuse no frame tasks. Nothing here
//!   wraps the terminal canvas, terminal input, or any per-keystroke element.
//!
//! Every helper takes a caller-supplied, stable `ElementId`. Give it a key
//! that is unique per open cycle (e.g. the Settings `open_serial`, a popup's
//! anchor, or a panel's host id) so a fresh mount starts the enter at
//! `delta = 0`; re-renders while the surface stays open keep the same key and
//! continue the same animation instead of restarting it.

use std::time::Duration;

use gpui::{
    div, ease_in_out, ease_out_quint, prelude::*, px, Animation, AnimationExt, AnyElement,
    ElementId, IntoElement, Styled,
};

/// Open duration for dialogs, native tool-window content and dock panels.
pub const OPEN_MS: u64 = 160;
/// Open duration for in-shell popups and context menus.
pub const POPUP_MS: u64 = 140;
/// Close fade duration for menus / context menus that keep painting their
/// last snapshot while closing. The logical close is still immediate; the
/// snapshot is non-interactive and is dropped when this deadline passes.
pub const CLOSE_MS: u64 = 110;
/// Upward travel of dialog / tool-window content while it fades in.
pub const DIALOG_RISE_PX: f32 = 8.0;
/// Travel of popups and context menus while they fade in: **zero** — menus
/// are a pure opacity fade (no slide, no rise, no scale). Kept as a public
/// token so callers/tests can assert the "no travel" rule explicitly.
pub const POPUP_RISE_PX: f32 = 0.0;
/// Inward travel of dock panels while they fade in.
pub const PANEL_SLIDE_PX: f32 = 6.0;

/// Which enter shape a surface uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterKind {
    /// Flex-centred dialog card or full tool-window overlay: fade + 8 px rise.
    Dialog,
    /// Absolutely positioned popup/context menu: pure opacity fade, no travel.
    Popup,
    /// Left dock panel: fade + slide in from the left edge.
    PanelLeft,
    /// Right dock panel: fade + slide in from the right edge.
    PanelRight,
    /// Bottom dock panel: fade + slide in from the bottom edge.
    PanelBottom,
}

impl EnterKind {
    /// Every enter shape (used by tests and callers building per-kind keys).
    pub const ALL: [EnterKind; 5] = [
        EnterKind::Dialog,
        EnterKind::Popup,
        EnterKind::PanelLeft,
        EnterKind::PanelRight,
        EnterKind::PanelBottom,
    ];

    /// Animation duration in milliseconds for this enter shape.
    #[must_use]
    pub fn duration_ms(self) -> u64 {
        match self {
            EnterKind::Popup => POPUP_MS,
            EnterKind::Dialog
            | EnterKind::PanelLeft
            | EnterKind::PanelRight
            | EnterKind::PanelBottom => OPEN_MS,
        }
    }

    /// Animation duration for this enter shape.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_millis(self.duration_ms())
    }

    /// Resting-to-starting travel of this enter shape in logical pixels.
    /// Menus (`Popup`) are a pure opacity fade and travel `0.0`.
    #[must_use]
    pub fn travel_px(self) -> f32 {
        match self {
            EnterKind::Dialog => DIALOG_RISE_PX,
            EnterKind::Popup => POPUP_RISE_PX,
            EnterKind::PanelLeft | EnterKind::PanelRight | EnterKind::PanelBottom => PANEL_SLIDE_PX,
        }
    }
}

/// Whether decorative enter motion should run at all. `[ui] reduce_motion`
/// (Host-projected `settings.reduce_motion`) turns every enter into an
/// immediate mount.
#[must_use]
pub fn enabled(reduce_motion: bool) -> bool {
    !reduce_motion
}

/// Duration a closing menu / context menu fades out over while its owner
/// keeps painting the closed snapshot.
#[must_use]
pub fn close_duration() -> Duration {
    Duration::from_millis(CLOSE_MS)
}

/// Opacity for an entering element at normalised eased progress `delta`.
/// Clamped so an easing curve can never produce an out-of-range opacity.
#[must_use]
pub fn enter_opacity(delta: f32) -> f32 {
    delta.clamp(0.0, 1.0)
}

/// Remaining travel offset (in logical pixels) for an entering element at
/// normalised eased progress `delta`; `0.0` at rest.
#[must_use]
pub fn enter_offset_px(travel_px: f32, delta: f32) -> f32 {
    travel_px * (1.0 - delta.clamp(0.0, 1.0))
}

/// Opacity for a closing menu at normalised eased progress `delta`:
/// `1.0` when the close starts, `0.0` when it has fully faded out. Clamped so
/// an easing curve can never produce an out-of-range opacity.
#[must_use]
pub fn exit_opacity(delta: f32) -> f32 {
    1.0 - delta.clamp(0.0, 1.0)
}

/// Animate `el` into place for the given enter shape.
///
/// `id` must be stable while the surface stays open and different for a fresh
/// open cycle; `reduce_motion` short-circuits to an immediate, fully opaque
/// mount with no animation element attached. `EnterKind::Popup` only animates
/// opacity — menus never get a margin/translate/scale offset.
pub fn enter<E>(el: E, id: impl Into<ElementId>, reduce_motion: bool, kind: EnterKind) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    if !enabled(reduce_motion) {
        return el.into_any_element();
    }
    let animation = Animation::new(kind.duration()).with_easing(ease_out_quint());
    el.with_animation(id, animation, move |el, delta| {
        let opacity = enter_opacity(delta);
        let faded = el.opacity(opacity);
        match kind {
            // Menus/context menus: pure opacity, never any travel/scale.
            EnterKind::Popup => faded,
            EnterKind::Dialog | EnterKind::PanelBottom => {
                faded.mt(px(enter_offset_px(kind.travel_px(), delta)))
            }
            EnterKind::PanelLeft => faded.ml(px(-enter_offset_px(kind.travel_px(), delta))),
            EnterKind::PanelRight => faded.mr(px(-enter_offset_px(kind.travel_px(), delta))),
        }
    })
    .into_any_element()
}

/// Fade a backdrop / scrim / overlay root in from transparent.
///
/// Used where the surface has no card to rise (Quick Connect's scrim), or as
/// the whole-overlay fade for native tool-window content. `duration_ms == 0`
/// or `reduce_motion` mounts the element immediately.
pub fn fade_in<E>(
    el: E,
    id: impl Into<ElementId>,
    reduce_motion: bool,
    duration_ms: u64,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    if !enabled(reduce_motion) || duration_ms == 0 {
        return el.into_any_element();
    }
    let animation =
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint());
    el.with_animation(id, animation, |el, delta| el.opacity(enter_opacity(delta)))
        .into_any_element()
}

/// Fade `el` out from full opacity to transparent over `duration_ms`, with no
/// travel and no scale.
///
/// This is the stay-mounted close primitive for menus / context menus: the
/// owner keeps painting the last snapshot of a logically closed menu with a
/// fresh `id` (one per close cycle) and drops the snapshot after
/// [`close_duration`]. `duration_ms == 0` or `reduce_motion` returns `el`
/// untouched; callers that must not show a stale menu should skip mounting the
/// snapshot entirely when motion is reduced.
pub fn fade_out<E>(
    el: E,
    id: impl Into<ElementId>,
    reduce_motion: bool,
    duration_ms: u64,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    if !enabled(reduce_motion) || duration_ms == 0 {
        return el.into_any_element();
    }
    let animation = Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_in_out);
    el.with_animation(id, animation, |el, delta| el.opacity(exit_opacity(delta)))
        .into_any_element()
}

/// Pure opacity fade-in for popup / context menus (`POPUP_MS`, no travel).
pub fn fade_popup_in<E>(el: E, id: impl Into<ElementId>, reduce_motion: bool) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    fade_in(el, id, reduce_motion, POPUP_MS)
}

/// Pure opacity fade-out for a logically closed popup / context menu
/// (`CLOSE_MS`, no travel). The caller owns the snapshot deadline.
pub fn fade_popup_out<E>(el: E, id: impl Into<ElementId>, reduce_motion: bool) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    fade_out(el, id, reduce_motion, CLOSE_MS)
}

/// Build the `ElementId` for an enter wrapper from a string label. Dynamic
/// labels (popup anchors, panel ids) need a `SharedString` rather than a
/// `&'static str`, so this keeps call sites uniform.
#[must_use]
pub fn enter_id(label: impl Into<String>) -> ElementId {
    ElementId::Name(label.into().into())
}

/// A plain flex-filling `Div` that gives a native tool overlay a positioned
/// parent to animate inside. Not used directly by callers that already have
/// an overlay root; kept for tests of the full-window fade wrapper.
#[must_use]
pub fn tool_window_overlay<E>(overlay: E, kind_key: u64, reduce_motion: bool) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    let wrapper = div()
        .id("tool-window-motion-root")
        .size_full()
        .flex()
        .flex_col();
    let animated = enter(
        overlay,
        ("tool-window-open", kind_key),
        reduce_motion,
        EnterKind::Dialog,
    );
    wrapper.child(animated).into_any_element()
}

/// A tiny stateful root used by tests to prove the helper accepts the same
/// `Stateful<Div>` shape every shell surface builds.
#[cfg(test)]
fn sample_card() -> gpui::Stateful<gpui::Div> {
    div().id("motion-sample-card").flex().flex_col()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_tokens_are_fast_and_bounded() {
        // Fast, non-looping vocabulary: opens 140–160 ms, menu close ~110 ms.
        assert_eq!(OPEN_MS, 160);
        assert_eq!(POPUP_MS, 140);
        assert_eq!(CLOSE_MS, 110);
        assert_eq!(close_duration(), Duration::from_millis(110));
        for kind in EnterKind::ALL {
            let ms = kind.duration_ms();
            assert!(
                (140..=180).contains(&ms),
                "{kind:?} open duration {ms} ms out of range"
            );
            assert_eq!(kind.duration(), Duration::from_millis(ms));
            // No spring/bounce: dialogs/panels travel a handful of logical
            // pixels; menus are a pure opacity fade and never travel.
            if kind == EnterKind::Popup {
                assert_eq!(kind.travel_px(), 0.0, "menus must not travel");
            } else {
                assert!(
                    kind.travel_px() > 0.0 && kind.travel_px() <= 8.0,
                    "{kind:?}"
                );
            }
        }
        assert_eq!(POPUP_RISE_PX, 0.0);
        assert_eq!(EnterKind::Popup.travel_px(), 0.0);
        assert_eq!(EnterKind::Popup.duration_ms(), POPUP_MS);
        for kind in [
            EnterKind::Dialog,
            EnterKind::PanelLeft,
            EnterKind::PanelRight,
            EnterKind::PanelBottom,
        ] {
            assert_eq!(kind.duration_ms(), OPEN_MS);
        }
    }

    #[test]
    fn reduce_motion_disables_every_enter_shape() {
        for kind in EnterKind::ALL {
            assert!(enabled(false), "normal motion must stay on");
            assert!(!enabled(true), "reduce_motion must skip {kind:?}");
        }
        assert!(enabled(false));
        assert!(!enabled(true));
    }

    #[test]
    fn enter_curve_starts_hidden_and_lands_exactly_at_rest() {
        // delta = 0: transparent at full travel; delta = 1: opaque at rest.
        // Menus travel 0 px at every delta (pure opacity fade).
        for kind in EnterKind::ALL {
            assert_eq!(enter_opacity(0.0), 0.0);
            assert_eq!(enter_opacity(1.0), 1.0);
            assert_eq!(enter_offset_px(kind.travel_px(), 0.0), kind.travel_px());
            assert_eq!(enter_offset_px(kind.travel_px(), 1.0), 0.0);
            // Midway: partially faded, closer to rest than to start.
            let mid = ease_out_quint()(0.5);
            assert!(mid > 0.5 && mid < 1.0, "ease_out_quint(0.5) = {mid}");
            assert!(enter_opacity(mid) > enter_opacity(0.25));
            if kind.travel_px() > 0.0 {
                assert!(enter_offset_px(kind.travel_px(), mid) < kind.travel_px() * 0.5);
            } else {
                assert_eq!(enter_offset_px(kind.travel_px(), mid), 0.0);
            }
        }
        // Easing never overshoots (no bounce): values stay inside 0..=1.
        for step in 0..=20 {
            let t = step as f32 / 20.0;
            let eased = ease_out_quint()(t);
            assert!(
                (0.0..=1.0).contains(&eased),
                "ease_out_quint({t}) = {eased}"
            );
            let clamped = enter_opacity(eased + 0.25);
            assert!((0.0..=1.0).contains(&clamped));
        }
    }

    #[test]
    fn popup_motion_is_pure_opacity_fade_in_and_fade_out() {
        // Enter: opacity 0 -> 1, zero travel at every point of the curve.
        for step in 0..=20 {
            let t = step as f32 / 20.0;
            let eased = ease_out_quint()(t);
            assert!((0.0..=1.0).contains(&enter_opacity(eased)));
            assert_eq!(enter_offset_px(EnterKind::Popup.travel_px(), t), 0.0);
        }
        // Exit: opacity 1 -> 0, monotonically decreasing, no overshoot.
        assert_eq!(exit_opacity(0.0), 1.0);
        assert_eq!(exit_opacity(1.0), 0.0);
        let mut previous = exit_opacity(0.0);
        for step in 1..=20 {
            let t = step as f32 / 20.0;
            let eased = ease_in_out(t);
            assert!((0.0..=1.0).contains(&eased), "ease_in_out({t}) = {eased}");
            let opacity = exit_opacity(eased);
            assert!((0.0..=1.0).contains(&opacity));
            assert!(opacity <= previous, "fade-out must never brighten");
            previous = opacity;
        }
        // Clamping keeps out-of-range easing inputs safe.
        assert_eq!(exit_opacity(-0.5), 1.0);
        assert_eq!(exit_opacity(1.5), 0.0);
    }

    #[test]
    fn enter_and_fade_helpers_mount_under_both_motion_modes() {
        // reduce_motion: immediate element, no AnimationElement wrapper.
        let reduced = enter(
            sample_card(),
            ("motion-test-reduced", 1usize),
            true,
            EnterKind::Dialog,
        );
        let _ = reduced;
        // Normal: AnimationElement -> AnyElement conversion also compiles.
        let animated = enter(
            sample_card(),
            ("motion-test-animated", 1usize),
            false,
            EnterKind::Popup,
        );
        let _ = animated;
        let faded = fade_in(
            div().id("motion-test-fade"),
            ("motion-test-fade-id", 1usize),
            false,
            OPEN_MS,
        );
        let _ = faded;
        let reduced_fade = fade_in(
            div().id("motion-test-fade-reduced"),
            ("motion-test-fade-reduced-id", 1usize),
            true,
            OPEN_MS,
        );
        let _ = reduced_fade;
        let zero = fade_in(div(), ("motion-test-zero", 0u64), false, 0);
        let _ = zero;
        // Pure menu fades: fade-in (140 ms) and stay-mounted fade-out (110 ms)
        // mount in both motion modes; zero-duration and reduced-motion fade-out
        // return the element untouched.
        let popup_in = fade_popup_in(div().id("motion-test-popup-in"), "popup-in", false);
        let _ = popup_in;
        let popup_in_reduced = fade_popup_in(
            div().id("motion-test-popup-in-reduced"),
            "popup-in-reduced",
            true,
        );
        let _ = popup_in_reduced;
        let popup_out = fade_popup_out(div().id("motion-test-popup-out"), "popup-out", false);
        let _ = popup_out;
        let popup_out_reduced = fade_popup_out(
            div().id("motion-test-popup-out-reduced"),
            "popup-out-reduced",
            true,
        );
        let _ = popup_out_reduced;
        let out = fade_out(
            div().id("motion-test-fade-out"),
            ("motion-test-fade-out-id", 1usize),
            false,
            CLOSE_MS,
        );
        let _ = out;
        let out_zero = fade_out(div(), ("motion-test-fade-out-zero", 0u64), false, 0);
        let _ = out_zero;
        let wrapped = tool_window_overlay(sample_card(), 7, false);
        let _ = wrapped;
    }

    #[test]
    fn enter_ids_are_stable_per_key_and_distinct_between_cycles() {
        assert_eq!(enter_id("popup-open-top-10"), enter_id("popup-open-top-10"));
        assert_ne!(enter_id("popup-open-top-10"), enter_id("popup-open-top-11"));
        assert_eq!(
            ElementId::from(("motion-test-a", 3usize)),
            ElementId::from(("motion-test-a", 3usize))
        );
        assert_ne!(
            ElementId::from(("motion-test-a", 3usize)),
            ElementId::from(("motion-test-a", 4usize))
        );
    }
}

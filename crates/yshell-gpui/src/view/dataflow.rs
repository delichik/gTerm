//! Status-bar terminal data-flow indicator (uplink input / downlink output).
//!
//! Mirrors Xshell's compact two-arrow readout: ↑ (`upload`) lights when the
//! focused terminal of the projected window sends input bytes and ↓
//! (`download`) lights when it receives output bytes. Both flags are
//! Host-authoritative booleans projected by `AppProjection`
//! (`terminal_input_activity` / `terminal_output_activity`): the Host keeps a
//! direction lit for 500 ms after its last real non-empty bytes and its tick
//! pushes one final projection when that hold expires, so the arrows dim on
//! their own without any GPUI timer.
//!
//! The indicator is read-only: no click action, no new settings/commands and
//! no extra chrome focus stop (like the status bar's selection / dimensions
//! readouts). It exposes `Role::Status` + a localized aria label (the same
//! short text as the hover tooltip) and never animates: the arrows are a
//! static accent/muted on/off readout, so `[ui] reduce_motion` renders the
//! identical frame. When no terminal is active (New Tab / Quick Connect /
//! SFTP / disconnected) the Host projects both flags false and both arrows
//! stay dim instead of fabricating activity.

use gpui::{div, prelude::*, px, Div, Role, SharedString, Stateful};

use super::accessibility;
use super::i18n;
use super::icons;
use super::state::StatusInfo;
use super::theme::Theme;

/// ↑ arrow icon (embedded SVG): bytes sent to the shell.
pub const INPUT_ICON: &str = "upload";
/// ↓ arrow icon (embedded SVG): bytes received from the shell.
pub const OUTPUT_ICON: &str = "download";
/// Arrow glyph size in logical px: compact, one step below `icons::ICON_SM`.
pub const ARROW_ICON_SIZE: f32 = 12.0;
/// Idle arrow ink opacity; active arrows paint at full `theme.accent`.
pub const IDLE_OPACITY: f32 = 0.45;

/// Pure two-direction model derived only from the Host-projected flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataflowIndicatorModel {
    pub input_active: bool,
    pub output_active: bool,
}

impl DataflowIndicatorModel {
    #[must_use]
    pub const fn from_status(status: &StatusInfo) -> Self {
        Self {
            input_active: status.terminal_input_activity,
            output_active: status.terminal_output_activity,
        }
    }

    #[must_use]
    pub const fn from_flags(input_active: bool, output_active: bool) -> Self {
        Self {
            input_active,
            output_active,
        }
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        self.input_active || self.output_active
    }

    /// English msgid (localized with `i18n::t`) for the hover tooltip and the
    /// indicator's aria label.
    #[must_use]
    pub const fn label_msgid(self) -> &'static str {
        match (self.input_active, self.output_active) {
            (true, true) => "Sending input and receiving output",
            (true, false) => "Sending input",
            (false, true) => "Receiving output",
            (false, false) => "No data flow",
        }
    }

    #[must_use]
    pub fn label(self) -> SharedString {
        SharedString::from(i18n::t(self.label_msgid()))
    }

    /// Arrow ink: full accent while the direction is active, muted ink when
    /// idle (the idle wrapper additionally applies [`IDLE_OPACITY`]). Static
    /// on/off in both normal and `[ui] reduce_motion` modes: the indicator has
    /// no pulse/fade/timer of its own.
    #[must_use]
    pub fn arrow_ink(self, theme: &Theme, active: bool) -> gpui::Rgba {
        if active {
            theme.accent
        } else {
            theme.text_muted
        }
    }
}

/// Build the always-rendered compact indicator (`↑` input, `↓` output).
///
/// The container is `Role::Status` + aria label and carries the same short
/// localized text as a delayed hover tooltip. It exposes no click or key
/// handler and adds no stop to the F6 chrome focus ring.
#[must_use]
pub fn status_bar_indicator(theme: &Theme, status: &StatusInfo) -> Stateful<Div> {
    let model = DataflowIndicatorModel::from_status(status);
    let label = model.label();
    let arrow = |id: &'static str, icon: &'static str, active: bool| {
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .when(!active, |this| this.opacity(IDLE_OPACITY))
            .child(icons::icon(
                icon,
                ARROW_ICON_SIZE,
                model.arrow_ink(theme, active),
            ))
    };
    let indicator = div()
        .id("status-dataflow")
        .role(Role::Status)
        .aria_label(label.clone())
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(3.0))
        .child(arrow(
            "status-dataflow-input",
            INPUT_ICON,
            model.input_active,
        ))
        .child(arrow(
            "status-dataflow-output",
            OUTPUT_ICON,
            model.output_active,
        ));
    accessibility::with_tooltip(indicator, label, theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn labels_cover_all_four_direction_states_in_both_languages() {
        let cases = [
            ((false, false), "No data flow", "无数据流动"),
            ((true, false), "Sending input", "正在发送输入"),
            ((false, true), "Receiving output", "正在接收输出"),
            (
                (true, true),
                "Sending input and receiving output",
                "正在发送输入并接收输出",
            ),
        ];
        for ((input, output), english, chinese) in cases {
            let model = DataflowIndicatorModel::from_flags(input, output);
            assert_eq!(model.label_msgid(), english);
            set_active_language(Language::ZhCn);
            assert_eq!(model.label().as_ref(), chinese, "zh-CN label");
            set_active_language(Language::EnUs);
            assert_eq!(model.label().as_ref(), english, "en-US label");
        }
        set_active_language(Language::ZhCn);
    }

    #[test]
    fn model_mirrors_host_flags_and_lights_only_the_flowing_directions() {
        let mut status = StatusInfo::default();
        let idle = DataflowIndicatorModel::from_status(&status);
        assert_eq!(idle, DataflowIndicatorModel::default());
        assert!(!idle.is_active());
        assert_eq!(idle.label_msgid(), "No data flow");

        status.terminal_input_activity = true;
        let input = DataflowIndicatorModel::from_status(&status);
        assert_eq!(input, DataflowIndicatorModel::from_flags(true, false));
        assert!(input.is_active());
        assert_eq!(input.label_msgid(), "Sending input");

        status.terminal_input_activity = false;
        status.terminal_output_activity = true;
        let output = DataflowIndicatorModel::from_status(&status);
        assert_eq!(output, DataflowIndicatorModel::from_flags(false, true));
        assert!(output.is_active());
        assert_eq!(output.label_msgid(), "Receiving output");

        status.terminal_input_activity = true;
        let both = DataflowIndicatorModel::from_status(&status);
        assert_eq!(both, DataflowIndicatorModel::from_flags(true, true));
        assert!(both.is_active());
        assert_eq!(both.label_msgid(), "Sending input and receiving output");
    }

    #[test]
    fn arrows_use_accent_when_active_and_muted_ink_when_idle_without_motion() {
        let theme = Theme::default();
        let active = DataflowIndicatorModel::from_flags(true, true);
        assert_eq!(active.arrow_ink(&theme, true), theme.accent);
        assert_eq!(active.arrow_ink(&theme, false), theme.text_muted);
        let idle = DataflowIndicatorModel::from_flags(false, false);
        assert_eq!(idle.arrow_ink(&theme, true), theme.accent);
        assert_eq!(idle.arrow_ink(&theme, false), theme.text_muted);
        // The ink depends only on the direction flag + theme token, never on
        // a motion/animation phase: repeated sampling yields the identical
        // static frame, so reduce_motion and normal mode look the same.
        for _ in 0..3 {
            assert_eq!(active.arrow_ink(&theme, true), theme.accent);
            assert_eq!(active.arrow_ink(&theme, false), theme.text_muted);
        }
        const {
            assert!(IDLE_OPACITY > 0.0 && IDLE_OPACITY < 1.0);
        }
    }

    #[test]
    fn both_arrow_icons_are_embedded_in_the_asset_bundle() {
        assert_eq!(icons::icon_path(INPUT_ICON).as_ref(), "icons/upload.svg");
        assert_eq!(icons::icon_path(OUTPUT_ICON).as_ref(), "icons/download.svg");
        assert_eq!(ARROW_ICON_SIZE, 12.0);
    }
}

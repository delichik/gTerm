//! Serial advanced strip helpers.
//!
//! Pure view-side intent builders for the serial strip. The Host remains the
//! source of truth: these functions only construct `UiCall`s (or sanitize the
//! local, non-persisted HEX send draft) and never mutate projected state.
//! No serial TX/RX, DTR/RTS or HEX logic lives here.

use super::state::{HostArg, ShellAction};

/// The three Host-projected HEX-send newline ids and their short labels.
pub const HEX_NEWLINE_OPTIONS: [(&str, &str); 3] = [("cr", "CR"), ("lf", "LF"), ("crlf", "CRLF")];

fn host_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `serial_set_dtr([bool])`.
pub fn dtr_action(enabled: bool) -> ShellAction {
    host_call("serial_set_dtr", vec![HostArg::Bool(enabled)])
}

/// `serial_set_rts([bool])`.
pub fn rts_action(enabled: bool) -> ShellAction {
    host_call("serial_set_rts", vec![HostArg::Bool(enabled)])
}

/// `serial_send_break([])`.
pub fn send_break_action() -> ShellAction {
    host_call("serial_send_break", Vec::new())
}

/// `serial_hex_toggle([])`.
pub fn hex_toggle_action() -> ShellAction {
    host_call("serial_hex_toggle", Vec::new())
}

/// `serial_hex_clear([])` (clears only the Host HEX log, never the terminal).
pub fn hex_clear_action() -> ShellAction {
    host_call("serial_hex_clear", Vec::new())
}

/// `serial_hex_send([text])`: the local HEX draft is passed verbatim as the
/// single string argument. The Host parses/validates and projects any error.
pub fn hex_send_action(draft: &str) -> ShellAction {
    host_call("serial_hex_send", vec![HostArg::Str(draft.to_owned())])
}

/// `serial_set_hex_send_newline([id])`.
pub fn newline_action(id: &str) -> ShellAction {
    host_call(
        "serial_set_hex_send_newline",
        vec![HostArg::Str(id.to_owned())],
    )
}

/// Whether `id` is one of the three projected newline choices.
pub fn is_newline_id(id: &str) -> bool {
    HEX_NEWLINE_OPTIONS
        .iter()
        .any(|(option_id, _)| *option_id == id)
}

/// Short display label for a projected newline id (falls back to the id).
pub fn newline_label(id: &str) -> &str {
    HEX_NEWLINE_OPTIONS
        .iter()
        .find(|(option_id, _)| *option_id == id)
        .map_or(id, |(_, label)| label)
}

/// Stable element id for a newline choice button.
pub fn newline_button_id(id: &str) -> &'static str {
    match id {
        "cr" => "serial-hex-newline-cr",
        "lf" => "serial-hex-newline-lf",
        "crlf" => "serial-hex-newline-crlf",
        _ => "serial-hex-newline-unknown",
    }
}

/// Keeps the local HEX draft single-line and printable: control characters,
/// line breaks and tabs are dropped; all other characters are preserved so the
/// Host can report invalid hex honestly instead of the view silently editing it.
pub fn sanitize_draft(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Appends typed/pasted text to the local HEX draft after removing control
/// characters.
pub fn append_draft(draft: &str, text: &str) -> String {
    let mut updated = draft.to_owned();
    updated.push_str(&sanitize_draft(text));
    updated
}

/// Backspace on the local draft (removes one character).
pub fn backspace_draft(draft: &str) -> String {
    let mut updated = draft.to_owned();
    updated.pop();
    updated
}

/// Whether the HEX send input/button is active: only a visible serial strip
/// with the HEX block shown and a non-blank draft can send.
pub fn hex_send_ready(visible: bool, hex_display: bool, draft: &str) -> bool {
    visible && hex_display && !draft.trim().is_empty()
}

/// Short cooldown between two accepted HEX sends (keyboard Enter / Send
/// button). A held Enter key (GPUI `is_held`) is always ignored, and a second
/// send inside this window is dropped so one key press can never write twice.
pub const HEX_SEND_COOLDOWN_MS: u128 = 300;

/// Whether a HEX send at this moment is accepted. `since_last_ms` is the time
/// since the last accepted send (`None` before the first send).
pub fn hex_send_allowed(is_repeat: bool, since_last_ms: Option<u128>) -> bool {
    !is_repeat && since_last_ms.is_none_or(|elapsed| elapsed >= HEX_SEND_COOLDOWN_MS)
}

/// Localize the fixed Host serial-HEX error sentences for the inline strip.
/// Unknown raw details and en-US stay verbatim.
pub(crate) fn serial_error_display(raw: &str) -> String {
    if super::i18n::is_english() {
        return raw.to_owned();
    }
    let text = raw.trim();
    let quoted = |prefix: &str, suffix: &str| -> Option<&str> {
        text.strip_prefix(prefix)?.strip_suffix(suffix)
    };
    match text {
        "No live serial session is attached." => "没有已连接的串口会话。".to_owned(),
        "active serial session is missing" => "活动的串口会话不存在。".to_owned(),
        "A `0x` prefix cannot start inside a byte; separate the bytes first." => {
            "`0x` 前缀不能出现在字节中间；请先分隔字节。".to_owned()
        }
        "A `0x` prefix must be followed by two hex digits." => {
            "`0x` 前缀后必须跟两位 HEX 数字。".to_owned()
        }
        "Hex input has an odd number of digits before a separator; bytes need two digits each." => {
            "分隔符前的 HEX 数字个数为奇数；每个字节需要两位数字。".to_owned()
        }
        "Hex input ends with a single digit; hex bytes need two digits each." => {
            "HEX 输入以单个数字结尾；每个字节需要两位数字。".to_owned()
        }
        "Enter hex bytes to send (for example: 48 65 6C 6C 6F)." => {
            "请输入要发送的 HEX 字节（例如：48 65 6C 6C 6F）。".to_owned()
        }
        _ => {
            if let Some(character) = quoted(
                "Invalid hex character `",
                "` (use 0-9, A-F and spaces, commas or colons).",
            ) {
                format!("无效的 HEX 字符 “{character}”（请使用 0-9、A-F 及空格、逗号或冒号）。")
            } else if let Some(id) =
                quoted("Unknown HEX send newline `", "` (expected cr, lf or crlf).")
            {
                format!("未知 HEX 发送换行符 “{id}”（应为 cr、lf 或 crlf）。")
            } else {
                raw.to_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(action: ShellAction) -> (&'static str, Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall { method, args } => (method, args),
            other => panic!("expected HostUiCall, got {other:?}"),
        }
    }

    #[test]
    fn dtr_and_rts_toggles_send_json_bool_arguments() {
        assert_eq!(
            call(dtr_action(true)),
            ("serial_set_dtr", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            call(dtr_action(false)),
            ("serial_set_dtr", vec![HostArg::Bool(false)])
        );
        assert_eq!(
            call(rts_action(true)),
            ("serial_set_rts", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            call(rts_action(false)),
            ("serial_set_rts", vec![HostArg::Bool(false)])
        );
    }

    #[test]
    fn break_hex_toggle_and_clear_send_empty_argument_calls() {
        assert_eq!(call(send_break_action()), ("serial_send_break", vec![]));
        assert_eq!(call(hex_toggle_action()), ("serial_hex_toggle", vec![]));
        assert_eq!(call(hex_clear_action()), ("serial_hex_clear", vec![]));
    }

    #[test]
    fn hex_send_passes_the_local_draft_as_one_string_argument() {
        assert_eq!(
            call(hex_send_action("48 65 6C 6C 6F")),
            (
                "serial_hex_send",
                vec![HostArg::Str("48 65 6C 6C 6F".to_owned())]
            )
        );
        assert_eq!(
            call(hex_send_action("")),
            ("serial_hex_send", vec![HostArg::Str(String::new())])
        );
    }

    #[test]
    fn newline_choice_maps_stable_ids_and_rejects_unknown_ones() {
        assert_eq!(
            call(newline_action("cr")),
            (
                "serial_set_hex_send_newline",
                vec![HostArg::Str("cr".to_owned())]
            )
        );
        assert_eq!(
            call(newline_action("lf")),
            (
                "serial_set_hex_send_newline",
                vec![HostArg::Str("lf".to_owned())]
            )
        );
        assert_eq!(
            call(newline_action("crlf")),
            (
                "serial_set_hex_send_newline",
                vec![HostArg::Str("crlf".to_owned())]
            )
        );
        assert!(is_newline_id("cr"));
        assert!(is_newline_id("lf"));
        assert!(is_newline_id("crlf"));
        assert!(!is_newline_id("none"));
        assert!(!is_newline_id("CR"));
        assert_eq!(newline_label("cr"), "CR");
        assert_eq!(newline_label("lf"), "LF");
        assert_eq!(newline_label("crlf"), "CRLF");
        assert_eq!(newline_label("other"), "other");
    }

    #[test]
    fn draft_editing_drops_controls_and_gates_sending_on_visibility_and_text() {
        assert_eq!(sanitize_draft("48 65\r\n6C"), "48 656C");
        assert_eq!(append_draft("48 ", "65\t6C"), "48 656C");
        assert_eq!(backspace_draft("48 6"), "48 ");
        assert_eq!(backspace_draft(""), "");
        assert!(hex_send_ready(true, true, "48 65"));
        assert!(!hex_send_ready(false, true, "48 65"));
        assert!(!hex_send_ready(true, false, "48 65"));
        assert!(!hex_send_ready(true, true, "   "));
        assert!(!hex_send_ready(true, true, ""));
    }

    #[test]
    fn hex_send_cooldown_rejects_repeat_and_fast_second_send() {
        assert!(hex_send_allowed(false, None));
        assert!(!hex_send_allowed(true, None));
        assert!(!hex_send_allowed(false, Some(HEX_SEND_COOLDOWN_MS - 1)));
        assert!(hex_send_allowed(false, Some(HEX_SEND_COOLDOWN_MS)));
    }

    #[test]
    fn fixed_serial_hex_errors_localize_and_unknown_details_pass_through() {
        // The active language is process-global; exercise zh-CN explicitly.
        super::super::i18n::set_active_language(super::super::language::Language::ZhCn);
        assert_eq!(
            serial_error_display(
                "Invalid hex character `z` (use 0-9, A-F and spaces, commas or colons)."
            ),
            "无效的 HEX 字符 “z”（请使用 0-9、A-F 及空格、逗号或冒号）。"
        );
        assert_eq!(
            serial_error_display("Enter hex bytes to send (for example: 48 65 6C 6C 6F)."),
            "请输入要发送的 HEX 字节（例如：48 65 6C 6C 6F）。"
        );
        assert_eq!(serial_error_display("raw OS detail"), "raw OS detail");
        super::super::i18n::set_active_language(super::super::language::Language::EnUs);
        assert_eq!(serial_error_display("raw OS detail"), "raw OS detail");
        super::super::i18n::set_active_language(super::super::language::Language::ZhCn);
    }
}

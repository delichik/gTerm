//! Declarative UI prompt model.
//!
//! Prompts are plain data: no HTML, CSS, or scripting. The Host renders them
//! with its own native widgets and returns a [`UiAnswer`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Field kind for a plain single-line text input.
pub const FIELD_KIND_TEXT: &str = "text";
/// Field kind for a masked secret input.
pub const FIELD_KIND_SECRET: &str = "secret";
/// Field kind for a numeric input.
pub const FIELD_KIND_NUMBER: &str = "number";
/// Field kind for a boolean toggle.
pub const FIELD_KIND_TOGGLE: &str = "toggle";
/// Field kind for picking one of the field's `options`.
pub const FIELD_KIND_CHOICE: &str = "choice";

/// Every field and setting kind accepted by protocol version 1.
pub const FIELD_KINDS: [&str; 5] = [
    FIELD_KIND_TEXT,
    FIELD_KIND_SECRET,
    FIELD_KIND_NUMBER,
    FIELD_KIND_TOGGLE,
    FIELD_KIND_CHOICE,
];

/// Maximum byte length of an element id (`UiField::id`, `UiOption::id`, ...).
pub const MAX_ID_LEN: usize = 64;
/// Maximum byte length of a title, label, or short caption.
pub const MAX_LABEL_LEN: usize = 200;
/// Maximum byte length of an option or field description.
pub const MAX_DESCRIPTION_LEN: usize = 2_000;
/// Maximum byte length of prompt body text.
pub const MAX_BODY_LEN: usize = 16_000;
/// Maximum byte length of one field value or placeholder.
pub const MAX_VALUE_LEN: usize = 8_000;
/// Maximum byte length of a prompt link.
pub const MAX_LINK_LEN: usize = 2_048;
/// Maximum number of fields in one prompt.
pub const MAX_PROMPT_FIELDS: usize = 64;
/// Maximum number of options in one field or list, and of prompt items.
pub const MAX_OPTIONS: usize = 128;
/// Maximum decoded PNG size accepted for [`UiPrompt::image_png_base64`].
pub const MAX_PROMPT_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Answer action: confirm.
pub const ANSWER_ACTION_CONFIRM: &str = "confirm";
/// Answer action: cancel.
pub const ANSWER_ACTION_CANCEL: &str = "cancel";
/// Answer action: secondary.
pub const ANSWER_ACTION_SECONDARY: &str = "secondary";
/// Every answer action accepted by the Host.
pub const ANSWER_ACTIONS: [&str; 3] = [
    ANSWER_ACTION_CONFIRM,
    ANSWER_ACTION_CANCEL,
    ANSWER_ACTION_SECONDARY,
];

/// Returns whether `kind` is one of the five protocol-v1 field kinds.
#[must_use]
pub fn is_field_kind(kind: &str) -> bool {
    FIELD_KINDS.contains(&kind)
}

/// Returns whether `id` is a safe, bounded identifier.
///
/// Safe ids start with an ASCII letter or digit, contain only ASCII letters,
/// digits, `_`, `-`, or `.`, and are at most [`MAX_ID_LEN`] bytes long.
#[must_use]
pub fn is_safe_id(id: &str) -> bool {
    if id.len() > MAX_ID_LEN {
        return false;
    }
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {
            chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        }
        _ => false,
    }
}

fn validate_id(what: &str, id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    if !is_safe_id(id) {
        return Err(format!(
            "{what} '{id}' must be at most {MAX_ID_LEN} bytes and contain only ASCII letters, digits, '_', '-', or '.' starting with a letter or digit"
        ));
    }
    Ok(())
}

fn validate_text(what: &str, value: &str, max: usize, required: bool) -> Result<(), String> {
    if required && value.trim().is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    if value.len() > max {
        return Err(format!("{what} must be at most {max} bytes"));
    }
    Ok(())
}

/// Validates standard padded base64 and returns the decoded byte length.
pub(crate) fn decoded_base64_len(input: &str) -> Result<usize, String> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Err("base64 value must not be empty".to_owned());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err("base64 value length must be a multiple of 4".to_owned());
    }
    let padding = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let data = &bytes[..bytes.len() - padding];
    if !data
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'+' | b'/'))
    {
        return Err("base64 value contains characters outside the standard alphabet".to_owned());
    }
    Ok(bytes.len() / 4 * 3 - padding)
}

/// Checks a value against its kind: choice membership, toggle booleans, finite
/// numbers. Text and secret values are only length-checked by the caller.
pub(crate) fn validate_value_for_kind(
    what: &str,
    kind: &str,
    options: &[UiOption],
    value: &str,
) -> Result<(), String> {
    match kind {
        FIELD_KIND_CHOICE => {
            if !options.iter().any(|option| option.id == value) {
                return Err(format!("{what} value '{value}' is not one of its options"));
            }
        }
        FIELD_KIND_TOGGLE => {
            if !matches!(value, "true" | "false") {
                return Err(format!("{what} toggle value must be 'true' or 'false'"));
            }
        }
        FIELD_KIND_NUMBER => match value.parse::<f64>() {
            Ok(number) if number.is_finite() => {}
            _ => {
                return Err(format!(
                    "{what} number value '{value}' is not a finite number"
                ));
            }
        },
        _ => {}
    }
    Ok(())
}

fn validate_options(
    what: &str,
    options: &[UiOption],
    require_non_empty: bool,
) -> Result<(), String> {
    if require_non_empty && options.is_empty() {
        return Err(format!("{what} must declare at least one option"));
    }
    if options.len() > MAX_OPTIONS {
        return Err(format!("{what} must declare at most {MAX_OPTIONS} options"));
    }
    let mut seen: Vec<&str> = Vec::with_capacity(options.len());
    for option in options {
        option
            .validate()
            .map_err(|error| format!("{what}: {error}"))?;
        if seen.contains(&option.id.as_str()) {
            return Err(format!(
                "{what} contains duplicate option id '{}'",
                option.id
            ));
        }
        seen.push(option.id.as_str());
    }
    Ok(())
}

/// One selectable option used by fields, lists, and settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiOption {
    /// Option identifier returned in `UiAnswer::selected` or field values.
    pub id: String,
    /// Human-readable label.
    pub label: String,
    /// Optional short description.
    pub description: String,
}

impl UiOption {
    /// Validates the option id, label, and description bounds.
    pub fn validate(&self) -> Result<(), String> {
        validate_id("option id", &self.id)?;
        validate_text("option label", &self.label, MAX_LABEL_LEN, true)?;
        validate_text(
            "option description",
            &self.description,
            MAX_DESCRIPTION_LEN,
            false,
        )?;
        Ok(())
    }
}

/// One declarative input field of a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiField {
    /// Field identifier used as the key in `UiAnswer::values`.
    pub id: String,
    /// Human-readable label.
    pub label: String,
    /// Optional helper text.
    pub description: String,
    /// One of `text`, `secret`, `number`, `toggle`, or `choice`.
    pub kind: String,
    /// Initial value, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Placeholder shown while the field is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Choices for `kind == "choice"`; empty for every other kind.
    pub options: Vec<UiOption>,
    /// Validation message shown under the field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl UiField {
    /// Validates the field id, label, kind, options, value, and error bounds.
    pub fn validate(&self) -> Result<(), String> {
        validate_id("field id", &self.id)?;
        validate_text("field label", &self.label, MAX_LABEL_LEN, true)?;
        validate_text(
            "field description",
            &self.description,
            MAX_DESCRIPTION_LEN,
            false,
        )?;
        if !is_field_kind(&self.kind) {
            return Err(format!(
                "field '{}' has unknown kind '{}' (expected text, secret, number, toggle, or choice)",
                self.id, self.kind
            ));
        }
        let what = format!("field '{}'", self.id);
        if self.kind == FIELD_KIND_CHOICE {
            validate_options(&what, &self.options, true)?;
        } else if !self.options.is_empty() {
            return Err(format!(
                "field '{}' of kind '{}' must not declare options",
                self.id, self.kind
            ));
        }
        if let Some(value) = &self.value {
            validate_text("field value", value, MAX_VALUE_LEN, false)?;
            validate_value_for_kind(&what, &self.kind, &self.options, value)?;
        }
        if let Some(placeholder) = &self.placeholder {
            validate_text("field placeholder", placeholder, MAX_VALUE_LEN, false)?;
        }
        if let Some(error) = &self.error {
            validate_text("field error", error, MAX_LABEL_LEN, false)?;
        }
        Ok(())
    }
}

/// A declarative prompt shown by the Host and answered by the user.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrompt {
    /// Short window or dialog title.
    pub title: String,
    /// Explanatory body text.
    pub body: String,
    /// Input fields rendered above the actions.
    pub fields: Vec<UiField>,
    /// Selectable items; the chosen id is returned in `UiAnswer::selected`.
    pub items: Vec<UiOption>,
    /// Confirm button label; the Host picks a default when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_label: Option<String>,
    /// Cancel button label; the Host picks a default when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_label: Option<String>,
    /// Optional PNG image as standard padded base64 (bounded decoded size).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_png_base64: Option<String>,
    /// Optional `http://` or `https://` link shown next to the body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// When true the Host shows a busy state and suppresses input.
    pub busy: bool,
}

impl UiPrompt {
    /// Validates prompt text, field/list ids, options, link, and image size.
    pub fn validate(&self) -> Result<(), String> {
        validate_text("prompt title", &self.title, MAX_LABEL_LEN, true)?;
        validate_text("prompt body", &self.body, MAX_BODY_LEN, false)?;
        if self.fields.len() > MAX_PROMPT_FIELDS {
            return Err(format!(
                "prompt must declare at most {MAX_PROMPT_FIELDS} fields"
            ));
        }
        let mut field_ids: Vec<&str> = Vec::with_capacity(self.fields.len());
        for field in &self.fields {
            field
                .validate()
                .map_err(|error| format!("prompt fields: {error}"))?;
            if field_ids.contains(&field.id.as_str()) {
                return Err(format!("prompt contains duplicate field id '{}'", field.id));
            }
            field_ids.push(field.id.as_str());
        }
        validate_options("prompt items", &self.items, false)?;
        if let Some(label) = &self.confirm_label {
            validate_text("confirm_label", label, MAX_LABEL_LEN, true)?;
        }
        if let Some(label) = &self.cancel_label {
            validate_text("cancel_label", label, MAX_LABEL_LEN, true)?;
        }
        if let Some(link) = &self.link {
            validate_link(link)?;
        }
        if let Some(image) = &self.image_png_base64 {
            let decoded_len =
                decoded_base64_len(image).map_err(|error| format!("image_png_base64: {error}"))?;
            if decoded_len > MAX_PROMPT_IMAGE_BYTES {
                return Err(format!(
                    "image_png_base64 exceeds the {MAX_PROMPT_IMAGE_BYTES}-byte decoded limit"
                ));
            }
            if !image.starts_with("iVBORw0KGgo") {
                return Err(
                    "image_png_base64 must be a base64-encoded PNG (missing PNG signature)"
                        .to_owned(),
                );
            }
        }
        Ok(())
    }
}

fn validate_link(link: &str) -> Result<(), String> {
    if link.len() > MAX_LINK_LEN {
        return Err(format!("link must be at most {MAX_LINK_LEN} bytes"));
    }
    if link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("link must not contain whitespace or control characters".to_owned());
    }
    let lower = link.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| "link must start with http:// or https://".to_owned())?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() || host.starts_with(':') || host.starts_with('?') || host.starts_with('#') {
        return Err("link must include a host".to_owned());
    }
    Ok(())
}

/// The user's answer to a [`UiPrompt`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiAnswer {
    /// One of `confirm`, `cancel`, or `secondary`.
    pub action: String,
    /// Field values keyed by field id.
    pub values: BTreeMap<String, String>,
    /// Selected list item id, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
}

impl UiAnswer {
    /// Validates the action name and the bounds of returned field values.
    pub fn validate(&self) -> Result<(), String> {
        if !ANSWER_ACTIONS.contains(&self.action.as_str()) {
            return Err(format!(
                "answer action '{}' must be one of confirm, cancel, or secondary",
                self.action
            ));
        }
        if self.values.len() > MAX_PROMPT_FIELDS {
            return Err(format!(
                "answer must contain at most {MAX_PROMPT_FIELDS} values"
            ));
        }
        for (id, value) in &self.values {
            validate_id("answer value id", id)?;
            validate_text("answer value", value, MAX_VALUE_LEN, false)?;
        }
        if let Some(selected) = &self.selected {
            validate_id("answer selected id", selected)?;
        }
        Ok(())
    }
}

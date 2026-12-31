//! Plugin manifest data model and validation.

use serde::{Deserialize, Serialize};

use crate::protocol::PROTOCOL_VERSION;
use crate::ui::{
    is_field_kind, is_safe_id, validate_value_for_kind, UiOption, FIELD_KIND_CHOICE,
    MAX_DESCRIPTION_LEN, MAX_ID_LEN, MAX_LABEL_LEN, MAX_OPTIONS, MAX_VALUE_LEN,
};

/// Manifest schema version understood by this crate.
pub const MANIFEST_VERSION: u32 = 1;

/// Capability: provide selectable and resolvable sessions.
pub const CAPABILITY_SESSION_PROVIDER: &str = "session.provider";
/// Capability: list signing keys and sign data.
pub const CAPABILITY_KEY_PROVIDER: &str = "key.provider";
/// Capability: open and close proxied connections.
pub const CAPABILITY_PROXY_PROVIDER: &str = "proxy.provider";
/// Capability: describe and open Host-rendered panels.
pub const CAPABILITY_PANEL_PROVIDER: &str = "panel.provider";
/// Version of every capability supported by protocol version 1.
pub const CAPABILITY_VERSION: u32 = 1;

/// Every capability name accepted by protocol version 1.
pub const SUPPORTED_CAPABILITIES: [&str; 4] = [
    CAPABILITY_SESSION_PROVIDER,
    CAPABILITY_KEY_PROVIDER,
    CAPABILITY_PROXY_PROVIDER,
    CAPABILITY_PANEL_PROVIDER,
];

/// Maximum byte length of a plugin id.
pub const MAX_PLUGIN_ID_LEN: usize = 64;
/// Maximum byte length of a plugin display name.
pub const MAX_PLUGIN_NAME_LEN: usize = 200;
/// Maximum byte length of a plugin version string.
pub const MAX_PLUGIN_VERSION_LEN: usize = 64;
/// Maximum byte length of the entry path.
pub const MAX_ENTRY_LEN: usize = 512;
/// Maximum number of launch arguments.
pub const MAX_ARGS: usize = 64;
/// Maximum byte length of one launch argument.
pub const MAX_ARG_LEN: usize = 4_096;
/// Maximum byte length of one permission token.
pub const MAX_PERMISSION_LEN: usize = 128;
/// Maximum number of settings a manifest may declare.
pub const MAX_MANIFEST_SETTINGS: usize = 64;

/// One capability declared by a plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CapabilityDecl {
    /// Capability name, one of [`SUPPORTED_CAPABILITIES`].
    pub id: String,
    /// Capability contract version, currently [`CAPABILITY_VERSION`].
    pub version: u32,
}

/// One user-configurable setting declared by a plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSettingField {
    /// Setting identifier used as the key in stored plugin settings.
    pub id: String,
    /// Human-readable label.
    pub label: String,
    /// Optional helper text.
    pub description: String,
    /// One of `text`, `secret`, `number`, `toggle`, or `choice`.
    pub kind: String,
    /// Initial value, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Choices for `kind == "choice"`; empty for every other kind.
    pub options: Vec<UiOption>,
}

/// Plugin manifest, typically stored as `plugin.json` next to the entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginManifest {
    /// Manifest schema version; must equal [`MANIFEST_VERSION`].
    pub manifest_version: u32,
    /// Lowercase plugin slug.
    pub id: String,
    /// Human-readable plugin name.
    pub name: String,
    /// Plugin's own version string (for example `1.0.0`).
    pub version: String,
    /// Optional short description.
    pub description: String,
    /// Wire protocol version; must equal [`PROTOCOL_VERSION`].
    pub protocol: u32,
    /// Relative path to the plugin executable.
    pub entry: String,
    /// Extra launch arguments passed to the executable.
    pub args: Vec<String>,
    /// Capabilities the plugin provides.
    pub capabilities: Vec<CapabilityDecl>,
    /// Permission tokens the plugin asks the Host to grant.
    pub permissions: Vec<String>,
    /// Settings rendered by the Host and passed to the plugin.
    pub settings: Vec<PluginSettingField>,
}

impl Default for PluginManifest {
    fn default() -> Self {
        Self {
            manifest_version: MANIFEST_VERSION,
            id: String::new(),
            name: String::new(),
            version: String::new(),
            description: String::new(),
            protocol: PROTOCOL_VERSION,
            entry: String::new(),
            args: Vec::new(),
            capabilities: Vec::new(),
            permissions: Vec::new(),
            settings: Vec::new(),
        }
    }
}

impl PluginSettingField {
    /// Validates the setting id, label, kind, options, and default value.
    pub fn validate(&self) -> Result<(), String> {
        if !is_safe_id(&self.id) {
            return Err(format!(
                "setting id '{}' must be at most {MAX_ID_LEN} bytes and contain only ASCII letters, digits, '_', '-', or '.' starting with a letter or digit",
                self.id
            ));
        }
        if self.label.trim().is_empty() {
            return Err(format!("setting '{}' label must not be empty", self.id));
        }
        if self.label.len() > MAX_LABEL_LEN {
            return Err(format!(
                "setting '{}' label must be at most {MAX_LABEL_LEN} bytes",
                self.id
            ));
        }
        if self.description.len() > MAX_DESCRIPTION_LEN {
            return Err(format!(
                "setting '{}' description must be at most {MAX_DESCRIPTION_LEN} bytes",
                self.id
            ));
        }
        if !is_field_kind(&self.kind) {
            return Err(format!(
                "setting '{}' has unknown kind '{}' (expected text, secret, number, toggle, or choice)",
                self.id, self.kind
            ));
        }
        if self.kind == FIELD_KIND_CHOICE {
            if self.options.is_empty() {
                return Err(format!(
                    "setting '{}' is a choice and must declare options",
                    self.id
                ));
            }
        } else if !self.options.is_empty() {
            return Err(format!(
                "setting '{}' of kind '{}' must not declare options",
                self.id, self.kind
            ));
        }
        if self.options.len() > MAX_OPTIONS {
            return Err(format!(
                "setting '{}' must declare at most {MAX_OPTIONS} options",
                self.id
            ));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.options.len());
        for option in &self.options {
            option
                .validate()
                .map_err(|error| format!("setting '{}': {error}", self.id))?;
            if seen.contains(&option.id.as_str()) {
                return Err(format!(
                    "setting '{}' contains duplicate option id '{}'",
                    self.id, option.id
                ));
            }
            seen.push(option.id.as_str());
        }
        if let Some(default) = &self.default {
            if default.len() > MAX_VALUE_LEN {
                return Err(format!(
                    "setting '{}' default must be at most {MAX_VALUE_LEN} bytes",
                    self.id
                ));
            }
            validate_value_for_kind(
                &format!("setting '{}'", self.id),
                &self.kind,
                &self.options,
                default,
            )?;
        }
        Ok(())
    }
}

/// Returns whether `id` is a valid plugin slug.
///
/// A slug starts with a lowercase ASCII letter or digit, contains only
/// lowercase ASCII letters, digits, `-`, or `_`, and is at most
/// [`MAX_PLUGIN_ID_LEN`] bytes long.
#[must_use]
pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_PLUGIN_ID_LEN {
        return false;
    }
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        }
        _ => false,
    }
}

/// Validates a plugin's own version string.
///
/// The version must start with a digit and contain only ASCII letters, digits,
/// `.`, `-`, and `+`, with no trailing `.` or `..` segment, and fit within
/// [`MAX_PLUGIN_VERSION_LEN`] bytes.
pub fn validate_plugin_version(version: &str) -> Result<(), String> {
    if version.is_empty() || version.len() > MAX_PLUGIN_VERSION_LEN {
        return Err(format!(
            "version must be 1..={MAX_PLUGIN_VERSION_LEN} bytes"
        ));
    }
    let bytes = version.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_digit) {
        return Err("version must start with a digit (for example 1.0.0)".to_owned());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'-' | b'+'))
    {
        return Err("version may contain only ASCII letters, digits, '.', '-', and '+'".to_owned());
    }
    if version.ends_with('.') || version.contains("..") {
        return Err("version must not end with '.' or contain '..'".to_owned());
    }
    Ok(())
}

/// Validates that `entry` is a relative path without `..` segments.
pub fn validate_entry(entry: &str) -> Result<(), String> {
    if entry.trim().is_empty() {
        return Err("entry must not be empty".to_owned());
    }
    if entry.len() > MAX_ENTRY_LEN {
        return Err(format!("entry must be at most {MAX_ENTRY_LEN} bytes"));
    }
    if entry.chars().any(char::is_control) {
        return Err("entry must not contain control characters".to_owned());
    }
    let has_drive_prefix = entry
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        && entry.as_bytes().get(1) == Some(&b':');
    if entry.starts_with('/') || entry.starts_with('\\') || has_drive_prefix {
        return Err("entry must be a relative path".to_owned());
    }
    if entry.ends_with('/') || entry.ends_with('\\') {
        return Err("entry must name a file, not a directory".to_owned());
    }
    if entry.split(['/', '\\']).any(|segment| segment == "..") {
        return Err("entry must not contain '..' path segments".to_owned());
    }
    Ok(())
}

impl PluginManifest {
    /// Returns whether this manifest declares `capability` at `version`.
    #[must_use]
    pub fn supports_capability(&self, capability: &str, version: u32) -> bool {
        self.capabilities
            .iter()
            .any(|decl| decl.id == capability && decl.version == version)
    }
}

/// Returns whether `manifest` declares `capability` at `version`.
#[must_use]
pub fn supports_capability(manifest: &PluginManifest, capability: &str, version: u32) -> bool {
    manifest.supports_capability(capability, version)
}

/// Validates a manifest against the protocol-v1 contract.
///
/// Checks schema and protocol versions, the id slug, name and description
/// bounds, the version string, the relative entry path, launch arguments,
/// capabilities (known name, supported version, unique), permissions (unique
/// non-empty tokens), and settings (unique ids and valid kinds/options).
pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), String> {
    if manifest.manifest_version != MANIFEST_VERSION {
        return Err(format!(
            "manifest_version {} is not supported (expected {MANIFEST_VERSION})",
            manifest.manifest_version
        ));
    }
    if manifest.protocol != PROTOCOL_VERSION {
        return Err(format!(
            "protocol {} is not supported (expected {PROTOCOL_VERSION})",
            manifest.protocol
        ));
    }
    if !is_valid_plugin_id(&manifest.id) {
        return Err(format!(
            "id '{}' must be a lowercase slug of at most {MAX_PLUGIN_ID_LEN} ASCII letters, digits, '-', or '_' starting with a letter or digit",
            manifest.id
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err("name must not be empty".to_owned());
    }
    if manifest.name.len() > MAX_PLUGIN_NAME_LEN {
        return Err(format!("name must be at most {MAX_PLUGIN_NAME_LEN} bytes"));
    }
    if manifest.description.len() > MAX_DESCRIPTION_LEN {
        return Err(format!(
            "description must be at most {MAX_DESCRIPTION_LEN} bytes"
        ));
    }
    validate_plugin_version(&manifest.version)?;
    validate_entry(&manifest.entry)?;
    if manifest.args.len() > MAX_ARGS {
        return Err(format!("args must contain at most {MAX_ARGS} entries"));
    }
    for arg in &manifest.args {
        if arg.len() > MAX_ARG_LEN {
            return Err(format!("each arg must be at most {MAX_ARG_LEN} bytes"));
        }
        if arg.contains('\0') {
            return Err("args must not contain NUL characters".to_owned());
        }
    }
    let mut capabilities: Vec<&str> = Vec::with_capacity(manifest.capabilities.len());
    for capability in &manifest.capabilities {
        if capability.id.trim().is_empty() {
            return Err("capability id must not be empty".to_owned());
        }
        if !SUPPORTED_CAPABILITIES.contains(&capability.id.as_str()) {
            return Err(format!(
                "unsupported capability '{}' (expected one of {})",
                capability.id,
                SUPPORTED_CAPABILITIES.join(", ")
            ));
        }
        if capability.version != CAPABILITY_VERSION {
            return Err(format!(
                "capability '{}' version {} is not supported (expected {CAPABILITY_VERSION})",
                capability.id, capability.version
            ));
        }
        if capabilities.contains(&capability.id.as_str()) {
            return Err(format!("duplicate capability '{}'", capability.id));
        }
        capabilities.push(capability.id.as_str());
    }
    let mut permissions: Vec<&str> = Vec::with_capacity(manifest.permissions.len());
    for permission in &manifest.permissions {
        if permission.trim().is_empty()
            || permission.len() > MAX_PERMISSION_LEN
            || permission
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(format!(
                "permission '{permission}' must be a non-empty token of at most {MAX_PERMISSION_LEN} bytes without whitespace or control characters"
            ));
        }
        if permissions.contains(&permission.as_str()) {
            return Err(format!("duplicate permission '{permission}'"));
        }
        permissions.push(permission.as_str());
    }
    if manifest.settings.len() > MAX_MANIFEST_SETTINGS {
        return Err(format!(
            "manifest must declare at most {MAX_MANIFEST_SETTINGS} settings"
        ));
    }
    let mut setting_ids: Vec<&str> = Vec::with_capacity(manifest.settings.len());
    for setting in &manifest.settings {
        setting.validate()?;
        if setting_ids.contains(&setting.id.as_str()) {
            return Err(format!("duplicate setting id '{}'", setting.id));
        }
        setting_ids.push(setting.id.as_str());
    }
    Ok(())
}

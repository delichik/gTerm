//! Read-only plugin UI projection: filled by the Host, rendered by GPUI.
//!
//! Every struct derives `Default` and tolerates missing fields on
//! deserialization. Fields are strings, primitives, and vectors rather than
//! closed enums so older projections keep deserializing. Empty strings stand
//! for "absent" in non-`Option` text fields (for example an empty
//! `confirm_label` lets the UI pick its default caption).

use serde::{Deserialize, Serialize};

use crate::ui::UiOption;

/// Version of the plugin UI projection produced by the current Host.
pub const PROJECTION_VERSION: u32 = 1;

/// Complete plugin slice of the Host projection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginUiProjection {
    /// Projection schema version, filled with [`PROJECTION_VERSION`].
    pub version: u32,
    /// Monotonic completion counter for Host-side plugin install/rescan/
    /// uninstall operations. Changes even when the visible card list is
    /// unchanged, so the Shell can finish its local busy guard reliably.
    pub management_revision: u64,
    /// Last plugin-management failure shown in the Plugin Manager window.
    /// Empty when there is no visible failure.
    pub management_error: String,
    /// Installed plugin cards.
    pub plugins: Vec<PluginCard>,
    /// Prompt currently shown over the shell, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_prompt: Option<PluginPromptView>,
    /// Open plugin panes.
    pub panes: Vec<PluginPaneView>,
}

/// One installed plugin row in the settings/plugin list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginCard {
    /// Plugin id slug.
    pub id: String,
    /// Display name.
    pub title: String,
    /// Short description.
    pub description: String,
    /// Plugin's own version string.
    pub version: String,
    /// Whether the plugin is enabled in settings.
    pub enabled: bool,
    /// Lifecycle status text supplied by the Host (for example `running`).
    pub status: String,
    /// Last error text; empty when there is no error.
    pub error: String,
    /// Settings rendered for this plugin.
    pub settings: Vec<PluginSettingView>,
    /// Whether settings were edited and not yet saved.
    pub dirty: bool,
    /// Whether the Host is applying a settings or lifecycle operation.
    pub busy: bool,
}

/// One rendered setting row.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSettingView {
    /// Setting identifier.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Helper text.
    pub description: String,
    /// One of `text`, `secret`, `number`, `toggle`, or `choice`.
    pub kind: String,
    /// Current value as text; secrets are never projected here.
    pub value: String,
    /// Whether the plugin currently has a stored value for this setting.
    pub has_value: bool,
    /// Choices for `choice` settings; empty otherwise.
    pub options: Vec<UiOption>,
    /// Selected option id for `choice` settings; empty when none is selected.
    pub selected: String,
    /// Validation or save error text; empty when there is no error.
    pub error: String,
}

/// One rendered prompt field.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginFieldView {
    /// Field identifier.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Helper text.
    pub description: String,
    /// One of `text`, `secret`, `number`, `toggle`, or `choice`.
    pub kind: String,
    /// Initial or current value; empty when unset.
    pub value: String,
    /// Placeholder text; empty when unset.
    pub placeholder: String,
    /// Choices for `choice` fields; empty otherwise.
    pub options: Vec<UiOption>,
    /// Validation message; empty when there is no error.
    pub error: String,
}

/// The prompt currently shown by the shell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginPromptView {
    /// Prompt identifier.
    pub id: String,
    /// Host window the prompt belongs to.
    pub window_id: u64,
    /// Tab the prompt belongs to, when tab-scoped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Host operation awaiting the answer.
    pub operation_id: u64,
    /// Monotonic prompt revision used to discard stale answers.
    pub revision: u64,
    /// Prompt title.
    pub title: String,
    /// Prompt body text.
    pub body: String,
    /// Input fields.
    pub fields: Vec<PluginFieldView>,
    /// Selectable items.
    pub items: Vec<UiOption>,
    /// Confirm caption; empty lets the UI choose its default.
    pub confirm_label: String,
    /// Cancel caption; empty lets the UI choose its default.
    pub cancel_label: String,
    /// Asset id of the decoded prompt image, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_asset_id: Option<String>,
    /// External `http(s)` link, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Whether the prompt is waiting on the Host.
    pub busy: bool,
}

/// One open plugin pane.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginPaneView {
    /// Pane identifier.
    pub id: String,
    /// Plugin that owns the pane.
    pub plugin_id: String,
    /// Pane title.
    pub title: String,
    /// Fallback text body rendered by the Host.
    pub body: String,
    /// Optional Host-provided content (for example a formatted readout).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Whether the pane is waiting on the Host.
    pub busy: bool,
    /// Last pane error, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

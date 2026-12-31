//! Plugin UI for the GPUI shell: Settings → Plugins page, the topmost plugin
//! prompt overlay, the pane list and the session-provider entry.
//!
//! Everything rendered here comes from `ShellState::plugin_ui`
//! (`yshell_plugin_wire::PluginUiProjection`); local state is only input drafts,
//! focus and the cached prompt image. Every action is a fixed `HostUiCall`:
//!
//! * `plugin_set_enabled([id, bool])`
//! * `plugin_retry([id])`
//! * `plugin_setting_update([id, key, value])`
//! * `plugin_setting_save([id])` / `plugin_setting_cancel([id])`
//! * `plugin_ui_prompt_submit([prompt_id, revision, answer_json])`
//! * `plugin_ui_prompt_cancel([prompt_id, revision])`
//! * `plugin_session_start([plugin_id, window_id])`
//! * `plugin_panel_describe([])` / `plugin_panel_action([plugin_id, panel_id, action, payload_json])`
//!
//! `plugin_ui_asset([asset_id, revision])` is fetched by the binary through
//! `HostCommand::PluginUiAsset` and its PNG base64 result reaches the view via
//! `HostEvent::PluginUiAsset` → `set_plugin_prompt_image` (cached by
//! `(asset_id, revision)` and cleared when the prompt changes).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, px, ClipboardItem, Context, Div, FontWeight, KeyDownEvent, MouseButton,
    ObjectFit, PathPromptOptions, RenderImage, Rgba, Role, SharedString, Stateful, Toggled, Window,
};
use image::{Frame, ImageBuffer, Rgba as ImageRgba};
use yshell_plugin_wire::{
    PluginCard, PluginFieldView, PluginPaneView, PluginPromptView, PluginSettingView,
    PluginUiProjection, UiAnswer, ANSWER_ACTION_CONFIRM, FIELD_KIND_CHOICE, FIELD_KIND_NUMBER,
    FIELD_KIND_SECRET, FIELD_KIND_TEXT, FIELD_KIND_TOGGLE,
};

use crate::terminal_input::quick_connect_prefer_text;

use super::i18n;
use super::ime_preedit;
use super::settings_style;
use super::shell::ShellView;
use super::state::{DockPanel, HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;

/// Duplicate-submit guard for one prompt answer: the Host projection normally
/// moves/hides the prompt far sooner; the timeout only prevents a lost call
/// from stranding the buttons.
pub const PROMPT_RETRY_WINDOW: Duration = Duration::from_millis(1_500);

const MAX_IMAGE_BASE64_LEN: usize = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Local state
// ---------------------------------------------------------------------------

/// One local editable setting draft (text / number / secret). The Host
/// projection stays authoritative; a draft only shadows it while the user
/// edits, and is dropped on Save / Cancel / when the setting disappears.
#[derive(Clone)]
pub struct SettingDraft {
    pub text: String,
    pub caret: Caret,
}

/// Cached prompt image keyed by `(asset_id, revision)`.
#[derive(Clone)]
pub enum PromptImageStatus {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(String),
}

impl Default for PromptImageStatus {
    fn default() -> Self {
        Self::Loading
    }
}

#[derive(Clone, Default)]
pub struct PromptImageState {
    pub key: Option<(String, u64)>,
    pub status: PromptImageStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptFocus {
    Field(usize),
    Items,
    Confirm,
    Cancel,
}

/// View-local state of the Host-driven plugin prompt overlay.
#[derive(Clone)]
pub struct PluginPromptState {
    identity: Option<(String, u64)>,
    values: BTreeMap<String, String>,
    carets: BTreeMap<String, Caret>,
    selected: Option<String>,
    focus: PromptFocus,
    submitted_at: Option<Instant>,
    image: PromptImageState,
    image_requested: Option<(String, u64)>,
}

impl Default for PluginPromptState {
    fn default() -> Self {
        Self {
            identity: None,
            values: BTreeMap::new(),
            carets: BTreeMap::new(),
            selected: None,
            focus: PromptFocus::Confirm,
            submitted_at: None,
            image: PromptImageState::default(),
            image_requested: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plugin_management_revision_changed, PluginBusyKind, PluginManagementBusy};
    use std::time::Instant;

    #[test]
    fn management_revision_change_finishes_busy_guard() {
        let busy = PluginManagementBusy {
            kind: PluginBusyKind::Refresh,
            baseline_revision: 7,
            baseline_status: "Plugins rescanned: 1 installed.".to_owned(),
            baseline_kind: "plugin-refreshed".to_owned(),
            baseline_cards: vec!["demo".to_owned()],
            started_at: Instant::now(),
        };
        assert!(!plugin_management_revision_changed(&busy, 7));
        assert!(plugin_management_revision_changed(&busy, 8));
    }
}

impl PluginPromptState {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn note_submitted(&mut self) {
        self.submitted_at = Some(Instant::now());
    }

    fn submitting(&self, now: Instant) -> bool {
        self.submitted_at
            .is_some_and(|at| now.saturating_duration_since(at) < PROMPT_RETRY_WINDOW)
    }

    /// Adopt a fresh prompt identity (clears drafts/caret/image), or keep the
    /// local edits while the Host projects the same `(id, revision)`.
    fn sync(&mut self, prompt: Option<&PluginPromptView>) {
        let Some(prompt) = prompt else {
            if self.identity.is_some() || self.image.key.is_some() {
                self.reset();
            } else {
                self.values.clear();
                self.carets.clear();
                self.selected = None;
            }
            return;
        };
        let key = (prompt.id.clone(), prompt.revision);
        if self.identity.as_ref() != Some(&key) {
            self.identity = Some(key);
            self.values.clear();
            self.carets.clear();
            self.selected = prompt.items.first().map(|item| item.id.clone());
            self.submitted_at = None;
            self.image = PromptImageState::default();
            self.image_requested = None;
            for field in &prompt.fields {
                let value = initial_prompt_value(field);
                self.values.insert(field.id.clone(), value);
            }
            self.focus = default_prompt_focus(prompt);
            return;
        }
        // Same prompt identity: keep user edits, add newly projected fields,
        // prune vanished ones and clamp the focus / selection.
        for field in &prompt.fields {
            self.values
                .entry(field.id.clone())
                .or_insert_with(|| initial_prompt_value(field));
        }
        self.values
            .retain(|id, _| prompt.fields.iter().any(|field| &field.id == id));
        self.carets
            .retain(|id, _| prompt.fields.iter().any(|field| &field.id == id));
        if let Some(selected) = &self.selected {
            if !prompt.items.iter().any(|item| &item.id == selected) {
                self.selected = None;
            }
        }
        match self.focus {
            PromptFocus::Field(index) if index < prompt.fields.len() => {}
            PromptFocus::Items if !prompt.items.is_empty() => {}
            PromptFocus::Confirm | PromptFocus::Cancel => {}
            _ => self.focus = default_prompt_focus(prompt),
        }
    }

    fn value(&self, field: &PluginFieldView) -> String {
        self.values
            .get(&field.id)
            .cloned()
            .unwrap_or_else(|| initial_prompt_value(field))
    }

    fn caret(&self, field: &PluginFieldView) -> Caret {
        self.carets
            .get(&field.id)
            .copied()
            .unwrap_or_else(|| Caret::end_of(&self.value(field)))
    }

    fn focus_stops(prompt: &PluginPromptView) -> Vec<PromptFocus> {
        let mut stops: Vec<PromptFocus> =
            (0..prompt.fields.len()).map(PromptFocus::Field).collect();
        if !prompt.items.is_empty() {
            stops.push(PromptFocus::Items);
        }
        stops.push(PromptFocus::Confirm);
        stops.push(PromptFocus::Cancel);
        stops
    }

    fn move_focus(&mut self, prompt: &PluginPromptView, forward: bool) {
        let stops = Self::focus_stops(prompt);
        if stops.is_empty() {
            self.focus = PromptFocus::Confirm;
            return;
        }
        let current = stops.iter().position(|stop| *stop == self.focus);
        let next = match current {
            Some(index) if forward => stops[(index + 1) % stops.len()],
            Some(index) => stops[(index + stops.len() - 1) % stops.len()],
            None if forward => stops[0],
            None => stops[stops.len() - 1],
        };
        self.focus = next;
    }

    fn focus_field(&mut self, index: usize, prompt: &PluginPromptView) {
        if index < prompt.fields.len() {
            self.focus = PromptFocus::Field(index);
        }
    }

    fn select_item(&mut self, item_id: &str) {
        self.selected = Some(item_id.to_owned());
    }

    fn step_item(&mut self, prompt: &PluginPromptView, delta: i32) {
        if prompt.items.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_deref()
            .and_then(|selected| prompt.items.iter().position(|item| item.id == selected));
        let count = prompt.items.len() as i32;
        let next = match current {
            Some(index) => (index as i32 + delta).rem_euclid(count),
            None if delta >= 0 => 0,
            None => count - 1,
        };
        if let Some(item) = prompt.items.get(next as usize) {
            self.selected = Some(item.id.clone());
        }
    }

    fn set_field_text(&mut self, field_id: &str, text: String) {
        self.values.insert(field_id.to_owned(), text);
    }

    fn answer(&self, prompt: &PluginPromptView) -> UiAnswer {
        let mut values = BTreeMap::new();
        for field in &prompt.fields {
            values.insert(field.id.clone(), self.value(field));
        }
        UiAnswer {
            action: ANSWER_ACTION_CONFIRM.to_owned(),
            values,
            selected: self
                .selected
                .clone()
                .filter(|selected| prompt.items.iter().any(|item| &item.id == selected)),
        }
    }
}

fn initial_prompt_value(field: &PluginFieldView) -> String {
    match field.kind.as_str() {
        FIELD_KIND_CHOICE => {
            if !field.value.is_empty()
                && field.options.iter().any(|option| option.id == field.value)
            {
                field.value.clone()
            } else {
                field
                    .options
                    .first()
                    .map(|option| option.id.clone())
                    .unwrap_or_default()
            }
        }
        FIELD_KIND_TOGGLE => {
            if field.value == "true" {
                "true".to_owned()
            } else {
                "false".to_owned()
            }
        }
        _ => field.value.clone(),
    }
}

fn default_prompt_focus(prompt: &PluginPromptView) -> PromptFocus {
    if !prompt.fields.is_empty() {
        PromptFocus::Field(0)
    } else if !prompt.items.is_empty() {
        PromptFocus::Items
    } else {
        PromptFocus::Confirm
    }
}

/// View-local plugin UI state (Settings → Plugins page + prompt overlay).
#[derive(Clone, Default)]
pub struct PluginUiState {
    /// The native Plugin Manager tool window is open (Shell-local lifecycle).
    pub open: bool,
    /// Expanded plugin card id on the Settings → Plugins page.
    pub selected_plugin: Option<String>,
    /// Local setting drafts keyed by `(plugin id, setting id)`.
    pub setting_drafts: BTreeMap<(String, String), SettingDraft>,
    /// Focused editable setting (`plugin id`, `setting id`).
    pub setting_focus: Option<(String, String)>,
    /// Plugin card whose uninstall confirmation row is visible.
    pub pending_uninstall: Option<String>,
    /// UI-local busy guard for an in-flight install copy or directory rescan.
    pub management_busy: Option<PluginManagementBusy>,
    /// Focused Plugin Manager control (Tab focus ring + Enter/Space).
    pub manager_focus: Option<PluginManagerFocus>,
    pub prompt: PluginPromptState,
}

/// Fallback busy timeout so a lost reply can never strand the manager buttons.
const PLUGIN_BUSY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginBusyKind {
    Install,
    Refresh,
}

impl PluginBusyKind {
    fn busy_label(self) -> &'static str {
        match self {
            Self::Install => i18n::t("Installing…"),
            Self::Refresh => i18n::t("Scanning…"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PluginManagementBusy {
    pub kind: PluginBusyKind,
    /// Host completion counter when this operation started. A changed value
    /// means the operation finished, even when its visible status text and
    /// card list are identical to the previous run.
    pub baseline_revision: u64,
    pub baseline_status: String,
    pub baseline_kind: String,
    pub baseline_cards: Vec<String>,
    pub started_at: Instant,
}

impl PluginManagementBusy {
    fn begin(kind: PluginBusyKind, state: &super::state::ShellState) -> Self {
        Self {
            kind,
            baseline_revision: state.plugin_ui.management_revision,
            baseline_status: state.status.status_text.clone(),
            baseline_kind: state.status.status_kind.clone(),
            baseline_cards: state
                .plugin_ui
                .plugins
                .iter()
                .map(|card| card.id.clone())
                .collect(),
            started_at: Instant::now(),
        }
    }
}

/// One focus stop of the Plugin Manager window. Setting inputs keep their own
/// `setting_focus` and are entered from [`Self::CardSettings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginManagerFocus {
    Install,
    Refresh,
    CardToggle(String),
    CardUninstall(String),
    CardCancelUninstall(String),
    CardConfirmUninstall(String),
    CardSettings(String),
    CardSaveSettings(String),
    CardCancelSettings(String),
    CardRetry(String),
    CardConnect(String),
    RefreshPanes,
    PaneRefresh(String),
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn plugin_management_revision_changed(busy: &PluginManagementBusy, current_revision: u64) -> bool {
    current_revision != busy.baseline_revision
}

fn kind_is_input(kind: &str) -> bool {
    matches!(
        kind,
        FIELD_KIND_TEXT | FIELD_KIND_SECRET | FIELD_KIND_NUMBER
    )
}

fn mask_secret(value: &str) -> String {
    "•".repeat(text_edit::char_len(value))
}

fn filter_input_text(kind: &str, text: &str) -> String {
    // Single-line inputs never accept control characters (newlines, tabs, ...).
    let _ = kind;
    text.chars().filter(|ch| !ch.is_control()).collect()
}

fn plugin_link_allowed(link: &str) -> bool {
    let trimmed = link.trim();
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 || bytes.len() > MAX_IMAGE_BASE64_LEN {
        return None;
    }
    let value = |byte: u8| -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let chunks = bytes.len() / 4;
    let mut out = Vec::with_capacity(chunks * 3);
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = index + 1 == chunks;
        let a = value(chunk[0])?;
        let b = value(chunk[1])?;
        let c_pad = chunk[2] == b'=';
        let d_pad = chunk[3] == b'=';
        if (c_pad || d_pad) && !last {
            return None;
        }
        if c_pad && !d_pad {
            return None;
        }
        let c = if c_pad { 0 } else { value(chunk[2])? };
        let d = if d_pad { 0 } else { value(chunk[3])? };
        out.push((a << 2) | (b >> 4));
        if !c_pad {
            out.push((b << 4) | (c >> 2));
        }
        if !d_pad {
            out.push((c << 6) | d);
        }
    }
    Some(out)
}

/// Decode one Host-provided base64 PNG into a GPUI `RenderImage` (BGRA8).
pub fn decode_png_base64(base64: &str) -> Result<Arc<RenderImage>, String> {
    let bytes = decode_base64(base64.trim())
        .ok_or_else(|| "image data is not standard base64".to_owned())?;
    let decoded = image::load_from_memory(&bytes)
        .map_err(|error| format!("image decode failed: {error}"))?
        .to_rgba8();
    let (width, height) = (decoded.width(), decoded.height());
    if width == 0 || height == 0 {
        return Err("image has no pixels".to_owned());
    }
    let mut pixels = decoded.into_raw();
    // RGBA8 -> GPUI RenderImage BGRA8.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = ImageBuffer::<ImageRgba<u8>, _>::from_raw(width, height, pixels)
        .ok_or_else(|| "image buffer size mismatch".to_owned())?;
    Ok(Arc::new(RenderImage::new([Frame::new(buffer)])))
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    /// Host window id this view belongs to (the owner's id for a tool window).
    pub(crate) fn set_host_window_id(&mut self, host_window_id: u64) {
        self.host_window_id = host_window_id;
        self.sync_plugin_prompt_state();
    }

    /// Whether a prompt owned by `window_id` is shown in this view. `0` is the
    /// Host's "any window" marker; otherwise only the owning main window shows
    /// it (tool windows keep their own dialog surface).
    fn plugin_prompt_window_matches(&self, window_id: u64) -> bool {
        if self.tool_kind.is_some() {
            return false;
        }
        if window_id == 0 {
            return true;
        }
        window_id == self.host_window_id
    }

    /// The prompt this view should render, if any.
    fn visible_plugin_prompt(&self) -> Option<&PluginPromptView> {
        let prompt = self.state.plugin_ui.active_prompt.as_ref()?;
        self.plugin_prompt_window_matches(prompt.window_id)
            .then_some(prompt)
    }

    pub(crate) fn plugin_prompt_active(&self) -> bool {
        self.visible_plugin_prompt().is_some()
    }

    /// Keep the local draft state in step with the visible prompt (identity
    /// change clears drafts/caret/image; hiding resets everything).
    pub(crate) fn sync_plugin_prompt_state(&mut self) {
        let prompt = self.visible_plugin_prompt().cloned();
        self.plugin_ui.prompt.sync(prompt.as_ref());
    }

    /// One-shot image request for the current prompt (`(asset_id, revision)`),
    /// deduplicated against already requested/fetched keys.
    pub(crate) fn take_plugin_asset_request(&mut self) -> Option<(String, u64)> {
        self.sync_plugin_prompt_state();
        let prompt = self.visible_plugin_prompt()?.clone();
        let asset_id = prompt.image_asset_id.clone().filter(|id| !id.is_empty())?;
        let key = (asset_id.clone(), prompt.revision);
        let state = &mut self.plugin_ui.prompt;
        if state.image_requested.as_ref() == Some(&key) {
            return None;
        }
        if state.image.key.as_ref() == Some(&key)
            && matches!(state.image.status, PromptImageStatus::Ready(_))
        {
            return None;
        }
        state.image_requested = Some(key.clone());
        if state.image.key.as_ref() != Some(&key) {
            state.image = PromptImageState {
                key: Some(key),
                status: PromptImageStatus::Loading,
            };
        }
        Some((asset_id, prompt.revision))
    }

    /// Install a `plugin_ui_asset` reply for the current prompt. Stale replies
    /// (the prompt changed meanwhile) are dropped.
    pub(crate) fn set_plugin_prompt_image(
        &mut self,
        asset_id: &str,
        revision: u64,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.visible_plugin_prompt().cloned() else {
            return;
        };
        if prompt.revision != revision || prompt.image_asset_id.as_deref() != Some(asset_id) {
            return;
        }
        let key = (asset_id.to_owned(), revision);
        let status = match result {
            Ok(base64) => match decode_png_base64(&base64) {
                Ok(image) => PromptImageStatus::Ready(image),
                Err(_) => PromptImageStatus::Failed("image could not be decoded".to_owned()),
            },
            Err(_) => PromptImageStatus::Failed("image unavailable".to_owned()),
        };
        self.plugin_ui.prompt.image = PromptImageState {
            key: Some(key),
            status,
        };
        cx.notify();
    }

    // ---- Host calls -------------------------------------------------------

    fn dispatch_host(
        &mut self,
        method: &'static str,
        args: Vec<HostArg>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(ShellAction::HostUiCall { method, args }, window, cx);
    }

    pub(crate) fn plugin_set_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_host(
            "plugin_set_enabled",
            vec![HostArg::Str(plugin_id.to_owned()), HostArg::Bool(enabled)],
            window,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn plugin_retry(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_host(
            "plugin_retry",
            vec![HostArg::Str(plugin_id.to_owned())],
            window,
            cx,
        );
        cx.notify();
    }

    /// "Install plugin…" in the Plugin Manager window: open the native folder
    /// picker and, if a folder is chosen, dispatch `plugin_install([path])`.
    /// Cancelling the picker sends nothing.
    pub(crate) fn plugin_pick_install_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_ui.management_busy.is_some() || !self.plugin_ui.open {
            cx.notify();
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(i18n::t("Select plugin folder"))),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            }
            .map(|path| path.display().to_string());
            this.update_in(cx, |this, window, cx| {
                this.plugin_pick_install_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn plugin_pick_install_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.plugin_ui.open {
            return;
        }
        let Some(path) = picked else {
            cx.notify();
            return;
        };
        if self.plugin_ui.management_busy.is_some() {
            return;
        }
        self.plugin_ui.management_busy = Some(PluginManagementBusy::begin(
            PluginBusyKind::Install,
            &self.state,
        ));
        self.dispatch_host("plugin_install", vec![HostArg::Str(path)], window, cx);
        cx.notify();
    }

    /// "Rescan" in the Plugin Manager window: dispatch `plugin_refresh([])`.
    pub(crate) fn plugin_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.plugin_ui.management_busy.is_some() {
            cx.notify();
            return;
        }
        self.plugin_ui.management_busy = Some(PluginManagementBusy::begin(
            PluginBusyKind::Refresh,
            &self.state,
        ));
        self.dispatch_host("plugin_refresh", Vec::new(), window, cx);
        cx.notify();
    }

    /// Opens the inline uninstall confirmation for one card; no Host call is
    /// sent until the red confirm button is explicitly activated.
    pub(crate) fn plugin_request_uninstall(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        self.plugin_ui.pending_uninstall = Some(plugin_id.to_owned());
        // Destructive confirmation starts on Cancel, never on the red button.
        self.plugin_ui.manager_focus = Some(PluginManagerFocus::CardCancelUninstall(
            plugin_id.to_owned(),
        ));
        cx.notify();
    }

    pub(crate) fn plugin_cancel_uninstall(&mut self, cx: &mut Context<Self>) {
        if let Some(plugin_id) = self.plugin_ui.pending_uninstall.take() {
            self.plugin_ui.manager_focus = Some(PluginManagerFocus::CardUninstall(plugin_id));
        }
        cx.notify();
    }

    fn plugin_confirm_uninstall(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_ui.pending_uninstall.as_deref() != Some(plugin_id) {
            return;
        }
        self.plugin_ui.pending_uninstall = None;
        self.plugin_ui.manager_focus = None;
        self.dispatch_host(
            "plugin_uninstall",
            vec![HostArg::Str(plugin_id.to_owned())],
            window,
            cx,
        );
        cx.notify();
    }

    fn close_plugin_manager(&mut self, cx: &mut Context<Self>) {
        self.plugin_ui.open = false;
        self.plugin_ui.pending_uninstall = None;
        self.plugin_ui.management_busy = None;
        self.plugin_ui.manager_focus = None;
        cx.notify();
    }

    /// Focus stops of the Plugin Manager window in Tab order.
    fn plugin_manager_focus_stops(
        &self,
        projection: &PluginUiProjection,
    ) -> Vec<PluginManagerFocus> {
        let mut stops = vec![PluginManagerFocus::Install, PluginManagerFocus::Refresh];
        let selected = self.plugin_ui.selected_plugin.clone();
        for card in &projection.plugins {
            if self.plugin_ui.pending_uninstall.as_deref() == Some(card.id.as_str()) {
                stops.push(PluginManagerFocus::CardCancelUninstall(card.id.clone()));
                stops.push(PluginManagerFocus::CardConfirmUninstall(card.id.clone()));
            }
            if selected.as_deref() == Some(card.id.as_str()) {
                if !card.settings.is_empty() {
                    stops.push(PluginManagerFocus::CardSettings(card.id.clone()));
                }
                stops.push(PluginManagerFocus::CardCancelSettings(card.id.clone()));
                stops.push(PluginManagerFocus::CardSaveSettings(card.id.clone()));
            } else {
                stops.push(PluginManagerFocus::CardSettings(card.id.clone()));
            }
            stops.push(PluginManagerFocus::CardToggle(card.id.clone()));
            stops.push(PluginManagerFocus::CardUninstall(card.id.clone()));
            stops.push(PluginManagerFocus::CardRetry(card.id.clone()));
            stops.push(PluginManagerFocus::CardConnect(card.id.clone()));
        }
        if !projection.panes.is_empty() {
            stops.push(PluginManagerFocus::RefreshPanes);
            for pane in &projection.panes {
                stops.push(PluginManagerFocus::PaneRefresh(pane.id.clone()));
            }
        }
        stops
    }

    fn plugin_manager_step_focus(&mut self, forward: bool) {
        let projection = self.state.plugin_ui.clone();
        let stops = self.plugin_manager_focus_stops(&projection);
        if stops.is_empty() {
            self.plugin_ui.manager_focus = None;
            return;
        }
        let current = self
            .plugin_ui
            .manager_focus
            .as_ref()
            .and_then(|focus| stops.iter().position(|candidate| candidate == focus));
        let next = match current {
            Some(index) if forward => stops[(index + 1) % stops.len()].clone(),
            Some(index) => stops[(index + stops.len() - 1) % stops.len()].clone(),
            None if forward => stops[0].clone(),
            None => stops[stops.len() - 1].clone(),
        };
        self.plugin_ui.manager_focus = Some(next);
    }

    fn plugin_manager_activate_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focus) = self.plugin_ui.manager_focus.clone() else {
            return;
        };
        let projection = self.state.plugin_ui.clone();
        let card = |id: &str| {
            projection
                .plugins
                .iter()
                .find(|card| card.id.as_str() == id)
                .cloned()
        };
        match focus {
            PluginManagerFocus::Install => self.plugin_pick_install_folder(window, cx),
            PluginManagerFocus::Refresh => self.plugin_refresh(window, cx),
            PluginManagerFocus::CardToggle(plugin_id) => {
                if let Some(card) = card(&plugin_id) {
                    if !card.busy {
                        self.plugin_set_enabled(&plugin_id, !card.enabled, window, cx);
                    }
                }
            }
            PluginManagerFocus::CardUninstall(plugin_id) => {
                if self.plugin_ui.management_busy.is_none() {
                    self.plugin_request_uninstall(&plugin_id, cx);
                }
            }
            PluginManagerFocus::CardCancelUninstall(_) => self.plugin_cancel_uninstall(cx),
            PluginManagerFocus::CardConfirmUninstall(plugin_id) => {
                if self.plugin_ui.management_busy.is_none() {
                    self.plugin_confirm_uninstall(&plugin_id, window, cx);
                }
            }
            PluginManagerFocus::CardSettings(plugin_id) => {
                if let Some(card) = card(&plugin_id) {
                    if self.plugin_ui.selected_plugin.as_deref() != Some(card.id.as_str()) {
                        self.plugin_ui.selected_plugin = Some(card.id.clone());
                        self.plugin_ui.setting_focus = None;
                    }
                    if let Some(setting) = card
                        .settings
                        .iter()
                        .find(|setting| kind_is_input(&setting.kind))
                    {
                        self.plugin_focus_setting(&card.id, &setting.id, cx);
                    }
                    cx.notify();
                }
            }
            PluginManagerFocus::CardCancelSettings(plugin_id) => {
                self.plugin_cancel_settings(&plugin_id, window, cx);
            }
            PluginManagerFocus::CardSaveSettings(plugin_id) => {
                if let Some(card) = card(&plugin_id) {
                    self.plugin_save_settings(&card, window, cx);
                }
            }
            PluginManagerFocus::CardRetry(plugin_id) => {
                if let Some(card) = card(&plugin_id) {
                    if !card.busy {
                        self.plugin_retry(&plugin_id, window, cx);
                    }
                }
            }
            PluginManagerFocus::CardConnect(plugin_id) => {
                if let Some(card) = card(&plugin_id) {
                    if card.enabled && !card.busy {
                        self.plugin_connect_session(&plugin_id, window, cx);
                    }
                }
            }
            PluginManagerFocus::RefreshPanes => self.plugin_panel_describe(window, cx),
            PluginManagerFocus::PaneRefresh(pane_id) => {
                if let Some(pane) = projection.panes.iter().find(|pane| pane.id == pane_id) {
                    self.plugin_pane_action(&pane.plugin_id.clone(), &pane.id.clone(), window, cx);
                }
            }
        }
    }

    /// Whether the UI-local busy guard for an install/rescan has finished
    /// (accepted status -> final status, card list change, or timeout).
    fn plugin_manager_busy_finished(&self, busy: &PluginManagementBusy) -> bool {
        if busy.started_at.elapsed() > PLUGIN_BUSY_TIMEOUT {
            return true;
        }
        if plugin_management_revision_changed(busy, self.state.plugin_ui.management_revision) {
            return true;
        }
        let accepted_kind = match busy.kind {
            PluginBusyKind::Install => "plugin-installing",
            PluginBusyKind::Refresh => "plugin-refreshing",
        };
        let status = self.state.status.status_text.trim();
        let kind = self.state.status.status_kind.as_str();
        if status != busy.baseline_status.trim() || kind != busy.baseline_kind.as_str() {
            // The accepted ("installing…"/"scanning…") status keeps the busy
            // guard; any other status (success, failure, Host call error)
            // finishes it. `plugin-installing` is only produced by an accepted
            // install, and a stale baseline with the same text is covered by
            // the card-list / timeout checks below.
            return kind != accepted_kind;
        }
        let cards: Vec<&str> = self
            .state
            .plugin_ui
            .plugins
            .iter()
            .map(|card| card.id.as_str())
            .collect();
        if cards.len() != busy.baseline_cards.len() {
            return true;
        }
        cards
            .iter()
            .zip(busy.baseline_cards.iter())
            .any(|(current, base)| *current != base.as_str())
    }

    /// Keydown handler for the Plugin Manager native tool window. Consumes
    /// every key while the window is open; setting fields first use the shared
    /// plugin settings field handler (typing, caret, Enter commit, Esc blur).
    pub(crate) fn handle_plugin_manager_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plugin_ui.open {
            return false;
        }
        if self.plugin_ui.setting_focus.is_some() && plugin_settings_key(self, ev, window, cx) {
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();
        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
        if key == "ime-commit" {
            return true;
        }
        if !plain {
            return true;
        }
        match key {
            "escape" | "esc" => {
                if self.plugin_ui.pending_uninstall.take().is_some() {
                    if let Some(focus) = self.plugin_ui.manager_focus.clone() {
                        if matches!(
                            focus,
                            PluginManagerFocus::CardCancelUninstall(_)
                                | PluginManagerFocus::CardConfirmUninstall(_)
                        ) {
                            self.plugin_ui.manager_focus = None;
                        }
                    }
                    cx.notify();
                } else if self.plugin_ui.setting_focus.is_some() {
                    self.plugin_ui.setting_focus = None;
                    cx.notify();
                } else {
                    self.close_plugin_manager(cx);
                }
                true
            }
            "tab" => {
                self.plugin_manager_step_focus(!modifiers.shift);
                cx.notify();
                true
            }
            "up" | "arrowup" | "arrow_up" => {
                self.plugin_manager_step_focus(false);
                cx.notify();
                true
            }
            "down" | "arrowdown" | "arrow_down" => {
                self.plugin_manager_step_focus(true);
                cx.notify();
                true
            }
            "enter" | "return" | "space" => {
                self.plugin_manager_activate_focused(window, cx);
                true
            }
            _ => true,
        }
    }

    pub(crate) fn plugin_connect_session(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_id = i64::try_from(self.host_window_id).unwrap_or(i64::MAX);
        self.dispatch_host(
            "plugin_session_start",
            vec![HostArg::Str(plugin_id.to_owned()), HostArg::Int(window_id)],
            window,
            cx,
        );
        cx.notify();
    }

    fn plugin_setting_update_value(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_host(
            "plugin_setting_update",
            vec![
                HostArg::Str(plugin_id.to_owned()),
                HostArg::Str(setting_id.to_owned()),
                HostArg::Str(value.to_owned()),
            ],
            window,
            cx,
        );
        cx.notify();
    }

    fn plugin_select_card(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        let already = self
            .plugin_ui
            .selected_plugin
            .as_deref()
            .is_some_and(|selected| selected == plugin_id);
        self.plugin_ui.selected_plugin = if already {
            None
        } else {
            Some(plugin_id.to_owned())
        };
        self.plugin_ui.setting_focus = None;
        cx.notify();
    }

    fn projected_setting(&self, plugin_id: &str, setting_id: &str) -> Option<PluginSettingView> {
        self.state
            .plugin_ui
            .plugins
            .iter()
            .find(|card| card.id == plugin_id)
            .and_then(|card| {
                card.settings
                    .iter()
                    .find(|setting| setting.id == setting_id)
            })
            .cloned()
    }

    /// Ensure a local draft exists for one text/number/secret setting, seeded
    /// from the Host-projected value (secrets are never projected: seeded empty).
    fn ensure_setting_draft(&mut self, plugin_id: &str, setting_id: &str) -> bool {
        let key = (plugin_id.to_owned(), setting_id.to_owned());
        if self.plugin_ui.setting_drafts.contains_key(&key) {
            return true;
        }
        let Some(setting) = self.projected_setting(plugin_id, setting_id) else {
            return false;
        };
        if !kind_is_input(&setting.kind) {
            return false;
        }
        let text = setting.value.clone();
        let caret = Caret::end_of(&text);
        self.plugin_ui
            .setting_drafts
            .insert(key, SettingDraft { text, caret });
        true
    }

    fn setting_draft_mut(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
    ) -> Option<&mut SettingDraft> {
        if !self.ensure_setting_draft(plugin_id, setting_id) {
            return None;
        }
        self.plugin_ui
            .setting_drafts
            .get_mut(&(plugin_id.to_owned(), setting_id.to_owned()))
    }

    pub(crate) fn plugin_focus_setting(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_setting_draft(plugin_id, setting_id) {
            return;
        }
        self.plugin_ui.setting_focus = Some((plugin_id.to_owned(), setting_id.to_owned()));
        cx.notify();
    }

    fn editable_setting_ids(&self, plugin_id: &str) -> Vec<String> {
        self.state
            .plugin_ui
            .plugins
            .iter()
            .find(|card| card.id == plugin_id)
            .map(|card| {
                card.settings
                    .iter()
                    .filter(|setting| kind_is_input(&setting.kind))
                    .map(|setting| setting.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn plugin_move_setting_focus(
        &mut self,
        plugin_id: &str,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let ids = self.editable_setting_ids(plugin_id);
        if ids.is_empty() {
            self.plugin_ui.setting_focus = None;
            cx.notify();
            return;
        }
        let current = self
            .plugin_ui
            .setting_focus
            .as_ref()
            .and_then(|(_, id)| ids.iter().position(|candidate| candidate == id));
        let next = match current {
            Some(index) if forward => ids[(index + 1) % ids.len()].clone(),
            Some(index) => ids[(index + ids.len() - 1) % ids.len()].clone(),
            None if forward => ids[0].clone(),
            None => ids[ids.len() - 1].clone(),
        };
        self.plugin_focus_setting(plugin_id, &next, cx);
    }

    fn plugin_append_setting_text(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        kind: &str,
        text: &str,
    ) {
        let filtered = filter_input_text(kind, text);
        if filtered.is_empty() {
            return;
        }
        if let Some(draft) = self.setting_draft_mut(plugin_id, setting_id) {
            text_edit::insert(&mut draft.text, &mut draft.caret, &filtered);
        }
    }

    fn plugin_commit_setting_field(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self
            .plugin_ui
            .setting_drafts
            .get(&(plugin_id.to_owned(), setting_id.to_owned()))
            .map(|draft| draft.text.clone())
        else {
            return;
        };
        if kind == FIELD_KIND_SECRET && draft.is_empty() {
            // Never send an empty secret: it would clear the stored value.
            return;
        }
        self.dispatch_host(
            "plugin_setting_update",
            vec![
                HostArg::Str(plugin_id.to_owned()),
                HostArg::Str(setting_id.to_owned()),
                HostArg::Str(draft),
            ],
            window,
            cx,
        );
        if kind == FIELD_KIND_SECRET {
            // Secrets are write-only: drop the local buffer after sending it.
            self.plugin_ui
                .setting_drafts
                .remove(&(plugin_id.to_owned(), setting_id.to_owned()));
            self.plugin_ui.setting_focus = None;
        }
        cx.notify();
    }

    /// Dirty local drafts of one plugin card, in stable key order.
    fn dirty_setting_drafts(&self, card: &PluginCard) -> Vec<(String, String, bool)> {
        let mut dirty = Vec::new();
        for setting in &card.settings {
            let Some(draft) = self
                .plugin_ui
                .setting_drafts
                .get(&(card.id.clone(), setting.id.clone()))
            else {
                continue;
            };
            if setting.kind == FIELD_KIND_SECRET {
                if !draft.text.is_empty() {
                    dirty.push((setting.id.clone(), draft.text.clone(), true));
                }
            } else if kind_is_input(&setting.kind) && draft.text != setting.value {
                dirty.push((setting.id.clone(), draft.text.clone(), false));
            }
        }
        dirty
    }

    fn clear_plugin_drafts(&mut self, plugin_id: &str) {
        self.plugin_ui
            .setting_drafts
            .retain(|(owner, _), _| owner != plugin_id);
        if let Some((focused_plugin, _)) = self.plugin_ui.setting_focus.clone() {
            if focused_plugin == plugin_id {
                self.plugin_ui.setting_focus = None;
            }
        }
    }

    /// Save: send every locally dirty setting update first (so the Host draft
    /// matches what the user typed), then `plugin_setting_save([id])`.
    pub(crate) fn plugin_save_settings(
        &mut self,
        card: &PluginCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if card.busy {
            return;
        }
        let dirty = self.dirty_setting_drafts(card);
        for (setting_id, value, _) in &dirty {
            self.dispatch_host(
                "plugin_setting_update",
                vec![
                    HostArg::Str(card.id.clone()),
                    HostArg::Str(setting_id.clone()),
                    HostArg::Str(value.clone()),
                ],
                window,
                cx,
            );
        }
        self.clear_plugin_drafts(&card.id);
        self.dispatch_host(
            "plugin_setting_save",
            vec![HostArg::Str(card.id.clone())],
            window,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn plugin_cancel_settings(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_plugin_drafts(plugin_id);
        self.dispatch_host(
            "plugin_setting_cancel",
            vec![HostArg::Str(plugin_id.to_owned())],
            window,
            cx,
        );
        cx.notify();
    }

    fn plugin_pane_action(
        &mut self,
        plugin_id: &str,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefix = format!("plugin:{plugin_id}:");
        let panel_id = pane_id.strip_prefix(&prefix).unwrap_or(pane_id).to_owned();
        self.dispatch_host(
            "plugin_panel_action",
            vec![
                HostArg::Str(plugin_id.to_owned()),
                HostArg::Str(panel_id),
                HostArg::Str("refresh".to_owned()),
                HostArg::Str("{}".to_owned()),
            ],
            window,
            cx,
        );
        cx.notify();
    }

    fn plugin_panel_describe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_host("plugin_panel_describe", Vec::new(), window, cx);
        cx.notify();
    }

    // ---- Prompt actions ---------------------------------------------------

    fn prompt_submitting(&self) -> bool {
        self.plugin_ui.prompt.submitting(Instant::now())
    }

    pub(crate) fn plugin_prompt_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.visible_plugin_prompt().cloned() else {
            return;
        };
        if prompt.busy || self.prompt_submitting() {
            return;
        }
        self.plugin_ui.prompt.note_submitted();
        let answer = self.plugin_ui.prompt.answer(&prompt);
        let json = serde_json::to_string(&answer).unwrap_or_else(|_| "{}".to_owned());
        let revision = i64::try_from(prompt.revision).unwrap_or(i64::MAX);
        self.ime.set_accepts_text(false);
        self.dispatch_host(
            "plugin_ui_prompt_submit",
            vec![
                HostArg::Str(prompt.id),
                HostArg::Int(revision),
                HostArg::Str(json),
            ],
            window,
            cx,
        );
        cx.notify();
    }

    pub(crate) fn plugin_prompt_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.visible_plugin_prompt().cloned() else {
            return;
        };
        if prompt.busy || self.prompt_submitting() {
            return;
        }
        self.plugin_ui.prompt.note_submitted();
        let revision = i64::try_from(prompt.revision).unwrap_or(i64::MAX);
        self.ime.set_accepts_text(false);
        self.dispatch_host(
            "plugin_ui_prompt_cancel",
            vec![HostArg::Str(prompt.id), HostArg::Int(revision)],
            window,
            cx,
        );
        cx.notify();
    }

    fn plugin_prompt_focus_field(
        &mut self,
        index: usize,
        prompt: &PluginPromptView,
        cx: &mut Context<Self>,
    ) {
        self.plugin_ui.prompt.focus_field(index, prompt);
        if let Some(field) = prompt.fields.get(index) {
            let value = self.plugin_ui.prompt.value(field);
            let caret = self
                .plugin_ui
                .prompt
                .carets
                .get(&field.id)
                .copied()
                .unwrap_or_else(|| Caret::end_of(&value));
            self.plugin_ui.prompt.carets.insert(field.id.clone(), caret);
        }
        cx.notify();
    }

    fn plugin_prompt_toggle_field(
        &mut self,
        index: usize,
        prompt: &PluginPromptView,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = prompt.fields.get(index) else {
            return;
        };
        if field.kind != FIELD_KIND_TOGGLE {
            return;
        }
        let current = self.plugin_ui.prompt.value(field);
        let next = if current == "true" { "false" } else { "true" };
        self.plugin_ui
            .prompt
            .set_field_text(&field.id, next.to_owned());
        self.plugin_ui.prompt.focus = PromptFocus::Field(index);
        cx.notify();
    }

    fn plugin_prompt_set_choice(
        &mut self,
        index: usize,
        option_id: String,
        prompt: &PluginPromptView,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = prompt.fields.get(index) else {
            return;
        };
        if field.kind != FIELD_KIND_CHOICE {
            return;
        }
        self.plugin_ui.prompt.set_field_text(&field.id, option_id);
        self.plugin_ui.prompt.focus = PromptFocus::Field(index);
        cx.notify();
    }

    fn plugin_prompt_select_item(&mut self, item_id: &str, cx: &mut Context<Self>) {
        self.plugin_ui.prompt.select_item(item_id);
        self.plugin_ui.prompt.focus = PromptFocus::Items;
        cx.notify();
    }

    fn plugin_prompt_text_key(
        &mut self,
        ev: &KeyDownEvent,
        prompt: &PluginPromptView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PromptFocus::Field(index) = self.plugin_ui.prompt.focus else {
            return;
        };
        let Some(field) = prompt.fields.get(index).cloned() else {
            return;
        };
        if !kind_is_input(&field.kind) {
            return;
        }
        let kind = field.kind.clone();
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();
        if matches!(key, "escape" | "esc") {
            self.plugin_prompt_cancel(window, cx);
            return;
        }
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.plugin_prompt_insert_text(&field, &kind, text);
            }
            cx.notify();
            return;
        }
        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                let letter = |target: char| {
                    let target = target.to_string();
                    key.eq_ignore_ascii_case(&target)
                        || keystroke
                            .key_char
                            .as_deref()
                            .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
                };
                if letter('v') {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.plugin_prompt_insert_text(&field, &kind, &text);
                    }
                } else if letter('a') {
                    if let Some(value) = self.plugin_ui.prompt.values.get(&field.id) {
                        let len = text_edit::char_len(value);
                        self.plugin_ui.prompt.carets.insert(
                            field.id.clone(),
                            Caret {
                                pos: len,
                                anchor: 0,
                            },
                        );
                    }
                } else if letter('c') || letter('x') {
                    if kind != FIELD_KIND_SECRET {
                        let caret = self.plugin_ui.prompt.caret(&field);
                        let value = self.plugin_ui.prompt.value(&field);
                        let selected = caret.selection(&value).map(str::to_owned);
                        if let Some(selected) = selected {
                            cx.write_to_clipboard(ClipboardItem::new_string(selected));
                            if letter('x') {
                                if let Some(draft) = self
                                    .plugin_ui
                                    .prompt
                                    .values
                                    .get_mut(&field.id)
                                    .zip(self.plugin_ui.prompt.carets.get_mut(&field.id))
                                {
                                    text_edit::cut(draft.0, draft.1);
                                }
                            }
                        }
                    }
                } else {
                    let motion = match key {
                        "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                        "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                        "home" => Some(Motion::DocHome),
                        "end" => Some(Motion::DocEnd),
                        _ => None,
                    };
                    if let Some(motion) = motion {
                        self.plugin_prompt_move_caret(&field, motion, modifiers.shift);
                    }
                }
            }
            cx.notify();
            return;
        }
        match key {
            "tab" => {
                self.plugin_ui.prompt.move_focus(prompt, !modifiers.shift);
                cx.notify();
                return;
            }
            "enter" | "return" => {
                self.plugin_prompt_submit(window, cx);
                return;
            }
            "backspace" | "bs" => {
                self.plugin_prompt_edit_text(&field, |text, caret| {
                    text_edit::backspace(text, caret);
                });
            }
            "delete" | "del" => {
                self.plugin_prompt_edit_text(&field, |text, caret| {
                    text_edit::delete(text, caret);
                });
            }
            "left" | "arrowleft" | "arrow_left" => {
                self.plugin_prompt_move_caret(&field, Motion::Left, modifiers.shift);
            }
            "right" | "arrowright" | "arrow_right" => {
                self.plugin_prompt_move_caret(&field, Motion::Right, modifiers.shift);
            }
            "home" => {
                self.plugin_prompt_move_caret(&field, Motion::Home, modifiers.shift);
            }
            "end" => {
                self.plugin_prompt_move_caret(&field, Motion::End, modifiers.shift);
            }
            "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {}
            "space" => {
                self.plugin_prompt_insert_text(&field, &kind, " ");
            }
            "ime-commit" => {
                if let Some(text) = keystroke.key_char.as_deref() {
                    self.plugin_prompt_insert_text(&field, &kind, text);
                }
            }
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.plugin_prompt_insert_text(&field, &kind, text);
                } else if key.chars().count() == 1 {
                    self.plugin_prompt_insert_text(&field, &kind, key);
                }
            }
        }
        cx.notify();
    }

    fn plugin_prompt_insert_text(&mut self, field: &PluginFieldView, kind: &str, text: &str) {
        let filtered = filter_input_text(kind, text);
        if filtered.is_empty() {
            return;
        }
        let caret = self.plugin_ui.prompt.caret(field);
        self.plugin_ui.prompt.carets.insert(field.id.clone(), caret);
        let element = self
            .plugin_ui
            .prompt
            .values
            .entry(field.id.clone())
            .or_insert_with(|| initial_prompt_value(field));
        let mut caret = self
            .plugin_ui
            .prompt
            .carets
            .get(&field.id)
            .copied()
            .unwrap_or_else(|| Caret::end_of(element));
        text_edit::insert(element, &mut caret, &filtered);
        self.plugin_ui.prompt.carets.insert(field.id.clone(), caret);
    }

    fn plugin_prompt_edit_text(
        &mut self,
        field: &PluginFieldView,
        edit: impl Fn(&mut String, &mut Caret),
    ) {
        let mut caret = self.plugin_ui.prompt.caret(field);
        let element = self
            .plugin_ui
            .prompt
            .values
            .entry(field.id.clone())
            .or_insert_with(|| initial_prompt_value(field));
        edit(element, &mut caret);
        self.plugin_ui.prompt.carets.insert(field.id.clone(), caret);
    }

    fn plugin_prompt_move_caret(&mut self, field: &PluginFieldView, motion: Motion, extend: bool) {
        let mut caret = self.plugin_ui.prompt.caret(field);
        let value = self.plugin_ui.prompt.value(field);
        text_edit::move_caret(&value, &mut caret, motion, extend);
        self.plugin_ui.prompt.carets.insert(field.id.clone(), caret);
    }

    /// Root key handler for the topmost plugin prompt overlay. Every key is
    /// consumed while the prompt is visible.
    pub(crate) fn handle_plugin_prompt_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.visible_plugin_prompt().cloned() else {
            return;
        };
        if prompt.busy || self.prompt_submitting() {
            return;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();
        match self.plugin_ui.prompt.focus {
            PromptFocus::Field(index) => {
                let Some(field) = prompt.fields.get(index).cloned() else {
                    return;
                };
                if kind_is_input(&field.kind) {
                    self.plugin_prompt_text_key(ev, &prompt, window, cx);
                    return;
                }
                if matches!(key, "escape" | "esc") {
                    self.plugin_prompt_cancel(window, cx);
                    return;
                }
                if modifiers.control || modifiers.alt || modifiers.platform {
                    return;
                }
                match key {
                    "tab" => {
                        self.plugin_ui.prompt.move_focus(&prompt, !modifiers.shift);
                    }
                    "enter" | "return" | "space" => {
                        if field.kind == FIELD_KIND_TOGGLE {
                            self.plugin_prompt_toggle_field(index, &prompt, cx);
                        } else if field.kind == FIELD_KIND_CHOICE {
                            let current = self.plugin_ui.prompt.value(&field);
                            let options = &field.options;
                            if !options.is_empty() {
                                let next = options
                                    .iter()
                                    .position(|option| option.id == current)
                                    .map(|position| (position + 1) % options.len())
                                    .unwrap_or(0);
                                if let Some(option) = options.get(next) {
                                    self.plugin_ui
                                        .prompt
                                        .set_field_text(&field.id, option.id.clone());
                                }
                            }
                        }
                    }
                    "left" | "arrowleft" | "arrow_left" | "right" | "arrowright"
                    | "arrow_right"
                        if field.kind == FIELD_KIND_CHOICE =>
                    {
                        let current = self.plugin_ui.prompt.value(&field);
                        let options = &field.options;
                        if !options.is_empty() {
                            let position = options
                                .iter()
                                .position(|option| option.id == current)
                                .unwrap_or(0);
                            let next = if matches!(key, "left" | "arrowleft" | "arrow_left") {
                                (position + options.len() - 1) % options.len()
                            } else {
                                (position + 1) % options.len()
                            };
                            if let Some(option) = options.get(next) {
                                self.plugin_ui
                                    .prompt
                                    .set_field_text(&field.id, option.id.clone());
                            }
                        }
                    }
                    "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {
                        self.plugin_ui
                            .prompt
                            .move_focus(&prompt, !matches!(key, "up" | "arrowup" | "arrow_up"));
                    }
                    _ => {}
                }
                cx.notify();
            }
            PromptFocus::Items => {
                if matches!(key, "escape" | "esc") {
                    self.plugin_prompt_cancel(window, cx);
                    return;
                }
                if modifiers.control || modifiers.alt || modifiers.platform {
                    return;
                }
                match key {
                    "tab" => {
                        self.plugin_ui.prompt.move_focus(&prompt, !modifiers.shift);
                    }
                    "up" | "arrowup" | "arrow_up" => {
                        self.plugin_ui.prompt.step_item(&prompt, -1);
                    }
                    "down" | "arrowdown" | "arrow_down" => {
                        self.plugin_ui.prompt.step_item(&prompt, 1);
                    }
                    "left" | "arrowleft" | "arrow_left" => {
                        self.plugin_ui.prompt.step_item(&prompt, -1);
                    }
                    "right" | "arrowright" | "arrow_right" => {
                        self.plugin_ui.prompt.step_item(&prompt, 1);
                    }
                    "enter" | "return" | "space" => {
                        self.plugin_prompt_submit(window, cx);
                        return;
                    }
                    _ => {}
                }
                cx.notify();
            }
            PromptFocus::Confirm | PromptFocus::Cancel => {
                if matches!(key, "escape" | "esc") {
                    self.plugin_prompt_cancel(window, cx);
                    return;
                }
                if modifiers.control || modifiers.alt || modifiers.platform {
                    return;
                }
                match key {
                    "tab" => {
                        self.plugin_ui.prompt.move_focus(&prompt, !modifiers.shift);
                    }
                    "left" | "arrowleft" | "arrow_left" | "right" | "arrowright"
                    | "arrow_right" => {
                        self.plugin_ui.prompt.focus =
                            if self.plugin_ui.prompt.focus == PromptFocus::Confirm {
                                PromptFocus::Cancel
                            } else {
                                PromptFocus::Confirm
                            };
                    }
                    "enter" | "return" | "space" => {
                        if self.plugin_ui.prompt.focus == PromptFocus::Confirm {
                            self.plugin_prompt_submit(window, cx);
                        } else {
                            self.plugin_prompt_cancel(window, cx);
                        }
                        return;
                    }
                    _ => {}
                }
                cx.notify();
            }
        }
    }

    /// Topmost plugin prompt overlay (painted last in main and tool windows).
    pub(crate) fn plugin_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        self.sync_plugin_prompt_state();
        let prompt = self.visible_plugin_prompt().cloned()?;
        let snapshot = self.plugin_ui.prompt.clone();
        let busy = prompt.busy || snapshot.submitting(Instant::now());

        let title = if prompt.title.trim().is_empty() {
            SharedString::from(i18n::t("Plugin"))
        } else {
            SharedString::from(prompt.title.clone())
        };
        let mut card = div()
            .id("plugin-prompt-card")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(520.0))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .p_4()
            .rounded_lg()
            .bg(theme.overlay_bg)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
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
            .on_scroll(cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
            .child(
                div()
                    .flex_none()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            );

        if !prompt.body.trim().is_empty() {
            card = card.child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(prompt.body.clone())),
            );
        }

        if let Some(link) = prompt
            .link
            .as_deref()
            .map(str::trim)
            .filter(|link| plugin_link_allowed(link))
            .map(str::to_owned)
        {
            let link_for_click = link.clone();
            card = card.child(
                div()
                    .id("plugin-prompt-link")
                    .flex_none()
                    .text_xs()
                    .text_color(theme.accent)
                    .cursor_pointer()
                    .hover(|style| style.text_color(theme.accent_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |_this, _ev, _window, cx| {
                        cx.stop_propagation();
                        if plugin_link_allowed(&link_for_click) {
                            cx.open_url(link_for_click.trim());
                        }
                    }))
                    .child(SharedString::from(link)),
            );
        }

        if let Some(asset_id) = prompt
            .image_asset_id
            .as_deref()
            .filter(|asset| !asset.is_empty())
        {
            let key = (asset_id.to_owned(), prompt.revision);
            if snapshot.image.key.as_ref() == Some(&key) {
                match &snapshot.image.status {
                    PromptImageStatus::Ready(image) => {
                        card = card.child(
                            div()
                                .id("plugin-prompt-image")
                                .flex_none()
                                .w_full()
                                .h(px(200.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    img(image.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                ),
                        );
                    }
                    PromptImageStatus::Failed(_) => {
                        card = card.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(i18n::t("Image unavailable")),
                        );
                    }
                    PromptImageStatus::Loading => {
                        card = card.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(i18n::t("Loading image…")),
                        );
                    }
                }
            } else {
                card = card.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(i18n::t("Loading image…")),
                );
            }
        }

        for (index, field) in prompt.fields.iter().enumerate() {
            let field_title = if field.label.trim().is_empty() {
                field.id.clone()
            } else {
                field.label.clone()
            };
            let mut field_col = div()
                .id(SharedString::from(format!("plugin-prompt-field-{index}")))
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.text_primary)
                        .child(SharedString::from(field_title.clone())),
                );
            if !field.description.trim().is_empty() {
                field_col = field_col.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(field.description.clone())),
                );
            }
            let focused = snapshot.focus == PromptFocus::Field(index);
            match field.kind.as_str() {
                FIELD_KIND_TEXT | FIELD_KIND_SECRET | FIELD_KIND_NUMBER => {
                    let value = snapshot.value(field);
                    let secret = field.kind == FIELD_KIND_SECRET;
                    let display = if secret {
                        mask_secret(&value)
                    } else {
                        value.clone()
                    };
                    let caret = snapshot.caret(field);
                    let placeholder = if field.placeholder.is_empty() {
                        if secret {
                            i18n::t("Enter a new value").to_owned()
                        } else {
                            String::new()
                        }
                    } else {
                        field.placeholder.clone()
                    };
                    let input = prompt_input(
                        SharedString::from(format!("plugin-prompt-input-{index}")),
                        SharedString::from(field_title),
                        display,
                        caret,
                        placeholder,
                        focused,
                        theme,
                        cx,
                        {
                            let prompt_for_click = prompt.clone();
                            move |this: &mut ShellView,
                                  _ev: &gpui::MouseDownEvent,
                                  _window: &mut Window,
                                  cx: &mut Context<ShellView>| {
                                cx.stop_propagation();
                                this.plugin_prompt_focus_field(index, &prompt_for_click, cx);
                            }
                        },
                    );
                    field_col = field_col.child(input);
                }
                FIELD_KIND_TOGGLE => {
                    let on = snapshot.value(field) == "true";
                    let label = SharedString::from(field_title.clone());
                    let label_for_toggle = label.clone();
                    let prompt_for_toggle = prompt.clone();
                    let toggle = div()
                        .id(SharedString::from(format!("plugin-prompt-toggle-{index}")))
                        .role(Role::Switch)
                        .aria_label(label)
                        .aria_toggled(if on { Toggled::True } else { Toggled::False })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .w_full()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(if focused {
                            theme.focus_ring
                        } else {
                            theme.border
                        })
                        .bg(theme.control_bg)
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.control_hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.plugin_prompt_toggle_field(index, &prompt_for_toggle, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child(label_for_toggle),
                        )
                        .child(settings_style::switch_control(theme, on));
                    field_col = field_col.child(toggle);
                }
                FIELD_KIND_CHOICE => {
                    let selected_value = snapshot.value(field);
                    let mut track = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap_1()
                        .w_full()
                        .flex_none()
                        .p(px(2.0))
                        .rounded_md()
                        .bg(theme.control_bg);
                    for (option_index, option) in field.options.iter().enumerate() {
                        let selected = option.id == selected_value;
                        let label = if option.label.trim().is_empty() {
                            option.id.clone()
                        } else {
                            option.label.clone()
                        };
                        let option_id = option.id.clone();
                        let prompt_for_click = prompt.clone();
                        let pill = div()
                            .id(SharedString::from(format!(
                                "plugin-prompt-choice-{index}-{option_index}"
                            )))
                            .role(Role::ListItem)
                            .aria_label(SharedString::from(label.clone()))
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
                            .cursor_pointer()
                            .hover(|style| style.text_color(theme.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                            )
                            .on_click(cx.listener(move |this, _ev, _window, cx| {
                                cx.stop_propagation();
                                this.plugin_prompt_set_choice(
                                    index,
                                    option_id.clone(),
                                    &prompt_for_click,
                                    cx,
                                );
                            }))
                            .child(SharedString::from(label));
                        track = track.child(pill);
                    }
                    field_col = field_col.child(track);
                }
                _ => {
                    let value = snapshot.value(field);
                    if !value.is_empty() {
                        field_col = field_col.child(
                            div()
                                .text_sm()
                                .text_color(theme.text_primary)
                                .child(SharedString::from(value)),
                        );
                    }
                }
            }
            if !field.error.trim().is_empty() {
                field_col = field_col.child(
                    div()
                        .text_xs()
                        .text_color(theme.critical)
                        .child(SharedString::from(field.error.clone())),
                );
            }
            card = card.child(field_col);
        }

        if !prompt.items.is_empty() {
            let mut list = div()
                .id("plugin-prompt-items")
                .role(Role::List)
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none();
            if snapshot.focus == PromptFocus::Items {
                list = list
                    .rounded_md()
                    .border_1()
                    .border_color(theme.focus_ring)
                    .p(px(2.0));
            }
            for (item_index, item) in prompt.items.iter().enumerate() {
                let selected = snapshot.selected.as_deref() == Some(item.id.as_str());
                let label = if item.label.trim().is_empty() {
                    item.id.clone()
                } else {
                    item.label.clone()
                };
                let item_id = item.id.clone();
                let mut row = div()
                    .id(SharedString::from(format!(
                        "plugin-prompt-item-{item_index}"
                    )))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_selected(selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.plugin_prompt_select_item(&item_id, cx);
                        }),
                    );
                if selected {
                    row = row
                        .bg(theme.accent_soft)
                        .border_1()
                        .border_color(theme.accent);
                } else {
                    row = row.hover(|style| style.bg(theme.hover_bg));
                }
                row = row.child(
                    div().flex_1().min_w_0().flex().flex_col().gap_0p5().child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(SharedString::from(label)),
                    ),
                );
                if !item.description.trim().is_empty() {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(item.description.clone())),
                    );
                }
                list = list.child(row);
            }
            card = card.child(list);
        }

        let confirm_label = if prompt.confirm_label.trim().is_empty() {
            i18n::t("Confirm").to_owned()
        } else {
            prompt.confirm_label.clone()
        };
        let cancel_label = if prompt.cancel_label.trim().is_empty() {
            i18n::t("Cancel").to_owned()
        } else {
            prompt.cancel_label.clone()
        };
        let cancel_button = prompt_button(
            "plugin-prompt-cancel",
            cancel_label,
            false,
            snapshot.focus == PromptFocus::Cancel,
            busy,
            theme,
            cx,
            |this, window, cx| this.plugin_prompt_cancel(window, cx),
        );
        let confirm_button = prompt_button(
            "plugin-prompt-confirm",
            confirm_label,
            true,
            snapshot.focus == PromptFocus::Confirm,
            busy,
            theme,
            cx,
            |this, window, cx| this.plugin_prompt_submit(window, cx),
        );
        let mut footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .when(busy, |el| el.child(i18n::t("Waiting for the plugin…"))),
            )
            .child(cancel_button)
            .child(confirm_button);
        // Keep the flex_1 placeholder from collapsing the footer.
        footer = footer.justify_end();
        card = card.child(footer);

        Some(
            div()
                .id("plugin-prompt-scrim")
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
                        this.plugin_prompt_cancel(window, cx);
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
                .child(card),
        )
    }

    // ---- Settings → Plugins page -----------------------------------------

    /// Full-bleed native Plugin Manager tool window content: header with
    /// install/rescan actions and a scrollable body of plugin cards + panes.
    pub(crate) fn plugin_manager_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.plugin_ui.open {
            return None;
        }
        // Clear a completed operation before reading the busy state for this
        // frame. Clearing it later inside plugin_manager_page would only
        // affect the next render, leaving the header stuck on "Scanning…"
        // until another unrelated event happens.
        if let Some(busy) = self.plugin_ui.management_busy.clone() {
            if self.plugin_manager_busy_finished(&busy) {
                self.plugin_ui.management_busy = None;
            }
        }
        let busy = self.plugin_ui.management_busy.clone();
        let busy_kind = busy.as_ref().map(|busy| busy.kind);
        let management_error = self.state.plugin_ui.management_error.clone();
        let install_focused = self.plugin_ui.manager_focus == Some(PluginManagerFocus::Install);
        let refresh_focused = self.plugin_ui.manager_focus == Some(PluginManagerFocus::Refresh);

        let mut title_col = div().flex().flex_col().gap_0p5().min_w_0().flex_1().child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(i18n::t("Plugin Manager")),
        );
        if let Some(kind) = busy_kind {
            title_col = title_col.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(kind.busy_label()),
            );
        }
        let install_button = plugin_small_button(
            "plugin-install-button".to_owned(),
            i18n::t("Install plugin…"),
            busy_kind.is_none(),
            install_focused,
            theme,
            cx,
            |this, window, cx| this.plugin_pick_install_folder(window, cx),
        );
        let refresh_button = plugin_small_button(
            "plugin-refresh-button".to_owned(),
            i18n::t("Rescan"),
            busy_kind.is_none(),
            refresh_focused,
            theme,
            cx,
            |this, window, cx| this.plugin_refresh(window, cx),
        );
        let header = div()
            .id("plugin-manager-header")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .flex_none()
            .child(title_col)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .child(install_button)
                    .child(refresh_button),
            );

        let body = self.plugin_manager_page(theme, cx);
        let mut root = div()
            .id("plugin-manager-root")
            .role(Role::Dialog)
            .aria_label(SharedString::from(i18n::t("Plugin Manager")))
            .flex()
            .flex_col()
            .gap_3()
            .size_full()
            .px_4()
            .py_4()
            .child(header);
        if !management_error.is_empty() {
            root = root.child(
                div()
                    .id("plugin-manager-error")
                    .w_full()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(theme.critical)
                    .child(management_error),
            );
        }
        Some(
            root.child(
                div()
                    .id("plugin-manager-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            ),
        )
    }

    /// Plugin Manager body: installed plugin cards (empty state when none) and
    /// the open plugin panes list. Applies local-state pruning from the latest
    /// Host projection; never mutates the Host projection optimistically.
    pub(crate) fn plugin_manager_page(&mut self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let projection = self.state.plugin_ui.clone();
        if let Some(busy) = self.plugin_ui.management_busy.clone() {
            if self.plugin_manager_busy_finished(&busy) {
                self.plugin_ui.management_busy = None;
            }
        }
        self.plugin_ui.selected_plugin = self
            .plugin_ui
            .selected_plugin
            .clone()
            .filter(|id| projection.plugins.iter().any(|card| &card.id == id));
        if let Some(pending) = self.plugin_ui.pending_uninstall.clone() {
            if !projection.plugins.iter().any(|card| card.id == pending) {
                self.plugin_ui.pending_uninstall = None;
                if self.plugin_ui.manager_focus.as_ref().is_some_and(|focus| {
                    matches!(
                        focus,
                        PluginManagerFocus::CardCancelUninstall(id)
                            | PluginManagerFocus::CardConfirmUninstall(id)
                            if id == &pending
                    )
                }) {
                    self.plugin_ui.manager_focus = None;
                }
            }
        }
        self.plugin_ui
            .setting_drafts
            .retain(|(plugin_id, setting_id), _| {
                projection.plugins.iter().any(|card| {
                    &card.id == plugin_id
                        && card
                            .settings
                            .iter()
                            .any(|setting| &setting.id == setting_id)
                })
            });
        if let Some((plugin_id, setting_id)) = self.plugin_ui.setting_focus.clone() {
            let valid = projection.plugins.iter().any(|card| {
                card.id == plugin_id
                    && card
                        .settings
                        .iter()
                        .any(|setting| setting.id == setting_id && kind_is_input(&setting.kind))
            });
            if !valid {
                self.plugin_ui.setting_focus = None;
            }
        }
        if let Some(focus) = self.plugin_ui.manager_focus.clone() {
            if !self
                .plugin_manager_focus_stops(&projection)
                .contains(&focus)
            {
                self.plugin_ui.manager_focus = None;
            }
        }
        let ui = self.plugin_ui.clone();

        let mut page = div().flex().flex_col().gap_3().w_full();
        if projection.plugins.is_empty() {
            page = page.child(
                settings_style::group(theme).child(
                    div()
                        .px_3()
                        .py_3()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(i18n::t("No plugins installed.")),
                ),
            );
        } else {
            let mut list = div()
                .id("plugin-manager-list")
                .flex()
                .flex_col()
                .gap_2()
                .w_full()
                .flex_none();
            for card in &projection.plugins {
                let selected_card = ui
                    .selected_plugin
                    .as_deref()
                    .is_some_and(|selected| selected == card.id.as_str());
                list = list.child(plugin_card_view(theme, card, selected_card, &ui, cx));
            }
            page = page.child(list);
        }

        // ---- Open plugin panes --------------------------------------------
        let mut panes = settings_style::group(theme);
        let panes_refresh_focused = ui.manager_focus == Some(PluginManagerFocus::RefreshPanes);
        let pane_header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(i18n::t("Plugin panes")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(i18n::t("Panes opened by running plugins.")),
                    ),
            )
            .child(plugin_small_button(
                "plugin-pane-describe".to_owned(),
                i18n::t("Refresh panes"),
                true,
                panes_refresh_focused,
                theme,
                cx,
                |this, window, cx| this.plugin_panel_describe(window, cx),
            ));
        panes = panes.child(pane_header);
        if projection.panes.is_empty() {
            panes = panes.child(settings_style::divider(theme)).child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(i18n::t("No plugin panes are open.")),
            );
        } else {
            for pane in &projection.panes {
                let focused =
                    ui.manager_focus == Some(PluginManagerFocus::PaneRefresh(pane.id.clone()));
                panes = panes.child(settings_style::divider(theme));
                panes = panes.child(plugin_pane_view(theme, pane, focused, cx));
            }
        }
        page = page.child(panes);
        page
    }

    /// Dock body for `DockPanel::Plugins`: renders the Host-projected
    /// `plugin_ui.panes` in the same compact rows as Settings → Plugins, plus
    /// a Refresh button that asks the Host to re-run `panel.describe`.
    pub(crate) fn plugin_panes_body(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut body = div()
            .id("dock-plugins-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    this.focus_dock_panel(DockPanel::Plugins, cx);
                }),
            );
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w_full()
            .flex_none()
            .px_2()
            .py_1()
            .child(plugin_small_button(
                "dock-plugin-pane-describe".to_owned(),
                i18n::t("Refresh panes"),
                true,
                false,
                theme,
                cx,
                |this, window, cx| this.plugin_panel_describe(window, cx),
            ));
        body = body.child(header);
        if self.state.plugin_ui.panes.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .p_4()
                    .text_center()
                    .child(
                        div()
                            .text_color(theme.text_secondary)
                            .child(i18n::t("No plugin panes are open.")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(i18n::t("Panes opened by running plugins.")),
                    ),
            );
        } else {
            let mut list = div()
                .id("dock-plugin-panes-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scroll();
            for (index, pane) in self.state.plugin_ui.panes.iter().enumerate() {
                if index > 0 {
                    list = list.child(settings_style::divider(theme));
                }
                list = list.child(plugin_pane_view(theme, pane, false, cx));
            }
            body = body.child(list);
        }
        body
    }
}

// ---------------------------------------------------------------------------
// Prompt building blocks
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn prompt_input(
    id: SharedString,
    label: SharedString,
    display: String,
    caret: Caret,
    placeholder: String,
    active: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &gpui::MouseDownEvent, &mut Window, &mut Context<ShellView>)
        + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(label)
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_h(px(30.0))
        .px_2p5()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if active {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .cursor_text()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev, window, cx| {
                on_click(this, ev, window, cx);
            }),
        );
    if !display.is_empty() {
        el = el.aria_value(SharedString::from(display.clone()));
    }
    if !placeholder.is_empty() {
        el = el.aria_placeholder(SharedString::from(placeholder.clone()));
    }
    if display.is_empty() {
        if active {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
        if !placeholder.is_empty() {
            el = el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(placeholder)),
            );
        }
    } else if active {
        el = el.child(ime_preedit::field_row(
            &display,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        ));
    } else {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_primary)
                .child(SharedString::from(display)),
        );
    }
    el
}

#[allow(clippy::too_many_arguments)]
fn prompt_button(
    id: &'static str,
    label: String,
    primary: bool,
    focused: bool,
    disabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Div {
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(SharedString::from(label.clone()))
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(SharedString::from(label));
    button = if primary {
        button.bg(theme.accent).text_color(theme.accent_text)
    } else {
        button.bg(theme.control_bg).text_color(theme.text_secondary)
    };
    if disabled {
        button = button.opacity(0.6).cursor_not_allowed();
    } else {
        button = button
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
        button = if primary {
            button.hover(|style| style.bg(theme.accent_hover))
        } else {
            button.hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
        };
    }
    ShellView::focus_ring_wrap(button, focused, theme)
}

// ---------------------------------------------------------------------------
// Plugins page building blocks
// ---------------------------------------------------------------------------

fn plugin_status_color(status: &str, theme: &Theme) -> Rgba {
    match status.trim().to_ascii_lowercase().as_str() {
        "running" => theme.accent,
        "failed" => theme.critical,
        _ => theme.text_muted,
    }
}

fn plugin_status_label(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "running" => i18n::t("Running"),
        "starting" => i18n::t("Starting"),
        "stopped" => i18n::t("Stopped"),
        "failed" => i18n::t("Failed"),
        _ => i18n::t("Unknown"),
    }
}

#[allow(clippy::too_many_arguments)]
fn plugin_small_button(
    id: String,
    label: &'static str,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label)
        .aria_disabled(!enabled)
        .h(px(26.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_2p5()
        .rounded_md()
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.control_bg)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_secondary)
        .child(label);
    if enabled {
        button
            .cursor_pointer()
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
        button.opacity(0.5).cursor_not_allowed()
    }
}

/// Destructive red confirmation button for the inline uninstall row.
#[allow(clippy::too_many_arguments)]
fn plugin_danger_button(
    id: String,
    label: &'static str,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label)
        .aria_disabled(!enabled)
        .h(px(26.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_2p5()
        .rounded_md()
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.critical
        })
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label);
    if enabled {
        button
            .bg(theme.critical)
            .text_color(theme.accent_text)
            .cursor_pointer()
            .hover(|style| style.opacity(0.9))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }))
    } else {
        button
            .bg(theme.control_bg)
            .text_color(theme.text_disabled)
            .opacity(0.5)
            .cursor_not_allowed()
    }
}

fn plugin_card_view(
    theme: &Theme,
    card: &PluginCard,
    selected: bool,
    ui: &PluginUiState,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let title = if card.title.trim().is_empty() {
        card.id.clone()
    } else {
        card.title.clone()
    };
    let card_id_for_select = card.id.clone();
    let focus = ui.manager_focus.clone();
    let settings_focused =
        focus.as_ref() == Some(&PluginManagerFocus::CardSettings(card.id.clone()));
    let mut group = div()
        .id(SharedString::from(format!("plugin-card-{}", card.id)))
        .flex()
        .flex_col()
        .w_full()
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            theme.accent
        } else if settings_focused {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.surface_bg)
        .overflow_hidden();

    let mut title_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(SharedString::from(title.clone())),
        );
    if !card.version.trim().is_empty() {
        title_row = title_row.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(format!("v{}", card.version.trim()))),
        );
    }
    let status = if card.status.trim().is_empty() {
        i18n::t("Unknown")
    } else {
        plugin_status_label(&card.status)
    };
    title_row = title_row.child(
        div()
            .flex_none()
            .text_xs()
            .text_color(plugin_status_color(&card.status, theme))
            .child(status),
    );
    if card.busy {
        title_row = title_row.child(
            div()
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(i18n::t("Working…")),
        );
    }
    let mut info = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .flex_1()
        .min_w_0()
        .child(title_row);
    if !card.description.trim().is_empty() {
        info = info.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(card.description.clone())),
        );
    }
    if !card.error.trim().is_empty() {
        info = info.child(
            div()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(card.error.clone())),
        );
    }

    let enabled = card.enabled;
    let busy = card.busy;
    let management_busy = ui.management_busy.is_some();
    let toggle_focused = focus.as_ref() == Some(&PluginManagerFocus::CardToggle(card.id.clone()));
    let uninstall_focused =
        focus.as_ref() == Some(&PluginManagerFocus::CardUninstall(card.id.clone()));
    let retry_focused = focus.as_ref() == Some(&PluginManagerFocus::CardRetry(card.id.clone()));
    let connect_focused = focus.as_ref() == Some(&PluginManagerFocus::CardConnect(card.id.clone()));
    let card_id_for_switch = card.id.clone();
    let mut switch = div()
        .id(SharedString::from(format!("plugin-enable-{}", card.id)))
        .role(Role::Switch)
        .aria_label(SharedString::from(if enabled {
            i18n::t("Disable plugin")
        } else {
            i18n::t("Enable plugin")
        }))
        .aria_toggled(if enabled {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(settings_style::switch_control(theme, enabled));
    if busy {
        switch = switch.opacity(0.5);
    } else {
        switch = switch
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.plugin_set_enabled(&card_id_for_switch, !enabled, window, cx);
            }));
    }
    let switch = ShellView::focus_ring_wrap(switch, toggle_focused, theme);

    let retry_id = card.id.clone();
    let retry = plugin_small_button(
        format!("plugin-retry-{}", card.id),
        i18n::t("Retry"),
        !busy,
        retry_focused,
        theme,
        cx,
        move |this, window, cx| this.plugin_retry(&retry_id, window, cx),
    );
    let connect_id = card.id.clone();
    let connect = plugin_small_button(
        format!("plugin-connect-{}", card.id),
        i18n::t("Connect"),
        enabled && !busy,
        connect_focused,
        theme,
        cx,
        move |this, window, cx| this.plugin_connect_session(&connect_id, window, cx),
    );
    let uninstall_id = card.id.clone();
    let uninstall = plugin_small_button(
        format!("plugin-uninstall-{}", card.id),
        i18n::t("Uninstall"),
        !management_busy,
        uninstall_focused,
        theme,
        cx,
        move |this, _window, cx| this.plugin_request_uninstall(&uninstall_id, cx),
    );

    let summary = div()
        .id(SharedString::from(format!("plugin-summary-{}", card.id)))
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .w_full()
        .px_3()
        .py_2p5()
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.plugin_select_card(&card_id_for_select, cx);
            }),
        )
        .child(info)
        .child(connect)
        .child(retry)
        .child(uninstall)
        .child(switch);
    group = group.child(summary);

    if ui.pending_uninstall.as_deref() == Some(card.id.as_str()) {
        let cancel_focused =
            focus.as_ref() == Some(&PluginManagerFocus::CardCancelUninstall(card.id.clone()));
        let confirm_focused =
            focus.as_ref() == Some(&PluginManagerFocus::CardConfirmUninstall(card.id.clone()));
        let confirm_id = card.id.clone();
        let confirm_row = div()
            .id(SharedString::from(format!(
                "plugin-uninstall-confirm-{}",
                card.id
            )))
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .w_full()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.window_bg)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(i18n::t(
                        "Uninstall this plugin and delete its settings and data? This cannot be undone.",
                    )),
            )
            .child(plugin_small_button(
                format!("plugin-uninstall-cancel-{}", card.id),
                i18n::t("Cancel"),
                true,
                cancel_focused,
                theme,
                cx,
                move |this, _window, cx| this.plugin_cancel_uninstall(cx),
            ))
            .child(plugin_danger_button(
                format!("plugin-uninstall-confirm-button-{}", card.id),
                i18n::t("Uninstall"),
                !management_busy,
                confirm_focused,
                theme,
                cx,
                move |this, window, cx| this.plugin_confirm_uninstall(&confirm_id, window, cx),
            ));
        group = group.child(confirm_row);
    }

    if selected {
        group = group.child(settings_style::divider(theme));
        let mut detail = div().flex().flex_col().gap_2().w_full().px_3().py_3();
        if card.settings.is_empty() {
            detail = detail.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(i18n::t("This plugin has no settings.")),
            );
        }
        for setting in &card.settings {
            detail = detail.child(plugin_setting_row(theme, card, setting, ui, cx));
        }
        let card_for_save = card.clone();
        let cancel_id = card.id.clone();
        let retry2_id = card.id.clone();
        let cancel_focused =
            focus.as_ref() == Some(&PluginManagerFocus::CardCancelSettings(card.id.clone()));
        let save_focused =
            focus.as_ref() == Some(&PluginManagerFocus::CardSaveSettings(card.id.clone()));
        let mut actions = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .w_full()
            .mt_1()
            .child(plugin_small_button(
                format!("plugin-settings-cancel-{}", card.id),
                i18n::t("Cancel"),
                !busy,
                cancel_focused,
                theme,
                cx,
                move |this, window, cx| this.plugin_cancel_settings(&cancel_id, window, cx),
            ))
            .child(plugin_small_button(
                format!("plugin-settings-save-{}", card.id),
                i18n::t("Save"),
                !busy,
                save_focused,
                theme,
                cx,
                move |this, window, cx| {
                    this.plugin_save_settings(&card_for_save, window, cx);
                },
            ))
            .child(plugin_small_button(
                format!("plugin-settings-retry-{}", card.id),
                i18n::t("Retry"),
                !busy,
                retry_focused,
                theme,
                cx,
                move |this, window, cx| this.plugin_retry(&retry2_id, window, cx),
            ));
        if card.dirty {
            actions = actions.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(i18n::t("Unsaved changes")),
            );
        }
        detail = detail.child(actions);
        group = group.child(detail);
    }
    group
}

fn plugin_setting_row(
    theme: &Theme,
    card: &PluginCard,
    setting: &PluginSettingView,
    ui: &PluginUiState,
    cx: &mut Context<ShellView>,
) -> Div {
    let label = if setting.label.trim().is_empty() {
        setting.id.clone()
    } else {
        setting.label.clone()
    };
    let mut row = div().flex().flex_col().gap_1().w_full().flex_none().child(
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .w_full()
            .flex_none()
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(SharedString::from(label.clone())),
            ),
    );
    if !setting.description.trim().is_empty() {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(setting.description.clone())),
        );
    }

    match setting.kind.as_str() {
        FIELD_KIND_TEXT | FIELD_KIND_SECRET | FIELD_KIND_NUMBER => {
            let key = (card.id.clone(), setting.id.clone());
            let active = ui.setting_focus.as_ref() == Some(&key);
            let draft = ui.setting_drafts.get(&key);
            let secret = setting.kind == FIELD_KIND_SECRET;
            let text = draft
                .map(|draft| draft.text.clone())
                .unwrap_or_else(|| setting.value.clone());
            let display = if secret {
                if text.is_empty() {
                    if setting.has_value {
                        "••••••••".to_owned()
                    } else {
                        String::new()
                    }
                } else {
                    mask_secret(&text)
                }
            } else {
                text.clone()
            };
            let caret = draft
                .map(|draft| draft.caret)
                .unwrap_or_else(|| Caret::end_of(&text));
            let placeholder = if secret {
                if setting.has_value {
                    i18n::t("Leave empty to keep the saved value").to_owned()
                } else {
                    i18n::t("Enter a new value").to_owned()
                }
            } else {
                String::new()
            };
            let plugin_id = card.id.clone();
            let setting_id = setting.id.clone();
            let input = prompt_input(
                SharedString::from(format!("plugin-setting-input-{}-{}", card.id, setting.id)),
                SharedString::from(label),
                display,
                caret,
                placeholder,
                active,
                theme,
                cx,
                move |this: &mut ShellView,
                      _ev: &gpui::MouseDownEvent,
                      _window: &mut Window,
                      cx: &mut Context<ShellView>| {
                    cx.stop_propagation();
                    this.plugin_focus_setting(&plugin_id, &setting_id, cx);
                },
            );
            row = row.child(input);
        }
        FIELD_KIND_TOGGLE => {
            let on = setting.value == "true";
            let plugin_id = card.id.clone();
            let setting_id = setting.id.clone();
            let label_owned = label.clone();
            let toggle = div()
                .id(SharedString::from(format!(
                    "plugin-setting-toggle-{}-{}",
                    card.id, setting.id
                )))
                .role(Role::Switch)
                .aria_label(SharedString::from(label_owned))
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .w_full()
                .flex_none()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.control_bg)
                .cursor_pointer()
                .hover(|style| style.bg(theme.control_hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.plugin_setting_update_value(
                        &plugin_id,
                        &setting_id,
                        if on { "false" } else { "true" },
                        window,
                        cx,
                    );
                }))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(if on { i18n::t("On") } else { i18n::t("Off") }),
                )
                .child(settings_style::switch_control(theme, on));
            row = row.child(toggle);
        }
        FIELD_KIND_CHOICE => {
            let selected = if !setting.selected.is_empty() {
                setting.selected.clone()
            } else {
                setting.value.clone()
            };
            let mut track = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_1()
                .w_full()
                .flex_none()
                .p(px(2.0))
                .rounded_md()
                .bg(theme.control_bg);
            for (option_index, option) in setting.options.iter().enumerate() {
                let is_selected = option.id == selected;
                let label_text = if option.label.trim().is_empty() {
                    option.id.clone()
                } else {
                    option.label.clone()
                };
                let plugin_id = card.id.clone();
                let setting_id = setting.id.clone();
                let option_id = option.id.clone();
                let pill = div()
                    .id(SharedString::from(format!(
                        "plugin-setting-choice-{}-{}-{option_index}",
                        card.id, setting.id
                    )))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(label_text.clone()))
                    .aria_selected(is_selected)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(24.0))
                    .px_2p5()
                    .rounded(px(4.0))
                    .text_xs()
                    .text_color(if is_selected {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .when(is_selected, |el| {
                        el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
                    })
                    .cursor_pointer()
                    .hover(|style| style.text_color(theme.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.plugin_setting_update_value(
                            &plugin_id,
                            &setting_id,
                            &option_id,
                            window,
                            cx,
                        );
                    }))
                    .child(SharedString::from(label_text));
                track = track.child(pill);
            }
            row = row.child(track);
        }
        _ => {
            if !setting.value.is_empty() {
                row = row.child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(SharedString::from(setting.value.clone())),
                );
            }
        }
    }
    if !setting.error.trim().is_empty() {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(setting.error.clone())),
        );
    }
    row
}

pub(crate) fn plugin_pane_view(
    theme: &Theme,
    pane: &PluginPaneView,
    focused: bool,
    cx: &mut Context<ShellView>,
) -> Div {
    let title = if pane.title.trim().is_empty() {
        pane.id.clone()
    } else {
        pane.title.clone()
    };
    let body = pane
        .content
        .as_deref()
        .filter(|content| !content.trim().is_empty())
        .unwrap_or(pane.body.as_str());
    let plugin_id = pane.plugin_id.clone();
    let pane_id = pane.id.clone();
    let mut row = div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(theme.text_primary)
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(pane.plugin_id.clone())),
                        ),
                )
                .child(plugin_small_button(
                    format!("plugin-pane-refresh-{}", pane.id),
                    i18n::t("Refresh"),
                    !pane.busy,
                    focused,
                    theme,
                    cx,
                    move |this, window, cx| {
                        this.plugin_pane_action(&plugin_id, &pane_id, window, cx);
                    },
                )),
        );
    if !body.trim().is_empty() {
        row = row.child(
            div()
                .text_sm()
                .text_color(theme.text_secondary)
                .child(SharedString::from(body.to_owned())),
        );
    }
    if pane.busy {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(i18n::t("Working…")),
        );
    }
    if let Some(error) = pane
        .error
        .as_deref()
        .filter(|error| !error.trim().is_empty())
    {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(error.to_owned())),
        );
    }
    row
}

/// The Settings → Plugins page's keyboard handler for a focused editable
/// setting (text / number / secret). Returns `true` when it consumed the key;
/// `false` lets the normal Settings key routing run (sections / footer).
pub(crate) fn plugin_settings_key(
    view: &mut ShellView,
    ev: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<ShellView>,
) -> bool {
    let Some((plugin_id, setting_id)) = view.plugin_ui.setting_focus.clone() else {
        return false;
    };
    let Some(setting) = view.projected_setting(&plugin_id, &setting_id) else {
        view.plugin_ui.setting_focus = None;
        return false;
    };
    let kind = setting.kind.clone();
    if !kind_is_input(&kind) {
        return false;
    }
    let keystroke = &ev.keystroke;
    let modifiers = keystroke.modifiers;
    let key = keystroke.key.as_str();
    if let Some(text) = quick_connect_prefer_text(
        ev.prefer_character_input,
        modifiers.control,
        modifiers.alt,
        keystroke.key_char.as_deref(),
    ) {
        if let Some(text) = text {
            view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, text);
            cx.notify();
        }
        return true;
    }
    if modifiers.control || modifiers.alt || modifiers.platform {
        if modifiers.control && !modifiers.alt && !modifiers.platform {
            let letter = |target: char| {
                let target = target.to_string();
                key.eq_ignore_ascii_case(&target)
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if letter('v') {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, &text);
                }
            } else if letter('a') {
                if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                    let len = text_edit::char_len(&draft.text);
                    draft.caret = Caret {
                        pos: len,
                        anchor: 0,
                    };
                }
            } else if letter('c') || letter('x') {
                if kind != FIELD_KIND_SECRET {
                    let copied =
                        if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                            let caret = draft.caret;
                            let selected = caret.selection(&draft.text).map(str::to_owned);
                            if letter('x') && selected.is_some() {
                                text_edit::cut(&mut draft.text, &mut draft.caret);
                            }
                            selected
                        } else {
                            None
                        };
                    if let Some(selected) = copied {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    }
                }
            } else {
                let motion = match key {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::DocHome),
                    "end" => Some(Motion::DocEnd),
                    _ => None,
                };
                if let Some(motion) = motion {
                    if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                        text_edit::move_caret(
                            &draft.text,
                            &mut draft.caret,
                            motion,
                            modifiers.shift,
                        );
                    }
                }
            }
            cx.notify();
        }
        return true;
    }
    match key {
        "escape" | "esc" => {
            view.plugin_ui.setting_focus = None;
            cx.notify();
            true
        }
        "tab" => {
            view.plugin_move_setting_focus(&plugin_id, !modifiers.shift, cx);
            true
        }
        "enter" | "return" => {
            view.plugin_commit_setting_field(&plugin_id, &setting_id, &kind, window, cx);
            true
        }
        "backspace" | "bs" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::backspace(&mut draft.text, &mut draft.caret);
            }
            cx.notify();
            true
        }
        "delete" | "del" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::delete(&mut draft.text, &mut draft.caret);
            }
            cx.notify();
            true
        }
        "left" | "arrowleft" | "arrow_left" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::move_caret(&draft.text, &mut draft.caret, Motion::Left, modifiers.shift);
            }
            cx.notify();
            true
        }
        "right" | "arrowright" | "arrow_right" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::move_caret(
                    &draft.text,
                    &mut draft.caret,
                    Motion::Right,
                    modifiers.shift,
                );
            }
            cx.notify();
            true
        }
        "home" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::move_caret(&draft.text, &mut draft.caret, Motion::Home, modifiers.shift);
            }
            cx.notify();
            true
        }
        "end" => {
            if let Some(draft) = view.setting_draft_mut(&plugin_id, &setting_id) {
                text_edit::move_caret(&draft.text, &mut draft.caret, Motion::End, modifiers.shift);
            }
            cx.notify();
            true
        }
        "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => true,
        "space" => {
            view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, " ");
            cx.notify();
            true
        }
        "ime-commit" => {
            if let Some(text) = keystroke.key_char.as_deref() {
                view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, text);
            }
            cx.notify();
            true
        }
        _ => {
            if let Some(text) = keystroke
                .key_char
                .as_deref()
                .filter(|text| !text.is_empty())
            {
                view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, text);
            } else if key.chars().count() == 1 {
                view.plugin_append_setting_text(&plugin_id, &setting_id, &kind, key);
            }
            cx.notify();
            true
        }
    }
}

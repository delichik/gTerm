//! Active terminal input: keys, clipboard, search, selection, scrolling and resize.

use crate::{
    error::AppError, error::AppResult, session_runtime::SessionRuntime,
    session_runtime::TerminalViewportMetrics,
};
use yshell_core::{CommandDispatcher, SessionCommand};
use yshell_terminal::{GridPoint, TerminalSnapshot};

use super::terminal_input::{self, PasteDecision};
use super::*;

impl AppRuntime {
    pub fn send_active_terminal_input(&mut self, input: &str) -> AppResult<AppProjection> {
        self.send_active_terminal_bytes(input.as_bytes())
    }

    pub fn send_active_terminal_key(
        &mut self,
        text: &str,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    ) -> AppResult<AppProjection> {
        let mode = self
            .active_session_id
            .as_ref()
            .and_then(|key| self.sessions.get(key))
            .map(SessionRuntime::key_mode)
            .unwrap_or_default();
        let bytes = yshell_terminal::encode_key_with_mode(text, ctrl, alt, shift, meta, mode);
        let projection = self.send_active_terminal_bytes(&bytes)?;
        // N9：控制键（Ctrl+C 等）广播后给状态栏 chip 一次非阻塞提示（不弹窗）。
        // IME 组合在提交前不会到达这里，因此只有提交后的文本才会触发。
        if self.note_input_sync_control_broadcast(text, ctrl, alt, shift, meta, &bytes) {
            return Ok(self.projection());
        }
        Ok(projection)
    }

    pub fn send_active_terminal_key_fast(
        &mut self,
        text: &str,
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    ) -> AppResult<serde_json::Value> {
        let mode = self
            .active_session_id
            .as_ref()
            .and_then(|key| self.sessions.get(key))
            .map(SessionRuntime::key_mode)
            .unwrap_or_default();
        let bytes = yshell_terminal::encode_key_with_mode(text, ctrl, alt, shift, meta, mode);
        self.send_active_terminal_bytes_inner(&bytes)?;
        if self.note_input_sync_control_broadcast(text, ctrl, alt, shift, meta, &bytes) {
            self.mark_ui_dirty();
        }
        Ok(self.active_terminal_fast_state())
    }

    fn send_active_terminal_bytes_inner(&mut self, bytes: &[u8]) -> AppResult<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let session_key = self.active_session_key()?;
        let session_id = self
            .sessions
            .get(&session_key)
            .map(|session| session.session_id().clone())
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        self.dispatcher
            .dispatch(SessionCommand::SendTerminalInput {
                session_id,
                bytes: bytes.to_vec(),
            })
            .map_err(AppError::from_error)?;
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        let _ = runtime
            .write_terminal_input(bytes)
            .map_err(AppError::from_error)?;
        // N9：唯一汇聚点的扇出——源写成功后把同一批字节按稳定顺序写入目标
        // （目标只写输入；目标回显由各自轮询进各自网格，不再回灌）。
        self.broadcast_synced_input(bytes);
        // D4：正常按键/输入不写状态栏（此前每个字符都刷成 "Sent N bytes…"）。
        self.fold_logging_notice_from_session(&session_key);
        Ok(())
    }

    pub fn send_active_terminal_bytes(&mut self, bytes: &[u8]) -> AppResult<AppProjection> {
        self.send_active_terminal_bytes_inner(bytes)?;
        Ok(self.projection())
    }

    pub fn copy_active_terminal_visible_text(&mut self) -> AppResult<AppProjection> {
        let session_key = self.active_session_key()?;
        let visible = self
            .sessions
            .get(&session_key)
            .map(SessionRuntime::visible_text)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        self.terminal_clipboard = visible;
        if self.terminal_clipboard.trim().is_empty() {
            self.set_status_kind(
                "terminal-copied-visible-empty",
                "Copied visible terminal view, but it was empty.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            let characters = self.terminal_clipboard.chars().count();
            self.set_status_kind(
                "terminal-copied-visible",
                format!(
                    "Copied {characters} characters from the visible terminal view into the app clipboard."
                ),
                characters.to_string(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// Settings → Terminal 的多行粘贴策略：`Some` 表示这次粘贴被拦下并已有状态提示。
    fn multi_line_paste_refusal(&mut self, text: &str) -> Option<AppProjection> {
        match terminal_input::paste_decision(
            self.config_document.ui.terminal_multi_line_paste,
            text,
        ) {
            PasteDecision::Send | PasteDecision::Confirm => None,
            PasteDecision::Block => {
                self.set_status_kind(
                    "terminal-paste-blocked-multiline",
                    "Multi-line paste is blocked in Settings → Terminal.".to_owned(),
                    String::new(),
                    String::new(),
                );
                Some(self.projection())
            }
        }
    }

    /// Settings → Terminal 的自动复制：选区结束且有内容时返回要写剪贴板的文本。
    pub fn auto_copy_terminal_selection(&mut self) -> Option<String> {
        let text = self.active_terminal_selection_text();
        terminal_input::should_auto_copy(
            self.config_document.ui.terminal_auto_copy,
            !text.is_empty(),
        )
        .then_some(text)
    }

    pub fn paste_terminal_clipboard(&mut self) -> AppResult<AppProjection> {
        if self.terminal_clipboard.is_empty() {
            self.set_status_kind(
                "terminal-clipboard-empty",
                "Terminal clipboard is empty, so nothing was pasted.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        }
        let mut payload = self.terminal_clipboard.clone();
        if !payload.ends_with('\n') {
            payload.push('\n');
        }
        self.send_active_terminal_input(&payload)
    }

    pub fn paste_text_into_terminal(&mut self, text: &str) -> AppResult<AppProjection> {
        if text.is_empty() {
            self.set_status_kind(
                "clipboard-empty-paste",
                "Clipboard is empty, so nothing was pasted.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        }
        if let Some(projection) = self.multi_line_paste_refusal(text) {
            return Ok(projection);
        }
        self.terminal_clipboard = text.to_owned();
        // Paste sends the clipboard bytes verbatim; terminals do not append a
        // newline, so pasted text waits for the user to press Enter.
        self.send_active_terminal_bytes(text.as_bytes())
    }

    /// Paste wrapped in DEC bracketed-paste sequences (`CSI 200 ~` / `CSI 201 ~`).
    ///
    /// Mode detection is not tracked yet; this is an explicit user affordance for
    /// shells that honor bracketed paste.
    pub fn paste_text_into_terminal_bracketed(&mut self, text: &str) -> AppResult<AppProjection> {
        if text.is_empty() {
            self.set_status_kind(
                "clipboard-empty-paste",
                "Clipboard is empty, so nothing was pasted.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        }
        if let Some(projection) = self.multi_line_paste_refusal(text) {
            return Ok(projection);
        }
        self.terminal_clipboard = text.to_owned();
        let mut bytes = Vec::with_capacity(text.len() + 12);
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
        self.send_active_terminal_bytes(&bytes)
    }

    pub fn clear_active_terminal(&mut self) -> AppResult<AppProjection> {
        let session_key = self.active_session_key()?;
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        runtime.clear_visible_terminal();
        self.terminal_search_query.clear();
        self.terminal_search_matches.clear();
        self.terminal_search_current_index = None;
        self.terminal_search_error.clear();
        self.set_status_kind(
            "terminal-cleared",
            "Cleared the visible terminal view.".to_owned(),
            String::new(),
            String::new(),
        );
        Ok(self.projection())
    }

    pub fn clear_active_terminal_scrollback(&mut self) -> AppResult<AppProjection> {
        let session_key = self.active_session_key()?;
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        if runtime.clear_scrollback_only() {
            self.terminal_search_query.clear();
            self.terminal_search_matches.clear();
            self.terminal_search_current_index = None;
            self.terminal_search_error.clear();
            self.set_status_kind(
                "terminal-scrollback-cleared",
                "Cleared terminal scrollback. Live screen kept.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "terminal-scrollback-empty",
                "Scrollback is already empty.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    pub fn copy_active_terminal_current_line(&mut self) -> AppResult<AppProjection> {
        let session_key = self.active_session_key()?;
        let line = self
            .sessions
            .get(&session_key)
            .map(SessionRuntime::current_line_text)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        self.terminal_clipboard = line;
        if self.terminal_clipboard.trim().is_empty() {
            self.set_status_kind(
                "terminal-line-empty",
                "Copied the current line, but it was empty.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            let characters = self.terminal_clipboard.chars().count();
            self.set_status_kind(
                "terminal-copied-line",
                format!("Copied {characters} characters from the current line."),
                characters.to_string(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    pub fn select_screen_active_terminal(&mut self) -> AppResult<AppProjection> {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "terminal-select-none",
                "No active terminal to select.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        if !runtime.select_screen_terminal() {
            self.set_status_kind(
                "terminal-screen-empty",
                "Visible screen is empty.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        // Success is reported by the dedicated selection statistics chip
        // (`terminal_selection_characters/lines`, projected from the Host
        // selection) instead of a transient status sentence.
        Ok(self.projection())
    }

    pub fn find_in_active_terminal(&mut self, query: &str) -> AppResult<AppProjection> {
        self.terminal_search_query = query.to_owned();
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn set_terminal_search_regex(&mut self, regex: bool) -> AppResult<AppProjection> {
        self.terminal_search_regex = regex;
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn set_terminal_search_case_sensitive(
        &mut self,
        case_sensitive: bool,
    ) -> AppResult<AppProjection> {
        self.terminal_search_case_sensitive = case_sensitive;
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn set_terminal_search_whole_word(&mut self, whole_word: bool) -> AppResult<AppProjection> {
        self.terminal_search_whole_word = whole_word;
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn select_next_terminal_match(&mut self) -> AppResult<AppProjection> {
        self.rotate_terminal_match(true);
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn select_previous_terminal_match(&mut self) -> AppResult<AppProjection> {
        self.rotate_terminal_match(false);
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn terminal_clipboard_text(&self) -> &str {
        &self.terminal_clipboard
    }

    #[must_use]
    pub fn active_terminal_frame_id(&self) -> u64 {
        self.active_terminal_runtime()
            .map(SessionRuntime::frame_id)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn active_terminal_scroll_offset(&self) -> u64 {
        self.active_terminal_runtime()
            .map(|runtime| runtime.viewport_offset() as u64)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn active_terminal_scroll_geometry(&self) -> (usize, usize) {
        self.active_terminal_viewport_metrics()
            .map(|metrics| {
                // `top_absolute_row + viewport_offset` reconstructs the scrollback length
                // without reaching into the session runtime.
                let scrollback = metrics
                    .top_absolute_row
                    .saturating_add(metrics.viewport_offset);
                (
                    scrollback.saturating_add(usize::from(metrics.rows)),
                    usize::from(metrics.rows),
                )
            })
            .unwrap_or((0, 0))
    }

    #[must_use]
    pub fn active_terminal_selection_active(&self) -> bool {
        self.active_terminal_runtime()
            .map(SessionRuntime::terminal_selection_active)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn active_terminal_selection_text(&self) -> String {
        self.active_terminal_runtime()
            .map(SessionRuntime::terminal_selection_text)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn active_terminal_viewport_metrics(&self) -> Option<TerminalViewportMetrics> {
        self.active_terminal_runtime()
            .map(SessionRuntime::terminal_viewport_metrics)
    }

    #[must_use]
    pub fn active_terminal_render_snapshot(&self) -> Option<TerminalSnapshot<'_>> {
        self.active_terminal_runtime()
            .and_then(SessionRuntime::terminal_render_snapshot)
    }

    fn scroll_active_terminal_inner(&mut self, delta: i32) -> AppResult<()> {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "terminal-scroll-none",
                "No active terminal to scroll.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(());
        };
        let (offset, changed) = {
            let runtime = self
                .sessions
                .get_mut(&session_key)
                .ok_or_else(|| AppError::new("active runtime session is missing"))?;
            let changed = runtime.scroll_terminal(delta);
            (runtime.viewport_offset(), changed)
        };
        if offset == 0 {
            self.set_status_kind(
                "terminal-scrolled-bottom",
                "Terminal scrolled to the live bottom.".to_owned(),
                String::new(),
                String::new(),
            );
        } else if changed {
            self.set_status_kind(
                "terminal-scrolled-back",
                format!("Terminal scrolled back {offset} line(s) into scrollback."),
                offset.to_string(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "terminal-scroll-top",
                "Terminal is already at the top of the scrollback buffer.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(())
    }

    pub fn scroll_active_terminal(&mut self, delta: i32) -> AppResult<AppProjection> {
        self.scroll_active_terminal_inner(delta)?;
        Ok(self.projection())
    }

    pub fn scroll_active_terminal_fast(&mut self, delta: i32) -> AppResult<serde_json::Value> {
        self.scroll_active_terminal_inner(delta)?;
        Ok(self.active_terminal_fast_state())
    }

    fn scroll_active_terminal_to_line_inner(&mut self, line_from_top: i32) -> AppResult<()> {
        let Some(current_top) = self
            .active_terminal_viewport_metrics()
            .map(|metrics| metrics.top_absolute_row)
        else {
            self.set_status_kind(
                "terminal-scroll-none",
                "No active terminal to scroll.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(());
        };
        let target = usize::try_from(line_from_top.max(0)).unwrap_or(usize::MAX);
        let delta = if target >= current_top {
            -i32::try_from(target - current_top).unwrap_or(i32::MAX)
        } else {
            i32::try_from(current_top - target).unwrap_or(i32::MAX)
        };
        self.scroll_active_terminal_inner(delta)
    }

    pub fn scroll_active_terminal_to_line(
        &mut self,
        line_from_top: i32,
    ) -> AppResult<AppProjection> {
        self.scroll_active_terminal_to_line_inner(line_from_top)?;
        Ok(self.projection())
    }

    pub fn scroll_active_terminal_to_line_fast(
        &mut self,
        line_from_top: i32,
    ) -> AppResult<serde_json::Value> {
        self.scroll_active_terminal_to_line_inner(line_from_top)?;
        Ok(self.active_terminal_fast_state())
    }

    /// Stage F: scroll the active terminal of one split leaf (`pane_id`) to an
    /// absolute top line. Per-leaf scrollbar drag/track clicks use this so a
    /// non-focused pane scrolls its own session without stealing focus.
    fn scroll_pane_terminal_to_line_inner(
        &mut self,
        window_id: u64,
        pane_id: u64,
        line_from_top: i32,
    ) -> AppResult<()> {
        let Some(session_key) = self
            .window_pane_session(window_id, pane_id)
            .map(str::to_owned)
        else {
            self.set_status_kind(
                "terminal-scroll-none",
                "No active terminal to scroll.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(());
        };
        let Some(current_top) = self
            .sessions
            .get(&session_key)
            .map(|runtime| runtime.terminal_viewport_metrics().top_absolute_row)
        else {
            return Err(AppError::new("pane runtime session is missing"));
        };
        let target = usize::try_from(line_from_top.max(0)).unwrap_or(usize::MAX);
        let delta = if target >= current_top {
            -i32::try_from(target - current_top).unwrap_or(i32::MAX)
        } else {
            i32::try_from(current_top - target).unwrap_or(i32::MAX)
        };
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("pane runtime session is missing"))?;
        let changed = runtime.scroll_terminal(delta);
        let offset = runtime.viewport_offset();
        if offset == 0 {
            self.set_status_kind(
                "terminal-scrolled-bottom",
                "Terminal scrolled to the live bottom.".to_owned(),
                String::new(),
                String::new(),
            );
        } else if changed {
            self.set_status_kind(
                "terminal-scrolled-back",
                format!("Terminal scrolled back {offset} line(s) into scrollback."),
                offset.to_string(),
                String::new(),
            );
        }
        Ok(())
    }

    /// Stage F: per-leaf scrollbar drag/track (`scroll_pane_terminal_to_line`'s
    /// fast counterpart). Args from the Shell: `[window_id, pane_id, line]`.
    pub fn scroll_pane_terminal_to_line_fast(
        &mut self,
        window_id: u64,
        pane_id: u64,
        line_from_top: i32,
    ) -> AppResult<serde_json::Value> {
        self.scroll_pane_terminal_to_line_inner(window_id, pane_id, line_from_top)?;
        Ok(self.active_terminal_fast_state())
    }

    fn scroll_active_terminal_to_bottom_inner(&mut self) -> AppResult<()> {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "terminal-scroll-none",
                "No active terminal to scroll.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(());
        };
        let scrolled = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?
            .scroll_terminal_to_bottom();
        if scrolled {
            self.set_status_kind(
                "terminal-scrolled-bottom",
                "Terminal scrolled to the live bottom.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(())
    }

    pub fn scroll_active_terminal_to_bottom(&mut self) -> AppResult<AppProjection> {
        self.scroll_active_terminal_to_bottom_inner()?;
        Ok(self.projection())
    }

    pub fn scroll_active_terminal_to_bottom_fast(&mut self) -> AppResult<serde_json::Value> {
        self.scroll_active_terminal_to_bottom_inner()?;
        Ok(self.active_terminal_fast_state())
    }

    pub fn begin_active_terminal_selection(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<AppProjection> {
        self.update_active_terminal_selection_with(column, absolute_row, |runtime, point| {
            runtime.begin_terminal_selection(point)
        })
    }

    pub fn update_active_terminal_selection(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<AppProjection> {
        self.update_active_terminal_selection_with(column, absolute_row, |runtime, point| {
            runtime.update_terminal_selection(point)
        })
    }

    pub fn finish_active_terminal_selection(&mut self) -> AppResult<AppProjection> {
        let Some(session_key) = self.active_session_id.clone() else {
            return Ok(self.projection());
        };
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        let _ = runtime.finish_terminal_selection();
        Ok(self.projection())
    }

    pub fn select_word_in_active_terminal(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<AppProjection> {
        self.update_active_terminal_selection_with(column, absolute_row, |runtime, point| {
            runtime.select_word_at(point)
        })
    }

    /// Triple-click: select the whole visual line under the absolute grid point.
    pub fn select_line_in_active_terminal(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<AppProjection> {
        self.update_active_terminal_selection_with(column, absolute_row, |runtime, point| {
            runtime.select_line_at(point)
        })
    }

    pub fn select_all_active_terminal(&mut self) -> AppResult<AppProjection> {
        let Some(session_key) = self.active_session_id.clone() else {
            self.set_status_kind(
                "terminal-select-none",
                "No active terminal to select.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        };
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        // Success is reported by the dedicated selection statistics chip
        // (`terminal_selection_characters/lines`, projected from the Host
        // selection) instead of a transient status sentence.
        let _ = runtime.select_all_terminal();
        Ok(self.projection())
    }

    pub fn copy_active_terminal_selection(&mut self) -> AppResult<AppProjection> {
        self.active_session_key()?;
        let text = self.active_terminal_selection_text();
        if text.is_empty() {
            self.set_status_kind(
                "terminal-copy-none",
                "No terminal selection to copy.".to_owned(),
                String::new(),
                String::new(),
            );
            return Ok(self.projection());
        }
        self.terminal_clipboard = text;
        let characters = self.terminal_clipboard.chars().count();
        self.set_status_kind(
            "terminal-copied-selection",
            format!("Copied {characters} characters from the terminal selection."),
            characters.to_string(),
            String::new(),
        );
        Ok(self.projection())
    }

    pub(crate) fn update_active_terminal_selection_with(
        &mut self,
        column: u16,
        absolute_row: u16,
        update: impl FnOnce(&mut SessionRuntime, GridPoint) -> bool,
    ) -> AppResult<AppProjection> {
        self.update_active_terminal_selection_inner(column, absolute_row, update)?;
        Ok(self.projection())
    }

    pub(crate) fn update_active_terminal_selection_inner(
        &mut self,
        column: u16,
        absolute_row: u16,
        update: impl FnOnce(&mut SessionRuntime, GridPoint) -> bool,
    ) -> AppResult<()> {
        let Some(session_key) = self.active_session_id.clone() else {
            return Ok(());
        };
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        let _ = update(
            runtime,
            GridPoint {
                column,
                row: absolute_row,
            },
        );
        Ok(())
    }

    pub(crate) fn active_terminal_fast_state(&self) -> serde_json::Value {
        let runtime = self.active_terminal_runtime();
        let frame_id = runtime.map_or(0, SessionRuntime::frame_id);
        let scroll_offset =
            i32::try_from(runtime.map_or(0, SessionRuntime::viewport_offset)).unwrap_or(i32::MAX);
        let (scrollback_lines, viewport_rows) = runtime
            .map(|rt| {
                let metrics = rt.terminal_viewport_metrics();
                let total = metrics
                    .top_absolute_row
                    .saturating_add(metrics.viewport_offset)
                    .saturating_add(usize::from(metrics.rows));
                (
                    i32::try_from(total).unwrap_or(i32::MAX),
                    i32::from(metrics.rows),
                )
            })
            .unwrap_or((0, 0));
        let selection_active = runtime.is_some_and(SessionRuntime::terminal_selection_active);
        let selection_summary = runtime
            .filter(|runtime| runtime.state == yshell_core::SessionState::Connected)
            .and_then(SessionRuntime::terminal_selection_summary);
        let (selection_characters, selection_lines) = selection_summary.unwrap_or((0, 0));
        serde_json::json!({
            "frame_id": frame_id,
            "scroll_offset": scroll_offset,
            "scrollback_lines": scrollback_lines,
            "viewport_rows": viewport_rows,
            "selection_active": selection_active,
            "has_selection": selection_active,
            "selection_characters": selection_characters,
            "selection_lines": selection_lines,
        })
    }

    pub fn begin_active_terminal_selection_fast(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<serde_json::Value> {
        self.update_active_terminal_selection_inner(column, absolute_row, |runtime, point| {
            runtime.begin_terminal_selection(point)
        })?;
        Ok(self.active_terminal_fast_state())
    }

    pub fn update_active_terminal_selection_fast(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<serde_json::Value> {
        self.update_active_terminal_selection_inner(column, absolute_row, |runtime, point| {
            runtime.update_terminal_selection(point)
        })?;
        Ok(self.active_terminal_fast_state())
    }

    pub fn finish_active_terminal_selection_fast(&mut self) -> AppResult<serde_json::Value> {
        if let Some(session_key) = self.active_session_id.clone() {
            let runtime = self
                .sessions
                .get_mut(&session_key)
                .ok_or_else(|| AppError::new("active runtime session is missing"))?;
            let _ = runtime.finish_terminal_selection();
        }
        Ok(self.active_terminal_fast_state())
    }

    pub fn select_word_in_active_terminal_fast(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<serde_json::Value> {
        self.update_active_terminal_selection_inner(column, absolute_row, |runtime, point| {
            runtime.select_word_at(point)
        })?;
        Ok(self.active_terminal_fast_state())
    }

    /// Triple-click fast variant: select the whole line and return the quick
    /// state (`frame_id`, scroll geometry, selection flags) for the next paint.
    pub fn select_line_in_active_terminal_fast(
        &mut self,
        column: u16,
        absolute_row: u16,
    ) -> AppResult<serde_json::Value> {
        self.update_active_terminal_selection_inner(column, absolute_row, |runtime, point| {
            runtime.select_line_at(point)
        })?;
        Ok(self.active_terminal_fast_state())
    }

    pub(crate) fn active_terminal_runtime(&self) -> Option<&SessionRuntime> {
        self.active_session_id
            .as_ref()
            .and_then(|session_key| self.sessions.get(session_key))
    }

    pub fn resize_active_terminal(&mut self, columns: u16, rows: u16) -> AppResult<AppProjection> {
        let session_key = self.active_session_key()?;
        let session_id = self
            .sessions
            .get(&session_key)
            .map(|session| session.session_id().clone())
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        self.dispatcher
            .dispatch(SessionCommand::ResizeTerminal {
                session_id,
                columns,
                rows,
            })
            .map_err(AppError::from_error)?;
        let runtime = self
            .sessions
            .get_mut(&session_key)
            .ok_or_else(|| AppError::new("active runtime session is missing"))?;
        let _ = runtime
            .resize_shell_pty(columns, rows)
            .map_err(AppError::from_error)?;
        // 只有已连接的会话才用"已调整终端尺寸"更新状态栏：断开/失败的会话
        // （例如密码错误的连接失败）需要把失败原因留在状态栏直到用户下一步操作。
        let session_connected = self
            .sessions
            .get(&session_key)
            .is_some_and(|session| session.state == yshell_core::SessionState::Connected);
        if session_connected {
            self.set_status_kind(
                "terminal-resized",
                format!("Resized runtime terminal to {}x{}.", columns, rows),
                format!("{columns}x{rows}"),
                String::new(),
            );
        }
        self.refresh_terminal_search_for_active_session();
        Ok(self.projection())
    }

    pub fn sync_active_terminal_size_passive(
        &mut self,
        columns: u16,
        rows: u16,
    ) -> AppResult<Option<AppProjection>> {
        let Some(session_key) = self.active_session_id.clone() else {
            return Ok(None);
        };
        let (current_size, force) = {
            let runtime = self
                .sessions
                .get(&session_key)
                .ok_or_else(|| AppError::new("active runtime session is missing"))?;
            (
                runtime.current_pty_size(),
                runtime.needs_pty_viewport_resync(),
            )
        };
        if current_size.columns == columns && current_size.rows == rows && !force {
            return Ok(None);
        }
        let projection = self.resize_active_terminal(columns, rows)?;
        if let Some(runtime) = self.sessions.get_mut(&session_key) {
            runtime.clear_pty_force_resync();
        }
        Ok(Some(projection))
    }

    pub(crate) fn refresh_terminal_search_for_active_session(&mut self) {
        if self.terminal_search_across {
            self.refresh_terminal_search_across_sessions();
            return;
        }
        let query = self.terminal_search_query.clone();
        self.terminal_search_error.clear();
        if query.trim().is_empty() {
            self.terminal_search_matches.clear();
            self.terminal_search_current_index = None;
            return;
        }
        let case_sensitive = self.terminal_search_case_sensitive;
        let whole_word = self.terminal_search_whole_word;
        let regex = self.terminal_search_regex;
        let result = self
            .active_terminal_runtime()
            .map(|runtime| {
                runtime.find_visible_text_with_options(&query, case_sensitive, whole_word, regex)
            })
            .transpose();
        match result {
            Ok(Some(matches)) => {
                self.terminal_search_current_index =
                    if matches.is_empty() { None } else { Some(0) };
                self.terminal_search_matches = matches;
            }
            Ok(None) => {
                self.terminal_search_matches.clear();
                self.terminal_search_current_index = None;
            }
            Err(error) => {
                self.terminal_search_error = error;
                self.terminal_search_matches.clear();
                self.terminal_search_current_index = None;
            }
        }
    }

    pub fn set_terminal_search_across(&mut self, across: bool) -> AppResult<AppProjection> {
        self.terminal_search_across = across;
        if !across {
            self.terminal_search_across_rows.clear();
            self.terminal_search_across_selected = None;
        }
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    pub fn activate_terminal_find_across_match(
        &mut self,
        index: usize,
    ) -> AppResult<AppProjection> {
        let Some(row) = self.terminal_search_across_rows.get(index) else {
            return Err(AppError::new(format!(
                "find-across match index `{index}` is out of range"
            )));
        };
        let tab_id = row.tab_id.clone();
        self.terminal_search_across_selected = Some(index);
        self.activate_tab(&tab_id)?;
        self.terminal_search_across = false;
        self.terminal_search_across_rows.clear();
        self.terminal_search_across_selected = None;
        self.refresh_terminal_search_for_active_session();
        self.set_terminal_search_status();
        Ok(self.projection())
    }

    fn refresh_terminal_search_across_sessions(&mut self) {
        use super::TerminalFindAcrossRow;

        let query = self.terminal_search_query.clone();
        self.terminal_search_error.clear();
        self.terminal_search_across_rows.clear();
        self.terminal_search_matches.clear();
        self.terminal_search_current_index = None;
        if query.trim().is_empty() {
            self.terminal_search_across_selected = None;
            return;
        }
        let case_sensitive = self.terminal_search_case_sensitive;
        let whole_word = self.terminal_search_whole_word;
        let regex = self.terminal_search_regex;
        let mut invalid: Option<String> = None;
        for tab in &self.tabs {
            if tab.is_new_tab() || tab.kind.mode_text() == "sftp" {
                continue;
            }
            let Some(session_id) = tab.session_id() else {
                continue;
            };
            let Some(runtime) = self.sessions.get(session_id) else {
                continue;
            };
            if runtime.is_sftp() {
                continue;
            }
            match runtime.find_visible_text_with_options(&query, case_sensitive, whole_word, regex)
            {
                Ok(matches) if !matches.is_empty() => {
                    let snippet = Self::terminal_search_snippet(runtime, &query, &matches[0]);
                    let title = self.tab_display_title(&tab.tab_id);
                    let match_count = i32::try_from(matches.len()).unwrap_or(i32::MAX);
                    self.terminal_search_across_rows
                        .push(TerminalFindAcrossRow {
                            tab_id: tab.tab_id.clone(),
                            title,
                            snippet,
                            match_count,
                        });
                }
                Err(error) if invalid.is_none() => invalid = Some(error),
                _ => {}
            }
        }
        if let Some(error) = invalid {
            if self.terminal_search_across_rows.is_empty() {
                self.terminal_search_error = error;
            }
        }
        self.terminal_search_across_selected = if self.terminal_search_across_rows.is_empty() {
            None
        } else {
            Some(0)
        };
    }

    fn terminal_search_snippet(
        runtime: &crate::session_runtime::SessionRuntime,
        query: &str,
        first_match: &yshell_terminal::SearchMatch,
    ) -> String {
        let lines = runtime.visible_lines();
        let row = first_match.start.row as usize;
        let line = lines.get(row).map(String::as_str).unwrap_or("");
        terminal_search_snippet_from_line(line, query)
    }

    pub(crate) fn rotate_terminal_match(&mut self, forward: bool) {
        if self.terminal_search_across {
            if self.terminal_search_across_rows.is_empty() {
                return;
            }
            let len = self.terminal_search_across_rows.len();
            let current = self.terminal_search_across_selected.unwrap_or(0);
            let next = if forward {
                (current + 1) % len
            } else if current == 0 {
                len - 1
            } else {
                current - 1
            };
            self.terminal_search_across_selected = Some(next);
            return;
        }
        if self.terminal_search_matches.is_empty() {
            return;
        }
        let len = self.terminal_search_matches.len();
        let current = self.terminal_search_current_index.unwrap_or(0);
        let next = if forward {
            (current + 1) % len
        } else if current == 0 {
            len - 1
        } else {
            current - 1
        };
        self.terminal_search_current_index = Some(next);
    }

    pub(crate) fn terminal_search_summary_parts(&self) -> (&'static str, i32, i32) {
        if !self.terminal_search_error.is_empty() {
            return ("invalid", 0, 0);
        }
        if self.terminal_search_query.trim().is_empty() {
            return ("prompt", 0, 0);
        }
        if self.terminal_search_across {
            if self.terminal_search_across_rows.is_empty() {
                return ("empty", 0, 0);
            }
            let count = i32::try_from(self.terminal_search_across_rows.len()).unwrap_or(i32::MAX);
            let current = i32::try_from(self.terminal_search_across_selected.unwrap_or(0) + 1)
                .unwrap_or(i32::MAX);
            return ("found", count, current);
        }
        if self.terminal_search_matches.is_empty() {
            return ("empty", 0, 0);
        }
        let count = i32::try_from(self.terminal_search_matches.len()).unwrap_or(i32::MAX);
        let current =
            i32::try_from(self.terminal_search_current_index.unwrap_or(0) + 1).unwrap_or(i32::MAX);
        ("found", count, current)
    }

    pub(crate) fn terminal_search_summary_legacy_text(&self) -> String {
        if !self.terminal_search_error.is_empty() {
            return self.terminal_search_error.clone();
        }
        match self.terminal_search_summary_parts().0 {
            "prompt" => "Find in terminal".to_owned(),
            "empty" => format!(
                "No matches for `{}` in the visible terminal.",
                self.terminal_search_query
            ),
            _ => format!(
                "Found {} match(es) for `{}` in the visible terminal. Showing {}/{}.",
                self.terminal_search_matches.len(),
                self.terminal_search_query,
                self.terminal_search_current_index.unwrap_or(0) + 1,
                self.terminal_search_matches.len()
            ),
        }
    }

    /// I18N-1：把搜索摘要投影成状态栏 kind（`TextFormats.status-message`）。
    pub(crate) fn set_terminal_search_status(&mut self) {
        let (kind, count, _current) = self.terminal_search_summary_parts();
        let query = self.terminal_search_query.clone();
        let text = self.terminal_search_summary_legacy_text();
        match kind {
            "invalid" => {
                let detail = self.terminal_search_error.clone();
                self.set_status_kind("terminal-search-invalid", text, detail, String::new());
            }
            "prompt" => {
                self.set_status_kind("terminal-search-prompt", text, String::new(), String::new());
            }
            "empty" => {
                self.set_status_kind("terminal-search-empty", text, query, String::new());
            }
            _ => {
                self.set_status_kind("terminal-search-found", text, query, count.to_string());
            }
        }
    }
}

fn terminal_search_snippet_from_line(line: &str, query: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let q = query.trim();
    if q.is_empty() || chars.is_empty() {
        return chars.into_iter().take(72).collect();
    }
    let mut lower_line = String::with_capacity(line.len());
    let mut lower_byte_to_char = Vec::with_capacity(line.len());
    let mut buf = [0u8; 4];
    for (char_idx, &ch) in chars.iter().enumerate() {
        for lower in ch.to_lowercase() {
            let encoded = lower.encode_utf8(&mut buf);
            lower_line.push_str(encoded);
            for _ in 0..encoded.len() {
                lower_byte_to_char.push(char_idx);
            }
        }
    }
    let lower_q = q.to_lowercase();
    let Some(pos) = lower_line.find(&lower_q) else {
        return chars.into_iter().take(72).collect();
    };
    let end_pos = pos + lower_q.len();
    let match_char_start = lower_byte_to_char.get(pos).copied().unwrap_or(0);
    let match_char_end = end_pos
        .checked_sub(1)
        .and_then(|idx| lower_byte_to_char.get(idx).copied())
        .map(|idx| idx + 1)
        .unwrap_or(match_char_start)
        .min(chars.len());
    let start = match_char_start.saturating_sub(24);
    let end = (match_char_end + 24).min(chars.len());
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    snippet.extend(&chars[start..end]);
    if end < chars.len() {
        snippet.push('…');
    }
    snippet
}

#[cfg(test)]
mod tests {
    use super::terminal_search_snippet_from_line;

    #[test]
    fn terminal_search_snippet_handles_mixed_cjk_and_expanding_unicode() {
        let prefix = "中文前缀测试".repeat(6);
        let suffix = "更多汉字内容".repeat(6);
        let line = format!("{prefix}Target关键字{suffix}");
        let snippet = terminal_search_snippet_from_line(&line, "target");
        assert!(snippet.contains("Target关键字"));
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));

        let expanding = format!("{}Secret{}", "İ".repeat(30), "İ".repeat(30));
        let unicode_snippet = terminal_search_snippet_from_line(&expanding, "secret");
        assert!(unicode_snippet.contains("Secret"));
    }
}

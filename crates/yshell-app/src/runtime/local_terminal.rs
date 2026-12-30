//! TAB-4/TAB-5：本地 PTY 终端标签。
//!
//! `+`（[`AppRuntime::handle_new_tab_default`]）和冷启动都走
//! [`AppRuntime::open_local_terminal`]：用 `yshell-local` 的
//! `LocalPty::spawn_boxed` 启动平台默认 shell（D3；不同 shell 由调用方显式构造
//! `LocalPtyConfig`，不读环境变量），
//! 再通过既有的 `ShellSession` 管线接入终端网格/输入/尺寸同步。
//!
//! 本地标签与 SSH 标签共享标签/会话登记，但**没有** SSH 连接：`SessionSource::Local`
//! 的 `ssh_config` 只是占位配置，重连/主机密钥/认证/SFTP 路径都会在进入网络层之前
//! 被守卫（见 `connection.rs` / `sftp.rs` / `auth.rs`）。

use yshell_core::{CommandDispatcher, SessionCommand, SessionState};
use yshell_local::{LocalPty, LocalPtyConfig};
use yshell_ssh::{PtySize, ShellSession};

use crate::{error::AppError, error::AppResult, session_runtime::SessionRuntime};

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum LocalAttachMode {
    /// File → New Local Terminal: always a fresh terminal tab, never reuse.
    TerminalNew,
    /// A new page: fresh tab, local shell first, Quick Connect layer on top
    /// when the user setting enables it.
    NewPage,
    /// Saved LOCAL session: spawn the platform default shell and attach to the
    /// routed tab (reuse it when present; otherwise insert a fresh terminal).
    Saved(Option<String>),
}

#[allow(dead_code)]
impl AppRuntime {
    /// TAB-4：新建一个本地终端标签（`+` 的默认行为）。
    ///
    /// 使用平台默认 shell（Windows 按 D3 探测 `pwsh` → `powershell` → `cmd`，
    /// Unix 走 `$SHELL` / `/bin/sh`），PTY 初始尺寸取最近一次窗口视口尺寸；
    /// 窗口尚未创建时退回 `120x32`。spawn 失败时只写状态栏，不创建标签。
    pub fn open_local_terminal(&mut self) -> AppProjection {
        let (columns, rows) = self.local_terminal_initial_size();
        let config = LocalPtyConfig::for_default_shell().with_size(columns, rows);
        self.open_local_terminal_with_config(config)
    }

    /// 同 [`Self::open_local_terminal`]，但允许调用方显式指定 shell/尺寸
    /// （测试与未来设置项覆盖使用）。
    pub(crate) fn open_local_terminal_with_config(
        &mut self,
        config: LocalPtyConfig,
    ) -> AppProjection {
        let display_name = config.shell_name();
        let size = config.size;
        match LocalPty::spawn_boxed(config) {
            Ok(shell_session) => {
                self.open_local_terminal_with_shell(display_name, size, shell_session)
            }
            Err(error) => {
                tracing::warn!(
                    target: "yshell::runtime",
                    shell = %display_name,
                    %error,
                    "failed to start the local shell"
                );
                // 不创建标签、不插入会话：失败不会留下抢输入的坏标签。
                self.set_status_kind(
                    "local-terminal-start-failed",
                    format!("Could not start the local shell `{display_name}`: {error}"),
                    display_name.to_string(),
                    error.to_string(),
                );
                self.projection()
            }
        }
    }

    /// 用已建立的 shell 会话完成本地标签接线（测试注入 `TestShellSession` 的入口）。
    pub(crate) fn open_local_terminal_with_shell(
        &mut self,
        display_name: impl Into<String>,
        size: PtySize,
        shell_session: Box<dyn ShellSession>,
    ) -> AppProjection {
        let runtime = SessionRuntime::from_local(
            self.allocate_runtime_ordinal(),
            display_name.into(),
            shell_session,
        );
        match self.attach_local_runtime(runtime, size, LocalAttachMode::TerminalNew) {
            Ok(projection) => projection,
            Err(error) => {
                tracing::warn!(
                    target: "yshell::runtime",
                    %error,
                    "failed to attach the local terminal to the runtime"
                );
                self.set_status_kind(
                    "local-terminal-attach-failed",
                    format!("Could not open the local terminal: {error}"),
                    error.to_string(),
                    String::new(),
                );
                self.projection()
            }
        }
    }

    /// Opens a saved `LOCAL` session with the platform default shell. The
    /// profile's name/icon/terminal style/logging settings resolve through the
    /// normal saved-session path; `reuse_tab_id` follows the shared routing
    /// rule for opening saved sessions.
    pub(crate) fn open_saved_local_profile(
        &mut self,
        profile: &yshell_config::SessionProfile,
        reuse_tab_id: Option<String>,
    ) -> AppProjection {
        let (columns, rows) = self.local_terminal_initial_size();
        let config = LocalPtyConfig::for_default_shell().with_size(columns, rows);
        let shell_name = config.shell_name().to_owned();
        let size = config.size;
        let display_name = if profile.name.trim().is_empty() {
            shell_name.clone()
        } else {
            profile.name.clone()
        };
        match LocalPty::spawn_boxed(config) {
            Ok(shell_session) => {
                match self.open_saved_local_with_shell(
                    profile,
                    display_name,
                    size,
                    shell_session,
                    reuse_tab_id,
                ) {
                    Ok(projection) => projection,
                    Err(error) => {
                        tracing::warn!(
                            target: "yshell::runtime",
                            %error,
                            "failed to attach the saved local terminal to the runtime"
                        );
                        self.set_status_kind(
                            "local-terminal-attach-failed",
                            format!("Could not open the local terminal: {error}"),
                            error.to_string(),
                            String::new(),
                        );
                        self.projection()
                    }
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "yshell::runtime",
                    shell = %shell_name,
                    %error,
                    "failed to start the local shell for saved session"
                );
                self.set_status_kind(
                    "local-terminal-start-failed",
                    format!("Could not start the local shell `{shell_name}`: {error}"),
                    shell_name,
                    error.to_string(),
                );
                self.projection()
            }
        }
    }

    /// Wires an already-spawned local shell into a saved LOCAL session. Kept
    /// crate-visible so tests can inject a deterministic shell without
    /// starting a real PTY.
    pub(crate) fn open_saved_local_with_shell(
        &mut self,
        profile: &yshell_config::SessionProfile,
        display_name: impl Into<String>,
        size: PtySize,
        shell_session: Box<dyn ShellSession>,
        reuse_tab_id: Option<String>,
    ) -> AppResult<AppProjection> {
        let runtime = SessionRuntime::from_saved_local(
            self.allocate_runtime_ordinal(),
            display_name.into(),
            shell_session,
            profile.id.clone(),
        );
        self.selected_saved_session_id = Some(profile.id.clone());
        self.attach_local_runtime(runtime, size, LocalAttachMode::Saved(reuse_tab_id))
    }

    /// 把一个已连接的本地运行时接入会话表/标签条（成功后才插入）。
    fn attach_local_runtime(
        &mut self,
        mut runtime: SessionRuntime,
        size: PtySize,
        mode: LocalAttachMode,
    ) -> AppResult<AppProjection> {
        if let LocalAttachMode::Saved(reuse_tab_id) = &mode {
            if let Some(tab_id) = reuse_tab_id {
                runtime.retarget_tab_id(tab_id);
                self.adopt_reused_tab_terminal_screen(&mut runtime, Some(tab_id));
            }
        }
        let session_id = runtime.session_id().clone();
        let tab_id = runtime.tab_id().clone();
        let tab_id_text = tab_id.as_str().to_owned();
        let session_key = session_id.as_str().to_owned();
        let display_name = runtime.display_name.clone();
        // 本地 PTY 已按 spawn 配置创建。先 seed 期望尺寸与网格，按新会话配置好
        // 限额/宽行模式，最后才 resize shell 并消费首屏输出。
        runtime.ssh_config.pty.size = size;
        runtime.terminal_grid.resize(size.columns, size.rows);
        // 先按新会话配置好限额/宽行模式，再消费首屏输出。
        self.configure_runtime_terminal_limits(&mut runtime);
        let _ = runtime.resize_shell_pty(size.columns, size.rows);
        // 立即消费 shell 的首屏输出（提示符/banner），第一帧就有内容。
        let _ = runtime.poll_shell_output();

        // N5/D17：创建时冻结外观；日志/回滚上限与 SSH 会话同一路径。
        self.capture_runtime_appearance(&mut runtime);
        self.configure_runtime_logging(&mut runtime);
        let logging_notice = runtime.take_logging_notice();

        let open_events = self
            .dispatcher
            .dispatch(SessionCommand::OpenSession {
                tab_id,
                session_id: session_id.clone(),
            })
            .map_err(AppError::from_error)?;
        Self::apply_session_events(&session_id, &mut runtime, open_events);
        let state_events = self
            .dispatcher
            .dispatch(SessionCommand::SetSessionState {
                session_id: session_id.clone(),
                state: SessionState::Connected,
            })
            .map_err(AppError::from_error)?;
        Self::apply_session_events(&session_id, &mut runtime, state_events);
        runtime.log_runtime_event("Local terminal tab opened. PTY shell is attached.");

        self.sessions.insert(session_key.clone(), runtime);
        match mode {
            LocalAttachMode::TerminalNew => {
                self.attach_or_bind_runtime_tab(None, &tab_id_text, &session_key, false);
            }
            LocalAttachMode::NewPage => {
                let mut entry = TabEntry::new_tab(tab_id_text.clone());
                entry.new_page_session_id = Some(session_key.clone());
                entry.quick_connect_overlay = self.config_document.ui.new_page_quick_connect;
                self.attach_tab_entry(entry, Some(&session_key));
            }
            LocalAttachMode::Saved(reuse_tab_id) => {
                self.attach_or_bind_runtime_tab(
                    reuse_tab_id.as_deref(),
                    &tab_id_text,
                    &session_key,
                    false,
                );
            }
        }
        self.active_tab_id = Some(tab_id_text);
        self.active_session_id = Some(session_key.clone());
        // 本地标签没有 SSH/SFTP：生命周期固定为 disconnected（不触发远端连接）。
        let _ = self.sync_sftp_lifecycle_for_session(&session_key, false);
        self.set_status_kind(
            "session-connected",
            format!("Connected to {display_name}."),
            display_name,
            String::new(),
        );
        if let Some(notice) = logging_notice {
            self.fold_logging_notice_into_status(notice);
        }
        Ok(self.projection())
    }

    /// 冷启动工作区：无标签时创建一个 New Tab（快速连接页）。
    ///
    /// Saved `LOCAL` sessions open this same platform-default local shell
    /// through [`Self::open_saved_local_profile`]; fresh pages still use the
    /// local shell underneath the per-tab Quick Connect layer.
    pub fn prepare_desktop_startup_workspace(&mut self) -> AppProjection {
        if self.tabs.is_empty() {
            self.open_new_tab();
        }
        self.projection()
    }

    /// New page: start the platform's default local shell in a fresh tab,
    /// then show the Quick Connect layer above it according to the user
    /// setting. This never creates a terminal-less "New Tab".
    pub(crate) fn open_new_page_with_local_shell(&mut self) -> AppProjection {
        let (columns, rows) = self.local_terminal_initial_size();
        let config = LocalPtyConfig::for_default_shell().with_size(columns, rows);
        let display_name = config.shell_name();
        let size = config.size;
        match LocalPty::spawn_boxed(config) {
            Ok(shell_session) => {
                let runtime = SessionRuntime::from_local(
                    self.allocate_runtime_ordinal(),
                    display_name,
                    shell_session,
                );
                match self.attach_local_runtime(runtime, size, LocalAttachMode::NewPage) {
                    Ok(projection) => projection,
                    Err(error) => {
                        tracing::warn!(
                            target: "yshell::runtime",
                            %error,
                            "failed to attach the new page's local shell"
                        );
                        self.projection()
                    }
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "yshell::runtime",
                    %display_name,
                    %error,
                    "failed to start the local shell for a new page"
                );
                self.projection()
            }
        }
    }

    /// 测试注入版本：启动默认仍是 New Tab；注入的 shell 不再被使用。
    #[cfg(test)]
    pub(crate) fn prepare_desktop_startup_workspace_with_shell(
        &mut self,
        _display_name: impl Into<String>,
        _size: PtySize,
        _shell_session: Box<dyn ShellSession>,
    ) -> AppProjection {
        if self.tabs.is_empty() {
            self.open_new_tab();
        }
        self.projection()
    }
}

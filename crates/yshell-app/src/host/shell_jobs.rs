//! Shell IPC jobs drained on the Host supervisor loop (same pattern as McpInbox).

use std::collections::VecDeque;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::shell_ipc::WireTerminalSnapshot;
use super::HostWakeup;

pub enum ShellJob {
    Attach {
        pid: u32,
        window_count: u32,
        reply: Sender<Result<(u64, u32), String>>,
    },
    Detach {
        pid: u32,
    },
    SetWindowCount {
        pid: u32,
        count: u32,
    },
    Heartbeat {
        pid: u32,
        window_count: u32,
    },
    UiCall {
        method: String,
        args: Value,
        reply: Sender<Result<Value, String>>,
    },
    HostTick {
        reply: Sender<Result<HostTickReply, String>>,
    },
    GetProjection {
        window_id: u64,
        reply: Sender<Result<Value, String>>,
    },
    GetTerminalSnapshot {
        window_id: u64,
        secondary: bool,
        reply: Sender<Result<Option<WireTerminalSnapshot>, String>>,
    },
    /// Stage F（Q7）：one split leaf's own terminal snapshot (by pane id).
    GetPaneTerminalSnapshot {
        window_id: u64,
        pane_id: u64,
        reply: Sender<Result<Option<WireTerminalSnapshot>, String>>,
    },
}

/// Host-only result of one [`ShellJob::HostTick`]: the split dirty flags plus
/// the legacy aggregate and window/shutdown state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostTickReply {
    /// Legacy aggregate: `ui_dirty || terminal_dirty`.
    pub dirty: bool,
    /// Runtime/UI state changed (connections, SFTP, plugins, UiCall, ...):
    /// the Shell must refetch the projection.
    pub ui_dirty: bool,
    /// Terminal output changed only: refetching terminal snapshots is enough.
    pub terminal_dirty: bool,
    /// Host-side total window count reported by the tick.
    pub window_count: u32,
    /// Host asks the Shell to exit (last window closed / Explicit shutdown).
    pub shutdown: bool,
}

#[derive(Clone, Default)]
pub struct ShellJobInbox {
    inner: Arc<Mutex<VecDeque<ShellJob>>>,
    wakeup: Option<HostWakeup>,
}

impl ShellJobInbox {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_wakeup(wakeup: HostWakeup) -> Self {
        Self {
            inner: Arc::new(Mutex::new(VecDeque::new())),
            wakeup: Some(wakeup),
        }
    }

    pub fn push(&self, job: ShellJob) {
        if let Ok(mut queue) = self.inner.lock() {
            queue.push_back(job);
        }
        if let Some(wakeup) = &self.wakeup {
            wakeup.notify();
        }
    }

    pub fn try_pop(&self) -> Option<ShellJob> {
        self.inner.lock().ok()?.pop_front()
    }

    #[must_use]
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.inner.lock().map(|q| q.is_empty()).unwrap_or(true)
    }
}

pub fn oneshot<T>() -> (Sender<T>, mpsc::Receiver<T>) {
    mpsc::channel()
}

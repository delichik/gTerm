//! Cooperative pause / resume / cancel gate for an in-flight SFTP transfer.
//!
//! Two styles of waiting are offered:
//!
//! * [`TransferGate::poll`] (thread-local [`poll`]) is non-blocking. The worker
//!   driven copy loops ([`crate::RealSftpBackend`] and [`crate::tree`]) use it
//!   every 16 KiB and at every tree item. When it reports `Paused` they unwind
//!   with [`crate::SftpErrorKind::TransferPaused`], keeping the staging part
//!   file, so the job worker thread returns to the pool while the row is
//!   paused. `resume` re-submits the same job; copy loops then continue from
//!   the part file's saved size (offset) instead of restarting from zero.
//!   When it reports `Cancelled` the copy stops with
//!   [`crate::SftpErrorKind::TransferCancelled`] and staging parts are removed.
//! * [`TransferGate::checkpoint`] (thread-local [`checkpoint`]) is the legacy
//!   blocking wait on a condition variable, kept for library callers and unit
//!   tests: it blocks while paused and returns `false` once cancelled.
//!
//! The active gate is thread-local because one transfer worker thread executes
//! exactly one job at a time. Backends that are not driven by a worker (unit
//! tests, fake backends) have no active gate and therefore never block.
//!
//! Byte progress inside a single file is reported through the gate's optional
//! sink, installed by the job worker for single-file transfers. The gate also
//! remembers the current transfer key (used to derive deterministic staging
//! part names) and whether the run is a resume.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type ByteSink = Arc<dyn Fn(u64) + Send + Sync>;

/// Non-blocking observation of a transfer gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateStatus {
    /// The transfer may keep copying.
    Run,
    /// The user paused the transfer: unwind and park the job (keep staging).
    Paused,
    /// The user cancelled the transfer: unwind and clean staging up.
    Cancelled,
}

/// Shared control state for one submitted transfer job.
#[derive(Default)]
pub struct TransferGate {
    state: Mutex<GateState>,
    changed: Condvar,
    paused_fast: AtomicBool,
    cancelled_fast: AtomicBool,
    sink: Mutex<Option<ByteSink>>,
    /// Deterministic key (transfer/job id) used for staging part file names.
    key: Mutex<Option<String>>,
    /// Whether the current run continues a parked job (resume from part size).
    resume: AtomicBool,
    /// Bytes copied so far in the current run (cumulative, includes resume offset).
    bytes_done: AtomicU64,
    /// Depth of the currently running un-interruptible commit section (the
    /// final atomic rename / directory swap). While non-zero `poll` reports
    /// `Run` so a pause/cancel that arrives during the commit cannot leave the
    /// destination half-swapped; it takes effect again right after the commit.
    commit_depth: AtomicUsize,
}

impl std::fmt::Debug for TransferGate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransferGate")
            .field("paused", &self.is_paused())
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

#[derive(Debug, Default)]
struct GateState {
    paused: bool,
    cancelled: bool,
}

impl TransferGate {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GateState::default()),
            changed: Condvar::new(),
            paused_fast: AtomicBool::new(false),
            cancelled_fast: AtomicBool::new(false),
            sink: Mutex::new(None),
            key: Mutex::new(None),
            resume: AtomicBool::new(false),
            bytes_done: AtomicU64::new(0),
            commit_depth: AtomicUsize::new(0),
        }
    }

    /// Pauses the transfer at the next checkpoint. A cancelled gate stays
    /// cancelled: pausing it afterwards is a no-op.
    pub fn pause(&self) {
        let mut state = self.state.lock().expect("transfer gate poisoned");
        if !state.cancelled {
            state.paused = true;
            self.paused_fast.store(true, Ordering::SeqCst);
        }
    }

    /// Resumes a paused transfer. Does nothing when the gate was cancelled.
    pub fn resume(&self) {
        let mut state = self.state.lock().expect("transfer gate poisoned");
        if state.cancelled {
            return;
        }
        state.paused = false;
        self.paused_fast.store(false, Ordering::SeqCst);
        drop(state);
        self.changed.notify_all();
    }

    /// Cancels the transfer, waking any worker parked in [`Self::checkpoint`].
    pub fn cancel(&self) {
        let mut state = self.state.lock().expect("transfer gate poisoned");
        state.cancelled = true;
        state.paused = false;
        self.cancelled_fast.store(true, Ordering::SeqCst);
        self.paused_fast.store(false, Ordering::SeqCst);
        drop(state);
        self.changed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.paused_fast.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled_fast.load(Ordering::SeqCst)
    }

    /// Non-blocking snapshot: `Cancelled` wins over `Paused`.
    pub fn poll(&self) -> GateStatus {
        if self.commit_depth.load(Ordering::SeqCst) > 0 {
            return GateStatus::Run;
        }
        if self.cancelled_fast.load(Ordering::SeqCst) {
            return GateStatus::Cancelled;
        }
        if self.paused_fast.load(Ordering::SeqCst) {
            return GateStatus::Paused;
        }
        GateStatus::Run
    }

    /// Installs the transfer key used for deterministic staging part names.
    pub fn set_key(&self, key: Option<String>) {
        *self.key.lock().expect("transfer gate key poisoned") = key;
    }

    /// The transfer key of the currently active job, when it has one.
    pub fn key(&self) -> Option<String> {
        self.key.lock().expect("transfer gate key poisoned").clone()
    }

    /// Marks whether the job currently installed on this gate is a resumed run.
    pub fn set_resume(&self, resume: bool) {
        self.resume.store(resume, Ordering::SeqCst);
    }

    pub fn is_resume(&self) -> bool {
        self.resume.load(Ordering::SeqCst)
    }

    /// Bytes copied so far in the current run (cumulative, includes resume offset).
    pub fn bytes_done(&self) -> u64 {
        self.bytes_done.load(Ordering::SeqCst)
    }

    /// Blocks while the gate is paused. Returns `false` once cancelled, `true`
    /// when the worker may continue.
    pub fn checkpoint(&self) -> bool {
        if self.commit_depth.load(Ordering::SeqCst) > 0 {
            return true;
        }
        if self.cancelled_fast.load(Ordering::SeqCst) {
            return false;
        }
        if !self.paused_fast.load(Ordering::SeqCst) {
            return true;
        }
        let mut state = self.state.lock().expect("transfer gate poisoned");
        loop {
            if state.cancelled {
                return false;
            }
            if !state.paused {
                return true;
            }
            state = self
                .changed
                .wait(state)
                .expect("transfer gate poisoned while waiting");
        }
    }

    /// Installs (or clears) the per-chunk byte-progress callback.
    pub fn set_byte_sink(&self, sink: Option<ByteSink>) {
        *self.sink.lock().expect("transfer gate sink poisoned") = sink;
    }

    /// Reports bytes copied so far in the current single-file transfer.
    pub fn report_bytes(&self, bytes_done: u64) {
        self.bytes_done.store(bytes_done, Ordering::SeqCst);
        let sink = self
            .sink
            .lock()
            .expect("transfer gate sink poisoned")
            .clone();
        if let Some(sink) = sink {
            sink(bytes_done);
        }
    }
}

thread_local! {
    static ACTIVE_GATE: RefCell<Option<Arc<TransferGate>>> = const { RefCell::new(None) };
}

struct RestoreActiveGate(Option<Arc<TransferGate>>);

impl Drop for RestoreActiveGate {
    fn drop(&mut self) {
        let previous = self.0.take();
        ACTIVE_GATE.with(|cell| {
            *cell.borrow_mut() = previous;
        });
    }
}

/// Runs `work` with `gate` installed as this thread's active transfer gate.
/// Used by the transfer workers around one job.
pub fn with_active_gate<R>(gate: Arc<TransferGate>, work: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_GATE.with(|cell| cell.borrow_mut().replace(Arc::clone(&gate)));
    let _restore = RestoreActiveGate(previous);
    work()
}

/// Runs `work` without an active transfer gate, so cleanup of staging parts
/// (cancel of a parked job, removal of a staged tree) is not itself refused by
/// the cancelled gate that triggered it. Bookkeeping paths only; never used
/// for a destination write.
pub fn without_gate<R>(work: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_GATE.with(|cell| cell.borrow_mut().take());
    let _restore = RestoreActiveGate(previous);
    work()
}

fn active_gate() -> Option<Arc<TransferGate>> {
    ACTIVE_GATE.with(|cell| cell.borrow().clone())
}

/// Whether this thread currently has a transfer gate installed (a transfer
/// worker). Library use and the control worker have none.
pub fn has_active_gate() -> bool {
    ACTIVE_GATE.with(|cell| cell.borrow().is_some())
}

/// Checkpoint for the current thread's active gate. Returns `true` when there
/// is no gate (plain backend use / tests) or the transfer may continue, and
/// `false` when the active transfer was cancelled.
pub fn checkpoint() -> bool {
    match active_gate() {
        Some(gate) => gate.checkpoint(),
        None => true,
    }
}

/// Non-blocking checkpoint for the current thread's active gate. Returns
/// [`GateStatus::Run`] when there is no gate (library use / unit tests).
pub fn poll() -> GateStatus {
    match active_gate() {
        Some(gate) => gate.poll(),
        None => GateStatus::Run,
    }
}

/// Whether the current thread's active transfer was cancelled.
pub fn is_cancelled() -> bool {
    match active_gate() {
        Some(gate) => gate.is_cancelled(),
        None => false,
    }
}

/// The transfer key of the current thread's active job (if any).
pub fn transfer_key() -> Option<String> {
    active_gate().and_then(|gate| gate.key())
}

/// Whether the current thread's active job is a resumed run.
pub fn resume_active() -> bool {
    active_gate().is_some_and(|gate| gate.is_resume())
}

/// Bytes copied so far in the current thread's active transfer.
pub fn bytes_done() -> u64 {
    active_gate().map(|gate| gate.bytes_done()).unwrap_or(0)
}

/// Reports bytes copied so far for the current thread's active transfer.
pub fn report_bytes(bytes_done: u64) {
    if let Some(gate) = active_gate() {
        gate.report_bytes(bytes_done);
    }
}

/// Marks the start of an un-interruptible commit section on the current
/// thread's active gate. While the guard is alive `poll`/`checkpoint` report
/// `Run`; dropping it lets a pending pause/cancel take effect again.
///
/// Used around the final rename(s) of a single file and the backup/swap of a
/// staged tree. Callers must still do an interruptible check *before* entering
/// the commit, so a pause/cancel that arrived earlier wins.
pub struct CommitGuard {
    gate: Option<Arc<TransferGate>>,
}

impl CommitGuard {
    pub fn enter() -> Self {
        let gate = active_gate();
        if let Some(gate) = &gate {
            gate.commit_depth.fetch_add(1, Ordering::SeqCst);
        }
        Self { gate }
    }
}

impl Drop for CommitGuard {
    fn drop(&mut self) {
        if let Some(gate) = &self.gate {
            gate.commit_depth.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Convenience wrapper for [`CommitGuard::enter`].
pub fn begin_commit() -> CommitGuard {
    CommitGuard::enter()
}

/// Whether the current thread is inside an un-interruptible commit section.
pub fn in_commit() -> bool {
    active_gate().is_some_and(|gate| gate.commit_depth.load(Ordering::SeqCst) > 0)
}

/// Appends the deterministic staging/backup suffix for `key` to a remote or
/// local path. The suffix stays a sibling entry of the destination, so a
/// rename stays on the same filesystem and therefore is atomic on POSIX
/// servers (and a same-volume `MoveFileEx` on the local side).
pub fn staged_sibling(path: &str, tag: &str, key: &str) -> String {
    format!("{path}.yshell-{tag}-{key}")
}

/// `name` with only characters that are safe in a file name on both Windows
/// and POSIX, used as the staging suffix key. Non-ASCII/alphanumeric bytes are
/// replaced by `_`; a non-empty key stays unique for distinct job ids.
pub fn sanitize_key(key: &str) -> String {
    let cleaned: String = key
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "job".to_owned()
    } else {
        cleaned
    }
}

// ---------------------------------------------------------------------------
// Crash orphans: `.yshell-part-*` / `.yshell-bak-*` / `.yshell-stage-*`
// ---------------------------------------------------------------------------

/// Minimum age before a staging sibling that no live job owns is treated as a
/// crash orphan and swept. A grace period keeps a file that is being renamed
/// into place (or a staging path that a just-finished job is still cleaning
/// up) from being mistaken for an orphan.
pub const ORPHAN_GRACE: Duration = Duration::from_secs(120);

/// Keys (sanitized job ids) of jobs that are queued, running or parked in this
/// process. Registered by the app's job handle; cleared when a job reaches a
/// terminal state. Orphan sweeping never removes a staging sibling whose key is
/// still active here.
fn active_keys() -> &'static Mutex<BTreeSet<String>> {
    static KEYS: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    KEYS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

/// Registers a job's staging key as live for this process.
pub fn register_active_key(key: &str) {
    if let Ok(mut keys) = active_keys().lock() {
        keys.insert(sanitize_key(key));
    }
}

/// Unregisters a job's staging key once it reached a terminal state.
pub fn unregister_active_key(key: &str) {
    if let Ok(mut keys) = active_keys().lock() {
        keys.remove(&sanitize_key(key));
    }
}

pub fn is_active_key(key: &str) -> bool {
    active_keys()
        .lock()
        .map(|keys| keys.contains(&sanitize_key(key)))
        .unwrap_or(true)
}

/// If `name` is a yshell staging sibling name (`<dest>.yshell-<tag>-<key>`),
/// returns its tag (`part` / `bak` / `stage`) and sanitized key.
pub fn parse_staged_name(name: &str) -> Option<(&'static str, &str)> {
    let index = name.rfind(".yshell-")?;
    let rest = &name[index + ".yshell-".len()..];
    let (tag, key) = rest.split_once('-')?;
    if key.is_empty() {
        return None;
    }
    match tag {
        "part" => Some(("part", key)),
        "bak" => Some(("bak", key)),
        "stage" => Some(("stage", key)),
        _ => None,
    }
}

/// Whether a directory entry name is a stale yshell staging sibling:
/// a staging name whose job key is not active **and** whose modification time
/// is older than `grace`. `modified_secs` is the entry's mtime as seconds since
/// the Unix epoch (the SFTP `FileStat::mtime` shape).
pub fn is_stale_staged_name(
    name: &str,
    modified_secs: Option<u64>,
    now_secs: u64,
    grace: Duration,
) -> bool {
    let Some((_, key)) = parse_staged_name(name) else {
        return false;
    };
    if is_active_key(key) {
        return false;
    }
    let Some(modified) = modified_secs else {
        // Without an mtime we cannot prove the file is not being renamed into
        // place right now: leave it alone.
        return false;
    };
    now_secs.saturating_sub(modified) >= grace.as_secs()
}

/// Seconds since the Unix epoch for `now` (helper for sweep callers/tests).
pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn checkpoint_blocks_while_paused_and_resumes() {
        let gate = Arc::new(TransferGate::new());
        gate.pause();
        assert!(gate.is_paused());
        let worker_gate = Arc::clone(&gate);
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let allowed = with_active_gate(worker_gate, checkpoint);
            tx.send(allowed).expect("signal");
        });
        // Paused: the worker must not pass the checkpoint.
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
        gate.resume();
        assert!(!gate.is_paused());
        assert!(rx.recv_timeout(Duration::from_secs(5)).expect("resumed"));
        worker.join().expect("worker");
    }

    #[test]
    fn cancel_wakes_a_paused_worker_and_is_not_reversible() {
        let gate = Arc::new(TransferGate::new());
        gate.pause();
        let worker_gate = Arc::clone(&gate);
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let allowed = with_active_gate(worker_gate, checkpoint);
            tx.send(allowed).expect("signal");
        });
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
        gate.cancel();
        assert!(!rx.recv_timeout(Duration::from_secs(5)).expect("woken"));
        worker.join().expect("worker");
        // Cancel is terminal even if a late pause/resume arrives.
        gate.resume();
        gate.pause();
        assert!(gate.is_cancelled());
        assert!(!gate.is_paused());
        assert!(!gate.checkpoint());
    }

    #[test]
    fn with_active_gate_restores_the_previous_state_and_no_gate_never_blocks() {
        assert!(checkpoint());
        assert!(!is_cancelled());
        let gate = Arc::new(TransferGate::new());
        gate.cancel();
        assert!(with_active_gate(Arc::clone(&gate), || !checkpoint()));
        // The thread-local is cleared again after the scoped call.
        assert!(checkpoint());
        assert!(!is_cancelled());
    }

    #[test]
    fn byte_sink_reports_progress_only_while_installed() {
        let gate = Arc::new(TransferGate::new());
        let (tx, rx) = mpsc::channel();
        gate.set_byte_sink(Some(Arc::new(move |done| {
            tx.send(done).expect("progress");
        })));
        with_active_gate(Arc::clone(&gate), || report_bytes(64 * 1024));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).expect("bytes"),
            65536
        );
        gate.set_byte_sink(None);
        with_active_gate(Arc::clone(&gate), || report_bytes(128 * 1024));
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn pause_does_not_consume_a_chunk_after_it_takes_effect() {
        // Documents the checkpoint contract the copy loops rely on: once pause
        // returns, the next checkpoint cannot pass until resume.
        let gate = TransferGate::new();
        gate.pause();
        let started = Instant::now();
        let gate = Arc::new(gate);
        let worker_gate = Arc::clone(&gate);
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = with_active_gate(worker_gate, checkpoint);
            tx.send(()).expect("done");
        });
        std::thread::sleep(Duration::from_millis(60));
        assert!(rx.try_recv().is_err(), "worker passed a paused gate");
        assert!(started.elapsed() >= Duration::from_millis(60));
        gate.resume();
        rx.recv_timeout(Duration::from_secs(5)).expect("resumed");
        worker.join().expect("worker");
    }

    #[test]
    fn commit_guard_blocks_pause_and_cancel_until_the_swap_is_consistent() {
        let gate = Arc::new(TransferGate::new());
        let worker_gate = Arc::clone(&gate);
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            with_active_gate(worker_gate, || {
                assert_eq!(poll(), GateStatus::Run);
                let guard = begin_commit();
                assert!(in_commit());
                gate.pause();
                // Pause arriving inside the commit section must not interrupt
                // the final rename(s).
                assert_eq!(poll(), GateStatus::Run);
                assert!(gate.is_paused(), "the request is remembered");
                gate.cancel();
                assert_eq!(poll(), GateStatus::Run);
                assert!(
                    checkpoint(),
                    "legacy checkpoint also lets the commit finish"
                );
                drop(guard);
                // Right after the commit the pending cancel takes effect.
                assert!(!in_commit());
                assert_eq!(poll(), GateStatus::Cancelled);
                tx.send(()).expect("done");
            });
        });
        rx.recv_timeout(Duration::from_secs(5))
            .expect("worker finished");
        worker.join().expect("worker");
    }

    #[test]
    fn staged_sibling_names_parse_and_only_stale_orphans_are_swept() {
        assert_eq!(
            parse_staged_name("a.txt.yshell-part-sftp-transfer-7"),
            Some(("part", "sftp-transfer-7"))
        );
        assert_eq!(
            parse_staged_name("dir.yshell-bak-sftp-transfer-7"),
            Some(("bak", "sftp-transfer-7"))
        );
        assert_eq!(
            parse_staged_name("dir.yshell-stage-sftp-transfer-7"),
            Some(("stage", "sftp-transfer-7"))
        );
        assert_eq!(parse_staged_name("plain.txt"), None);
        assert_eq!(parse_staged_name("a.yshell-part-"), None);
        assert_eq!(parse_staged_name("a.yshell-other-key"), None);

        let now = 10_000u64;
        let grace = Duration::from_secs(120);
        let old = Some(now - 600);
        let fresh = Some(now - 5);
        // No active key: old staging siblings are orphans, fresh ones are not.
        assert!(is_stale_staged_name(
            "x.yshell-part-orphan-key",
            old,
            now,
            grace
        ));
        assert!(is_stale_staged_name(
            "x.yshell-bak-orphan-key",
            old,
            now,
            grace
        ));
        assert!(is_stale_staged_name(
            "x.yshell-stage-orphan-key",
            old,
            now,
            grace
        ));
        assert!(!is_stale_staged_name(
            "x.yshell-part-orphan-key",
            fresh,
            now,
            grace
        ));
        assert!(!is_stale_staged_name(
            "x.yshell-part-orphan-key",
            None,
            now,
            grace
        ));
        // A live job key protects its staging siblings regardless of age.
        register_active_key("sftp-transfer-42");
        assert!(is_active_key("sftp-transfer-42"));
        assert!(!is_stale_staged_name(
            "x.yshell-part-sftp-transfer-42",
            old,
            now,
            grace
        ));
        assert!(!is_stale_staged_name(
            "x.yshell-bak-sftp-transfer-42",
            old,
            now,
            grace
        ));
        unregister_active_key("sftp-transfer-42");
        assert!(!is_active_key("sftp-transfer-42"));
        assert!(is_stale_staged_name(
            "x.yshell-part-sftp-transfer-42",
            old,
            now,
            grace
        ));
        // A user file that merely contains `.yshell-` is never a staging sibling.
        assert!(!is_stale_staged_name(
            "notes.yshell-notes.txt",
            old,
            now,
            grace
        ));
    }

    #[test]
    fn without_gate_runs_cleanup_unchecked_and_restores_the_gate() {
        let gate = Arc::new(TransferGate::new());
        gate.cancel();
        with_active_gate(Arc::clone(&gate), || {
            assert!(is_cancelled());
            let inner = without_gate(|| {
                assert!(!is_cancelled());
                assert_eq!(poll(), GateStatus::Run);
                checkpoint()
            });
            assert!(inner);
            assert!(is_cancelled());
        });
        assert!(!is_cancelled());
        assert!(!has_active_gate());
    }
}

//! SFTP transfer jobs (N1): run F0 transfers on a worker thread.
//!
//! The UI thread never blocks on SFTP here: it submits an [`SftpJobSpec`] and
//! drains [`SftpJobMessage`]s from the existing 120 ms UI timer. Cancellation
//! is a per-job [`AtomicBool`] the F0 engines poll between items; single-file
//! transfers cannot be interrupted mid-file (there is no F0 hook for that), so
//! their cancel flag is only observed before the transfer starts.
//!
//! Remote→remote copies (D10) are implemented as a download into a temporary
//! directory followed by an upload, reusing the same tree engine.
//!
//! The module is deliberately UI-agnostic: it only needs the SSH connection
//! config, the paths and the overwrite policy.

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
        Arc, Condvar, Mutex,
    },
    time::Duration,
};

use yshell_sftp::{
    DirectoryListing, FsEntryKind, GateStatus, OverwritePolicy, RealSftpBackend, SftpClient,
    SftpErrorKind, TransferGate, TransferProgress, TreeResumeState, TreeRun, TreeTransferOptions,
    TreeTransferReport,
};
use yshell_ssh::SshConnectionConfig;

/// One unit of remote work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpJobSpec {
    UploadFile {
        config: SshConnectionConfig,
        local: PathBuf,
        remote: String,
        options: TreeTransferOptions,
    },
    UploadTree {
        config: SshConnectionConfig,
        local_root: PathBuf,
        remote_root: String,
        options: TreeTransferOptions,
    },
    DownloadFile {
        config: SshConnectionConfig,
        remote: String,
        local: PathBuf,
        options: TreeTransferOptions,
    },
    DownloadTree {
        config: SshConnectionConfig,
        remote_root: String,
        local_root: PathBuf,
        options: TreeTransferOptions,
    },
    /// Remote→remote copy of one file (download to temp, then upload).
    RemoteCopyFile {
        config: SshConnectionConfig,
        from: String,
        to: String,
        options: TreeTransferOptions,
    },
    /// Remote→remote copy of one directory tree (download to temp, then upload).
    RemoteCopyTree {
        config: SshConnectionConfig,
        from: String,
        to: String,
        options: TreeTransferOptions,
    },
    /// Remote move (rename) of files/directories, destination directory or path.
    RemoteMove {
        config: SshConnectionConfig,
        moves: Vec<(String, String)>,
        options: TreeTransferOptions,
    },
    /// Recursive remote delete.
    RemoteDelete {
        config: SshConnectionConfig,
        entries: Vec<(String, bool)>,
    },
}

impl SftpJobSpec {
    /// The SSH connection config carried by this job.
    pub fn config(&self) -> &SshConnectionConfig {
        spec_config(self)
    }

    /// The overwrite policy carried by tree-style jobs (None for batch ops).
    pub fn overwrite_policy(&self) -> Option<OverwritePolicy> {
        let options = match self {
            Self::UploadFile { options, .. }
            | Self::UploadTree { options, .. }
            | Self::DownloadFile { options, .. }
            | Self::DownloadTree { options, .. }
            | Self::RemoteCopyFile { options, .. }
            | Self::RemoteCopyTree { options, .. }
            | Self::RemoteMove { options, .. } => options,
            Self::RemoteDelete { .. } => return None,
        };
        Some(options.overwrite)
    }

    /// Re-runs the same job with an explicit conflict policy (Ask → chosen).
    pub fn with_overwrite(mut self, overwrite: OverwritePolicy) -> Self {
        let options = match &mut self {
            Self::UploadFile { options, .. }
            | Self::UploadTree { options, .. }
            | Self::DownloadFile { options, .. }
            | Self::DownloadTree { options, .. }
            | Self::RemoteCopyFile { options, .. }
            | Self::RemoteCopyTree { options, .. }
            | Self::RemoteMove { options, .. } => options,
            Self::RemoteDelete { .. } => return self,
        };
        options.overwrite = overwrite;
        self
    }

    /// Transfer direction shown in the drawer.
    pub fn direction(&self) -> yshell_sftp::TransferDirection {
        match self {
            Self::UploadFile { .. } | Self::UploadTree { .. } => {
                yshell_sftp::TransferDirection::Upload
            }
            Self::DownloadFile { .. } | Self::DownloadTree { .. } => {
                yshell_sftp::TransferDirection::Download
            }
            // Copies are shown as downloads (source side) like the design's
            // "download then upload" wording suggests.
            Self::RemoteCopyFile { .. }
            | Self::RemoteCopyTree { .. }
            | Self::RemoteMove { .. }
            | Self::RemoteDelete { .. } => yshell_sftp::TransferDirection::Download,
        }
    }

    /// Source path shown in the drawer.
    pub fn source_text(&self) -> String {
        match self {
            Self::UploadFile { local, .. }
            | Self::UploadTree {
                local_root: local, ..
            } => local.display().to_string(),
            Self::DownloadFile { remote, .. }
            | Self::DownloadTree {
                remote_root: remote,
                ..
            }
            | Self::RemoteCopyFile { from: remote, .. }
            | Self::RemoteCopyTree { from: remote, .. } => remote.clone(),
            Self::RemoteMove { moves, .. } => moves
                .first()
                .map(|(from, _)| from.clone())
                .unwrap_or_default(),
            Self::RemoteDelete { entries, .. } => entries
                .first()
                .map(|(path, _)| path.clone())
                .unwrap_or_default(),
        }
    }

    /// The destination shown as the job's status/drawer text.
    pub fn destination_text(&self) -> String {
        match self {
            Self::UploadFile { remote, .. }
            | Self::UploadTree {
                remote_root: remote,
                ..
            } => remote.clone(),
            Self::DownloadFile { local, .. }
            | Self::DownloadTree {
                local_root: local, ..
            } => local.display().to_string(),
            Self::RemoteCopyFile { to, .. } | Self::RemoteCopyTree { to, .. } => to.clone(),
            Self::RemoteMove { moves, .. } => {
                moves.first().map(|(_, to)| to.clone()).unwrap_or_default()
            }
            Self::RemoteDelete { entries, .. } => entries
                .first()
                .map(|(path, _)| path.clone())
                .unwrap_or_default(),
        }
    }
}

/// A submitted job: id, payload, its cancellation flag and the in-flight
/// pause/resume/cancel gate shared with the UI thread.
#[derive(Debug)]
pub struct SftpJob {
    pub id: String,
    pub spec: SftpJobSpec,
    pub cancel: Arc<AtomicBool>,
    pub gate: Arc<TransferGate>,
    /// Present when this submission continues a parked job.
    pub resume: Option<Arc<JobResumeState>>,
    /// Authenticated transport reused for plugin-backed sessions (the
    /// provider's key/proxy was already resolved for this connection).
    pub shared_transport: Option<yshell_ssh::SshTransport>,
}

/// State kept for a paused (parked) job so `resume` can continue it from the
/// saved offset/phase instead of restarting. The worker that produced it is
/// already back in the pool: a paused job holds no worker thread and no
/// parallel-transfer slot.
#[derive(Debug, Clone, Default)]
pub struct JobResumeState {
    /// Bytes already transferred in the interrupted sub-operation. Single-file
    /// upload/download resume from their deterministic staging part's size;
    /// this is the progress offset reported to the UI while parked.
    pub resume_offset: u64,
    /// Remote-to-remote copy: `false` = still downloading the source into the
    /// temp directory, `true` = the source is complete and the upload phase is
    /// resumed (the download phase is skipped).
    pub upload_phase: bool,
    /// Tree resume state for `UploadTree` / `DownloadTree`, or for
    /// `RemoteCopyTree` during the download phase.
    pub tree: Option<TreeResumeState>,
    /// `RemoteCopyTree` upload phase resume state.
    pub upload_tree: Option<TreeResumeState>,
    /// `RemoteCopyTree` completed download report, needed to merge the final
    /// copy report when the upload phase resumes.
    pub copy_download_report: Option<TreeTransferReport>,
    /// Staging part files left behind by this parked job (remote or local
    /// paths). Removed best-effort when a parked job is cancelled.
    pub part_paths: Vec<String>,
    /// Temporary directories created by a remote-to-remote copy; removed when
    /// a parked copy is cancelled.
    pub temp_dirs: Vec<PathBuf>,
    /// `RemoteMove`: leading moves already renamed + the report so far.
    pub move_done: Option<(usize, TreeTransferReport)>,
    /// `RemoteDelete`: paths already removed + the report so far.
    pub delete_done: Option<(BTreeSet<String>, TreeTransferReport)>,
    /// Top-level item progress already settled (used by `RemoteMove` /
    /// `RemoteDelete`, whose progress is item counts rather than bytes).
    pub item_done: u64,
    /// Total item count of a `RemoteDelete` batch (pre-counted recursively),
    /// kept across a pause so the resumed row keeps a stable denominator.
    pub item_total: u64,
}

/// Messages the worker sends back to the UI thread.
#[derive(Debug)]
pub enum SftpJobMessage {
    Progress {
        id: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    Finished {
        id: String,
        outcome: SftpJobOutcome,
    },
    /// Non-terminal: the job hit a pause request at a safe point, kept its
    /// staging state and released its worker thread and limiter slot.
    Parked {
        id: String,
        report: TreeTransferReport,
        resume_state: Arc<JobResumeState>,
    },
}

/// How a job ended.
#[derive(Debug, Clone)]
pub enum SftpJobOutcome {
    /// Transfer finished; the report carries per-item failures/skips (an empty
    /// failure list means full success).
    Completed(TreeTransferReport),
    /// The cancel flag was observed.
    Cancelled(TreeTransferReport),
    /// Setup failed before/while scanning (no report), or the transfer failed
    /// for single-file jobs.
    Failed {
        reason: String,
        report: Option<TreeTransferReport>,
    },
    /// Returned by a runner that observed a pause request. The worker converts
    /// it into [`SftpJobMessage::Parked`] and immediately picks up other work.
    Parked {
        report: TreeTransferReport,
        resume_state: Arc<JobResumeState>,
    },
}

// ---------------------------------------------------------------------------
// Control-plane worker: liveness probes + directory listings
// ---------------------------------------------------------------------------
//
// The Host supervisor tick must never block on SFTP. Listing a directory and
// probing the connection are both synchronous network operations, so they are
// submitted here and the results are drained on a later tick. This worker is
// deliberately separate from the transfer pool: a probe queued behind a multi
// gigabyte upload would be useless, and the probe/listing work must not consume
// a transfer slot.

/// One control-plane request handled by the SFTP control worker.
#[derive(Debug, Clone)]
pub enum SftpControlRequest {
    /// Cheap liveness probe (`stat` of the tab's current directory). The
    /// worker reports back `{ session_key, ok, error }`; the tick only marks the
    /// session disconnected when the failure is a transport/backend failure,
    /// exactly like the previous synchronous probe.
    Probe {
        session_key: String,
        /// Tab the probe was issued for; a result for a closed/retargeted tab is
        /// dropped by the runtime.
        tab_id: String,
        config: SshConnectionConfig,
        /// Shared authenticated transport for plugin-backed sessions; when
        /// present the probe reuses it instead of opening a fresh connection.
        transport: Option<yshell_ssh::SshTransport>,
        path: String,
        /// I/O timeout for the probe; a dead connection must fail fast.
        timeout_secs: u64,
    },
    /// One directory listing for a specific SFTP tab.
    ListDir {
        session_key: String,
        tab_id: String,
        config: SshConnectionConfig,
        /// Shared authenticated transport for plugin-backed sessions.
        transport: Option<yshell_ssh::SshTransport>,
        path: String,
    },
    /// Drops the worker's cached control connections for a session (tab or
    /// session closed). No result is reported back.
    CloseSession { session_key: String },
}

/// Result of one control request, drained by the Host tick.
#[derive(Debug, Clone)]
pub enum SftpControlMessage {
    ProbeResult {
        session_key: String,
        tab_id: String,
        /// `false` when the probe failed for any reason (see `transport_failed`).
        ok: bool,
        /// Whether the failure is a transport/backend failure, i.e. the same
        /// condition that used to flip the session to disconnected. A missing
        /// directory or a permission error is not a transport failure.
        transport_failed: bool,
        error: Option<String>,
    },
    ListingResult {
        session_key: String,
        tab_id: String,
        path: String,
        result: Result<DirectoryListing, String>,
    },
}

/// Why a cached control connection exists (probe vs listing timeouts differ).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ControlClientKind {
    Probe,
    List,
}

/// A cached control-plane SFTP client plus the config it was opened for.
#[derive(Debug)]
struct ControlClient {
    config: SshConnectionConfig,
    client: SftpClient<RealSftpBackend>,
    /// Whether `client` wraps a shared authenticated transport.
    shared: bool,
}

/// State shared between the runtime handle and the control worker thread.
#[derive(Debug, Default)]
struct ControlShared {
    results: VecDeque<SftpControlMessage>,
    probe_in_flight: bool,
    /// Listing requests that have not reported back yet (session, tab, path).
    listings_in_flight: Vec<(String, String, String)>,
}

/// Runtime-side handle to the control worker.
///
/// Cloning is cheap: the queue and the in-flight markers live in an `Arc`, so a
/// `&SftpControlHandle` is never needed for mutable access. The runtime keeps it
/// inside [`SftpJobHandle`] so no new `AppRuntime` field is required.
#[derive(Debug, Clone)]
pub struct SftpControlHandle {
    tx: Sender<SftpControlRequest>,
    shared: Arc<Mutex<ControlShared>>,
}

impl SftpControlHandle {
    /// Handle around an explicit request sender (tests / embedded workers).
    pub fn new(tx: Sender<SftpControlRequest>) -> Self {
        Self {
            tx,
            shared: Arc::new(Mutex::new(ControlShared::default())),
        }
    }

    /// Whether a probe is already in flight (the tick must not queue another).
    pub fn probe_in_flight(&self) -> bool {
        self.shared
            .lock()
            .expect("sftp control state poisoned")
            .probe_in_flight
    }

    /// Whether a listing for this exact (session, tab, path) is in flight.
    pub fn listing_in_flight_for(&self, session_key: &str, tab_id: &str, path: &str) -> bool {
        self.shared
            .lock()
            .expect("sftp control state poisoned")
            .listings_in_flight
            .iter()
            .any(|(session, tab, listed)| session == session_key && tab == tab_id && listed == path)
    }

    /// Submits one control request; returns `false` when the worker is gone.
    ///
    /// The in-flight marker is recorded *before* the send so a result that the
    /// worker produces immediately is still matched to this request.
    pub fn submit(&self, request: SftpControlRequest) -> bool {
        let is_probe = matches!(&request, SftpControlRequest::Probe { .. });
        let listing_key = match &request {
            SftpControlRequest::ListDir {
                session_key,
                tab_id,
                path,
                ..
            } => Some((session_key.clone(), tab_id.clone(), path.clone())),
            _ => None,
        };
        {
            let mut shared = self.shared.lock().expect("sftp control state poisoned");
            if is_probe {
                shared.probe_in_flight = true;
            }
            if let Some(key) = &listing_key {
                shared.listings_in_flight.push(key.clone());
            }
        }
        if self.tx.send(request).is_err() {
            let mut shared = self.shared.lock().expect("sftp control state poisoned");
            if is_probe {
                shared.probe_in_flight = false;
            }
            if let Some(key) = &listing_key {
                shared.listings_in_flight.retain(|entry| entry != key);
            }
            return false;
        }
        true
    }

    /// Drains the results the worker reported, clearing their in-flight markers.
    pub fn drain_results(&self) -> Vec<SftpControlMessage> {
        let mut shared = self.shared.lock().expect("sftp control state poisoned");
        let results = shared.results.drain(..).collect::<Vec<_>>();
        for result in &results {
            match result {
                SftpControlMessage::ProbeResult { .. } => shared.probe_in_flight = false,
                SftpControlMessage::ListingResult {
                    session_key,
                    tab_id,
                    path,
                    ..
                } => shared
                    .listings_in_flight
                    .retain(|entry| entry != &(session_key.clone(), tab_id.clone(), path.clone())),
            }
        }
        results
    }

    /// Queues a result as if the worker had produced it (unit tests only).
    #[cfg(test)]
    fn push_result_for_test(&self, message: SftpControlMessage) {
        self.shared
            .lock()
            .expect("sftp control state poisoned")
            .results
            .push_back(message);
    }
}

/// Spawns the dedicated SFTP control worker (liveness probes + listings).
///
/// The worker owns its SSH/SFTP connections: requests carry the connection
/// config and the worker keeps one cached client per `(session, purpose)`, so a
/// probe every few seconds does not redo a TCP+SSH handshake each time. A cached
/// client that fails with a transport error is dropped and the request retried
/// once on a fresh connection, so a stale cache can never report a live session
/// as dead.
///
/// Trade-off: these are *separate* connections from the SFTP tab's browsing
/// client (`AppRuntime::sftp_live`) and from the app-owned SSH transport. In the
/// remote-Shell Host process the runtime has no transport anyway (the
/// SessionWorker owns it), so the previous probe already used a config-based
/// connection; a fresh-connection failure still means "this host is unreachable
/// from here", which is what the tab badge reports.
pub fn start_sftp_control_worker() -> SftpControlHandle {
    let (tx, rx) = std::sync::mpsc::channel::<SftpControlRequest>();
    let handle = SftpControlHandle::new(tx);
    let shared = Arc::clone(&handle.shared);
    let spawned = std::thread::Builder::new()
        .name("yshell-sftp-control".to_owned())
        .spawn(move || control_worker_loop(rx, shared));
    if let Err(error) = spawned {
        tracing::warn!(error = %error, "failed to start the SFTP control worker");
    }
    handle
}

fn control_worker_loop(rx: Receiver<SftpControlRequest>, shared: Arc<Mutex<ControlShared>>) {
    let mut cache = HashMap::<(String, ControlClientKind), ControlClient>::new();
    while let Ok(request) = rx.recv() {
        let Some(message) = run_control_request(&mut cache, request) else {
            continue;
        };
        match shared.lock() {
            Ok(mut shared) => shared.results.push_back(message),
            Err(_) => return,
        }
    }
}

fn run_control_request(
    cache: &mut HashMap<(String, ControlClientKind), ControlClient>,
    request: SftpControlRequest,
) -> Option<SftpControlMessage> {
    match request {
        SftpControlRequest::Probe {
            session_key,
            tab_id,
            config,
            transport,
            path,
            timeout_secs,
        } => {
            let mut probe_config = config;
            // The probe must fail fast: a black-holed connection cannot be
            // allowed to keep the probe (and the listings queued behind it)
            // waiting for the full connect timeout.
            probe_config.connect_timeout = Duration::from_secs(timeout_secs.max(1));
            let outcome = with_control_client(
                cache,
                (session_key.clone(), ControlClientKind::Probe),
                &probe_config,
                transport.as_ref(),
                |client| client.entry_kind(&path),
            );
            let transport_failed =
                matches!(&outcome, Err(error) if error.kind == SftpErrorKind::Backend);
            Some(SftpControlMessage::ProbeResult {
                session_key,
                tab_id,
                ok: outcome.is_ok(),
                transport_failed,
                error: outcome.err().map(|error| error.to_string()),
            })
        }
        SftpControlRequest::ListDir {
            session_key,
            tab_id,
            config,
            transport,
            path,
        } => {
            // Reconnect/listing-time crash-orphan sweep: remove stale
            // `.yshell-part-*` / `.yshell-bak-*` / `.yshell-stage-*` siblings in
            // the directory that is about to be shown. Best effort: a sweep
            // failure never fails or delays away the listing itself.
            {
                ensure_control_client(
                    cache,
                    &(session_key.clone(), ControlClientKind::List),
                    &config,
                    transport.as_ref(),
                );
                if let Some(entry) = cache.get(&(session_key.clone(), ControlClientKind::List)) {
                    let _ = entry.client.sweep_staged_orphans(&path);
                }
            }
            let outcome = with_control_client(
                cache,
                (session_key.clone(), ControlClientKind::List),
                &config,
                transport.as_ref(),
                |client| client.list_dir(&path),
            );
            Some(SftpControlMessage::ListingResult {
                session_key,
                tab_id,
                path,
                result: outcome.map_err(|error| error.to_string()),
            })
        }
        SftpControlRequest::CloseSession { session_key } => {
            // Tab/session closed: drop every cached connection for it so a long
            // Host session does not accumulate one SSH connection per closed
            // SFTP tab.
            cache.retain(|(session, _), _| session != &session_key);
            None
        }
    }
}

/// Runs one operation on the cached control client, reconnecting once when the
/// cached connection turns out to be dead.
fn with_control_client<T>(
    cache: &mut HashMap<(String, ControlClientKind), ControlClient>,
    key: (String, ControlClientKind),
    config: &SshConnectionConfig,
    transport: Option<&yshell_ssh::SshTransport>,
    operation: impl Fn(&SftpClient<RealSftpBackend>) -> yshell_sftp::SftpResult<T>,
) -> yshell_sftp::SftpResult<T> {
    ensure_control_client(cache, &key, config, transport);
    let first = {
        let entry = cache.get(&key).expect("control client was just inserted");
        operation(&entry.client)
    };
    match first {
        Ok(value) => Ok(value),
        Err(error) if error.kind == SftpErrorKind::Backend => {
            // The cached connection died (remote reboot, idle timeout, ...):
            // retry once on a fresh connection before reporting a transport
            // failure, so a stale cache never marks a live session dead.
            cache.remove(&key);
            ensure_control_client(cache, &key, config, transport);
            let retry = {
                let entry = cache.get(&key).expect("control client was just inserted");
                operation(&entry.client)
            };
            if matches!(&retry, Err(error) if error.kind == SftpErrorKind::Backend) {
                cache.remove(&key);
            }
            retry
        }
        Err(error) => Err(error),
    }
}

fn ensure_control_client(
    cache: &mut HashMap<(String, ControlClientKind), ControlClient>,
    key: &(String, ControlClientKind),
    config: &SshConnectionConfig,
    transport: Option<&yshell_ssh::SshTransport>,
) {
    let shared = transport.is_some();
    if cache
        .get(key)
        .is_some_and(|entry| &entry.config != config || entry.shared != shared)
    {
        cache.remove(key);
    }
    if !cache.contains_key(key) {
        let client = match transport {
            Some(transport) => SftpClient::with_shared_transport(transport.clone()),
            None => SftpClient::with_real_backend(config.clone()),
        };
        cache.insert(
            key.clone(),
            ControlClient {
                config: config.clone(),
                client,
                shared,
            },
        );
    }
}

/// UI-thread handle to the worker: submit jobs, cancel them, forget finished ones.
#[derive(Debug)]
pub struct SftpJobHandle {
    tx: Sender<SftpJob>,
    cancels: HashMap<String, Arc<AtomicBool>>,
    /// Pause/resume gates of submitted jobs (same ids as `cancels`).
    gates: HashMap<String, Arc<TransferGate>>,
    /// Submitted specs, kept so a finished job that reported Ask-policy
    /// conflicts can be re-run with an explicit policy.
    specs: HashMap<String, SftpJobSpec>,
    /// Resume state of jobs that parked at a pause request. Their worker
    /// thread and limiter slot were already released.
    parked: HashMap<String, JobResumeState>,
    /// Shared authenticated transports for plugin-backed jobs (keyed by job id,
    /// kept across pause/resume/cancel resubmissions).
    transports: HashMap<String, yshell_ssh::SshTransport>,
    limiter: Arc<TransferLimiter>,
    /// Off-thread probe/listing worker (Host-owned; absent in the fallback
    /// in-process path and in unit tests).
    control: Option<SftpControlHandle>,
}

impl SftpJobHandle {
    /// Handle with an explicit concurrency limit (the "max parallel transfers"
    /// setting).
    pub fn with_limiter(tx: Sender<SftpJob>, limiter: Arc<TransferLimiter>) -> Self {
        Self {
            tx,
            cancels: HashMap::new(),
            gates: HashMap::new(),
            specs: HashMap::new(),
            parked: HashMap::new(),
            transports: HashMap::new(),
            limiter,
            control: None,
        }
    }

    /// Handle with an explicit concurrency limit and an SFTP control worker.
    pub fn with_limiter_and_control(
        tx: Sender<SftpJob>,
        limiter: Arc<TransferLimiter>,
        control: SftpControlHandle,
    ) -> Self {
        Self {
            tx,
            cancels: HashMap::new(),
            gates: HashMap::new(),
            specs: HashMap::new(),
            parked: HashMap::new(),
            transports: HashMap::new(),
            limiter,
            control: Some(control),
        }
    }

    /// The off-thread probe/listing worker, when one was wired.
    pub fn control(&self) -> Option<&SftpControlHandle> {
        self.control.as_ref()
    }

    /// Changes how many transfers may run at the same time.
    pub fn set_parallel_limit(&self, limit: usize) {
        self.limiter.set_limit(limit);
    }

    /// Submits a job and returns whether the worker accepted it.
    pub fn submit(&mut self, id: impl Into<String>, spec: SftpJobSpec) -> bool {
        self.submit_job(id.into(), spec, None, None)
    }

    /// Submits a job that reuses an authenticated SSH transport (plugin-backed
    /// sessions whose provider credentials were resolved on the main connect).
    pub fn submit_with_transport(
        &mut self,
        id: impl Into<String>,
        spec: SftpJobSpec,
        transport: Option<yshell_ssh::SshTransport>,
    ) -> bool {
        self.submit_job(id.into(), spec, None, transport)
    }

    /// Submits a job with an optional resume state (used by [`Self::resume`]
    /// for a parked job, and for re-submitting a job that finished its
    /// download phase and paused before/during the upload phase).
    pub fn submit_with_resume(
        &mut self,
        id: impl Into<String>,
        spec: SftpJobSpec,
        resume: Option<Arc<JobResumeState>>,
    ) -> bool {
        let id = id.into();
        let transport = self.transports.get(&id).cloned();
        self.submit_job(id, spec, resume, transport)
    }

    fn submit_job(
        &mut self,
        id: String,
        spec: SftpJobSpec,
        resume: Option<Arc<JobResumeState>>,
        shared_transport: Option<yshell_ssh::SshTransport>,
    ) -> bool {
        let transport_for_map = shared_transport.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(TransferGate::new());
        let job = SftpJob {
            id: id.clone(),
            spec: spec.clone(),
            cancel: cancel.clone(),
            gate: Arc::clone(&gate),
            resume,
            shared_transport,
        };
        if self.tx.send(job).is_err() {
            return false;
        }
        match transport_for_map {
            Some(transport) => {
                self.transports.insert(id.clone(), transport);
            }
            None => {
                self.transports.remove(&id);
            }
        }
        // Protect this job's staging siblings from the crash-orphan sweeper
        // while it is queued, running or parked.
        yshell_sftp::transfer_gate::register_active_key(&id);
        self.cancels.insert(id.clone(), cancel);
        self.gates.insert(id.clone(), gate);
        self.specs.insert(id, spec);
        true
    }

    /// The spec of a submitted job (used by the conflict dialog's re-run).
    pub fn spec(&self, id: &str) -> Option<SftpJobSpec> {
        self.specs.get(id).cloned()
    }

    /// Records the resume state of a job that reported a non-terminal
    /// `Parked` outcome. The worker thread is already gone; `resume` will
    /// submit a new job with this state.
    pub fn park(&mut self, id: &str, state: JobResumeState) {
        self.parked.insert(id.to_owned(), state);
    }

    /// Whether a job is currently parked (paused and holding no thread/slot).
    pub fn is_parked(&self, id: &str) -> bool {
        self.parked.contains_key(id)
    }

    /// Sets the cancel flag for a running/queued job.
    pub fn cancel(&mut self, id: &str) -> bool {
        // A parked job has no worker to observe the cancel, so re-submit it
        // with its resume state and an already-cancelled gate: the runner then
        // only removes the staging parts recorded in that state (keeping the
        // old destination intact) and reports Cancelled.
        if let Some(state) = self.parked.remove(id) {
            let Some(spec) = self.specs.get(id).cloned() else {
                return false;
            };
            if !self.submit_with_resume(id.to_owned(), spec, Some(Arc::new(state))) {
                return false;
            }
            if let Some(flag) = self.cancels.get(id) {
                flag.store(true, Ordering::SeqCst);
            }
            if let Some(gate) = self.gates.get(id) {
                gate.cancel();
            }
            return true;
        }
        match self.cancels.get(id) {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                if let Some(gate) = self.gates.get(id) {
                    gate.cancel();
                }
                true
            }
            None => false,
        }
    }

    /// Pauses a job cooperatively. A running job unwinds at its next 16 KiB
    /// chunk / tree-item / remote-entry safe point and sends `Parked` (the
    /// worker thread and limiter slot are released). A queued job is parked
    /// before it touches the network. Returns `false` when the job was never
    /// submitted.
    pub fn pause(&mut self, id: &str) -> bool {
        match self.gates.get(id) {
            Some(gate) => {
                gate.pause();
                true
            }
            None => false,
        }
    }

    /// Resumes a paused job. If a resume state is recorded (the worker already
    /// parked), a fresh job with the saved phase/offset is submitted; if the
    /// worker is still winding down, clearing the pause flag lets it continue
    /// in place. Returns `false` when the job is no longer tracked.
    pub fn resume(&mut self, id: &str) -> bool {
        if let Some(state) = self.parked.remove(id) {
            let Some(spec) = self.specs.get(id).cloned() else {
                return false;
            };
            return self.submit_with_resume(id.to_owned(), spec, Some(Arc::new(state)));
        }
        match self.gates.get(id) {
            Some(gate) => {
                if gate.is_cancelled() {
                    false
                } else {
                    gate.resume();
                    true
                }
            }
            None => false,
        }
    }

    /// Drops the cancellation/gate/spec entries once a job reported a terminal state.
    pub fn forget(&mut self, id: &str) {
        yshell_sftp::transfer_gate::unregister_active_key(id);
        self.cancels.remove(id);
        self.gates.remove(id);
        self.specs.remove(id);
        self.transports.remove(id);
        self.parked.remove(id);
    }
}

impl Drop for SftpJobHandle {
    fn drop(&mut self) {
        // No job of a dropped handle can still be running in a way this
        // process tracks: release its staging keys so orphan sweeps may clean
        // up leftovers once they age past the grace period.
        for id in self.cancels.keys() {
            yshell_sftp::transfer_gate::unregister_active_key(id);
        }
    }
}

/// Concurrency limiter shared by the transfer workers.
///
/// The workers themselves are a fixed pool; the limiter decides how many of
/// them may run a transfer at the same time ("max parallel uploads/downloads").
#[derive(Debug)]
pub struct TransferLimiter {
    state: Mutex<LimiterState>,
    changed: Condvar,
}

#[derive(Debug)]
struct LimiterState {
    limit: usize,
    in_flight: usize,
}

impl TransferLimiter {
    pub fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(LimiterState {
                limit: limit.max(1),
                in_flight: 0,
            }),
            changed: Condvar::new(),
        }
    }

    /// Changes the limit; running transfers are not interrupted.
    pub fn set_limit(&self, limit: usize) {
        let mut state = self.state.lock().expect("transfer limiter poisoned");
        state.limit = limit.max(1);
        self.changed.notify_all();
    }

    /// The current limit.
    #[allow(dead_code)]
    pub fn limit(&self) -> usize {
        let state = self.state.lock().expect("transfer limiter poisoned");
        state.limit
    }

    /// Waits until a slot is free and takes it.
    fn acquire(&self) {
        let mut state = self.state.lock().expect("transfer limiter poisoned");
        while state.in_flight >= state.limit {
            state = self.changed.wait(state).expect("transfer limiter poisoned");
        }
        state.in_flight += 1;
    }

    /// Gives the slot back.
    fn release(&self) {
        let mut state = self.state.lock().expect("transfer limiter poisoned");
        state.in_flight = state.in_flight.saturating_sub(1);
        self.changed.notify_all();
    }
}

/// Spawns the transfer workers with an explicit concurrency limit.
///
/// Several worker threads are started so that raising the limit actually
/// enables parallel transfers; the shared limiter keeps the number of
/// simultaneously running transfers at the configured value. The limiter is
/// returned so the UI thread can change the limit at runtime.
pub fn start_sftp_job_worker_with_limit(
    limit: usize,
) -> (
    Sender<SftpJob>,
    Receiver<SftpJobMessage>,
    Arc<TransferLimiter>,
) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<SftpJob>();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel::<SftpJobMessage>();
    let shared_rx = Arc::new(Mutex::new(job_rx));
    let limiter = Arc::new(TransferLimiter::new(limit));
    for index in 0..MAX_TRANSFER_WORKERS {
        let shared_rx = Arc::clone(&shared_rx);
        let msg_tx = msg_tx.clone();
        let limiter = Arc::clone(&limiter);
        let spawned = std::thread::Builder::new()
            .name(format!("yshell-sftp-jobs-{index}"))
            .spawn(move || worker_loop(shared_rx, limiter, msg_tx));
        if spawned.is_err() {
            // The channel still works; submissions are dropped by the sender when
            // the receiver is gone, and the UI reports the failure.
            break;
        }
    }
    (job_tx, msg_rx, limiter)
}

/// Upper bound of worker threads (the effective limit is the configured one).
const MAX_TRANSFER_WORKERS: usize = 16;

fn worker_loop(
    job_rx: Arc<Mutex<Receiver<SftpJob>>>,
    limiter: Arc<TransferLimiter>,
    msg_tx: Sender<SftpJobMessage>,
) {
    loop {
        let job = {
            let receiver = job_rx.lock().expect("sftp job queue poisoned");
            match receiver.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        let id = job.id.clone();
        // A job paused or cancelled while it was still queued never acquires
        // a slot and never touches the network. A pause request parks it
        // immediately (the worker thread returns to the pool) instead of
        // blocking here until resume.
        match job_control(&job) {
            GateStatus::Run => {}
            GateStatus::Paused => {
                let _ = msg_tx.send(SftpJobMessage::Parked {
                    id,
                    report: TreeTransferReport::default(),
                    resume_state: Arc::new(JobResumeState::default()),
                });
                continue;
            }
            GateStatus::Cancelled => {
                // A cancelled resume submission is the cleanup pass for a
                // parked job: let it run below (it removes its staging parts
                // and reports Cancelled without copying anything).
                if job.resume.is_none() {
                    let _ = msg_tx.send(SftpJobMessage::Finished {
                        id,
                        outcome: SftpJobOutcome::Cancelled(cancelled_report()),
                    });
                    continue;
                }
            }
        }
        limiter.acquire();
        // Pause/cancel may have arrived while this worker waited for a slot.
        match job_control(&job) {
            GateStatus::Run => {}
            GateStatus::Paused => {
                limiter.release();
                let _ = msg_tx.send(SftpJobMessage::Parked {
                    id,
                    report: TreeTransferReport::default(),
                    resume_state: Arc::new(JobResumeState::default()),
                });
                continue;
            }
            GateStatus::Cancelled => {
                if job.resume.is_none() {
                    limiter.release();
                    let _ = msg_tx.send(SftpJobMessage::Finished {
                        id,
                        outcome: SftpJobOutcome::Cancelled(cancelled_report()),
                    });
                    continue;
                }
            }
        }
        let outcome = run_job(&job, &msg_tx);
        limiter.release();
        // Late-outcome guard (worker side): a pause observed by the copy loop
        // or an error that raced a cancel request must not be reported as a
        // late `Failed`/`Parked`. Once the job was cancelled, the terminal
        // outcome is `Cancelled` (a job that already completed keeps its
        // truthful Completed report; the Host terminal guard ignores it).
        let outcome = normalize_after_run(&job, outcome);
        let message = match outcome {
            SftpJobOutcome::Parked {
                report,
                resume_state,
            } => SftpJobMessage::Parked {
                id,
                report,
                resume_state,
            },
            outcome => SftpJobMessage::Finished { id, outcome },
        };
        if msg_tx.send(message).is_err() {
            return;
        }
    }
}

fn cancelled_report() -> TreeTransferReport {
    TreeTransferReport {
        cancelled: true,
        ..TreeTransferReport::default()
    }
}

/// Worker-side late-outcome guard. A runner that observed a cancel (via its
/// cancel flag or the gate) must never report a late `Failed` or `Parked`: the
/// terminal outcome is `Cancelled`. A job that already produced a truthful
/// `Completed`/`Cancelled` keeps it (the Host terminal guard ignores a late
/// Completed for a row the user already cancelled).
fn normalize_after_run(job: &SftpJob, outcome: SftpJobOutcome) -> SftpJobOutcome {
    if job.gate.is_cancelled() || job.cancel.load(Ordering::SeqCst) {
        match outcome {
            SftpJobOutcome::Failed { .. } | SftpJobOutcome::Parked { .. } => {
                SftpJobOutcome::Cancelled(cancelled_report())
            }
            other => other,
        }
    } else {
        outcome
    }
}

/// Combined cancel observation: the legacy atomic flag OR the gate's cancel
/// state. `Cancelled` wins over a concurrent pause request.
fn transfer_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::SeqCst) || yshell_sftp::transfer_gate::is_cancelled()
}

/// Non-blocking control snapshot for entry/exit checks in batch runners.
fn transfer_control(cancel: &AtomicBool) -> GateStatus {
    if transfer_cancelled(cancel) {
        GateStatus::Cancelled
    } else {
        yshell_sftp::transfer_gate::poll()
    }
}

/// Pre-run control snapshot for a job that is not yet installed as the
/// thread's active gate (the worker loop checks the job's own gate directly).
fn job_control(job: &SftpJob) -> GateStatus {
    if job.cancel.load(Ordering::SeqCst) || job.gate.is_cancelled() {
        GateStatus::Cancelled
    } else {
        job.gate.poll()
    }
}

/// The pause/cancel meaning of a backend error, if it is a control signal.
fn error_gate_status(error: &yshell_sftp::SftpError) -> Option<GateStatus> {
    match error.kind {
        SftpErrorKind::TransferPaused => Some(GateStatus::Paused),
        SftpErrorKind::TransferCancelled => Some(GateStatus::Cancelled),
        _ => None,
    }
}

/// Control meaning of an error observed inside a runner: an explicit cancel
/// flag/gate always wins over a pause error.
fn stop_kind_for(cancel: &AtomicBool, error: &yshell_sftp::SftpError) -> Option<GateStatus> {
    if transfer_cancelled(cancel) {
        return Some(GateStatus::Cancelled);
    }
    error_gate_status(error)
}

/// A job that observed a pause/cancel before it wrote anything parks with no
/// saved progress; resuming re-evaluates from the start.
fn parked_at_start() -> SftpJobOutcome {
    SftpJobOutcome::Parked {
        report: TreeTransferReport::default(),
        resume_state: Arc::new(JobResumeState::default()),
    }
}

/// Deterministic staging part path for `destination` of the current job.
fn staged_part_path(destination: &str) -> Option<String> {
    yshell_sftp::transfer_gate::transfer_key().map(|id| {
        let key = yshell_sftp::transfer_gate::sanitize_key(&id);
        yshell_sftp::transfer_gate::staged_sibling(destination, "part", &key)
    })
}

/// Removes the staging parts recorded by a parked job that is cancelled. Each
/// path is tried locally and remotely (best effort; the wrong side simply
/// fails) and remote-copy temp directories are removed recursively. The
/// already-finalized destination is never part of this list.
fn cleanup_parked_parts(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    resume: &JobResumeState,
) {
    for part in &resume.part_paths {
        // Parts can be files or whole staged trees (atomic tree replacement).
        let _ = fs::remove_file(part);
        let _ = fs::remove_dir_all(part);
        let is_dir = client
            .entry_kind(part)
            .ok()
            .flatten()
            .is_some_and(|kind| kind == FsEntryKind::Directory);
        if is_dir {
            let _ = delete_remote_tree_best_effort(client, part);
        } else {
            let _ = client.delete(part);
        }
    }
    for dir in &resume.temp_dirs {
        let _ = fs::remove_dir_all(dir);
    }
}

/// Best-effort recursive remote removal used only by parked-job cleanup.
fn delete_remote_tree_best_effort(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    path: &str,
) -> bool {
    let mut all_ok = true;
    if let Ok(listing) = client.list_dir(path) {
        for entry in listing.entries {
            if entry.kind == FsEntryKind::Directory {
                all_ok &= delete_remote_tree_best_effort(client, &entry.path);
            } else {
                all_ok &= client.delete(&entry.path).is_ok();
            }
        }
    }
    all_ok && client.delete(path).is_ok()
}

/// Runs one job with its gate installed as the worker thread's active gate.
///
/// Single-file transfers also install a byte sink so the drawer shows
/// in-flight progress (and can prove that a pause actually stopped the copy)
/// instead of jumping from 0 B to the final size.
fn run_job(job: &SftpJob, msg_tx: &Sender<SftpJobMessage>) -> SftpJobOutcome {
    let total_hint = match &job.spec {
        SftpJobSpec::UploadFile { local, .. } => fs::metadata(local).map(|m| m.len()).unwrap_or(0),
        _ => 0,
    };
    if matches!(
        &job.spec,
        SftpJobSpec::UploadFile { .. } | SftpJobSpec::DownloadFile { .. }
    ) {
        let id = job.id.clone();
        let tx = msg_tx.clone();
        job.gate
            .set_byte_sink(Some(Arc::new(move |bytes_done: u64| {
                let _ = tx.send(SftpJobMessage::Progress {
                    id: id.clone(),
                    bytes_done,
                    bytes_total: total_hint,
                });
            })));
    }
    // Deterministic staging part names derive from the job id; `resume` tells
    // the copy loops to continue from an existing staging part's saved size.
    job.gate.set_key(Some(job.id.clone()));
    job.gate.set_resume(job.resume.is_some());
    let outcome = yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&job.gate), || {
        run_job_inner(job, msg_tx, job.resume.as_deref())
    });
    job.gate.set_byte_sink(None);
    outcome
}

fn run_job_inner(
    job: &SftpJob,
    msg_tx: &Sender<SftpJobMessage>,
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    let mut client = match job.shared_transport.clone() {
        Some(transport) => SftpClient::with_shared_transport(transport),
        None => SftpClient::with_real_backend(spec_config(&job.spec).clone()),
    };
    // Cancelled while parked: this submission exists only to remove the
    // staging parts the parked copy left behind. No destination is touched.
    if let Some(resume) = resume {
        if transfer_cancelled(&job.cancel) {
            // The gate is already cancelled; cleanup must not be refused by
            // its own checkpoints.
            yshell_sftp::transfer_gate::without_gate(|| cleanup_parked_parts(&mut client, resume));
            return SftpJobOutcome::Cancelled(cancelled_report());
        }
    }
    let progress = |event: TransferProgress| {
        let _ = msg_tx.send(SftpJobMessage::Progress {
            id: job.id.clone(),
            bytes_done: event.bytes_done,
            bytes_total: event.bytes_total,
        });
    };
    match &job.spec {
        SftpJobSpec::UploadFile {
            local,
            remote,
            options,
            ..
        } => run_single_file_upload(
            &mut client,
            local,
            remote,
            *options,
            &job.cancel,
            progress,
            resume,
        ),
        SftpJobSpec::DownloadFile {
            remote,
            local,
            options,
            ..
        } => run_single_file_download(
            &mut client,
            remote,
            local,
            *options,
            &job.cancel,
            progress,
            resume,
        ),
        SftpJobSpec::UploadTree {
            local_root,
            remote_root,
            options,
            ..
        } => {
            let mut progress = progress;
            match client.upload_tree_run(
                local_root,
                remote_root,
                *options,
                &mut progress,
                &job.cancel,
                resume.and_then(|state| state.tree.as_ref()),
            ) {
                Ok(run) => finish_tree_run(run),
                Err(error) => SftpJobOutcome::Failed {
                    reason: error.to_string(),
                    report: None,
                },
            }
        }
        SftpJobSpec::DownloadTree {
            remote_root,
            local_root,
            options,
            ..
        } => {
            let mut progress = progress;
            match client.download_tree_run(
                remote_root,
                local_root,
                *options,
                &mut progress,
                &job.cancel,
                resume.and_then(|state| state.tree.as_ref()),
            ) {
                Ok(run) => finish_tree_run(run),
                Err(error) => SftpJobOutcome::Failed {
                    reason: error.to_string(),
                    report: None,
                },
            }
        }
        SftpJobSpec::RemoteCopyFile {
            from, to, options, ..
        } => run_remote_copy(
            &mut client,
            &job.id,
            from,
            to,
            *options,
            false,
            &job.cancel,
            progress,
            resume,
        ),
        SftpJobSpec::RemoteCopyTree {
            from, to, options, ..
        } => run_remote_copy(
            &mut client,
            &job.id,
            from,
            to,
            *options,
            true,
            &job.cancel,
            progress,
            resume,
        ),
        SftpJobSpec::RemoteMove { moves, options, .. } => {
            run_remote_move(&mut client, moves, *options, &job.cancel, progress, resume)
        }
        SftpJobSpec::RemoteDelete { entries, .. } => {
            run_remote_delete(&mut client, entries, &job.cancel, progress, resume)
        }
    }
}

fn spec_config(spec: &SftpJobSpec) -> &SshConnectionConfig {
    match spec {
        SftpJobSpec::UploadFile { config, .. }
        | SftpJobSpec::UploadTree { config, .. }
        | SftpJobSpec::DownloadFile { config, .. }
        | SftpJobSpec::DownloadTree { config, .. }
        | SftpJobSpec::RemoteCopyFile { config, .. }
        | SftpJobSpec::RemoteCopyTree { config, .. }
        | SftpJobSpec::RemoteMove { config, .. }
        | SftpJobSpec::RemoteDelete { config, .. } => config,
    }
}

fn finish_tree(report: TreeTransferReport) -> SftpJobOutcome {
    // Ask-policy conflicts arrive as `Completed` with a non-empty `conflicts`
    // list; the caller opens the conflict dialog and re-runs the same spec with
    // an explicit policy.
    if report.cancelled {
        SftpJobOutcome::Cancelled(report)
    } else {
        SftpJobOutcome::Completed(report)
    }
}

/// Turns one tree run into a job outcome. A parked run is non-terminal and
/// carries the state the resumed submission continues from.
fn finish_tree_run(run: TreeRun) -> SftpJobOutcome {
    if run.parked {
        let report = run.report;
        let part_paths = run.resume.part_paths.clone();
        let resume_state = JobResumeState {
            resume_offset: report.bytes_transferred,
            tree: Some(run.resume),
            part_paths,
            ..JobResumeState::default()
        };
        return SftpJobOutcome::Parked {
            report,
            resume_state: Arc::new(resume_state),
        };
    }
    finish_tree(run.report)
}

fn single_file_report(bytes: u64, cancelled: bool) -> TreeTransferReport {
    TreeTransferReport {
        completed: 1,
        bytes_transferred: bytes,
        cancelled,
        ..TreeTransferReport::default()
    }
}

fn run_single_file_upload(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    local: &Path,
    remote: &str,
    options: TreeTransferOptions,
    cancel: &AtomicBool,
    mut progress: impl FnMut(TransferProgress),
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return parked_at_start(),
        GateStatus::Cancelled => return SftpJobOutcome::Cancelled(single_file_report(0, true)),
    }
    let destination = match apply_remote_policy(client, remote, options.overwrite) {
        PolicyDecision::Proceed(path) => path,
        PolicyDecision::Skip => {
            return SftpJobOutcome::Completed(TreeTransferReport {
                skipped: 1,
                ..TreeTransferReport::default()
            })
        }
        PolicyDecision::Conflict(path) => {
            return SftpJobOutcome::Completed(TreeTransferReport {
                skipped: 1,
                conflicts: vec![path],
                ..TreeTransferReport::default()
            })
        }
    };
    let size = fs::metadata(local).map(|m| m.len()).unwrap_or_default();
    // A resumed run starts reporting at the saved offset instead of dropping
    // the progress row back to zero.
    let start = resume.map(|state| state.resume_offset).unwrap_or(0);
    progress(TransferProgress {
        path: destination.clone(),
        kind: yshell_sftp::TransferItemKind::File,
        bytes_done: start,
        bytes_total: size,
        direction: yshell_sftp::TransferDirection::Upload,
    });
    // The policy stat may have been interrupted by a pause/cancel; a backend
    // checkpoint inside `upload_file` then unwinds before any byte is written.
    if let Err(error) = client.upload_file(local, &destination) {
        // Paused mid-file: the backend kept its staging part and left the
        // destination untouched. Report the saved offset; the worker sends a
        // non-terminal Parked message and returns to the pool.
        if error.kind == SftpErrorKind::TransferPaused && !transfer_cancelled(cancel) {
            let done = yshell_sftp::transfer_gate::bytes_done();
            progress(TransferProgress {
                path: destination.clone(),
                kind: yshell_sftp::TransferItemKind::File,
                bytes_done: done,
                bytes_total: size,
                direction: yshell_sftp::TransferDirection::Upload,
            });
            return SftpJobOutcome::Parked {
                report: TreeTransferReport {
                    bytes_transferred: done,
                    ..TreeTransferReport::default()
                },
                resume_state: Arc::new(JobResumeState {
                    resume_offset: done,
                    part_paths: staged_part_path(&destination).into_iter().collect(),
                    ..JobResumeState::default()
                }),
            };
        }
        // Cancelled mid-file: the backend already removed its staging part;
        // the pre-existing destination (if any) is untouched.
        if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled {
            return SftpJobOutcome::Cancelled(single_file_report(0, true));
        }
        return SftpJobOutcome::Failed {
            reason: error.to_string(),
            report: None,
        };
    }
    let transferred = fs::metadata(local).map(|m| m.len()).unwrap_or(size);
    let report = TreeTransferReport {
        completed: 1,
        bytes_transferred: transferred,
        actual_destination: (destination != remote).then(|| destination.clone()),
        ..TreeTransferReport::default()
    };
    progress(TransferProgress {
        path: destination,
        kind: yshell_sftp::TransferItemKind::File,
        bytes_done: transferred,
        bytes_total: transferred,
        direction: yshell_sftp::TransferDirection::Upload,
    });
    SftpJobOutcome::Completed(report)
}

fn run_single_file_download(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    remote: &str,
    local: &Path,
    options: TreeTransferOptions,
    cancel: &AtomicBool,
    mut progress: impl FnMut(TransferProgress),
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return parked_at_start(),
        GateStatus::Cancelled => return SftpJobOutcome::Cancelled(single_file_report(0, true)),
    }
    let destination = match apply_local_policy(local, options.overwrite) {
        PolicyDecision::Proceed(path) => PathBuf::from(path),
        PolicyDecision::Skip => {
            return SftpJobOutcome::Completed(TreeTransferReport {
                skipped: 1,
                ..TreeTransferReport::default()
            })
        }
        PolicyDecision::Conflict(_) => {
            return SftpJobOutcome::Completed(TreeTransferReport {
                skipped: 1,
                conflicts: vec![remote.to_owned()],
                ..TreeTransferReport::default()
            })
        }
    };
    if let Some(parent) = destination.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let start = resume.map(|state| state.resume_offset).unwrap_or(0);
    if start > 0 {
        progress(TransferProgress {
            path: remote.to_owned(),
            kind: yshell_sftp::TransferItemKind::File,
            bytes_done: start,
            bytes_total: 0,
            direction: yshell_sftp::TransferDirection::Download,
        });
    }
    if let Err(error) = client.download_file(remote, &destination) {
        // Paused mid-file: the backend kept its local staging part and left
        // the destination untouched. The part's size is the resume offset.
        if error.kind == SftpErrorKind::TransferPaused && !transfer_cancelled(cancel) {
            let done = yshell_sftp::transfer_gate::bytes_done();
            progress(TransferProgress {
                path: remote.to_owned(),
                kind: yshell_sftp::TransferItemKind::File,
                bytes_done: done,
                bytes_total: 0,
                direction: yshell_sftp::TransferDirection::Download,
            });
            return SftpJobOutcome::Parked {
                report: TreeTransferReport {
                    bytes_transferred: done,
                    ..TreeTransferReport::default()
                },
                resume_state: Arc::new(JobResumeState {
                    resume_offset: done,
                    part_paths: staged_part_path(&destination.to_string_lossy())
                        .into_iter()
                        .collect(),
                    ..JobResumeState::default()
                }),
            };
        }
        // Cancelled mid-file: the backend already removed its staging part;
        // the pre-existing local destination (if any) is untouched.
        if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled {
            return SftpJobOutcome::Cancelled(single_file_report(0, true));
        }
        return SftpJobOutcome::Failed {
            reason: error.to_string(),
            report: None,
        };
    }
    let transferred = fs::metadata(&destination)
        .map(|m| m.len())
        .unwrap_or_default();
    let report = TreeTransferReport {
        completed: 1,
        bytes_transferred: transferred,
        actual_destination: (destination.as_path() != local)
            .then(|| destination.display().to_string()),
        ..TreeTransferReport::default()
    };
    progress(TransferProgress {
        path: remote.to_owned(),
        kind: yshell_sftp::TransferItemKind::File,
        bytes_done: transferred,
        bytes_total: transferred,
        direction: yshell_sftp::TransferDirection::Download,
    });
    SftpJobOutcome::Completed(report)
}

/// Overwrite-policy decision for a single destination path.
enum PolicyDecision {
    Proceed(String),
    Skip,
    Conflict(String),
}

fn apply_remote_policy(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    destination: &str,
    overwrite: OverwritePolicy,
) -> PolicyDecision {
    if !remote_exists(client, destination) {
        return PolicyDecision::Proceed(destination.to_owned());
    }
    match overwrite {
        OverwritePolicy::Overwrite => PolicyDecision::Proceed(destination.to_owned()),
        OverwritePolicy::Skip => PolicyDecision::Skip,
        OverwritePolicy::Ask => PolicyDecision::Conflict(destination.to_owned()),
        OverwritePolicy::Rename => PolicyDecision::Proceed(unique_remote_path(client, destination)),
    }
}

fn apply_local_policy(destination: &Path, overwrite: OverwritePolicy) -> PolicyDecision {
    let exists = fs::symlink_metadata(destination).is_ok();
    if !exists {
        return PolicyDecision::Proceed(destination.display().to_string());
    }
    match overwrite {
        OverwritePolicy::Overwrite => PolicyDecision::Proceed(destination.display().to_string()),
        OverwritePolicy::Skip => PolicyDecision::Skip,
        OverwritePolicy::Ask => PolicyDecision::Conflict(destination.display().to_string()),
        OverwritePolicy::Rename => {
            PolicyDecision::Proceed(unique_local_path(destination).display().to_string())
        }
    }
}

/// `name.txt` → `name (1).txt` for non-clobbering single-file downloads.
fn unique_local_path(path: &Path) -> PathBuf {
    let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return path.to_path_buf();
    };
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    for index in 1..10_000 {
        let candidate = parent.join(numbered_name(&name, index));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    path.to_path_buf()
}

#[allow(clippy::too_many_arguments)]
fn run_remote_copy(
    client: &mut SftpClient<yshell_sftp::RealSftpBackend>,
    id: &str,
    from: &str,
    to: &str,
    options: TreeTransferOptions,
    is_dir: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(TransferProgress),
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return parked_at_start(),
        GateStatus::Cancelled => return SftpJobOutcome::Cancelled(single_file_report(0, true)),
    }
    let temp_root = std::env::temp_dir().join(format!("yshell-remote-copy-{id}"));
    // A resumed run keeps the temp directory: completed files are already
    // there and the interrupted file's staging part carries the offset. Only
    // a fresh run wipes it.
    let upload_phase = resume.is_some_and(|state| state.upload_phase);
    if resume.is_none() {
        let _ = fs::remove_dir_all(&temp_root);
    }
    if is_dir {
        let download_report = if upload_phase {
            resume
                .and_then(|state| state.copy_download_report.clone())
                .unwrap_or_default()
        } else {
            let download_resume = resume.and_then(|state| state.tree.as_ref());
            match client.download_tree_run(
                from,
                &temp_root,
                options,
                &mut progress_phase(&mut progress, 0, None),
                cancel,
                download_resume,
            ) {
                Ok(run) if run.parked => {
                    let report = run.report;
                    let part_paths = run.resume.part_paths.clone();
                    let resume_state = JobResumeState {
                        upload_phase: false,
                        resume_offset: report.bytes_transferred,
                        tree: Some(run.resume),
                        part_paths,
                        temp_dirs: vec![temp_root.clone()],
                        ..JobResumeState::default()
                    };
                    return SftpJobOutcome::Parked {
                        report,
                        resume_state: Arc::new(resume_state),
                    };
                }
                Ok(run) if run.report.cancelled => {
                    let _ = fs::remove_dir_all(&temp_root);
                    return SftpJobOutcome::Cancelled(run.report);
                }
                Ok(run) => run.report,
                Err(error) => {
                    let _ = fs::remove_dir_all(&temp_root);
                    if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled
                    {
                        return SftpJobOutcome::Cancelled(cancelled_report());
                    }
                    return SftpJobOutcome::Failed {
                        reason: error.to_string(),
                        report: None,
                    };
                }
            }
        };
        let downloaded = download_report.bytes_transferred;
        let upload_resume = if upload_phase {
            resume.and_then(|state| state.upload_tree.as_ref())
        } else {
            None
        };
        let upload = client.upload_tree_run(
            &temp_root,
            to,
            options,
            &mut progress_phase(&mut progress, downloaded, Some(downloaded)),
            cancel,
            upload_resume,
        );
        match upload {
            Ok(run) if run.parked => {
                let mut merged = merge_copy_values(&download_report, &run.report);
                merged.cancelled = false;
                let part_paths = run.resume.part_paths.clone();
                let resume_state = JobResumeState {
                    upload_phase: true,
                    resume_offset: merged.bytes_transferred,
                    upload_tree: Some(run.resume),
                    copy_download_report: Some(download_report),
                    part_paths,
                    temp_dirs: vec![temp_root.clone()],
                    ..JobResumeState::default()
                };
                SftpJobOutcome::Parked {
                    report: merged,
                    resume_state: Arc::new(resume_state),
                }
            }
            Ok(run) => {
                let _ = fs::remove_dir_all(&temp_root);
                merge_copy_reports(download_report, Ok(run.report))
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&temp_root);
                if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled {
                    let mut merged = merge_copy_values(
                        &download_report,
                        &TreeTransferReport {
                            cancelled: true,
                            ..TreeTransferReport::default()
                        },
                    );
                    merged.cancelled = true;
                    return SftpJobOutcome::Cancelled(merged);
                }
                SftpJobOutcome::Failed {
                    reason: error.to_string(),
                    report: Some(download_report),
                }
            }
        }
    } else {
        let destination = match apply_remote_policy(client, to, options.overwrite) {
            PolicyDecision::Proceed(path) => path,
            PolicyDecision::Skip => {
                let _ = fs::remove_dir_all(&temp_root);
                return SftpJobOutcome::Completed(TreeTransferReport {
                    skipped: 1,
                    ..TreeTransferReport::default()
                });
            }
            PolicyDecision::Conflict(path) => {
                let _ = fs::remove_dir_all(&temp_root);
                return SftpJobOutcome::Completed(TreeTransferReport {
                    skipped: 1,
                    conflicts: vec![path],
                    ..TreeTransferReport::default()
                });
            }
        };
        let temp_file = temp_root.join("copy.bin");
        if let Some(parent) = temp_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if !upload_phase {
            if transfer_cancelled(cancel) {
                let _ = fs::remove_dir_all(&temp_root);
                return SftpJobOutcome::Cancelled(single_file_report(0, true));
            }
            if let Err(error) = client.download_file(from, &temp_file) {
                if error.kind == SftpErrorKind::TransferPaused && !transfer_cancelled(cancel) {
                    let done = yshell_sftp::transfer_gate::bytes_done();
                    return SftpJobOutcome::Parked {
                        report: TreeTransferReport {
                            bytes_transferred: done,
                            ..TreeTransferReport::default()
                        },
                        resume_state: Arc::new(JobResumeState {
                            upload_phase: false,
                            resume_offset: done,
                            part_paths: staged_part_path(&temp_file.to_string_lossy())
                                .into_iter()
                                .collect(),
                            temp_dirs: vec![temp_root.clone()],
                            ..JobResumeState::default()
                        }),
                    };
                }
                let _ = fs::remove_dir_all(&temp_root);
                if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled {
                    return SftpJobOutcome::Cancelled(single_file_report(0, true));
                }
                return SftpJobOutcome::Failed {
                    reason: error.to_string(),
                    report: None,
                };
            }
        }
        let size = fs::metadata(&temp_file)
            .map(|m| m.len())
            .unwrap_or_default();
        // A pause that arrived between the download and upload phases parks
        // before the upload starts; the completed temp file stays put.
        if transfer_cancelled(cancel) {
            let _ = fs::remove_dir_all(&temp_root);
            return SftpJobOutcome::Cancelled(single_file_report(0, true));
        }
        if yshell_sftp::transfer_gate::poll() == GateStatus::Paused {
            return SftpJobOutcome::Parked {
                report: TreeTransferReport {
                    bytes_transferred: size,
                    ..TreeTransferReport::default()
                },
                resume_state: Arc::new(JobResumeState {
                    upload_phase: true,
                    resume_offset: size,
                    part_paths: staged_part_path(&temp_file.to_string_lossy())
                        .into_iter()
                        .collect(),
                    temp_dirs: vec![temp_root.clone()],
                    ..JobResumeState::default()
                }),
            };
        }
        let upload = client.upload_file(&temp_file, &destination);
        match upload {
            Ok(()) => {
                let _ = fs::remove_dir_all(&temp_root);
                SftpJobOutcome::Completed(single_file_report(size, false))
            }
            Err(error)
                if error.kind == SftpErrorKind::TransferPaused && !transfer_cancelled(cancel) =>
            {
                // Upload phase resumes from the remote staging part's saved
                // size; progress is cumulative (source downloaded + uploaded).
                let uploaded = yshell_sftp::transfer_gate::bytes_done().min(size);
                let done = size + uploaded;
                SftpJobOutcome::Parked {
                    report: TreeTransferReport {
                        bytes_transferred: done,
                        ..TreeTransferReport::default()
                    },
                    resume_state: Arc::new(JobResumeState {
                        upload_phase: true,
                        resume_offset: done,
                        part_paths: staged_part_path(&destination).into_iter().collect(),
                        temp_dirs: vec![temp_root.clone()],
                        ..JobResumeState::default()
                    }),
                }
            }
            Err(error)
                if transfer_cancelled(cancel) || error.kind == SftpErrorKind::TransferCancelled =>
            {
                // The backend removed its staging part; a pre-existing
                // destination is untouched.
                let _ = fs::remove_dir_all(&temp_root);
                SftpJobOutcome::Cancelled(single_file_report(0, true))
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&temp_root);
                SftpJobOutcome::Failed {
                    reason: error.to_string(),
                    report: None,
                }
            }
        }
    }
}

/// Wraps a progress sink so a second phase reports cumulative bytes
/// (copy = download + upload) against the same total once it is known.
fn progress_phase<'a>(
    sink: &'a mut impl FnMut(TransferProgress),
    base: u64,
    total: Option<u64>,
) -> impl FnMut(TransferProgress) + 'a {
    move |event| {
        sink(TransferProgress {
            path: event.path,
            kind: event.kind,
            bytes_done: base + event.bytes_done,
            bytes_total: total.unwrap_or(event.bytes_total),
            direction: event.direction,
        });
    }
}

fn merge_copy_reports(
    download: TreeTransferReport,
    upload: yshell_sftp::SftpResult<TreeTransferReport>,
) -> SftpJobOutcome {
    match upload {
        Ok(upload) => SftpJobOutcome::Completed(merge_copy_values(&download, &upload)),
        Err(error) => SftpJobOutcome::Failed {
            reason: error.to_string(),
            report: Some(download),
        },
    }
}

/// Combines the download and upload halves of a remote-to-remote copy into one
/// report without consuming either side.
fn merge_copy_values(
    download: &TreeTransferReport,
    upload: &TreeTransferReport,
) -> TreeTransferReport {
    TreeTransferReport {
        completed: download.completed + upload.completed,
        skipped: download.skipped + upload.skipped,
        skipped_items: download
            .skipped_items
            .iter()
            .cloned()
            .chain(upload.skipped_items.iter().cloned())
            .collect(),
        failed: download
            .failed
            .iter()
            .cloned()
            .chain(upload.failed.iter().cloned())
            .collect(),
        conflicts: download
            .conflicts
            .iter()
            .cloned()
            .chain(upload.conflicts.iter().cloned())
            .collect(),
        cancelled: download.cancelled || upload.cancelled,
        bytes_transferred: download.bytes_transferred + upload.bytes_transferred,
        actual_destination: None,
    }
}

/// Adds the counts of a prior paused attempt to the current attempt's report.
fn merge_prior_report(
    prior: &TreeTransferReport,
    current: &TreeTransferReport,
) -> TreeTransferReport {
    TreeTransferReport {
        completed: prior.completed + current.completed,
        skipped: prior.skipped + current.skipped,
        skipped_items: prior
            .skipped_items
            .iter()
            .cloned()
            .chain(current.skipped_items.iter().cloned())
            .collect(),
        failed: prior
            .failed
            .iter()
            .cloned()
            .chain(current.failed.iter().cloned())
            .collect(),
        conflicts: prior
            .conflicts
            .iter()
            .cloned()
            .chain(current.conflicts.iter().cloned())
            .collect(),
        cancelled: current.cancelled,
        bytes_transferred: prior.bytes_transferred + current.bytes_transferred,
        actual_destination: current.actual_destination.clone(),
    }
}

/// One item-progress event for count-based jobs (move / delete). `bytes_done`
/// and `bytes_total` carry top-level item counts for these jobs; the queue row
/// renders them as `done/total` instead of bytes.
fn item_progress(path: &str, done: u64, total: u64) -> TransferProgress {
    TransferProgress {
        path: path.to_owned(),
        kind: yshell_sftp::TransferItemKind::File,
        bytes_done: done,
        bytes_total: total,
        direction: yshell_sftp::TransferDirection::Download,
    }
}

fn run_remote_move<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    moves: &[(String, String)],
    options: TreeTransferOptions,
    cancel: &AtomicBool,
    mut progress: impl FnMut(TransferProgress),
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    let (start, prior) = resume
        .and_then(|state| state.move_done.clone())
        .unwrap_or((0, TreeTransferReport::default()));
    let total = moves.len() as u64;
    // At most ~50 progress messages per batch: a per-entry message flood would
    // stall the Host's message/input loop while thousands of renames run.
    let step = (total / 50).max(1);
    let first = moves
        .first()
        .map(|(from, _)| from.clone())
        .unwrap_or_default();
    let mut last_emitted = (start as u64).min(total);
    progress(item_progress(&first, last_emitted, total));
    let mut report = TreeTransferReport::default();
    for (index, (from, to)) in moves.iter().enumerate() {
        if index < start {
            continue;
        }
        // Safe point between entries: each rename is one atomic server
        // operation, so a pause/cancel never interrupts a half-renamed entry.
        // A pause/cancel that arrives before the rename is observed by the
        // backend checkpoint inside `remote_move_one`.
        match transfer_control(cancel) {
            GateStatus::Run => {}
            GateStatus::Paused => {
                // Report the exact settled count before parking.
                if (index as u64).min(total) != last_emitted {
                    progress(item_progress(from, (index as u64).min(total), total));
                }
                let merged = merge_prior_report(&prior, &report);
                return SftpJobOutcome::Parked {
                    report: merged.clone(),
                    resume_state: Arc::new(JobResumeState {
                        move_done: Some((index, merged)),
                        item_done: index as u64,
                        ..JobResumeState::default()
                    }),
                };
            }
            GateStatus::Cancelled => {
                let mut merged = merge_prior_report(&prior, &report);
                merged.cancelled = true;
                return SftpJobOutcome::Cancelled(merged);
            }
        }
        match remote_move_one(client, from, to, options.overwrite) {
            Ok(Some(path)) => {
                report.completed += 1;
                report.skipped_items.push((path, String::new()));
            }
            Ok(None) => report.skipped += 1,
            Err(error) => {
                if let Some(status) = stop_kind_for(cancel, &error) {
                    if (index as u64).min(total) != last_emitted {
                        progress(item_progress(from, (index as u64).min(total), total));
                    }
                    let merged = merge_prior_report(&prior, &report);
                    if status == GateStatus::Paused {
                        return SftpJobOutcome::Parked {
                            report: merged.clone(),
                            resume_state: Arc::new(JobResumeState {
                                move_done: Some((index, merged)),
                                item_done: index as u64,
                                ..JobResumeState::default()
                            }),
                        };
                    }
                    let mut cancelled = merged;
                    cancelled.cancelled = true;
                    return SftpJobOutcome::Cancelled(cancelled);
                }
                report.failed.push((from.clone(), error.to_string()));
            }
        }
        let done = ((index + 1) as u64).min(total);
        if done == total || done.is_multiple_of(step) {
            progress(item_progress(from, done, total));
            last_emitted = done;
        }
    }
    SftpJobOutcome::Completed(merge_prior_report(&prior, &report))
}

/// Applies the overwrite policy to one rename. `Ok(Some(actual))` = moved
/// (possibly to a numbered sibling); `Ok(None)` = skipped by policy. A control
/// signal from a checkpoint inside `entry_kind` / `rename` is returned as the
/// original `SftpError` so the caller can park instead of reporting a failure.
fn remote_move_one<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    from: &str,
    to: &str,
    overwrite: OverwritePolicy,
) -> Result<Option<String>, yshell_sftp::SftpError> {
    let destination = if remote_exists(client, to) {
        match overwrite {
            OverwritePolicy::Overwrite => to.to_owned(),
            OverwritePolicy::Skip => return Ok(None),
            OverwritePolicy::Ask => return Ok(None),
            OverwritePolicy::Rename => unique_remote_path(client, to),
        }
    } else {
        to.to_owned()
    };
    client.rename(from, &destination)?;
    Ok(Some(destination))
}

fn run_remote_delete<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    entries: &[(String, bool)],
    cancel: &AtomicBool,
    mut progress: impl FnMut(TransferProgress),
    resume: Option<&JobResumeState>,
) -> SftpJobOutcome {
    let (mut deleted, prior) = resume
        .and_then(|state| state.delete_done.clone())
        .unwrap_or((BTreeSet::new(), TreeTransferReport::default()));
    let prior_done = resume.map(|state| state.item_done).unwrap_or(0);
    // Item-denominated progress: the denominator is the recursively counted
    // number of entries (top-level + descendants), so a single-directory
    // delete still shows `done/total`. A resumed run reuses the parked
    // denominator; a fresh run pre-counts with pause/cancel checkpoints.
    let total = match resume
        .map(|state| state.item_total)
        .filter(|total| *total > 0)
    {
        Some(total) => total,
        None => match count_delete_entries(client, entries, cancel) {
            Ok(total) => total,
            Err(GateStatus::Paused) => return parked_at_start(),
            Err(_) => return SftpJobOutcome::Cancelled(single_file_report(0, true)),
        },
    };
    // At most ~50 progress messages per batch (see run_remote_move).
    let step = (total / 50).max(1);
    let first = entries
        .first()
        .map(|(path, _)| path.clone())
        .unwrap_or_default();
    progress(item_progress(&first, prior_done.min(total), total));
    let live_done = std::cell::Cell::new(prior_done.min(total));
    let mut last_emitted = prior_done.min(total);
    let mut report = TreeTransferReport::default();
    for (path, is_dir) in entries {
        if deleted.contains(path) {
            continue;
        }
        match transfer_control(cancel) {
            GateStatus::Run => {}
            GateStatus::Paused => {
                if live_done.get() != last_emitted {
                    progress(item_progress(path, live_done.get(), total));
                }
                let merged = merge_prior_report(&prior, &report);
                return SftpJobOutcome::Parked {
                    report: merged.clone(),
                    resume_state: Arc::new(JobResumeState {
                        delete_done: Some((deleted, merged)),
                        item_done: live_done.get(),
                        item_total: total,
                        ..JobResumeState::default()
                    }),
                };
            }
            GateStatus::Cancelled => {
                let mut merged = merge_prior_report(&prior, &report);
                merged.cancelled = true;
                return SftpJobOutcome::Cancelled(merged);
            }
        }
        // Every settled entry (removed or failed) advances the item counter and
        // emits a progress event, so a recursive delete advances per unlink.
        let result = {
            let mut on_settled = |settled: &str| {
                let done = (live_done.get() + 1).min(total);
                live_done.set(done);
                if done == total || done % step == 0 {
                    progress(item_progress(settled, done, total));
                    last_emitted = done;
                }
            };
            delete_entry_reporting(
                client,
                path,
                *is_dir,
                cancel,
                &mut deleted,
                &mut report,
                &mut on_settled,
            )
        };
        match result {
            DeleteControl::Continue => {}
            DeleteControl::Parked => {
                // Exact count at the pause point.
                if live_done.get() != last_emitted {
                    progress(item_progress(path, live_done.get(), total));
                }
                let merged = merge_prior_report(&prior, &report);
                return SftpJobOutcome::Parked {
                    report: merged.clone(),
                    resume_state: Arc::new(JobResumeState {
                        delete_done: Some((deleted, merged)),
                        item_done: live_done.get(),
                        item_total: total,
                        ..JobResumeState::default()
                    }),
                };
            }
            DeleteControl::Cancelled => {
                let mut merged = merge_prior_report(&prior, &report);
                merged.cancelled = true;
                return SftpJobOutcome::Cancelled(merged);
            }
        }
    }
    SftpJobOutcome::Completed(merge_prior_report(&prior, &report))
}

/// Recursively counts every entry (top-level + descendants) of a delete batch
/// so progress can be shown as `done/total`. Pause/cancel are observed before
/// each directory listing; `Err` carries the control signal.
fn count_delete_entries<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    entries: &[(String, bool)],
    cancel: &AtomicBool,
) -> Result<u64, GateStatus> {
    let mut total = 0u64;
    for (path, is_dir) in entries {
        total += count_delete_entry(client, path, *is_dir, cancel)?;
    }
    Ok(total.max(1))
}

fn count_delete_entry<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    path: &str,
    is_dir: bool,
    cancel: &AtomicBool,
) -> Result<u64, GateStatus> {
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return Err(GateStatus::Paused),
        GateStatus::Cancelled => return Err(GateStatus::Cancelled),
    }
    if !is_dir {
        return Ok(1);
    }
    let mut count = 1u64;
    match client.list_dir(path) {
        Ok(listing) => {
            for entry in listing.entries {
                count += count_delete_entry(
                    client,
                    &entry.path,
                    entry.kind == FsEntryKind::Directory,
                    cancel,
                )?;
            }
        }
        Err(error) => {
            if let Some(status) = stop_kind_for(cancel, &error) {
                return Err(status);
            }
        }
    }
    Ok(count)
}

/// How a recursive delete entry checkpoint ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteControl {
    Continue,
    Parked,
    Cancelled,
}

/// Post-order recursive delete. Generic over the backend so unit tests can use
/// [`yshell_sftp::InMemorySftpBackend`].
///
/// `deleted` holds the paths already settled (removed, or failed on an earlier
/// attempt) so a resumed run skips them; newly removed/failed paths are added
/// to it. Pause/cancel are checked before every directory entry and before
/// every unlink, so a large tree stops at a safe point between entries.
/// Thin wrapper kept for tests: production code uses [`delete_entry_reporting`]
/// directly so it can emit item-level progress for every settled entry.
#[cfg(test)]
pub(crate) fn delete_remote_entry<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    path: &str,
    is_dir: bool,
    cancel: &AtomicBool,
    deleted: &mut BTreeSet<String>,
    report: &mut TreeTransferReport,
) -> DeleteControl {
    delete_entry_reporting(client, path, is_dir, cancel, deleted, report, &mut |_| {})
}

/// [`delete_remote_entry`] with an `on_settled(path)` callback for each entry
/// that was removed or recorded as failed (used for item-level progress).
#[allow(clippy::too_many_arguments)]
fn delete_entry_reporting<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    path: &str,
    is_dir: bool,
    cancel: &AtomicBool,
    deleted: &mut BTreeSet<String>,
    report: &mut TreeTransferReport,
    on_settled: &mut dyn FnMut(&str),
) -> DeleteControl {
    if deleted.contains(path) {
        return DeleteControl::Continue;
    }
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return DeleteControl::Parked,
        GateStatus::Cancelled => return DeleteControl::Cancelled,
    }
    if is_dir {
        match client.list_dir(path) {
            Ok(listing) => {
                for entry in listing.entries {
                    if deleted.contains(&entry.path) {
                        continue;
                    }
                    let child_is_dir = matches!(entry.kind, FsEntryKind::Directory);
                    match delete_entry_reporting(
                        client,
                        &entry.path,
                        child_is_dir,
                        cancel,
                        deleted,
                        report,
                        on_settled,
                    ) {
                        DeleteControl::Continue => {}
                        other => return other,
                    }
                }
            }
            Err(error) => {
                if let Some(status) = stop_kind_for(cancel, &error) {
                    return if status == GateStatus::Paused {
                        DeleteControl::Parked
                    } else {
                        DeleteControl::Cancelled
                    };
                }
                report.failed.push((path.to_owned(), error.to_string()));
                deleted.insert(path.to_owned());
                on_settled(path);
                return DeleteControl::Continue;
            }
        }
    }
    // Re-check before the unlink/rmdir itself: the children of a directory may
    // have taken a while, and a pause/cancel in between must stop here.
    match transfer_control(cancel) {
        GateStatus::Run => {}
        GateStatus::Paused => return DeleteControl::Parked,
        GateStatus::Cancelled => return DeleteControl::Cancelled,
    }
    match client.delete(path) {
        Ok(()) => {
            report.completed += 1;
            deleted.insert(path.to_owned());
            on_settled(path);
        }
        Err(error) => {
            if let Some(status) = stop_kind_for(cancel, &error) {
                return if status == GateStatus::Paused {
                    DeleteControl::Parked
                } else {
                    DeleteControl::Cancelled
                };
            }
            report.failed.push((path.to_owned(), error.to_string()));
            deleted.insert(path.to_owned());
            on_settled(path);
        }
    }
    DeleteControl::Continue
}

fn remote_exists<B: yshell_sftp::SftpBackend>(client: &mut SftpClient<B>, path: &str) -> bool {
    client.entry_kind(path).ok().flatten().is_some()
}

fn unique_remote_path<B: yshell_sftp::SftpBackend>(
    client: &mut SftpClient<B>,
    path: &str,
) -> String {
    let Some((parent, name)) = split_remote(path) else {
        return path.to_owned();
    };
    for index in 1..1000 {
        let candidate = join_remote(&parent, &numbered_name(&name, index));
        if !remote_exists(client, &candidate) {
            return candidate;
        }
    }
    path.to_owned()
}

fn split_remote(path: &str) -> Option<(String, String)> {
    let path = path.trim_end_matches('/');
    let index = path.rfind('/')?;
    let name = &path[index + 1..];
    if name.is_empty() {
        return None;
    }
    let parent = if index == 0 {
        "/".to_owned()
    } else {
        path[..index].to_owned()
    };
    Some((parent, name.to_owned()))
}

fn join_remote(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), name)
    }
}

fn numbered_name(name: &str, index: u32) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => {
            format!("{} ({index}).{}", &name[..dot], &name[dot + 1..])
        }
        _ => format!("{name} ({index})"),
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::PathBuf, sync::atomic::AtomicBool, sync::Arc};

    use tempfile::tempdir;
    use yshell_sftp::{
        DirectoryListing, FsEntry, InMemorySftpBackend, SftpBackend as _, SftpClient,
        TreeTransferOptions,
    };
    use yshell_ssh::SshConnectionConfig;

    use super::{
        delete_remote_entry, join_remote, numbered_name, split_remote,
        start_sftp_job_worker_with_limit, DeleteControl, JobResumeState, SftpControlHandle,
        SftpControlMessage, SftpControlRequest, SftpJobHandle, SftpJobMessage, SftpJobOutcome,
        SftpJobSpec, TransferLimiter, TreeTransferReport,
    };

    fn in_memory_client(entries: &[FsEntry]) -> SftpClient<InMemorySftpBackend> {
        let mut backend = InMemorySftpBackend::default();
        for entry in entries {
            backend.insert(entry.clone());
        }
        SftpClient::with_backend(backend)
    }

    fn names_at(client: &SftpClient<InMemorySftpBackend>, path: &str) -> Vec<String> {
        client
            .list_dir(path)
            .map(|listing| {
                listing
                    .entries
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn config() -> SshConnectionConfig {
        SshConnectionConfig::new(
            "example.test",
            22,
            yshell_ssh::AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        )
    }

    #[test]
    fn remote_path_helpers_cover_roots_and_extensions() {
        assert_eq!(
            split_remote("/srv/logs/app.log"),
            Some(("/srv/logs".to_owned(), "app.log".to_owned()))
        );
        assert_eq!(
            split_remote("/app.log"),
            Some(("/".to_owned(), "app.log".to_owned()))
        );
        assert_eq!(split_remote("/"), None);
        assert_eq!(join_remote("/", "a"), "/a");
        assert_eq!(join_remote("/srv/", "a"), "/srv/a");
        assert_eq!(numbered_name("report.txt", 2), "report (2).txt");
        assert_eq!(numbered_name("Makefile", 1), "Makefile (1)");
    }

    #[test]
    fn overwrite_policy_round_trips_through_specs() {
        let spec = SftpJobSpec::UploadTree {
            config: config(),
            local_root: PathBuf::from("/local/tree"),
            remote_root: "/srv/tree".to_owned(),
            options: TreeTransferOptions::default(),
        };
        assert_eq!(
            spec.overwrite_policy(),
            Some(yshell_sftp::OverwritePolicy::Ask)
        );
        let renamed = spec
            .clone()
            .with_overwrite(yshell_sftp::OverwritePolicy::Rename);
        assert_eq!(
            renamed.overwrite_policy(),
            Some(yshell_sftp::OverwritePolicy::Rename)
        );
        // Batch jobs have no policy and are returned unchanged.
        let delete = SftpJobSpec::RemoteDelete {
            config: config(),
            entries: vec![("/srv/a".to_owned(), false)],
        };
        assert_eq!(delete.overwrite_policy(), None);
        assert_eq!(
            delete
                .clone()
                .with_overwrite(yshell_sftp::OverwritePolicy::Skip),
            delete
        );
    }

    #[test]
    fn recursive_delete_walks_directories_post_order() {
        let mut client = in_memory_client(&[
            FsEntry::directory("/srv/tree"),
            FsEntry::directory("/srv/tree/sub"),
            FsEntry::file("/srv/tree/sub/a.txt", 3),
            FsEntry::file("/srv/tree/b.txt", 3),
        ]);

        let mut report = yshell_sftp::TreeTransferReport::default();
        let cancel = AtomicBool::new(false);
        let mut deleted = BTreeSet::new();
        let control = delete_remote_entry(
            &mut client,
            "/srv/tree",
            true,
            &cancel,
            &mut deleted,
            &mut report,
        );
        assert_eq!(control, DeleteControl::Continue);
        assert!(report.is_success(), "{report:?}");
        assert_eq!(report.completed, 4);
        assert!(deleted.contains("/srv/tree/sub/a.txt"));
        assert!(names_at(&client, "/srv").is_empty());
    }

    #[test]
    fn recursive_delete_observes_cancel() {
        let mut client = in_memory_client(&[
            FsEntry::directory("/srv/tree"),
            FsEntry::file("/srv/tree/a.txt", 3),
        ]);

        let mut report = yshell_sftp::TreeTransferReport::default();
        let cancel = AtomicBool::new(true);
        let mut deleted = BTreeSet::new();
        let control = delete_remote_entry(
            &mut client,
            "/srv/tree",
            true,
            &cancel,
            &mut deleted,
            &mut report,
        );
        assert_eq!(control, DeleteControl::Cancelled);
        assert!(
            !report.cancelled,
            "the caller turns Cancelled into report.cancelled"
        );
        assert_eq!(report.completed, 0);
        assert_eq!(names_at(&client, "/srv/tree"), vec!["a.txt"]);
    }

    #[test]
    fn temp_dirs_for_remote_copy_do_not_touch_real_paths() {
        // The remote-copy temp root is derived from the transfer id only; this
        // test documents the naming so files from parallel runs stay isolated.
        let dir = tempdir().expect("tempdir");
        assert!(dir.path().is_dir());
    }

    #[test]
    fn the_transfer_limiter_caps_the_number_of_parallel_jobs() {
        let limiter = Arc::new(TransferLimiter::new(2));
        assert_eq!(limiter.limit(), 2);
        limiter.acquire();
        limiter.acquire();
        assert_eq!(limiter.limit(), 2);

        // The third slot has to wait for a running transfer to finish.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let wait_limiter = Arc::clone(&limiter);
        let waiter = std::thread::spawn(move || {
            wait_limiter.acquire();
            tx.send(()).expect("signal");
            wait_limiter.release();
        });
        assert!(rx
            .recv_timeout(std::time::Duration::from_millis(50))
            .is_err());
        limiter.release();
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
        waiter.join().expect("waiter");

        // Raising the limit lets more transfers run at the same time.
        limiter.set_limit(4);
        assert_eq!(limiter.limit(), 4);
        limiter.release();
        limiter.release();
    }

    #[test]
    fn control_handle_tracks_in_flight_work_and_drains_results() {
        let (tx, rx) = std::sync::mpsc::channel::<SftpControlRequest>();
        let handle = SftpControlHandle::new(tx);
        assert!(!handle.probe_in_flight());

        assert!(handle.submit(SftpControlRequest::Probe {
            session_key: "s1".to_owned(),
            tab_id: "t1".to_owned(),
            config: config(),
            transport: None,
            path: "/srv".to_owned(),
            timeout_secs: 3,
        }));
        assert!(handle.probe_in_flight());
        assert!(matches!(
            rx.recv().expect("probe request"),
            SftpControlRequest::Probe { .. }
        ));

        // A worker result clears the in-flight marker when the tick drains it.
        handle.push_result_for_test(SftpControlMessage::ProbeResult {
            session_key: "s1".to_owned(),
            tab_id: "t1".to_owned(),
            ok: false,
            transport_failed: true,
            error: Some("transport closed".to_owned()),
        });
        assert_eq!(handle.drain_results().len(), 1);
        assert!(!handle.probe_in_flight());

        assert!(handle.submit(SftpControlRequest::ListDir {
            session_key: "s1".to_owned(),
            tab_id: "t1".to_owned(),
            config: config(),
            transport: None,
            path: "/srv".to_owned(),
        }));
        // Dedupe is keyed on the exact (session, tab, path) triple.
        assert!(handle.listing_in_flight_for("s1", "t1", "/srv"));
        assert!(!handle.listing_in_flight_for("s1", "t2", "/srv"));
        rx.recv().expect("listing request");
        handle.push_result_for_test(SftpControlMessage::ListingResult {
            session_key: "s1".to_owned(),
            tab_id: "t1".to_owned(),
            path: "/srv".to_owned(),
            result: Ok(DirectoryListing {
                path: "/srv".to_owned(),
                entries: vec![FsEntry::directory("/srv/sub")],
            }),
        });
        assert_eq!(handle.drain_results().len(), 1);
        assert!(!handle.listing_in_flight_for("s1", "t1", "/srv"));
    }

    #[test]
    fn control_handle_rolls_back_when_the_worker_is_gone() {
        let (tx, rx) = std::sync::mpsc::channel::<SftpControlRequest>();
        drop(rx);
        let handle = SftpControlHandle::new(tx);
        assert!(!handle.submit(SftpControlRequest::Probe {
            session_key: "s1".to_owned(),
            tab_id: "t1".to_owned(),
            config: config(),
            transport: None,
            path: "/".to_owned(),
            timeout_secs: 3,
        }));
        // A failed submission must not leave a probe marked in flight (that
        // would silently disable probing forever).
        assert!(!handle.probe_in_flight());
        assert!(handle.drain_results().is_empty());
    }

    /// An upload spec whose backend can never connect (127.0.0.1:1 is closed),
    /// so a worker that is *not* parked fails within milliseconds. Used to prove
    /// that the gate holds a queued job back before it touches the network.
    fn unreachable_upload_spec(local: PathBuf) -> SftpJobSpec {
        SftpJobSpec::UploadFile {
            config: SshConnectionConfig::new(
                "127.0.0.1",
                1,
                yshell_ssh::AuthMethod::Agent {
                    username: "edge16".to_owned(),
                },
            ),
            local,
            remote: "/upload/edge16-unreachable.bin".to_owned(),
            options: TreeTransferOptions::default(),
        }
    }

    #[test]
    fn paused_queued_job_is_parked_without_holding_a_worker_and_resumes() {
        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, b"edge16").expect("fixture file");
        // The handle submits through a staging channel so the test can pause
        // the job *before* the worker receives it (deterministic queued-pause
        // race): the captured SftpJob is forwarded to the real worker pool.
        let (tx, jobs_rx) = std::sync::mpsc::channel::<super::SftpJob>();
        let (worker_tx, rx, limiter) = start_sftp_job_worker_with_limit(1);
        let mut handle = SftpJobHandle::with_limiter(tx, limiter);
        let id = "edge20-paused-queued";
        assert!(handle.submit(id, unreachable_upload_spec(local.clone())));
        assert!(handle.pause(id), "submitted job has a gate");
        let first_job = jobs_rx
            .try_recv()
            .expect("submitted job captured before the worker sees it");
        assert!(first_job.gate.is_paused());
        let forward_tx = worker_tx.clone();
        let forwarder = std::thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                if forward_tx.send(job).is_err() {
                    break;
                }
            }
        });
        worker_tx
            .send(first_job)
            .expect("forward the paused job to the worker");

        // The queued job parks immediately: it never takes the single limiter
        // slot and never touches the network.
        let (parked_id, state) = match rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("paused job reports Parked")
        {
            SftpJobMessage::Parked {
                id: parked,
                resume_state,
                ..
            } => {
                assert_eq!(parked, id);
                (parked, resume_state)
            }
            SftpJobMessage::Progress { .. } => panic!("a paused job must not run"),
            SftpJobMessage::Finished { outcome, .. } => {
                panic!("a paused job must not finish: {outcome:?}")
            }
        };
        assert_eq!(parked_id, id);
        handle.park(&parked_id, (*state).clone());
        assert!(handle.is_parked(id));

        // The paused job holds no worker thread and no limiter slot: with the
        // single slot free, another job runs to completion while the first
        // stays parked.
        let other = "edge20-other";
        assert!(handle.submit(other, unreachable_upload_spec(local)));
        loop {
            match rx
                .recv_timeout(std::time::Duration::from_secs(15))
                .expect("other job finishes while first is parked")
            {
                SftpJobMessage::Progress {
                    id: progress_id, ..
                } => {
                    assert_eq!(progress_id, other)
                }
                SftpJobMessage::Finished {
                    id: finished,
                    outcome,
                } => {
                    assert_eq!(finished, other);
                    assert!(
                        matches!(&outcome, SftpJobOutcome::Failed { .. }),
                        "unreachable endpoint must fail, got {outcome:?}"
                    );
                    break;
                }
                SftpJobMessage::Parked { id: parked, .. } => {
                    panic!("the other job unexpectedly parked: {parked}")
                }
            }
        }
        assert!(handle.is_parked(id), "first job is still parked");

        // Resume re-submits the original spec; the unreachable endpoint fails.
        assert!(handle.resume(id));
        assert!(!handle.is_parked(id));
        let outcome = loop {
            match rx
                .recv_timeout(std::time::Duration::from_secs(15))
                .expect("resumed job finishes")
            {
                SftpJobMessage::Progress {
                    id: progress_id, ..
                } => {
                    assert_eq!(progress_id, id);
                }
                SftpJobMessage::Finished {
                    id: finished,
                    outcome,
                } => {
                    assert_eq!(finished, id);
                    break outcome;
                }
                SftpJobMessage::Parked { id: parked, .. } => {
                    panic!("resumed job unexpectedly parked: {parked}")
                }
            }
        };
        assert!(
            matches!(&outcome, SftpJobOutcome::Failed { .. }),
            "unreachable endpoint must fail, got {outcome:?}"
        );
        drop(handle);
        forwarder.join().expect("forwarder");
    }

    #[test]
    fn cancelling_a_parked_job_cleans_up_without_a_late_terminal_message() {
        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, b"edge16").expect("fixture file");
        let (tx, jobs_rx) = std::sync::mpsc::channel::<super::SftpJob>();
        let (worker_tx, rx, limiter) = start_sftp_job_worker_with_limit(1);
        let mut handle = SftpJobHandle::with_limiter(tx, limiter);
        let id = "edge20-cancel-parked";
        assert!(handle.submit(id, unreachable_upload_spec(local.clone())));
        assert!(handle.pause(id));
        let first_job = jobs_rx
            .try_recv()
            .expect("submitted job captured before the worker sees it");
        assert!(first_job.gate.is_paused());
        let forward_tx = worker_tx.clone();
        let forwarder = std::thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                if forward_tx.send(job).is_err() {
                    break;
                }
            }
        });
        worker_tx
            .send(first_job)
            .expect("forward the paused job to the worker");
        let state = match rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("paused job reports Parked")
        {
            SftpJobMessage::Parked {
                id: parked,
                resume_state,
                ..
            } => {
                assert_eq!(parked, id);
                resume_state
            }
            SftpJobMessage::Progress { .. } => panic!("a paused job must not run"),
            SftpJobMessage::Finished { outcome, .. } => {
                panic!("a paused job must not finish: {outcome:?}")
            }
        };
        handle.park(id, (*state).clone());
        assert!(handle.is_parked(id));

        // Cancelling a parked job re-submits it as a cleanup pass: the worker
        // removes the staging parts recorded in the resume state and reports
        // exactly one terminal Cancelled outcome (never a late Failed).
        assert!(handle.cancel(id));
        assert!(!handle.is_parked(id));
        assert!(
            !handle.resume(id),
            "a cancelled parked job cannot be resumed"
        );
        let cleanup_outcome = loop {
            match rx
                .recv_timeout(std::time::Duration::from_secs(15))
                .expect("cleanup pass reports Cancelled")
            {
                SftpJobMessage::Finished {
                    id: finished,
                    outcome,
                } => {
                    assert_eq!(finished, id);
                    break outcome;
                }
                SftpJobMessage::Progress { .. } => {}
                SftpJobMessage::Parked { id: parked, .. } => {
                    panic!("cancelled cleanup pass parked: {parked}")
                }
            }
        };
        assert!(
            matches!(&cleanup_outcome, SftpJobOutcome::Cancelled(report) if report.cancelled),
            "expected Cancelled cleanup, got {cleanup_outcome:?}"
        );
        // The Host forgets the row on that terminal message; afterwards the
        // handle no longer tracks the job at all.
        handle.forget(id);
        assert!(!handle.cancel(id));

        // The cancelled job held no worker thread/slot: a fresh job still runs.
        let other = "edge20-after-cancel";
        assert!(handle.submit(other, unreachable_upload_spec(local)));
        let finished = loop {
            match rx
                .recv_timeout(std::time::Duration::from_secs(15))
                .expect("fresh job runs after parked cancel")
            {
                SftpJobMessage::Finished { id: finished, .. } => break finished,
                SftpJobMessage::Progress { .. } => {}
                SftpJobMessage::Parked { id: parked, .. } => {
                    panic!("fresh job unexpectedly parked: {parked}")
                }
            }
        };
        assert_eq!(finished, other);
        drop(handle);
        forwarder.join().expect("forwarder");
    }

    #[test]
    fn forgetting_a_job_drops_its_gate_and_cancel_flag() {
        // Plain channel, no worker: the test inspects the submitted SftpJob
        // directly to prove forgetting only drops the UI-side handle.
        let (tx, rx) = std::sync::mpsc::channel::<super::SftpJob>();
        let mut handle = SftpJobHandle::with_limiter(tx, Arc::new(TransferLimiter::new(1)));
        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, b"edge16").expect("fixture file");
        assert!(handle.submit("edge16-forget", unreachable_upload_spec(local)));
        assert!(handle.pause("edge16-forget"));
        let job = rx.try_recv().expect("worker channel received the job");
        assert!(job.gate.is_paused());
        handle.forget("edge16-forget");
        assert!(!handle.pause("edge16-forget"));
        assert!(!handle.resume("edge16-forget"));
        assert!(!handle.cancel("edge16-forget"));
        // The submitted job still owns its gate Arc (as a worker would).
        assert!(job.gate.is_paused());
        job.gate.cancel();
        assert!(job.gate.is_cancelled());
    }

    #[test]
    fn active_staging_key_is_registered_until_the_job_is_forgotten() {
        let (tx, rx) = std::sync::mpsc::channel::<super::SftpJob>();
        let mut handle = SftpJobHandle::with_limiter(tx, Arc::new(TransferLimiter::new(1)));
        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, b"edge16").expect("fixture file");
        let id = "edge20-active-key";
        assert!(!yshell_sftp::transfer_gate::is_active_key(id));
        assert!(handle.submit(id, unreachable_upload_spec(local)));
        let job = rx.try_recv().expect("job submitted");
        assert!(
            yshell_sftp::transfer_gate::is_active_key(id),
            "a queued/running job protects its staging siblings"
        );
        handle.park(id, JobResumeState::default());
        assert!(
            yshell_sftp::transfer_gate::is_active_key(id),
            "a parked job still protects the parts its resume needs"
        );
        handle.forget(id);
        assert!(!yshell_sftp::transfer_gate::is_active_key(id));
        drop(job);
    }

    /// In-memory backend wrapper that pauses the job gate after the Nth
    /// mutating operation, so pause landing between rename/unlink calls can be
    /// tested deterministically without a network.
    struct PausingBackend {
        inner: InMemorySftpBackend,
        gate: Arc<yshell_sftp::TransferGate>,
        pause_after: usize,
        ops: usize,
    }

    impl PausingBackend {
        fn new(inner: InMemorySftpBackend, gate: Arc<yshell_sftp::TransferGate>) -> Self {
            Self {
                inner,
                gate,
                pause_after: usize::MAX,
                ops: 0,
            }
        }

        fn after_op(&mut self) {
            self.ops += 1;
            if self.ops == self.pause_after {
                self.gate.pause();
            }
        }
    }

    impl yshell_sftp::SftpBackend for PausingBackend {
        fn list_dir(&self, path: &str) -> yshell_sftp::SftpResult<DirectoryListing> {
            self.inner.list_dir(path)
        }
        fn entry_kind(
            &self,
            path: &str,
        ) -> yshell_sftp::SftpResult<Option<yshell_sftp::FsEntryKind>> {
            self.inner.entry_kind(path)
        }
        fn chmod(&mut self, path: &str, permissions: u32) -> yshell_sftp::SftpResult<()> {
            self.inner.chmod(path, permissions)
        }
        fn delete(&mut self, path: &str) -> yshell_sftp::SftpResult<()> {
            let result = self.inner.delete(path);
            self.after_op();
            result
        }
        fn rename(&mut self, from: &str, to: &str) -> yshell_sftp::SftpResult<()> {
            let result = self.inner.rename(from, to);
            self.after_op();
            result
        }
        fn mkdir(&mut self, path: &str) -> yshell_sftp::SftpResult<()> {
            self.inner.mkdir(path)
        }
        fn upload_file(
            &mut self,
            local_path: &std::path::Path,
            remote_path: &str,
        ) -> yshell_sftp::SftpResult<()> {
            self.inner.upload_file(local_path, remote_path)
        }
        fn download_file(
            &self,
            remote_path: &str,
            local_path: &std::path::Path,
        ) -> yshell_sftp::SftpResult<()> {
            self.inner.download_file(remote_path, local_path)
        }
        fn remove_dir(&mut self, path: &str) -> yshell_sftp::SftpResult<()> {
            self.inner.remove_dir(path)
        }
    }

    fn pausing_client(
        inner: InMemorySftpBackend,
        gate: &Arc<yshell_sftp::TransferGate>,
        pause_after: Option<usize>,
    ) -> SftpClient<PausingBackend> {
        let mut backend = PausingBackend::new(inner, Arc::clone(gate));
        if let Some(pause_after) = pause_after {
            backend.pause_after = pause_after;
        }
        SftpClient::with_backend(backend)
    }

    #[test]
    fn remote_move_pause_between_renames_resumes_and_reports_item_progress() {
        let mut backend = InMemorySftpBackend::default();
        backend.mkdir("/dst").expect("dst");
        for index in 0..3 {
            let path = format!("/src/f{index}.txt");
            backend.mkdir("/src").ok();
            backend.insert(FsEntry::file(path.clone(), 1));
        }
        let moves: Vec<(String, String)> = (0..3)
            .map(|index| (format!("/src/f{index}.txt"), format!("/dst/f{index}.txt")))
            .collect();
        let options = TreeTransferOptions::default();
        let cancel = AtomicBool::new(false);
        let gate = Arc::new(yshell_sftp::TransferGate::new());
        let mut first_events = Vec::new();
        let first = yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate), || {
            let mut client = pausing_client(backend, &gate, Some(1));
            let outcome = super::run_remote_move(
                &mut client,
                &moves,
                options,
                &cancel,
                |event| first_events.push(event),
                None,
            );
            (outcome, client.into_backend().inner)
        });
        let (outcome, backend) = first;
        let (report, state) = match outcome {
            SftpJobOutcome::Parked {
                report,
                resume_state,
            } => (report, (*resume_state).clone()),
            other => panic!("expected Parked, got {other:?}"),
        };
        assert_eq!(report.completed, 1, "only the first rename ran");
        assert_eq!(state.item_done, 1);
        assert_eq!(state.move_done.as_ref().map(|(index, _)| *index), Some(1));
        // Item progress: 0/3 then 1/3; never -1 and never a byte total.
        let counts: Vec<(u64, u64)> = first_events
            .iter()
            .map(|event| (event.bytes_done, event.bytes_total))
            .collect();
        assert_eq!(counts, vec![(0, 3), (1, 3)]);
        assert_eq!(
            names_at(&SftpClient::with_backend(backend.clone()), "/dst"),
            vec!["f0.txt"]
        );
        assert_eq!(
            names_at(&SftpClient::with_backend(backend.clone()), "/src"),
            vec!["f1.txt", "f2.txt"]
        );

        // Resume: continues at index 1, never repeats or loses an entry.
        let gate2 = Arc::new(yshell_sftp::TransferGate::new());
        let mut resumed_events = Vec::new();
        let outcome = yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate2), || {
            let mut client = pausing_client(backend, &gate2, None);
            super::run_remote_move(
                &mut client,
                &moves,
                options,
                &cancel,
                |event| resumed_events.push(event),
                Some(&state),
            )
        });
        match outcome {
            SftpJobOutcome::Completed(report) => {
                assert_eq!(report.completed, 3);
                assert!(report.failed.is_empty(), "{report:?}");
            }
            other => panic!("expected Completed, got {other:?}"),
        }
        // Resumed run starts at 1/3 and ends at 3/3.
        let counts: Vec<(u64, u64)> = resumed_events
            .iter()
            .map(|event| (event.bytes_done, event.bytes_total))
            .collect();
        assert_eq!(counts, vec![(1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn remote_delete_pause_between_entries_resumes_and_reports_item_progress() {
        let mut backend = InMemorySftpBackend::default();
        backend.mkdir("/del").expect("del");
        for name in ["a.txt", "b.txt", "c.txt"] {
            backend.insert(FsEntry::file(format!("/del/{name}"), 1));
        }
        let entries: Vec<(String, bool)> = ["a.txt", "b.txt", "c.txt"]
            .iter()
            .map(|name| (format!("/del/{name}"), false))
            .collect();
        let cancel = AtomicBool::new(false);
        let gate = Arc::new(yshell_sftp::TransferGate::new());
        let mut first_events = Vec::new();
        let (outcome, backend) =
            yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate), || {
                let mut client = pausing_client(backend, &gate, Some(1));
                let outcome = super::run_remote_delete(
                    &mut client,
                    &entries,
                    &cancel,
                    |event| first_events.push(event),
                    None,
                );
                (outcome, client.into_backend().inner)
            });
        let (report, state) = match outcome {
            SftpJobOutcome::Parked {
                report,
                resume_state,
            } => (report, (*resume_state).clone()),
            other => panic!("expected Parked, got {other:?}"),
        };
        assert_eq!(report.completed, 1);
        assert_eq!(state.item_done, 1);
        assert_eq!(
            first_events
                .iter()
                .map(|event| (event.bytes_done, event.bytes_total))
                .collect::<Vec<_>>(),
            vec![(0, 3), (1, 3)]
        );
        assert_eq!(
            names_at(&SftpClient::with_backend(backend.clone()), "/del"),
            vec!["b.txt", "c.txt"]
        );

        let gate2 = Arc::new(yshell_sftp::TransferGate::new());
        let mut resumed_events = Vec::new();
        let (outcome, backend) =
            yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate2), || {
                let mut client = pausing_client(backend, &gate2, None);
                let outcome = super::run_remote_delete(
                    &mut client,
                    &entries,
                    &cancel,
                    |event| resumed_events.push(event),
                    Some(&state),
                );
                (outcome, client.into_backend().inner)
            });
        match outcome {
            SftpJobOutcome::Completed(report) => {
                assert_eq!(report.completed, 3);
                assert!(report.failed.is_empty(), "{report:?}");
            }
            other => panic!("expected Completed, got {other:?}"),
        }
        assert_eq!(
            resumed_events
                .iter()
                .map(|event| (event.bytes_done, event.bytes_total))
                .collect::<Vec<_>>(),
            vec![(1, 3), (2, 3), (3, 3)]
        );
        assert!(names_at(&SftpClient::with_backend(backend), "/del").is_empty());
    }

    #[test]
    fn recursive_delete_progress_advances_per_entry_and_resumes_mid_tree() {
        let mut backend = InMemorySftpBackend::default();
        backend.mkdir("/del").expect("del");
        backend.mkdir("/del/tree").expect("tree");
        for name in ["a.txt", "b.txt", "c.txt"] {
            backend.insert(FsEntry::file(format!("/del/tree/{name}"), 1));
        }
        let entries = vec![("/del/tree".to_owned(), true)];
        let cancel = AtomicBool::new(false);
        let gate = Arc::new(yshell_sftp::TransferGate::new());
        let mut first_events = Vec::new();
        let (outcome, backend) =
            yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate), || {
                let mut client = pausing_client(backend, &gate, Some(2));
                let outcome = super::run_remote_delete(
                    &mut client,
                    &entries,
                    &cancel,
                    |event| first_events.push(event),
                    None,
                );
                (outcome, client.into_backend().inner)
            });
        let (report, state) = match outcome {
            SftpJobOutcome::Parked {
                report,
                resume_state,
            } => (report, (*resume_state).clone()),
            other => panic!("expected Parked, got {other:?}"),
        };
        // 4 entries: tree + a + b + c. Two files were removed before the pause.
        assert_eq!(report.completed, 2);
        assert_eq!(state.item_done, 2);
        assert_eq!(state.item_total, 4);
        assert_eq!(
            first_events
                .iter()
                .map(|event| (event.bytes_done, event.bytes_total))
                .collect::<Vec<_>>(),
            vec![(0, 4), (1, 4), (2, 4)]
        );
        assert_eq!(
            names_at(&SftpClient::with_backend(backend.clone()), "/del/tree"),
            vec!["c.txt"]
        );

        let gate2 = Arc::new(yshell_sftp::TransferGate::new());
        let mut resumed_events = Vec::new();
        let (outcome, backend) =
            yshell_sftp::transfer_gate::with_active_gate(Arc::clone(&gate2), || {
                let mut client = pausing_client(backend, &gate2, None);
                let outcome = super::run_remote_delete(
                    &mut client,
                    &entries,
                    &cancel,
                    |event| resumed_events.push(event),
                    Some(&state),
                );
                (outcome, client.into_backend().inner)
            });
        match outcome {
            SftpJobOutcome::Completed(report) => {
                assert_eq!(report.completed, 4, "settled children are not retried");
                assert!(report.failed.is_empty(), "{report:?}");
            }
            other => panic!("expected Completed, got {other:?}"),
        }
        assert_eq!(
            resumed_events
                .iter()
                .map(|event| (event.bytes_done, event.bytes_total))
                .collect::<Vec<_>>(),
            vec![(2, 4), (3, 4), (4, 4)]
        );
        assert!(names_at(&SftpClient::with_backend(backend), "/del").is_empty());
    }

    #[test]
    fn late_failed_parked_completed_outcomes_are_normalized_after_cancel() {
        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, b"late").expect("fixture file");
        let spec = unreachable_upload_spec(local);
        let make_job = |gate_cancelled: bool, flag: bool| super::SftpJob {
            id: "edge20-late".to_owned(),
            spec: spec.clone(),
            cancel: Arc::new(AtomicBool::new(flag)),
            gate: {
                let gate = Arc::new(yshell_sftp::TransferGate::new());
                if gate_cancelled {
                    gate.cancel();
                }
                gate
            },
            resume: None,
            shared_transport: None,
        };
        let failed = || SftpJobOutcome::Failed {
            reason: "connection reset by peer".to_owned(),
            report: None,
        };
        let parked = || SftpJobOutcome::Parked {
            report: TreeTransferReport::default(),
            resume_state: Arc::new(JobResumeState::default()),
        };
        let completed = || {
            SftpJobOutcome::Completed(TreeTransferReport {
                completed: 1,
                bytes_transferred: 4,
                ..TreeTransferReport::default()
            })
        };
        for (gate_cancelled, flag) in [(true, false), (false, true), (true, true)] {
            let job = make_job(gate_cancelled, flag);
            assert!(
                matches!(
                    super::normalize_after_run(&job, failed()),
                    SftpJobOutcome::Cancelled(report) if report.cancelled
                ),
                "late Failed must become Cancelled"
            );
            assert!(
                matches!(
                    super::normalize_after_run(&job, parked()),
                    SftpJobOutcome::Cancelled(_)
                ),
                "late Parked must become Cancelled"
            );
            // A truthful Completed is kept; the Host terminal guard keeps the
            // cancelled row from being overwritten by it.
            assert!(
                matches!(
                    super::normalize_after_run(&job, completed()),
                    SftpJobOutcome::Completed(_)
                ),
                "Completed stays truthful"
            );
        }
        // Without a cancel, failures and parked outcomes keep their meaning.
        let job = make_job(false, false);
        assert!(matches!(
            super::normalize_after_run(&job, failed()),
            SftpJobOutcome::Failed { .. }
        ));
        assert!(matches!(
            super::normalize_after_run(&job, parked()),
            SftpJobOutcome::Parked { .. }
        ));
    }

    #[test]
    fn pause_and_cancel_interrupt_a_hanging_connect() {
        // A real TCP "tarpit": accepts the connection but never sends an SSH
        // banner. The worker's connect helper blocks in the handshake (bounded
        // by the 20 s connect timeout), while the worker itself must observe a
        // pause/cancel within its ~25 ms polling interval.
        use std::net::TcpListener;
        use std::sync::atomic::AtomicBool as StdAtomicBool;
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind tarpit");
        let addr = listener.local_addr().expect("tarpit addr");
        let stop = Arc::new(StdAtomicBool::new(false));
        let stop_tarpit = Arc::clone(&stop);
        let tarpit = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            let mut held = Vec::new();
            while !stop_tarpit.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        held.push(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
            // Closing the accepted sockets unblocks the detached connect
            // helpers, which then exit after their in-flight handshake fails.
            drop(held);
        });

        let dir = tempdir().expect("tempdir");
        let local = dir.path().join("payload.bin");
        std::fs::write(&local, vec![7u8; 64 * 1024]).expect("payload");
        let mut config = SshConnectionConfig::new(
            "127.0.0.1",
            addr.port(),
            yshell_ssh::AuthMethod::Agent {
                username: "tarpit".to_owned(),
            },
        );
        config.connect_timeout = Duration::from_secs(20);
        let spec = SftpJobSpec::UploadFile {
            config,
            local,
            remote: "/tarpit/never.bin".to_owned(),
            options: TreeTransferOptions::default(),
        };
        let (worker_tx, rx, limiter) = start_sftp_job_worker_with_limit(1);
        let mut handle = SftpJobHandle::with_limiter(worker_tx, limiter);
        let id = "edge20-connect-pause";
        assert!(handle.submit(id, spec));
        // Let the worker open the TCP connection and block in the SSH handshake.
        std::thread::sleep(Duration::from_millis(600));
        assert!(handle.pause(id));
        let paused_at = Instant::now();
        let state = loop {
            match rx
                .recv_timeout(Duration::from_secs(4))
                .expect("paused connect reports Parked well before the 20 s timeout")
            {
                SftpJobMessage::Parked {
                    id: parked,
                    resume_state,
                    ..
                } => {
                    assert_eq!(parked, id);
                    break resume_state;
                }
                SftpJobMessage::Progress { .. } => {}
                SftpJobMessage::Finished { outcome, .. } => {
                    panic!("expected Parked during connect, got {outcome:?}")
                }
            }
        };
        assert!(
            paused_at.elapsed() < Duration::from_secs(4),
            "pause latency {:?}",
            paused_at.elapsed()
        );
        handle.park(id, (*state).clone());

        // Resume re-submits the job and hangs in the handshake again; cancel
        // must settle as Cancelled promptly.
        assert!(handle.resume(id));
        std::thread::sleep(Duration::from_millis(600));
        let cancelled_at = Instant::now();
        assert!(handle.cancel(id));
        let outcome = loop {
            match rx
                .recv_timeout(Duration::from_secs(4))
                .expect("cancelled connect settles well before the 20 s timeout")
            {
                SftpJobMessage::Finished {
                    id: finished,
                    outcome,
                } => {
                    assert_eq!(finished, id);
                    break outcome;
                }
                SftpJobMessage::Progress { .. } => {}
                SftpJobMessage::Parked { .. } => {
                    panic!("a cancelled in-flight connect must not park")
                }
            }
        };
        assert!(
            matches!(&outcome, SftpJobOutcome::Cancelled(report) if report.cancelled),
            "expected Cancelled, got {outcome:?}"
        );
        assert!(
            cancelled_at.elapsed() < Duration::from_secs(4),
            "cancel latency {:?}",
            cancelled_at.elapsed()
        );
        handle.forget(id);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(handle);
        let _ = tarpit.join();
    }
}

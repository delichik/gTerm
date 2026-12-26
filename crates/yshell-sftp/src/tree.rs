//! Recursive tree transfers and batch-operation helpers.
//!
//! The engine in this module is generic over [`SftpBackend`], so
//! [`InMemorySftpBackend`](crate::InMemorySftpBackend) and
//! [`RealSftpBackend`](crate::RealSftpBackend) share exactly the same
//! traversal, overwrite-policy and reporting behaviour.
//!
//! Semantics worth calling out:
//!
//! - Transfers never stop on a single item failure; every item is attempted
//!   and recorded in the returned [`TreeTransferReport`].
//! - `bytes_total` in [`TransferProgress`] is the pre-scan estimate over every
//!   planned file, so it does not shrink when an item is later skipped by the
//!   overwrite policy. `bytes_transferred` in the report is exact.
//! - Directories are merged, never treated as conflicts: an existing
//!   destination directory is reused even under [`OverwritePolicy::Ask`] and
//!   [`OverwritePolicy::Skip`].
//! - [`OverwritePolicy::Overwrite`] on an **existing** tree root replaces the
//!   whole destination tree atomically: the new tree is staged in a sibling
//!   (`<dest>.yshell-stage-<jobkey>`), then the old root is renamed to
//!   `<dest>.yshell-bak-<jobkey>`, the staged root is renamed into place, and
//!   only then is the backup removed. A pause/cancel before the swap leaves the
//!   old tree untouched; a failure inside the tree keeps the old tree; the swap
//!   itself runs under a commit guard (rollback if the second rename fails).
//! - Under [`OverwritePolicy::Ask`] conflicting paths are skipped and listed in
//!   [`TreeTransferReport::conflicts`] so the caller can prompt the user and
//!   re-run with an explicit policy.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    client::SftpBackend,
    error::{SftpError, SftpErrorKind, SftpResult},
    fs_entry::{FsEntry, FsEntryKind},
    transfer_gate::{self, GateStatus},
    transfer_task::TransferDirection,
};

/// Safety valve for pathological trees.
const MAX_TREE_DEPTH: usize = 128;
/// Remote symlinked directories are followed at most this many levels per branch.
const MAX_SYMLINK_DEPTH: usize = 8;
/// Number of `name (n)` candidates tried before giving up on a rename.
const RENAME_ATTEMPTS: u32 = 10_000;

const SYMLINK_SKIPPED: &str = "symlink skipped (follow_symlinks = false)";

/// What to do when a tree-transfer destination already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverwritePolicy {
    /// Do not touch existing destinations. Conflicting paths are counted as
    /// skipped and recorded in [`TreeTransferReport::conflicts`] so the caller
    /// can prompt the user and re-run with an explicit policy.
    #[default]
    Ask,
    /// Replace existing files and merge into existing directories.
    Overwrite,
    /// Keep both sides by transferring to a numbered sibling name
    /// (`report.txt` becomes `report (1).txt`).
    Rename,
    /// Leave existing destinations untouched, without recording conflicts.
    Skip,
}

/// Options for [`SftpBackend::upload_tree`] / [`SftpBackend::download_tree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeTransferOptions {
    /// How to treat destinations that already exist.
    pub overwrite: OverwritePolicy,
    /// Follow symlinks instead of skipping them.
    ///
    /// Local symlinks are resolved through the filesystem; remote symlinks are
    /// probed with a directory listing (falling back to a plain file
    /// download). Symlink cycles are detected where possible and reported as
    /// skipped items.
    pub follow_symlinks: bool,
}

impl Default for TreeTransferOptions {
    fn default() -> Self {
        Self {
            overwrite: OverwritePolicy::Ask,
            follow_symlinks: false,
        }
    }
}

/// Item kinds reported through [`TransferProgress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferItemKind {
    /// A regular file that is being transferred.
    File,
    /// A directory that was created (or confirmed) at the destination.
    Dir,
    /// A symlink item. Symlinks are resolved (see
    /// [`TreeTransferOptions::follow_symlinks`]) or skipped, so this kind is
    /// currently never emitted; it exists for forward compatibility with
    /// callers that render per-kind counters.
    Symlink,
}

/// One progress event emitted while a tree transfer runs.
///
/// `path` is always the *remote* path of the item (the destination for
/// uploads, the source for downloads) and `bytes_done`/`bytes_total` are
/// cumulative over the whole transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub path: String,
    pub kind: TransferItemKind,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub direction: TransferDirection,
}

/// Summary of a finished (or cancelled) tree transfer.
///
/// For a transfer that was not cancelled the following invariant holds:
/// `completed + skipped + failed.len() == total number of scanned items`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeTransferReport {
    /// Items that were created or transferred successfully. Directories count
    /// once each (created or merged).
    pub completed: u64,
    /// Items that were intentionally not transferred (symlinks with
    /// `follow_symlinks = false`, unsupported file types, overwrite-policy
    /// skips, and descendants of skipped directories).
    pub skipped: u64,
    /// Item-level skips as `(remote path, reason)`. Descendants of a skipped
    /// directory are only counted in [`TreeTransferReport::skipped`].
    pub skipped_items: Vec<(String, String)>,
    /// Per-item failures as `(remote path, reason)`; a failure never stops the
    /// rest of the transfer.
    pub failed: Vec<(String, String)>,
    /// Remote paths skipped because of [`OverwritePolicy::Ask`].
    pub conflicts: Vec<String>,
    /// True when the transfer stopped early because the cancel flag was set.
    pub cancelled: bool,
    /// Exact number of bytes transferred. Unlike progress `bytes_total` this
    /// excludes skipped and failed items.
    pub bytes_transferred: u64,
    /// Actual destination when it differs from the requested one (for example
    /// a single-file `OverwritePolicy::Rename` write to `name (1).ext`). `None`
    /// for tree/batch jobs and when the destination was unchanged.
    pub actual_destination: Option<String>,
}

impl TreeTransferReport {
    /// True when nothing failed and the transfer was not cancelled.
    pub fn is_success(&self) -> bool {
        !self.cancelled && self.failed.is_empty()
    }
}

/// Resume state carried across a cooperative pause of a tree transfer.
///
/// While a tree job is parked its worker thread is released; the job is
/// re-submitted on resume with this state. `accounted` maps every item path
/// that was already counted (completed, skipped by policy, Ask conflict, or a
/// scan-level skip) to the actual directory path descendants continue under
/// (`""` marks a whole skipped subtree). Items already accounted are skipped
/// silently on the resumed run, so merged counts never double-count and a
/// completed file is never mistaken for an `Ask`/`Rename` conflict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeResumeState {
    pub accounted: BTreeMap<String, String>,
    pub completed: u64,
    pub skipped: u64,
    pub skipped_items: Vec<(String, String)>,
    /// Item failures already recorded on earlier paused runs. Their paths are
    /// marked accounted (`""`) so a resumed run neither retries nor
    /// double-counts them.
    pub failed: Vec<(String, String)>,
    pub conflicts: Vec<String>,
    pub bytes_transferred: u64,
    /// Staging part files kept by an interrupted file copy at the pause point.
    /// A cancel while parked removes exactly these (local or remote, best
    /// effort) instead of losing track of orphaned partial files.
    pub part_paths: Vec<String>,
    /// Set when this run writes into a sibling staging tree for an atomic
    /// overwrite of an existing root (`OverwritePolicy::Overwrite`). A resumed
    /// run keeps writing into the same staging root; the swap happens only
    /// after a complete, failure-free run.
    pub staged_root: Option<String>,
}

/// Result of one tree run: the (merged) report, whether the run stopped at a
/// pause request, and the resume state for a later run.
#[derive(Debug, Clone, Default)]
pub struct TreeRun {
    pub report: TreeTransferReport,
    pub parked: bool,
    pub resume: TreeResumeState,
}

/// Result of one item of a batch operation such as
/// [`SftpBackend::delete_many`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchOpResult {
    pub path: String,
    pub result: SftpResult<()>,
}

impl BatchOpResult {
    /// A successful per-item result.
    pub fn ok(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            result: Ok(()),
        }
    }

    /// A failed per-item result.
    pub fn error(path: impl Into<String>, error: SftpError) -> Self {
        Self {
            path: path.into(),
            result: Err(error),
        }
    }

    /// True when this item succeeded.
    pub fn is_ok(&self) -> bool {
        self.result.is_ok()
    }

    /// The error of this item, if it failed.
    pub fn error_message(&self) -> Option<String> {
        self.result.as_ref().err().map(ToString::to_string)
    }
}

/// Apply [`SftpBackend::delete`] to every path, collecting per-item results
/// without stopping on failures.
pub(crate) fn delete_many<B: SftpBackend + ?Sized>(
    backend: &mut B,
    paths: &[String],
) -> Vec<BatchOpResult> {
    paths
        .iter()
        .map(|path| match backend.delete(path) {
            Ok(()) => BatchOpResult::ok(path.clone()),
            Err(error) => BatchOpResult::error(path.clone(), error),
        })
        .collect()
}

/// Apply [`SftpBackend::chmod`] to every path, collecting per-item results
/// without stopping on failures.
pub(crate) fn chmod_many<B: SftpBackend + ?Sized>(
    backend: &mut B,
    paths: &[String],
    permissions: u32,
) -> Vec<BatchOpResult> {
    paths
        .iter()
        .map(|path| match backend.chmod(path, permissions) {
            Ok(()) => BatchOpResult::ok(path.clone()),
            Err(error) => BatchOpResult::error(path.clone(), error),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Upload a local directory tree below `remote_root`.
pub(crate) fn upload_tree<B: SftpBackend + ?Sized>(
    backend: &mut B,
    local_root: &Path,
    remote_root: &str,
    options: TreeTransferOptions,
    progress: &mut dyn FnMut(TransferProgress),
    cancel: &AtomicBool,
) -> SftpResult<TreeTransferReport> {
    upload_tree_run(
        backend,
        local_root,
        remote_root,
        options,
        progress,
        cancel,
        None,
    )
    .map(|run| run.report)
}

/// Upload run with optional resume state from an earlier parked attempt.
pub(crate) fn upload_tree_run<B: SftpBackend + ?Sized>(
    backend: &mut B,
    local_root: &Path,
    remote_root: &str,
    options: TreeTransferOptions,
    progress: &mut dyn FnMut(TransferProgress),
    cancel: &AtomicBool,
    resume: Option<&TreeResumeState>,
) -> SftpResult<TreeRun> {
    let metadata = fs::metadata(local_root).map_err(|error| {
        SftpError::new(
            io_error_kind(&error),
            format!(
                "failed to read local upload root `{}`: {error}",
                local_root.display()
            ),
        )
    })?;
    if !metadata.is_dir() {
        return Err(SftpError::new(
            SftpErrorKind::InvalidPath,
            format!(
                "local upload root `{}` is not a directory",
                local_root.display()
            ),
        ));
    }
    let remote_root = normalize_remote_root(remote_root)?;

    let mut scan = UploadScan::default();
    if let Ok(canonical) = fs::canonicalize(local_root) {
        scan.visited_dirs.insert(canonical);
    }
    let scanned = scan_local_dir(local_root, 0, &options, &mut scan, cancel);
    if let Some(status) = scan.stopped {
        return Ok(stopped_scan_run(
            options,
            cancel,
            progress,
            TransferDirection::Upload,
            scan.bytes_total,
            resume,
            status,
        ));
    }
    let children = match scanned {
        ScanDir::Ready(nodes) => nodes,
        ScanDir::Skipped(reason) | ScanDir::Failed(reason) => {
            return Err(SftpError::new(SftpErrorKind::InvalidPath, reason));
        }
    };

    let mut ctx = ProcessCtx::new(
        options,
        cancel,
        progress,
        TransferDirection::Upload,
        scan.bytes_total,
        resume,
    );
    if ctx.stop_requested() {
        return Ok(ctx.finish());
    }

    // A resumed staged replacement continues writing into the same staging
    // root recorded on the prior run.
    if let Some(stage_root) = ctx.staged_root.clone() {
        ctx.logical_root = Some(remote_root.clone());
        if ctx.accounted_actual(&stage_root).is_none() {
            // The prior run parked before the staging root was created/accounted
            // (for example during the directory-chain mkdir): create it now.
            match resolve_upload_root(backend, &stage_root, options, &mut ctx) {
                Ok(Some(actual)) => process_upload_nodes(backend, &actual, &children, &mut ctx),
                Ok(None) => {}
                Err(error) => {
                    if !ctx.note_stop_error(&error) {
                        return Err(error);
                    }
                }
            }
        } else {
            // The stage root itself is already accounted; continue its children.
            process_upload_nodes(backend, &stage_root, &children, &mut ctx);
        }
        return finish_upload_run(backend, &remote_root, ctx);
    }

    // Overwrite of an existing root: stage the complete new tree in a sibling
    // and swap only after a complete, failure-free run. Other policies keep the
    // per-item merge behaviour.
    let root_kind = match remote_kind(backend, &remote_root) {
        Ok(kind) => kind,
        Err(error) => {
            if ctx.note_stop_error(&error) {
                return Ok(ctx.finish());
            }
            return Err(error);
        }
    };
    if options.overwrite == OverwritePolicy::Overwrite && root_kind.is_some() {
        let stage_root = upload_stage_root(&remote_root);
        // A stale stage from a crashed earlier attempt with the same key is
        // discarded; the old destination is untouched.
        if remote_kind(backend, &stage_root).ok().flatten().is_some() {
            let _ = remove_remote_tree(backend, &stage_root, true);
        }
        ctx.staged_root = Some(stage_root.clone());
        ctx.logical_root = Some(remote_root.clone());
        match resolve_upload_root(backend, &stage_root, options, &mut ctx) {
            Ok(Some(actual)) => process_upload_nodes(backend, &actual, &children, &mut ctx),
            Ok(None) => {}
            Err(error) => {
                if !ctx.note_stop_error(&error) {
                    return Err(error);
                }
            }
        }
        return finish_upload_run(backend, &remote_root, ctx);
    }

    match ctx.accounted_actual(&remote_root).map(str::to_owned) {
        // The root was already counted on an earlier paused run: continue
        // below its actual directory without counting it again.
        Some(actual) if !actual.is_empty() => {
            process_upload_nodes(backend, &actual, &children, &mut ctx);
        }
        // The whole root was skipped by policy earlier; nothing left to do.
        Some(_) => {}
        None => {
            let root = resolve_upload_root(backend, &remote_root, options, &mut ctx)?;
            match root {
                Some(root) => process_upload_nodes(backend, &root, &children, &mut ctx),
                None => {
                    ctx.skipped += 1 + upload_node_count(&children);
                    ctx.account_upload_subtree(&remote_root, &children);
                }
            }
        }
    }
    Ok(ctx.finish())
}

/// Download a remote directory tree below `local_root`.
pub(crate) fn download_tree<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_root: &str,
    local_root: &Path,
    options: TreeTransferOptions,
    progress: &mut dyn FnMut(TransferProgress),
    cancel: &AtomicBool,
) -> SftpResult<TreeTransferReport> {
    download_tree_run(
        backend,
        remote_root,
        local_root,
        options,
        progress,
        cancel,
        None,
    )
    .map(|run| run.report)
}

/// Download run with optional resume state from an earlier parked attempt.
pub(crate) fn download_tree_run<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_root: &str,
    local_root: &Path,
    options: TreeTransferOptions,
    progress: &mut dyn FnMut(TransferProgress),
    cancel: &AtomicBool,
    resume: Option<&TreeResumeState>,
) -> SftpResult<TreeRun> {
    let remote_root = normalize_remote_root(remote_root)?;

    let mut scan = DownloadScan::default();
    let scanned = scan_remote_dir(backend, &remote_root, 0, 0, &options, &mut scan, cancel);
    if let Some(status) = scan.stopped {
        return Ok(stopped_scan_run(
            options,
            cancel,
            progress,
            TransferDirection::Download,
            scan.bytes_total,
            resume,
            status,
        ));
    }
    let children = match scanned {
        ScanDir::Ready(nodes) => nodes,
        ScanDir::Skipped(reason) | ScanDir::Failed(reason) => {
            return Err(SftpError::new(SftpErrorKind::Backend, reason));
        }
    };

    let mut ctx = ProcessCtx::new(
        options,
        cancel,
        progress,
        TransferDirection::Download,
        scan.bytes_total,
        resume,
    );
    if ctx.stop_requested() {
        return Ok(ctx.finish());
    }

    // A resumed staged replacement continues writing into the same staging
    // root recorded on the prior run.
    if let Some(stage_root) = ctx.staged_root.clone() {
        ctx.logical_root = Some(remote_root.clone());
        process_download_nodes(
            backend,
            &remote_root,
            Path::new(&stage_root),
            &children,
            &mut ctx,
        );
        return finish_download_run(&remote_root, local_root, ctx);
    }

    // Overwrite of an existing local root: download into a sibling staging
    // directory and swap only after a complete, failure-free run.
    if options.overwrite == OverwritePolicy::Overwrite && fs::symlink_metadata(local_root).is_ok() {
        let stage_root = download_stage_root(local_root);
        if fs::symlink_metadata(&stage_root).is_ok() {
            let _ = remove_local_path(&stage_root);
        }
        ctx.staged_root = Some(stage_root.to_string_lossy().into_owned());
        ctx.logical_root = Some(remote_root.clone());
        match ensure_local_dir(&stage_root, options.overwrite, &remote_root, true, &mut ctx) {
            Ok(Some(actual)) => {
                process_download_nodes(backend, &remote_root, &actual, &children, &mut ctx)
            }
            Ok(None) => {}
            Err(error) => {
                if !ctx.note_stop_error(&error) {
                    return Err(error);
                }
            }
        }
        return finish_download_run(&remote_root, local_root, ctx);
    }

    match ctx.accounted_actual(&remote_root).map(str::to_owned) {
        Some(actual) if !actual.is_empty() => {
            process_download_nodes(
                backend,
                &remote_root,
                Path::new(&actual),
                &children,
                &mut ctx,
            );
        }
        Some(_) => {}
        None => {
            let root =
                ensure_local_dir(local_root, options.overwrite, &remote_root, true, &mut ctx)?;
            match root {
                Some(root) => {
                    process_download_nodes(backend, &remote_root, &root, &children, &mut ctx)
                }
                None => {
                    ctx.skipped += 1 + download_node_count(&children);
                    ctx.account_download_subtree(&remote_root, &children);
                }
            }
        }
    }
    Ok(ctx.finish())
}

// ---------------------------------------------------------------------------
// Stop signals, staged roots and atomic tree replacement
// ---------------------------------------------------------------------------

/// The pause/cancel meaning of a backend error, if it is a control signal.
fn stop_status(error: &SftpError) -> Option<GateStatus> {
    match error.kind {
        SftpErrorKind::TransferPaused => Some(GateStatus::Paused),
        SftpErrorKind::TransferCancelled => Some(GateStatus::Cancelled),
        _ => None,
    }
}

fn stop_error(status: GateStatus, operation: &str) -> Option<SftpError> {
    match status {
        GateStatus::Run => None,
        GateStatus::Paused => Some(SftpError::new(
            SftpErrorKind::TransferPaused,
            format!("{operation} was paused at a safe point"),
        )),
        GateStatus::Cancelled => Some(SftpError::new(
            SftpErrorKind::TransferCancelled,
            format!("{operation} was cancelled at a safe point"),
        )),
    }
}

/// Gate + legacy cancel-flag snapshot for scan/commit loops: cancel wins.
fn stop_requested_snapshot(cancel: &AtomicBool) -> Option<GateStatus> {
    match transfer_gate::poll() {
        GateStatus::Run if cancel.load(Ordering::Relaxed) => Some(GateStatus::Cancelled),
        GateStatus::Run => None,
        other => Some(other),
    }
}

/// A scan stopped at a pause/cancel request: nothing was written, so the run
/// reports zero new items and keeps the prior resume state (if any).
fn stopped_scan_run(
    options: TreeTransferOptions,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(TransferProgress),
    direction: TransferDirection,
    bytes_total: u64,
    resume: Option<&TreeResumeState>,
    status: GateStatus,
) -> TreeRun {
    let mut ctx = ProcessCtx::new(options, cancel, progress, direction, bytes_total, resume);
    match status {
        GateStatus::Paused => ctx.parked = true,
        GateStatus::Cancelled => ctx.cancelled = true,
        GateStatus::Run => {}
    }
    ctx.finish()
}

/// Deterministic staging key for a worker job, or a unique key for library use
/// without a transfer gate.
fn staging_key() -> String {
    match transfer_gate::transfer_key() {
        Some(key) => transfer_gate::sanitize_key(&key),
        None => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            format!("p{}-{nanos}", std::process::id())
        }
    }
}

fn upload_stage_root(remote_root: &str) -> String {
    transfer_gate::staged_sibling(remote_root, "stage", &staging_key())
}

fn download_stage_root(local_root: &Path) -> PathBuf {
    let mut name = local_root.as_os_str().to_os_string();
    name.push(format!(".yshell-stage-{}", staging_key()));
    PathBuf::from(name)
}

fn stage_key_from_root(stage_root: &str) -> Option<String> {
    let name = Path::new(stage_root).file_name()?.to_str()?;
    let (tag, key) = transfer_gate::parse_staged_name(name)?;
    (tag == "stage").then(|| key.to_owned())
}

/// Recursively removes a staging/backup tree (never a destination). Used for
/// cleanup of a cancelled staging tree and for post-commit backup removal.
fn remove_remote_tree<B: SftpBackend + ?Sized>(backend: &mut B, path: &str, is_dir: bool) -> bool {
    let mut all_ok = true;
    if is_dir {
        match backend.list_dir(path) {
            Ok(listing) => {
                for entry in listing.entries {
                    let child_is_dir = entry.kind == FsEntryKind::Directory;
                    all_ok &= remove_remote_tree(backend, &entry.path, child_is_dir);
                }
            }
            Err(_) => return false,
        }
    }
    all_ok && backend.delete(path).is_ok()
}

fn remove_local_path(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).is_ok(),
        Ok(_) => fs::remove_file(path).is_ok(),
        Err(_) => true,
    }
}

/// Swaps the staged remote tree into place. Runs under a commit guard so a
/// pause/cancel that arrives during the two renames cannot leave the
/// destination missing or half-swapped. A pause/cancel that arrived before the
/// commit wins (the stage is kept for resume / cleanup). If the second rename
/// fails the old tree is renamed back from the backup.
fn commit_staged_remote_tree<B: SftpBackend + ?Sized>(
    backend: &mut B,
    root: &str,
    stage_root: &str,
    key: &str,
    cancel: &AtomicBool,
) -> SftpResult<()> {
    if let Some(error) = stop_requested_snapshot(cancel)
        .and_then(|status| stop_error(status, "directory replacement"))
    {
        return Err(error);
    }
    let _commit = transfer_gate::begin_commit();
    let backup = transfer_gate::staged_sibling(root, "bak", key);
    if remote_kind(backend, &backup).ok().flatten().is_some() {
        let _ = remove_remote_tree(backend, &backup, true);
    }
    let moved_old = match remote_kind(backend, root).ok().flatten() {
        Some(_) => {
            backend.rename(root, &backup).map_err(|error| {
                SftpError::new(
                    error.kind,
                    format!("failed to move existing destination `{root}` to backup: {error}"),
                )
            })?;
            true
        }
        None => false,
    };
    if let Err(error) = backend.rename(stage_root, root) {
        if moved_old {
            let _ = backend.rename(&backup, root);
        }
        return Err(SftpError::new(
            error.kind,
            format!("failed to move staged tree into `{root}`: {error}"),
        ));
    }
    // Committed: the new tree is in place. Remove the old tree best effort; a
    // leftover `.yshell-bak-*` is a crash orphan for a later sweep.
    let _ = remove_remote_tree(backend, &backup, true);
    Ok(())
}

/// Local mirror of [`commit_staged_remote_tree`].
fn commit_staged_local_tree(
    root: &Path,
    stage_root: &Path,
    key: &str,
    cancel: &AtomicBool,
) -> SftpResult<()> {
    if let Some(error) = stop_requested_snapshot(cancel)
        .and_then(|status| stop_error(status, "directory replacement"))
    {
        return Err(error);
    }
    let _commit = transfer_gate::begin_commit();
    let backup = local_staged_sibling(root, "bak", key);
    let _ = remove_local_path(&backup);
    let moved_old = if fs::symlink_metadata(root).is_ok() {
        fs::rename(root, &backup).map_err(|error| {
            SftpError::new(
                SftpErrorKind::LocalIo,
                format!(
                    "failed to move existing local destination `{}` to backup: {error}",
                    root.display()
                ),
            )
        })?;
        true
    } else {
        false
    };
    if let Err(error) = fs::rename(stage_root, root) {
        if moved_old {
            let _ = fs::rename(&backup, root);
        }
        return Err(SftpError::new(
            SftpErrorKind::LocalIo,
            format!(
                "failed to move staged tree into `{}`: {error}",
                root.display()
            ),
        ));
    }
    let _ = remove_local_path(&backup);
    Ok(())
}

fn local_staged_sibling(path: &Path, tag: &str, key: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".yshell-{tag}-{key}"));
    PathBuf::from(name)
}

impl ProcessCtx<'_> {
    /// Drops counts of items that were written into a staging tree that is now
    /// discarded: nothing was committed to the real destination, so the report
    /// must not claim completed items. Failures are kept.
    fn reset_uncommitted(&mut self) {
        self.completed = 0;
        self.skipped = 0;
        self.skipped_items.clear();
        self.conflicts.clear();
        self.bytes_done = 0;
        self.bytes_transferred = 0;
        self.accounted.clear();
        self.prior = TreeResumeState::default();
    }
}

/// Post-processing for an upload run that may have written into a staging tree:
/// cancel/pause unwinds, a failed staged tree is discarded (old destination
/// kept), and a complete staged tree is swapped in atomically.
fn finish_upload_run<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_root: &str,
    mut ctx: ProcessCtx<'_>,
) -> SftpResult<TreeRun> {
    if ctx.stop_requested() || ctx.parked || ctx.cancelled {
        if ctx.cancelled {
            if let Some(stage_root) = ctx.staged_root.take() {
                let _ =
                    transfer_gate::without_gate(|| remove_remote_tree(backend, &stage_root, true));
                ctx.reset_uncommitted();
            }
        }
        return Ok(ctx.finish());
    }
    let Some(stage_root) = ctx.staged_root.clone() else {
        return Ok(ctx.finish());
    };
    if !ctx.failed.is_empty() {
        let _ = transfer_gate::without_gate(|| remove_remote_tree(backend, &stage_root, true));
        ctx.staged_root = None;
        ctx.reset_uncommitted();
        return Ok(ctx.finish());
    }
    let Some(key) = stage_key_from_root(&stage_root) else {
        let _ = transfer_gate::without_gate(|| remove_remote_tree(backend, &stage_root, true));
        ctx.staged_root = None;
        ctx.reset_uncommitted();
        ctx.record_failure_reason(
            remote_root,
            "internal error: staged tree has no staging key".to_owned(),
        );
        return Ok(ctx.finish());
    };
    let cancel = ctx.cancel;
    match commit_staged_remote_tree(backend, remote_root, &stage_root, &key, cancel) {
        Ok(()) => {
            ctx.staged_root = None;
            Ok(ctx.finish())
        }
        Err(error) => match stop_status(&error) {
            // Paused right before the commit: keep the stage for a resumed run.
            Some(GateStatus::Paused) => {
                ctx.parked = true;
                Ok(ctx.finish())
            }
            Some(GateStatus::Cancelled) => {
                let _ =
                    transfer_gate::without_gate(|| remove_remote_tree(backend, &stage_root, true));
                ctx.staged_root = None;
                ctx.cancelled = true;
                ctx.reset_uncommitted();
                Ok(ctx.finish())
            }
            _ => {
                let _ =
                    transfer_gate::without_gate(|| remove_remote_tree(backend, &stage_root, true));
                ctx.staged_root = None;
                ctx.reset_uncommitted();
                ctx.record_failure_reason(remote_root, error.to_string());
                Ok(ctx.finish())
            }
        },
    }
}

/// Local mirror of [`finish_upload_run`] for download trees.
fn finish_download_run(
    remote_root: &str,
    local_root: &Path,
    mut ctx: ProcessCtx<'_>,
) -> SftpResult<TreeRun> {
    if ctx.stop_requested() || ctx.parked || ctx.cancelled {
        if ctx.cancelled {
            if let Some(stage_root) = ctx.staged_root.take() {
                let _ = remove_local_path(Path::new(&stage_root));
                ctx.reset_uncommitted();
            }
        }
        return Ok(ctx.finish());
    }
    let Some(stage_root) = ctx.staged_root.clone() else {
        return Ok(ctx.finish());
    };
    if !ctx.failed.is_empty() {
        let _ = remove_local_path(Path::new(&stage_root));
        ctx.staged_root = None;
        ctx.reset_uncommitted();
        return Ok(ctx.finish());
    }
    let Some(key) = stage_key_from_root(&stage_root) else {
        let _ = remove_local_path(Path::new(&stage_root));
        ctx.staged_root = None;
        ctx.reset_uncommitted();
        ctx.record_failure_reason(
            remote_root,
            "internal error: staged tree has no staging key".to_owned(),
        );
        return Ok(ctx.finish());
    };
    let cancel = ctx.cancel;
    match commit_staged_local_tree(local_root, Path::new(&stage_root), &key, cancel) {
        Ok(()) => {
            ctx.staged_root = None;
            Ok(ctx.finish())
        }
        Err(error) => match stop_status(&error) {
            Some(GateStatus::Paused) => {
                ctx.parked = true;
                Ok(ctx.finish())
            }
            Some(GateStatus::Cancelled) => {
                let _ = remove_local_path(Path::new(&stage_root));
                ctx.staged_root = None;
                ctx.cancelled = true;
                ctx.reset_uncommitted();
                Ok(ctx.finish())
            }
            _ => {
                let _ = remove_local_path(Path::new(&stage_root));
                ctx.staged_root = None;
                ctx.reset_uncommitted();
                ctx.record_failure_reason(remote_root, error.to_string());
                Ok(ctx.finish())
            }
        },
    }
}

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

fn normalize_remote_root(remote_root: &str) -> SftpResult<String> {
    let trimmed = remote_root.trim();
    if !trimmed.starts_with('/') {
        return Err(SftpError::new(
            SftpErrorKind::InvalidPath,
            format!("remote root `{remote_root}` must be an absolute POSIX path"),
        ));
    }
    if trimmed == "/" {
        return Ok("/".to_owned());
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

fn join_remote(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), name)
    }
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

/// Remote kind of `path`: `Ok(None)` when it does not exist. A pause/cancel
/// checkpoint inside `entry_kind` surfaces as `TransferPaused` /
/// `TransferCancelled`; callers stop the run instead of treating it as absent.
fn remote_kind<B: SftpBackend + ?Sized>(
    backend: &B,
    path: &str,
) -> SftpResult<Option<FsEntryKind>> {
    backend.entry_kind(path)
}

/// First free sibling of `path`, using the `name (n).ext` scheme.
fn unique_remote_path<B: SftpBackend + ?Sized>(backend: &B, path: &str) -> String {
    let Some((parent, name)) = split_remote(path) else {
        return path.to_owned();
    };
    for index in 1..=RENAME_ATTEMPTS {
        let candidate = join_remote(&parent, &numbered_name(&name, index));
        if remote_kind(backend, &candidate).ok().flatten().is_none() {
            return candidate;
        }
    }
    path.to_owned()
}

/// Insert ` (n)` before the extension of `name` (`a.txt` -> `a (1).txt`).
fn numbered_name(name: &str, index: u32) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => {
            format!("{} ({index}).{}", &name[..dot], &name[dot + 1..])
        }
        _ => format!("{name} ({index})"),
    }
}

fn unique_local_path(path: &Path) -> PathBuf {
    let Some(name) = path.file_name() else {
        return path.to_path_buf();
    };
    let name = name.to_string_lossy();
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    for index in 1..=RENAME_ATTEMPTS {
        let candidate = parent.join(numbered_name(&name, index));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    path.to_path_buf()
}

fn io_error_kind(error: &io::Error) -> SftpErrorKind {
    match error.kind() {
        io::ErrorKind::NotFound => SftpErrorKind::NotFound,
        io::ErrorKind::PermissionDenied => SftpErrorKind::PermissionDenied,
        io::ErrorKind::AlreadyExists => SftpErrorKind::AlreadyExists,
        _ => SftpErrorKind::Backend,
    }
}

fn local_io_error(path: &Path, action: &str, error: io::Error) -> SftpError {
    SftpError::new(
        io_error_kind(&error),
        format!("failed to {action} `{}`: {error}", path.display()),
    )
}

// ---------------------------------------------------------------------------
// Scan phase
// ---------------------------------------------------------------------------

/// Children of a scanned directory.
enum ScanDir<T> {
    Ready(Vec<T>),
    Skipped(String),
    Failed(String),
}

enum UploadNode {
    Dir {
        name: String,
        children: ScanDir<UploadNode>,
    },
    File {
        local: PathBuf,
        name: String,
        size: u64,
    },
    Skipped {
        name: String,
        reason: String,
    },
    Failed {
        name: String,
        reason: String,
    },
}

enum DownloadNode {
    Dir {
        name: String,
        children: ScanDir<DownloadNode>,
    },
    File {
        name: String,
        size: u64,
    },
    Skipped {
        name: String,
        reason: String,
    },
}

#[derive(Default)]
struct UploadScan {
    bytes_total: u64,
    visited_dirs: BTreeSet<PathBuf>,
    /// Set when a pause/cancel checkpoint stopped the scan.
    stopped: Option<GateStatus>,
}

#[derive(Default)]
struct DownloadScan {
    bytes_total: u64,
    /// Set when a pause/cancel checkpoint stopped the scan.
    stopped: Option<GateStatus>,
}

/// Scan-loop stop check: records the first pause/cancel in `stopped` and
/// returns `true` so the caller unwinds. Cancel wins over pause.
fn scan_should_stop(scan: &mut UploadScan, cancel: &AtomicBool) -> bool {
    if scan.stopped.is_some() {
        return true;
    }
    if let Some(status) = stop_requested_snapshot(cancel) {
        scan.stopped = Some(status);
        return true;
    }
    false
}

fn scan_local_dir(
    dir: &Path,
    depth: usize,
    options: &TreeTransferOptions,
    scan: &mut UploadScan,
    cancel: &AtomicBool,
) -> ScanDir<UploadNode> {
    if scan_should_stop(scan, cancel) {
        return ScanDir::Skipped("scan stopped".to_owned());
    }
    if depth >= MAX_TREE_DEPTH {
        return ScanDir::Skipped(format!(
            "tree depth limit ({MAX_TREE_DEPTH}) exceeded at `{}`",
            dir.display()
        ));
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            return ScanDir::Failed(local_io_error(dir, "read local directory", error).to_string())
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        if scan_should_stop(scan, cancel) {
            return ScanDir::Skipped("scan stopped".to_owned());
        }
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(error) => {
                return ScanDir::Failed(format!(
                    "failed to read an entry of `{}`: {error}",
                    dir.display()
                ));
            }
        }
    }
    paths.sort_by(|left, right| left.file_name().cmp(&right.file_name()));

    let mut nodes = Vec::with_capacity(paths.len());
    for path in paths {
        if scan_should_stop(scan, cancel) {
            return ScanDir::Skipped("scan stopped".to_owned());
        }
        let name = local_file_name(&path);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                nodes.push(UploadNode::Failed {
                    name,
                    reason: local_io_error(&path, "read local metadata", error).to_string(),
                });
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            if !options.follow_symlinks {
                nodes.push(UploadNode::Skipped {
                    name,
                    reason: SYMLINK_SKIPPED.to_owned(),
                });
                continue;
            }
            let target = match fs::metadata(&path) {
                Ok(target) => target,
                Err(error) => {
                    nodes.push(UploadNode::Failed {
                        name,
                        reason: format!("broken symlink `{}`: {error}", path.display()),
                    });
                    continue;
                }
            };
            if target.is_dir() {
                let children = scan_local_symlink_dir(&path, depth, options, scan, cancel);
                nodes.push(UploadNode::Dir { name, children });
            } else if target.is_file() {
                scan.bytes_total += target.len();
                nodes.push(UploadNode::File {
                    local: path,
                    name,
                    size: target.len(),
                });
            } else {
                nodes.push(UploadNode::Skipped {
                    name,
                    reason: "unsupported symlink target type".to_owned(),
                });
            }
        } else if metadata.is_dir() {
            let children = scan_local_dir(&path, depth + 1, options, scan, cancel);
            nodes.push(UploadNode::Dir { name, children });
        } else if metadata.is_file() {
            scan.bytes_total += metadata.len();
            nodes.push(UploadNode::File {
                local: path,
                name,
                size: metadata.len(),
            });
        } else {
            nodes.push(UploadNode::Skipped {
                name,
                reason: "unsupported file type".to_owned(),
            });
        }
    }
    ScanDir::Ready(nodes)
}

/// Scan a directory reached through a local symlink, guarding against cycles.
fn scan_local_symlink_dir(
    path: &Path,
    depth: usize,
    options: &TreeTransferOptions,
    scan: &mut UploadScan,
    cancel: &AtomicBool,
) -> ScanDir<UploadNode> {
    let canonical = match fs::canonicalize(path) {
        Ok(canonical) => canonical,
        Err(error) => {
            return ScanDir::Failed(format!(
                "failed to resolve local symlink `{}`: {error}",
                path.display()
            ));
        }
    };
    if scan.visited_dirs.contains(&canonical) {
        return ScanDir::Skipped("symlink cycle detected".to_owned());
    }
    scan.visited_dirs.insert(canonical.clone());
    let result = scan_local_dir(path, depth + 1, options, scan, cancel);
    scan.visited_dirs.remove(&canonical);
    result
}

fn local_file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "?".to_owned())
}

fn scan_remote_dir<B: SftpBackend + ?Sized>(
    backend: &mut B,
    dir: &str,
    depth: usize,
    symlink_depth: usize,
    options: &TreeTransferOptions,
    scan: &mut DownloadScan,
    cancel: &AtomicBool,
) -> ScanDir<DownloadNode> {
    if scan.stopped.is_some() {
        return ScanDir::Skipped("scan stopped".to_owned());
    }
    if let Some(status) = stop_requested_snapshot(cancel) {
        scan.stopped = Some(status);
        return ScanDir::Skipped("scan stopped".to_owned());
    }
    if depth >= MAX_TREE_DEPTH {
        return ScanDir::Skipped(format!(
            "tree depth limit ({MAX_TREE_DEPTH}) exceeded at `{dir}`"
        ));
    }
    let listing = match backend.list_dir(dir) {
        Ok(listing) => listing,
        Err(error) => {
            if let Some(status) = stop_status(&error) {
                scan.stopped = Some(status);
                return ScanDir::Skipped("scan stopped".to_owned());
            }
            return ScanDir::Failed(format!("failed to list remote directory `{dir}`: {error}"));
        }
    };
    ScanDir::Ready(build_download_nodes(
        backend,
        dir,
        listing.entries,
        depth,
        symlink_depth,
        options,
        scan,
        cancel,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_download_nodes<B: SftpBackend + ?Sized>(
    backend: &mut B,
    dir: &str,
    mut entries: Vec<FsEntry>,
    depth: usize,
    symlink_depth: usize,
    options: &TreeTransferOptions,
    scan: &mut DownloadScan,
    cancel: &AtomicBool,
) -> Vec<DownloadNode> {
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    let mut nodes = Vec::with_capacity(entries.len());
    for entry in entries {
        if scan.stopped.is_some() {
            break;
        }
        if let Some(status) = stop_requested_snapshot(cancel) {
            scan.stopped = Some(status);
            break;
        }
        let name = entry.name.clone();
        match entry.kind {
            FsEntryKind::Directory => {
                let children = scan_remote_dir(
                    backend,
                    &join_remote(dir, &name),
                    depth + 1,
                    symlink_depth,
                    options,
                    scan,
                    cancel,
                );
                nodes.push(DownloadNode::Dir { name, children });
            }
            FsEntryKind::File => {
                scan.bytes_total += entry.size_bytes;
                nodes.push(DownloadNode::File {
                    name,
                    size: entry.size_bytes,
                });
            }
            FsEntryKind::Symlink => {
                if !options.follow_symlinks {
                    nodes.push(DownloadNode::Skipped {
                        name,
                        reason: SYMLINK_SKIPPED.to_owned(),
                    });
                    continue;
                }
                let child = join_remote(dir, &name);
                match backend.list_dir(&child) {
                    Ok(inner)
                        if depth + 1 < MAX_TREE_DEPTH && symlink_depth < MAX_SYMLINK_DEPTH =>
                    {
                        let children = ScanDir::Ready(build_download_nodes(
                            backend,
                            &child,
                            inner.entries,
                            depth + 1,
                            symlink_depth + 1,
                            options,
                            scan,
                            cancel,
                        ));
                        nodes.push(DownloadNode::Dir { name, children });
                    }
                    Ok(_) => nodes.push(DownloadNode::Skipped {
                        name,
                        reason: "symlink depth limit exceeded".to_owned(),
                    }),
                    Err(error) if stop_status(&error).is_some() => {
                        scan.stopped = stop_status(&error);
                        break;
                    }
                    Err(_) => {
                        // A symlink that cannot be listed behaves like a file
                        // for transfer purposes.
                        scan.bytes_total += entry.size_bytes;
                        nodes.push(DownloadNode::File {
                            name,
                            size: entry.size_bytes,
                        });
                    }
                }
            }
            FsEntryKind::Other => nodes.push(DownloadNode::Skipped {
                name,
                reason: "unsupported entry type".to_owned(),
            }),
        }
    }
    nodes
}

// ---------------------------------------------------------------------------
// Processing phase
// ---------------------------------------------------------------------------

struct ProcessCtx<'a> {
    options: TreeTransferOptions,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(TransferProgress),
    direction: TransferDirection,
    bytes_total: u64,
    bytes_done: u64,
    completed: u64,
    skipped: u64,
    skipped_items: Vec<(String, String)>,
    failed: Vec<(String, String)>,
    conflicts: Vec<String>,
    bytes_transferred: u64,
    cancelled: bool,
    /// Stopped at a cooperative pause request (not an error, not a cancel).
    parked: bool,
    /// Counts/resume state of paused attempts before this run.
    prior: TreeResumeState,
    /// Every item path already accounted, plus newly accounted items of this
    /// run; value is the actual directory path for descendants (`""` = whole
    /// subtree skipped).
    accounted: BTreeMap<String, String>,
    /// Staging part files of an interrupted file copy (set when the backend
    /// reports `TransferPaused`); carried into the resume state.
    part_paths: Vec<String>,
    /// Sibling staging root used for an atomic overwrite of an existing tree
    /// root, and the logical root its reported paths are mapped back to.
    staged_root: Option<String>,
    logical_root: Option<String>,
}

impl<'a> ProcessCtx<'a> {
    fn new(
        options: TreeTransferOptions,
        cancel: &'a AtomicBool,
        progress: &'a mut dyn FnMut(TransferProgress),
        direction: TransferDirection,
        bytes_total: u64,
        resume: Option<&TreeResumeState>,
    ) -> Self {
        let prior = resume.cloned().unwrap_or_default();
        Self {
            options,
            cancel,
            progress,
            direction,
            bytes_total,
            bytes_done: 0,
            completed: 0,
            skipped: 0,
            skipped_items: Vec::new(),
            failed: Vec::new(),
            conflicts: Vec::new(),
            bytes_transferred: 0,
            cancelled: false,
            parked: false,
            accounted: prior.accounted.clone(),
            part_paths: Vec::new(),
            staged_root: prior.staged_root.clone(),
            logical_root: None,
            prior,
        }
    }

    fn is_cancelled(&mut self) -> bool {
        if !self.cancelled && transfer_gate::is_cancelled() {
            self.cancelled = true;
        }
        if !self.cancelled && self.cancel.load(Ordering::Relaxed) {
            self.cancelled = true;
        }
        self.cancelled
    }

    /// Non-blocking stop check used before every item and directory. Cancel
    /// wins; a pause marks the run parked and unwinds without cleanup so the
    /// job can continue from its saved state.
    fn stop_requested(&mut self) -> bool {
        if self.is_cancelled() {
            return true;
        }
        match transfer_gate::poll() {
            GateStatus::Run => false,
            GateStatus::Paused => {
                self.parked = true;
                true
            }
            GateStatus::Cancelled => {
                self.cancelled = true;
                true
            }
        }
    }

    /// Records a pause/cancel error returned by the backend. Cancel wins over a
    /// stale pause; returns `true` when `error` was a control signal (so the
    /// caller must not record it as an item failure).
    fn note_stop_error(&mut self, error: &SftpError) -> bool {
        if self.is_cancelled() {
            return true;
        }
        match stop_status(error) {
            Some(GateStatus::Cancelled) => {
                self.cancelled = true;
                true
            }
            Some(GateStatus::Paused) => {
                self.parked = true;
                true
            }
            _ => false,
        }
    }

    /// Maps a staging-root path back to the logical destination path for
    /// progress/report output. Non-staged paths are returned unchanged.
    fn logical_path(&self, path: &str) -> String {
        if let (Some(stage), Some(logical)) = (&self.staged_root, &self.logical_root) {
            if path == stage {
                return logical.clone();
            }
            if let Some(rest) = path.strip_prefix(stage.as_str()) {
                if rest.starts_with('/') {
                    return format!("{logical}{rest}");
                }
            }
        }
        path.to_owned()
    }

    /// Marks `key` as already accounted; `actual` is the directory path its
    /// descendants continue under (`""` = skip the whole subtree).
    fn account(&mut self, key: &str, actual: &str) {
        self.accounted
            .entry(key.to_owned())
            .or_insert_with(|| actual.to_owned());
    }

    /// The actual directory path when `key` was already accounted.
    fn accounted_actual(&self, key: &str) -> Option<&str> {
        self.accounted.get(key).map(String::as_str)
    }

    /// Marks a skipped upload subtree (directory policy Skip/Ask, or a
    /// scan-level skipped directory) as accounted so a resumed run does not
    /// count or process it again.
    fn account_upload_subtree(&mut self, base: &str, nodes: &[UploadNode]) {
        for node in nodes {
            match node {
                UploadNode::Dir { name, children } => {
                    let path = join_remote(base, name);
                    self.account(&path, "");
                    if let ScanDir::Ready(children) = children {
                        self.account_upload_subtree(&path, children);
                    }
                }
                UploadNode::File { name, .. }
                | UploadNode::Skipped { name, .. }
                | UploadNode::Failed { name, .. } => {
                    let path = join_remote(base, name);
                    self.account(&path, "");
                }
            }
        }
    }

    /// Remote-path mirror of [`Self::account_upload_subtree`] for downloads.
    fn account_download_subtree(&mut self, base: &str, nodes: &[DownloadNode]) {
        for node in nodes {
            match node {
                DownloadNode::Dir { name, children } => {
                    let path = join_remote(base, name);
                    self.account(&path, "");
                    if let ScanDir::Ready(children) = children {
                        self.account_download_subtree(&path, children);
                    }
                }
                DownloadNode::File { name, .. } | DownloadNode::Skipped { name, .. } => {
                    let path = join_remote(base, name);
                    self.account(&path, "");
                }
            }
        }
    }

    fn emit(&mut self, path: &str, kind: TransferItemKind) {
        let path = self.logical_path(path);
        (self.progress)(TransferProgress {
            path,
            kind,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            direction: self.direction,
        });
    }

    fn complete_directory(&mut self, path: &str) {
        self.completed += 1;
        self.emit(path, TransferItemKind::Dir);
    }

    fn record_failure(&mut self, path: &str, error: &SftpError) {
        self.failed
            .push((self.logical_path(path), error.to_string()));
    }

    fn record_failure_reason(&mut self, path: &str, reason: String) {
        self.failed.push((self.logical_path(path), reason));
    }

    /// Count one item-level skip and keep its reason for the report.
    fn skip_item(&mut self, path: &str, reason: String) {
        self.skipped += 1;
        self.skipped_items.push((self.logical_path(path), reason));
    }

    fn finish(self) -> TreeRun {
        let prior = self.prior;
        let mut skipped_items = prior.skipped_items;
        skipped_items.extend(self.skipped_items);
        let mut failed = prior.failed;
        failed.extend(self.failed);
        let mut conflicts = prior.conflicts;
        conflicts.extend(self.conflicts);
        let report = TreeTransferReport {
            completed: prior.completed + self.completed,
            skipped: prior.skipped + self.skipped,
            skipped_items,
            failed,
            conflicts,
            cancelled: self.cancelled,
            bytes_transferred: prior.bytes_transferred + self.bytes_transferred,
            actual_destination: None,
        };
        let mut part_paths = self.part_paths;
        if self.parked {
            // A paused staged replacement keeps its staging tree; cancelling
            // the parked job must clean it up too (recorded like a staging
            // part, removed recursively by the caller).
            if let Some(stage) = &self.staged_root {
                if !part_paths.contains(stage) {
                    part_paths.push(stage.clone());
                }
            }
        }
        let resume = TreeResumeState {
            accounted: self.accounted,
            completed: report.completed,
            skipped: report.skipped,
            skipped_items: report.skipped_items.clone(),
            failed: report.failed.clone(),
            conflicts: report.conflicts.clone(),
            bytes_transferred: report.bytes_transferred,
            part_paths,
            staged_root: self.staged_root,
        };
        TreeRun {
            report,
            parked: self.parked,
            resume,
        }
    }
}

fn upload_node_count(nodes: &[UploadNode]) -> u64 {
    nodes
        .iter()
        .map(|node| {
            1 + match node {
                UploadNode::Dir { children, .. } => match children {
                    ScanDir::Ready(children) => upload_node_count(children),
                    ScanDir::Skipped(_) | ScanDir::Failed(_) => 0,
                },
                _ => 0,
            }
        })
        .sum()
}

fn download_node_count(nodes: &[DownloadNode]) -> u64 {
    nodes
        .iter()
        .map(|node| {
            1 + match node {
                DownloadNode::Dir { children, .. } => match children {
                    ScanDir::Ready(children) => download_node_count(children),
                    ScanDir::Skipped(_) | ScanDir::Failed(_) => 0,
                },
                _ => 0,
            }
        })
        .sum()
}

/// Prepare the remote transfer root. `Ok(None)` means the root was skipped by
/// policy (conflict or skip); `Err` means the transfer cannot start.
fn resolve_upload_root<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_root: &str,
    options: TreeTransferOptions,
    ctx: &mut ProcessCtx<'_>,
) -> SftpResult<Option<String>> {
    match remote_kind(backend, remote_root)? {
        Some(FsEntryKind::Directory) => {
            ctx.complete_directory(remote_root);
            ctx.account(remote_root, remote_root);
            Ok(Some(remote_root.to_owned()))
        }
        None => {
            ensure_remote_dir_chain(backend, remote_root)?;
            ctx.complete_directory(remote_root);
            ctx.account(remote_root, remote_root);
            Ok(Some(remote_root.to_owned()))
        }
        Some(_) => match options.overwrite {
            OverwritePolicy::Overwrite => {
                // Replacing a non-directory root with a directory: the delete +
                // mkdir pair is one un-interruptible micro-commit so a pause
                // cannot leave the path missing. (Existing directory roots are
                // handled by the staged replacement in `upload_tree_run`.)
                let _commit = transfer_gate::begin_commit();
                backend.delete(remote_root)?;
                ensure_remote_dir_chain(backend, remote_root)?;
                ctx.complete_directory(remote_root);
                ctx.account(remote_root, remote_root);
                Ok(Some(remote_root.to_owned()))
            }
            OverwritePolicy::Skip => Ok(None),
            OverwritePolicy::Ask => {
                ctx.conflicts.push(remote_root.to_owned());
                Ok(None)
            }
            OverwritePolicy::Rename => Err(SftpError::new(
                SftpErrorKind::InvalidPath,
                format!(
                    "remote upload root `{remote_root}` already exists and is not a directory; \
                     use Overwrite, Ask or Skip instead of Rename for the transfer root"
                ),
            )),
        },
    }
}

/// Create every missing segment of an absolute remote directory path.
fn ensure_remote_dir_chain<B: SftpBackend + ?Sized>(backend: &mut B, path: &str) -> SftpResult<()> {
    let mut prefix = String::new();
    for segment in path.trim_matches('/').split('/') {
        if segment.is_empty() {
            continue;
        }
        prefix.push('/');
        prefix.push_str(segment);
        if remote_kind(backend, &prefix)? == Some(FsEntryKind::Directory) {
            continue;
        }
        match backend.mkdir(&prefix) {
            Ok(()) => {}
            Err(error) if error.kind == SftpErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Create or reuse a destination directory for an upload. Returns the actual
/// remote directory when available, `None` when skipped or failed (already
/// recorded in `ctx`).
fn ensure_remote_dir<B: SftpBackend + ?Sized>(
    backend: &mut B,
    desired: &str,
    overwrite: OverwritePolicy,
    ctx: &mut ProcessCtx<'_>,
) -> Option<String> {
    let existing = match remote_kind(backend, desired) {
        Ok(kind) => kind,
        Err(error) => {
            ctx.note_stop_error(&error);
            return None;
        }
    };
    match existing {
        Some(FsEntryKind::Directory) => {
            ctx.complete_directory(desired);
            ctx.account(desired, desired);
            Some(desired.to_owned())
        }
        None => match backend.mkdir(desired) {
            Ok(()) => {
                ctx.complete_directory(desired);
                ctx.account(desired, desired);
                Some(desired.to_owned())
            }
            Err(error) if error.kind == SftpErrorKind::AlreadyExists => {
                ctx.complete_directory(desired);
                ctx.account(desired, desired);
                Some(desired.to_owned())
            }
            Err(error) => {
                if !ctx.note_stop_error(&error) {
                    ctx.record_failure(desired, &error);
                }
                None
            }
        },
        Some(_) => match overwrite {
            OverwritePolicy::Overwrite => {
                // Delete + mkdir is one un-interruptible micro-commit; a pause
                // before it returns from the delete checkpoint without touching
                // anything, and a pause during it takes effect at the next item.
                let _commit = transfer_gate::begin_commit();
                if let Err(error) = backend.delete(desired) {
                    if !ctx.note_stop_error(&error) {
                        ctx.record_failure(desired, &error);
                    }
                    return None;
                }
                match backend.mkdir(desired) {
                    Ok(()) => {
                        ctx.complete_directory(desired);
                        ctx.account(desired, desired);
                        Some(desired.to_owned())
                    }
                    Err(error) => {
                        if !ctx.note_stop_error(&error) {
                            ctx.record_failure(desired, &error);
                        }
                        None
                    }
                }
            }
            OverwritePolicy::Rename => {
                let candidate = unique_remote_path(backend, desired);
                match backend.mkdir(&candidate) {
                    Ok(()) => {
                        ctx.complete_directory(&candidate);
                        ctx.account(desired, &candidate);
                        Some(candidate)
                    }
                    Err(error) => {
                        if !ctx.note_stop_error(&error) {
                            ctx.record_failure(&candidate, &error);
                        }
                        None
                    }
                }
            }
            OverwritePolicy::Skip => None,
            OverwritePolicy::Ask => {
                ctx.conflicts.push(desired.to_owned());
                None
            }
        },
    }
}

fn process_upload_nodes<B: SftpBackend + ?Sized>(
    backend: &mut B,
    base: &str,
    nodes: &[UploadNode],
    ctx: &mut ProcessCtx<'_>,
) {
    for node in nodes {
        if ctx.stop_requested() || ctx.parked || ctx.cancelled {
            return;
        }
        match node {
            UploadNode::Dir { name, children } => {
                let desired = join_remote(base, name);
                // Already accounted on an earlier paused run: either skip the
                // whole subtree, or continue below the actual (possibly
                // renamed) directory without counting it again.
                if let Some(actual) = ctx.accounted_actual(&desired).map(str::to_owned) {
                    if !actual.is_empty() {
                        if let ScanDir::Ready(children) = children {
                            process_upload_nodes(backend, &actual, children, ctx);
                        }
                    }
                    continue;
                }
                match children {
                    ScanDir::Skipped(reason) => {
                        ctx.skip_item(&desired, reason.clone());
                        ctx.account(&desired, "");
                    }
                    ScanDir::Failed(reason) => {
                        ctx.record_failure_reason(&desired, reason.clone());
                        ctx.account(&desired, "");
                    }
                    ScanDir::Ready(children) => {
                        match ensure_remote_dir(backend, &desired, ctx.options.overwrite, ctx) {
                            Some(actual) => {
                                process_upload_nodes(backend, &actual, children, ctx);
                            }
                            None => {
                                ctx.skipped += 1 + upload_node_count(children);
                                ctx.account_upload_subtree(base, std::slice::from_ref(node));
                            }
                        }
                    }
                }
            }
            UploadNode::File { local, name, size } => {
                if ctx.accounted_actual(&join_remote(base, name)).is_some() {
                    continue;
                }
                process_upload_file(backend, base, name, local, *size, ctx)
            }
            UploadNode::Skipped { name, reason } => {
                let path = join_remote(base, name);
                if ctx.accounted_actual(&path).is_some() {
                    continue;
                }
                ctx.skip_item(&path, reason.clone());
                ctx.account(&path, "");
            }
            UploadNode::Failed { name, reason } => {
                let path = join_remote(base, name);
                if ctx.accounted_actual(&path).is_some() {
                    continue;
                }
                ctx.record_failure_reason(&path, reason.clone());
                ctx.account(&path, "");
            }
        }
    }
}

fn process_upload_file<B: SftpBackend + ?Sized>(
    backend: &mut B,
    base: &str,
    name: &str,
    local: &Path,
    size: u64,
    ctx: &mut ProcessCtx<'_>,
) {
    let desired = join_remote(base, name);
    let mut destination = desired.clone();
    let kind = match remote_kind(backend, &desired) {
        Ok(kind) => kind,
        Err(error) => {
            if !ctx.note_stop_error(&error) {
                ctx.record_failure(&desired, &error);
                ctx.account(&desired, "");
            }
            return;
        }
    };
    if let Some(kind) = kind {
        match ctx.options.overwrite {
            OverwritePolicy::Overwrite => {
                // Only a directory has to be removed before a file can take
                // its place. A regular file (or symlink) stays untouched until
                // the staged upload is renamed over it in finalize.
                if kind == FsEntryKind::Directory {
                    if let Err(error) = backend.delete(&desired) {
                        if !ctx.note_stop_error(&error) {
                            ctx.record_failure(&desired, &error);
                            ctx.account(&desired, "");
                        }
                        return;
                    }
                }
            }
            OverwritePolicy::Rename => destination = unique_remote_path(backend, &desired),
            OverwritePolicy::Skip => {
                ctx.skipped += 1;
                ctx.account(&desired, &desired);
                return;
            }
            OverwritePolicy::Ask => {
                ctx.skipped += 1;
                ctx.conflicts.push(desired.clone());
                ctx.account(&desired, &desired);
                return;
            }
        }
    }
    if ctx.stop_requested() {
        return;
    }
    ctx.emit(&destination, TransferItemKind::File);
    match backend.upload_file(local, &destination) {
        Ok(()) => {
            ctx.completed += 1;
            ctx.bytes_done += size;
            ctx.bytes_transferred += size;
            ctx.emit(&destination, TransferItemKind::File);
            ctx.account(&desired, &destination);
            if destination != desired {
                ctx.account(&destination, &destination);
            }
        }
        // Paused inside the copy loop: keep the staging part and unwind so the
        // worker thread is released. The item is not accounted, so a resumed
        // run picks it up again and continues from the part's saved size.
        Err(error) if error.kind == SftpErrorKind::TransferPaused => {
            if ctx.is_cancelled() {
                ctx.cancelled = true;
            } else {
                ctx.parked = true;
                if let Some(key) = transfer_gate::transfer_key() {
                    let key = transfer_gate::sanitize_key(&key);
                    ctx.part_paths
                        .push(transfer_gate::staged_sibling(&destination, "part", &key));
                }
            }
        }
        // In-flight cancel: the backend already dropped its staging part; the
        // pre-existing destination is untouched, so do not delete it here.
        Err(error) if error.kind == SftpErrorKind::TransferCancelled || ctx.is_cancelled() => {
            ctx.cancelled = true;
        }
        Err(error) => {
            if !ctx.note_stop_error(&error) {
                ctx.record_failure(&destination, &error);
                ctx.account(&desired, "");
            }
        }
    }
}

/// Create or reuse a destination directory for a download.
///
/// `is_root` rejects [`OverwritePolicy::Rename`] for the transfer root: the
/// report has no "actual destination" field, so silently transferring into a
/// numbered sibling directory would surprise the caller.
fn ensure_local_dir(
    desired: &Path,
    overwrite: OverwritePolicy,
    remote_path: &str,
    is_root: bool,
    ctx: &mut ProcessCtx<'_>,
) -> SftpResult<Option<PathBuf>> {
    let existing = match fs::symlink_metadata(desired) {
        Ok(metadata) if metadata.is_dir() => Some(true),
        Ok(_) => Some(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(local_io_error(desired, "read local metadata of", error)),
    };
    match existing {
        Some(true) => {
            ctx.complete_directory(remote_path);
            ctx.account(remote_path, &desired.to_string_lossy());
            Ok(Some(desired.to_path_buf()))
        }
        None => {
            fs::create_dir_all(desired)
                .map_err(|error| local_io_error(desired, "create local directory", error))?;
            ctx.complete_directory(remote_path);
            ctx.account(remote_path, &desired.to_string_lossy());
            Ok(Some(desired.to_path_buf()))
        }
        Some(false) => match overwrite {
            OverwritePolicy::Rename if is_root => Err(SftpError::new(
                SftpErrorKind::InvalidPath,
                format!(
                    "local download root `{}` already exists and is not a directory; \
                     use Overwrite, Ask or Skip instead of Rename for the transfer root",
                    desired.display()
                ),
            )),
            OverwritePolicy::Overwrite => {
                remove_local_entry(desired)?;
                fs::create_dir_all(desired)
                    .map_err(|error| local_io_error(desired, "create local directory", error))?;
                ctx.complete_directory(remote_path);
                ctx.account(remote_path, &desired.to_string_lossy());
                Ok(Some(desired.to_path_buf()))
            }
            OverwritePolicy::Rename => {
                let candidate = unique_local_path(desired);
                fs::create_dir_all(&candidate)
                    .map_err(|error| local_io_error(&candidate, "create local directory", error))?;
                ctx.complete_directory(remote_path);
                ctx.account(remote_path, &candidate.to_string_lossy());
                Ok(Some(candidate))
            }
            OverwritePolicy::Skip => Ok(None),
            OverwritePolicy::Ask => {
                ctx.conflicts.push(remote_path.to_owned());
                Ok(None)
            }
        },
    }
}

fn remove_local_entry(path: &Path) -> SftpResult<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(local_io_error(path, "read local metadata of", error)),
    };
    let result = if metadata.is_dir() {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|error| local_io_error(path, "replace local entry", error))
}

fn process_download_nodes<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_base: &str,
    local_base: &Path,
    nodes: &[DownloadNode],
    ctx: &mut ProcessCtx<'_>,
) {
    for node in nodes {
        if ctx.stop_requested() || ctx.parked || ctx.cancelled {
            return;
        }
        match node {
            DownloadNode::Dir { name, children } => {
                let remote_path = join_remote(remote_base, name);
                // Already accounted on an earlier paused run: skip the whole
                // subtree, or continue below the actual local directory.
                if let Some(actual) = ctx.accounted_actual(&remote_path).map(str::to_owned) {
                    if !actual.is_empty() {
                        if let ScanDir::Ready(children) = children {
                            process_download_nodes(
                                backend,
                                &remote_path,
                                Path::new(&actual),
                                children,
                                ctx,
                            );
                        }
                    }
                    continue;
                }
                match children {
                    ScanDir::Skipped(reason) => {
                        ctx.skip_item(&remote_path, reason.clone());
                        ctx.account(&remote_path, "");
                    }
                    ScanDir::Failed(reason) => {
                        ctx.record_failure_reason(&remote_path, reason.clone());
                        ctx.account(&remote_path, "");
                    }
                    ScanDir::Ready(children) => {
                        match ensure_local_dir(
                            &local_base.join(name),
                            ctx.options.overwrite,
                            &remote_path,
                            false,
                            ctx,
                        ) {
                            Ok(Some(actual)) => {
                                process_download_nodes(
                                    backend,
                                    &remote_path,
                                    &actual,
                                    children,
                                    ctx,
                                );
                            }
                            Ok(None) => {
                                ctx.skipped += 1 + download_node_count(children);
                                ctx.account_download_subtree(
                                    remote_base,
                                    std::slice::from_ref(node),
                                );
                            }
                            Err(error) => {
                                if !ctx.note_stop_error(&error) {
                                    ctx.record_failure(&remote_path, &error);
                                    ctx.skipped += 1 + download_node_count(children);
                                    ctx.account_download_subtree(
                                        remote_base,
                                        std::slice::from_ref(node),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            DownloadNode::File { name, size } => {
                if ctx
                    .accounted_actual(&join_remote(remote_base, name))
                    .is_some()
                {
                    continue;
                }
                process_download_file(backend, remote_base, local_base, name, *size, ctx);
            }
            DownloadNode::Skipped { name, reason } => {
                let remote_path = join_remote(remote_base, name);
                if ctx.accounted_actual(&remote_path).is_some() {
                    continue;
                }
                ctx.skip_item(&remote_path, reason.clone());
                ctx.account(&remote_path, "");
            }
        }
    }
}

fn process_download_file<B: SftpBackend + ?Sized>(
    backend: &mut B,
    remote_base: &str,
    local_base: &Path,
    name: &str,
    size: u64,
    ctx: &mut ProcessCtx<'_>,
) {
    let remote_path = join_remote(remote_base, name);
    let desired = local_base.join(name);
    let mut destination = desired.clone();
    match fs::symlink_metadata(&desired) {
        Ok(metadata) => match ctx.options.overwrite {
            OverwritePolicy::Overwrite => {
                // Only a directory entry has to be removed before a file can
                // take its place. A regular file or symlink is replaced as a
                // link atomically at finalize, never followed.
                if metadata.is_dir() {
                    if let Err(error) = remove_local_entry(&desired) {
                        ctx.record_failure(&remote_path, &error);
                        ctx.account(&remote_path, "");
                        return;
                    }
                }
            }
            OverwritePolicy::Rename => destination = unique_local_path(&desired),
            OverwritePolicy::Skip => {
                ctx.skipped += 1;
                ctx.account(&remote_path, &desired.to_string_lossy());
                return;
            }
            OverwritePolicy::Ask => {
                ctx.skipped += 1;
                ctx.conflicts.push(remote_path.clone());
                ctx.account(&remote_path, &desired.to_string_lossy());
                return;
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            ctx.record_failure(
                &remote_path,
                &local_io_error(&desired, "read local metadata of", error),
            );
            ctx.account(&remote_path, "");
            return;
        }
    }
    if ctx.stop_requested() {
        return;
    }
    ctx.emit(&remote_path, TransferItemKind::File);
    match backend.download_file(&remote_path, &destination) {
        Ok(()) => {
            ctx.completed += 1;
            ctx.bytes_done += size;
            ctx.bytes_transferred += size;
            ctx.emit(&remote_path, TransferItemKind::File);
            ctx.account(&remote_path, &destination.to_string_lossy());
            let destination_text = destination.to_string_lossy();
            if destination_text != desired.to_string_lossy() {
                ctx.account(&destination_text, &destination_text);
            }
        }
        // Paused inside the copy loop: keep the staging part for an offset
        // resume and unwind so the worker thread is released.
        Err(error) if error.kind == SftpErrorKind::TransferPaused => {
            if ctx.is_cancelled() {
                ctx.cancelled = true;
            } else {
                ctx.parked = true;
                if let Some(key) = transfer_gate::transfer_key() {
                    let key = transfer_gate::sanitize_key(&key);
                    let destination = destination.to_string_lossy();
                    ctx.part_paths
                        .push(transfer_gate::staged_sibling(&destination, "part", &key));
                }
            }
        }
        // In-flight cancel: the backend already removed its staging part; the
        // pre-existing destination file is untouched, so do not delete it.
        Err(error) if error.kind == SftpErrorKind::TransferCancelled || ctx.is_cancelled() => {
            ctx.cancelled = true;
        }
        Err(error) => {
            if !ctx.note_stop_error(&error) {
                ctx.record_failure(&remote_path, &error);
                ctx.account(&remote_path, "");
            }
        }
    }
}

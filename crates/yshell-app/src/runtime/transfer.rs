//! SFTP transfer queue projection and operations.
//!
//! The queue lives in `yshell_sftp::TransferQueue`; this module folds it into
//! the shapes N1 needs: a row model for the transfer drawer, pause/resume/
//! retry/cancel/remove operations, and the glue between F0 tree transfers
//! (progress, cancel flag, report) and queue task state.

use crate::sftp_view::format_sftp_size;
use yshell_sftp::{
    OverwritePolicy, ProgressUnit, TransferDirection, TransferQueue, TransferStatus, TransferTask,
    TreeTransferReport,
};

use super::*;

impl AppRuntime {
    pub(crate) fn enqueue_sftp_transfer(
        &mut self,
        direction: TransferDirection,
        source_path: String,
        destination_path: String,
        total_bytes: Option<u64>,
    ) -> String {
        let transfer_id = format!("sftp-transfer-{}", self.next_transfer_ordinal);
        self.next_transfer_ordinal += 1;
        self.transfer_queue.enqueue(TransferTask::new(
            transfer_id.clone(),
            direction,
            source_path,
            destination_path,
            total_bytes,
        ));
        let _ = self.transfer_queue.start_next();
        transfer_id
    }

    pub(crate) fn complete_sftp_transfer(&mut self, transfer_id: &str, bytes_done: u64) {
        let _ = self.transfer_queue.complete(transfer_id, bytes_done);
    }

    pub(crate) fn fail_sftp_transfer(&mut self, transfer_id: &str, reason: String) {
        let _ = self.transfer_queue.fail(transfer_id, reason);
    }

    pub(crate) fn transfer_queue_parts(&self) -> (String, bool) {
        if self.transfer_queue.tasks.is_empty() {
            return (String::new(), true);
        }
        let rows = self
            .transfer_queue
            .tasks
            .iter()
            .rev()
            .take(5)
            .map(|task| {
                let progress = task
                    .progress_percent()
                    .map(|percent| format!("{percent}%"))
                    .unwrap_or_else(|| format!("{} B", task.bytes_done));
                let error = task
                    .last_error
                    .as_ref()
                    .map(|error| format!(" error={error}"))
                    .unwrap_or_default();
                format!(
                    "{} {} {} {} {} -> {}{}",
                    task.id,
                    transfer_direction_label(task.direction),
                    transfer_status_label(task.status),
                    progress,
                    task.source_path,
                    task.destination_path,
                    error
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        (rows, false)
    }

    /// Marks a queued transfer's progress counters as top-level item counts
    /// (move/delete batches) instead of bytes.
    pub(crate) fn mark_transfer_progress_unit(&mut self, transfer_id: &str, unit: ProgressUnit) {
        if let Some(task) = self
            .transfer_queue
            .tasks
            .iter_mut()
            .find(|task| task.id == transfer_id)
        {
            task.progress_unit = unit;
        }
    }
}

/// A transfer that stopped on Ask-policy conflicts: the conflict dialog shows
/// the paths and re-runs the stored spec with an explicit policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpConflictPrompt {
    pub transfer_id: String,
    pub source_text: String,
    pub destination_text: String,
    pub conflicts: Vec<String>,
    /// Policy the transfer ran with (always `ask` today; shown in the dialog).
    pub policy_id: String,
    pub spec: Box<crate::sftp_jobs::SftpJobSpec>,
}

/// N1 Phase 2 additions: the transfer drawer row model and the queue menu
/// operations used by `sftp_panel.slint` / `bootstrap.rs`.
impl AppRuntime {
    /// Row model for the transfer drawer (N1 §1): newest first, with the flags
    /// the row context menu needs to enable/disable each queue action.
    pub fn sftp_transfer_rows(&self) -> Vec<TransferRowData> {
        self.transfer_queue
            .tasks
            .iter()
            .rev()
            .map(transfer_row_data)
            .collect()
    }

    /// Counts for the drawer summary line.
    pub fn sftp_transfer_counts(&self) -> TransferQueueCounts {
        let mut counts = TransferQueueCounts {
            total: self.transfer_queue.tasks.len(),
            ..TransferQueueCounts::default()
        };
        for task in &self.transfer_queue.tasks {
            match task.status {
                TransferStatus::Queued => counts.queued += 1,
                TransferStatus::Running => counts.running += 1,
                TransferStatus::Paused => counts.paused += 1,
                TransferStatus::Completed => counts.completed += 1,
                TransferStatus::Failed => counts.failed += 1,
                TransferStatus::Cancelled => counts.cancelled += 1,
            }
            if task.status == TransferStatus::Failed && task.retry_count < task.max_retries {
                counts.retryable += 1;
            }
        }
        counts.active = counts.queued + counts.running + counts.paused;
        counts
    }

    /// Pauses a queued/running transfer.
    pub fn pause_sftp_transfer(&mut self, transfer_id: &str) -> AppResult<AppProjection> {
        let changed = self
            .transfer_queue
            .pause(transfer_id)
            .map_err(AppError::from_error)?;
        if changed {
            // Park the real worker at its next checkpoint. A queued job that
            // has not started yet checks the gate before taking a slot.
            if let Some(handle) = self.sftp_jobs.as_mut() {
                handle.pause(transfer_id);
            }
            self.set_status_kind(
                "transfer-paused",
                format!("Paused transfer `{transfer_id}`."),
                transfer_id.to_owned(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "transfer-not-pausable",
                format!("Transfer `{transfer_id}` is not queued or running, so it was not paused."),
                transfer_id.to_owned(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// Pauses every queued or running transfer in the shared queue.
    pub fn pause_all_sftp_transfers(&mut self) -> AppProjection {
        // Collect the ids before the state flip: both queued and running tasks
        // change to paused, and each in-flight worker has to be parked.
        let active_ids: Vec<String> = self
            .transfer_queue
            .tasks
            .iter()
            .filter(|task| {
                matches!(
                    task.status,
                    TransferStatus::Queued | TransferStatus::Running
                )
            })
            .map(|task| task.id.clone())
            .collect();
        let changed = self.transfer_queue.pause_all_pausable();
        if changed > 0 {
            if let Some(handle) = self.sftp_jobs.as_mut() {
                for id in &active_ids {
                    handle.pause(id);
                }
            }
            self.set_status_kind(
                "transfers-paused-all",
                format!("Paused {changed} transfer(s)."),
                changed.to_string(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "transfers-nothing-to-pause",
                "No queued or running transfers to pause.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        self.projection()
    }

    /// Resumes every paused transfer in the shared queue.
    pub fn resume_all_sftp_transfers(&mut self) -> AppProjection {
        let paused_ids: Vec<String> = self
            .transfer_queue
            .tasks
            .iter()
            .filter(|task| task.status == TransferStatus::Paused)
            .map(|task| task.id.clone())
            .collect();
        let changed = self.transfer_queue.resume_all_paused();
        if changed > 0 {
            if let Some(handle) = self.sftp_jobs.as_mut() {
                for id in &paused_ids {
                    handle.resume(id);
                }
            }
            for _ in 0..changed {
                let _ = self.transfer_queue.start_next();
            }
            self.set_status_kind(
                "transfers-resumed-all",
                format!("Resumed {changed} transfer(s)."),
                changed.to_string(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "transfers-nothing-to-resume",
                "No paused transfers to resume.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        self.projection()
    }

    /// Puts a paused transfer back into the queue.
    pub fn resume_sftp_transfer(&mut self, transfer_id: &str) -> AppResult<AppProjection> {
        let changed = self
            .transfer_queue
            .resume(transfer_id)
            .map_err(AppError::from_error)?;
        if changed {
            // Wake the parked worker first: the copy continues from its
            // current offset while the queue row returns to running.
            if let Some(handle) = self.sftp_jobs.as_mut() {
                handle.resume(transfer_id);
            }
            let _ = self.transfer_queue.start_next();
            self.set_status_kind(
                "transfer-resumed",
                format!("Resumed transfer `{transfer_id}`."),
                transfer_id.to_owned(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "transfer-not-paused",
                format!("Transfer `{transfer_id}` is not paused, so it was not resumed."),
                transfer_id.to_owned(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// Re-queues a failed transfer while retries are left.
    pub fn retry_sftp_transfer(&mut self, transfer_id: &str) -> AppResult<AppProjection> {
        let task = self.sftp_transfer_task(transfer_id)?;
        let (status, retry_count, max_retries) = (task.status, task.retry_count, task.max_retries);
        // A retry must resubmit the original spec to the transfer worker. The
        // worker handle keeps specs of failed jobs (see
        // `apply_sftp_job_message`), so a failed row can genuinely run again
        // with the same id and retry counter instead of only flipping the
        // queue state to Running (BUG-12-2).
        let spec = if status == TransferStatus::Failed && retry_count < max_retries {
            match self
                .sftp_jobs
                .as_ref()
                .and_then(|handle| handle.spec(transfer_id))
            {
                Some(spec) => Some(spec),
                None => {
                    self.set_status_kind(
                        "transfer-retry-unavailable",
                        format!(
                            "Transfer `{transfer_id}` has no retained job details, so it was not retried."
                        ),
                        transfer_id.to_owned(),
                        String::new(),
                    );
                    return Ok(self.projection());
                }
            }
        } else {
            None
        };
        let retried = self
            .transfer_queue
            .retry(transfer_id)
            .map_err(AppError::from_error)?;
        if retried {
            let shared_transport = if spec
                .as_ref()
                .is_some_and(|spec| spec.config().uses_plugin_provider())
            {
                self.sftp_ready_session_key()
                    .and_then(|session_key| self.sessions.get(session_key))
                    .and_then(|runtime| runtime.transport.clone())
            } else {
                None
            };
            let accepted = spec.is_some_and(|spec| {
                self.sftp_jobs.as_mut().is_some_and(|handle| {
                    handle.submit_with_transport(transfer_id.to_owned(), spec, shared_transport)
                })
            });
            if accepted {
                // Mark this exact task Running (do not let start_next() pick an
                // unrelated queued row); the worker's Progress message will
                // update totals from here.
                update_sftp_transfer_progress(&mut self.transfer_queue, transfer_id, 0, None);
                self.set_status_kind(
                    "transfer-requeued",
                    format!("Re-queued transfer `{transfer_id}` for another attempt."),
                    transfer_id.to_owned(),
                    String::new(),
                );
            } else {
                let _ = self
                    .transfer_queue
                    .fail(transfer_id, "transfer worker is unavailable".to_owned());
                self.set_status_kind(
                    "transfer-retry-failed",
                    format!(
                        "Could not retry transfer `{transfer_id}`: the transfer worker is unavailable."
                    ),
                    transfer_id.to_owned(),
                    String::new(),
                );
            }
        } else if status == TransferStatus::Failed {
            self.set_status_kind(
                "transfer-retries-exhausted",
                format!(
                    "Transfer `{transfer_id}` already used its {retry_count}/{max_retries} retries."
                ),
                transfer_id.to_owned(),
                format!("{retry_count}/{max_retries}"),
            );
        } else {
            self.set_status_kind(
                "transfer-not-failed",
                format!(
                    "Only failed transfers can be retried; `{transfer_id}` is {}.",
                    transfer_status_label(status)
                ),
                transfer_id.to_owned(),
                transfer_status_label(status).to_owned(),
            );
        }
        Ok(self.projection())
    }

    /// Cancels a transfer that is still in flight.
    pub fn cancel_sftp_transfer(&mut self, transfer_id: &str) -> AppResult<AppProjection> {
        let status = self.sftp_transfer_task(transfer_id)?.status;
        if matches!(
            status,
            TransferStatus::Completed | TransferStatus::Cancelled
        ) {
            self.set_status_kind(
                "transfer-already-terminal",
                format!(
                    "Transfer `{transfer_id}` is already {}, so it was not cancelled.",
                    transfer_status_label(status)
                ),
                transfer_id.to_owned(),
                transfer_status_label(status).to_owned(),
            );
            return Ok(self.projection());
        }
        self.transfer_queue
            .cancel(transfer_id)
            .map_err(AppError::from_error)?;
        // Also flip the worker's cancel flag so an in-flight F0 tree transfer
        // stops between items (single-file transfers finish their current file).
        if let Some(handle) = self.sftp_jobs.as_mut() {
            handle.cancel(transfer_id);
        }
        self.set_status_kind(
            "transfer-cancelled",
            format!("Cancelled transfer `{transfer_id}`."),
            transfer_id.to_owned(),
            String::new(),
        );
        Ok(self.projection())
    }

    /// Removes a transfer from the queue regardless of status.
    pub fn remove_sftp_transfer(&mut self, transfer_id: &str) -> AppResult<AppProjection> {
        let was_active = self
            .sftp_transfer_task(transfer_id)
            .map(|task| {
                matches!(
                    task.status,
                    TransferStatus::Queued | TransferStatus::Running | TransferStatus::Paused
                )
            })
            .unwrap_or(false);
        self.transfer_queue
            .remove(transfer_id)
            .map_err(AppError::from_error)?;
        if let Some(handle) = self.sftp_jobs.as_mut() {
            // Removing a still-active row must also stop its worker; otherwise
            // the transfer would keep writing with no row to report to.
            if was_active {
                handle.cancel(transfer_id);
            }
            handle.forget(transfer_id);
        }
        self.set_status_kind(
            "transfer-removed",
            format!("Removed transfer `{transfer_id}` from the queue."),
            transfer_id.to_owned(),
            String::new(),
        );
        Ok(self.projection())
    }

    /// Drops every completed transfer; returns how many were cleared.
    pub fn clear_completed_sftp_transfers(&mut self) -> AppResult<AppProjection> {
        let removed = self.transfer_queue.clear_completed();
        if removed == 0 {
            self.set_status_kind(
                "transfers-none-completed",
                "No completed transfers to clear.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "transfers-cleared",
                format!("Cleared {removed} completed transfer(s)."),
                removed.to_string(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    fn sftp_transfer_task(&self, transfer_id: &str) -> AppResult<&TransferTask> {
        self.transfer_queue
            .tasks
            .iter()
            .find(|task| task.id == transfer_id)
            .ok_or_else(|| AppError::new(format!("unknown transfer `{transfer_id}`")))
    }
}

/// One transfer-drawer row, ready for the Slint model.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransferRowData {
    pub id: String,
    pub direction_id: String,
    pub direction_text: String,
    /// The file name shown as the row title (source side of the transfer).
    pub file_name_text: String,
    pub source_text: String,
    pub destination_text: String,
    pub status_id: String,
    pub status_text: String,
    pub progress_text: String,
    /// `-1` when the total size is unknown.
    pub progress_percent: i32,
    pub error_text: String,
    pub retry_count: i32,
    pub max_retries: i32,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_retry: bool,
    pub can_cancel: bool,
    pub can_remove: bool,
    pub is_active: bool,
    pub is_failed: bool,
    pub is_completed: bool,
}

/// Aggregate queue counts for the drawer summary line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransferQueueCounts {
    pub total: usize,
    pub queued: usize,
    pub running: usize,
    pub paused: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
    /// queued + running + paused
    pub active: usize,
    /// failed tasks that still have retries left
    pub retryable: usize,
}

/// Pushes one F0 tree-progress event into its queue task.
///
/// The task is enqueued without a known total; the first progress event
/// upgrades it to the F0 pre-scan estimate (so the drawer can show a percent)
/// and promotes a queued task to running. Completion is decided by the final
/// [`TreeTransferReport`], not by progress, because Ask-policy conflicts and
/// item failures also end a transfer.
pub(crate) fn update_sftp_transfer_progress(
    queue: &mut TransferQueue,
    transfer_id: &str,
    bytes_done: u64,
    bytes_total: Option<u64>,
) -> bool {
    let Some(task) = queue.tasks.iter_mut().find(|task| task.id == transfer_id) else {
        return false;
    };
    if let Some(total) = bytes_total.filter(|total| *total > 0) {
        task.total_bytes = Some(total);
    }
    task.bytes_done = match task.total_bytes {
        Some(total) => bytes_done.min(total),
        None => bytes_done,
    };
    if task.status == TransferStatus::Queued {
        task.status = TransferStatus::Running;
    }
    true
}

/// Final queue state for a finished F0 tree transfer.
///
/// * cancelled transfers stay cancelled;
/// * item failures fail the task with the first reason;
/// * Ask-policy conflicts also fail the task — the N1 flow prompts the user
///   and re-runs with an explicit policy (overwrite/rename/skip).
pub(crate) fn queue_task_state_for_report(
    report: &TreeTransferReport,
) -> (TransferStatus, Option<String>) {
    if report.cancelled {
        return (TransferStatus::Cancelled, None);
    }
    if let Some((path, reason)) = report.failed.first() {
        return (
            TransferStatus::Failed,
            Some(format!(
                "{} item(s) failed; first: `{path}` ({reason})",
                report.failed.len()
            )),
        );
    }
    if !report.conflicts.is_empty() {
        return (
            TransferStatus::Failed,
            Some(format!(
                "{} name conflict(s); choose overwrite, rename or skip and retry",
                report.conflicts.len()
            )),
        );
    }
    // A conflict resolved with "Skip" re-runs the job with an explicit skip
    // policy and reports `completed = 0, skipped > 0`. Nothing was written, so
    // this must not become a fake "completed 0 B" row (BUG-12-1). Use the
    // terminal cancelled state so completed counts/clear-completed ignore it.
    if report.completed == 0 && report.failed.is_empty() && report.skipped > 0 {
        return (TransferStatus::Cancelled, None);
    }
    (TransferStatus::Completed, None)
}

/// Applies a finished F0 report to its queue task.
pub(crate) fn apply_sftp_tree_report(
    queue: &mut TransferQueue,
    transfer_id: &str,
    report: &TreeTransferReport,
) {
    // A single-file Rename conflict writes to a numbered sibling. Reflect the
    // actual destination in the queue row instead of showing the requested
    // path that was not written (BUG-12-3).
    if let Some(actual) = report.actual_destination.as_deref() {
        if let Some(task) = queue.tasks.iter_mut().find(|task| task.id == transfer_id) {
            task.destination_path = actual.to_owned();
        }
    }
    let (status, error) = queue_task_state_for_report(report);
    match status {
        TransferStatus::Completed => {
            // Item-denominated rows (move/delete) complete at 100 % of their
            // item counter; `report.bytes_transferred` is zero for them.
            let item_total = queue
                .tasks
                .iter()
                .find(|task| task.id == transfer_id)
                .and_then(|task| {
                    (task.progress_unit == ProgressUnit::Items)
                        .then_some(task.total_bytes.unwrap_or(task.bytes_done))
                });
            let done = item_total.unwrap_or(report.bytes_transferred);
            let _ = queue.complete(transfer_id, done);
        }
        TransferStatus::Cancelled => {
            let _ = queue.cancel(transfer_id);
        }
        TransferStatus::Failed => {
            let _ = queue.fail(transfer_id, error.unwrap_or_default());
        }
        TransferStatus::Queued | TransferStatus::Running | TransferStatus::Paused => {}
    }
}

/// Human-readable result of a finished tree transfer (legacy status channel).
pub(crate) fn tree_transfer_status_text(
    report: &TreeTransferReport,
    direction: TransferDirection,
    destination: &str,
) -> String {
    let verb = match direction {
        TransferDirection::Upload => "Uploaded",
        TransferDirection::Download => "Downloaded",
    };
    format!(
        "{verb} tree `{destination}` through SFTP: {} completed · {} skipped · {} failed · {} conflict(s) · {}.",
        report.completed,
        report.skipped,
        report.failed.len(),
        report.conflicts.len(),
        format_sftp_size(report.bytes_transferred)
    )
}

/// Builds one drawer row from a queue task.
fn transfer_row_data(task: &TransferTask) -> TransferRowData {
    let progress_percent = task.progress_percent();
    let status_id = transfer_status_label(task.status);
    TransferRowData {
        id: task.id.clone(),
        direction_id: transfer_direction_label(task.direction).to_owned(),
        direction_text: transfer_direction_label(task.direction).to_owned(),
        file_name_text: transfer_file_name(&task.source_path),
        source_text: task.source_path.clone(),
        destination_text: task.destination_path.clone(),
        status_id: status_id.to_owned(),
        status_text: status_id.to_owned(),
        progress_text: match task.progress_unit {
            ProgressUnit::Bytes => match progress_percent {
                Some(percent) => format!("{percent}%"),
                None => format_sftp_size(task.bytes_done),
            },
            // Move / delete batches: `bytes_done` and `total_bytes` are
            // top-level item counts. Show `done/total` instead of `-1%` or a
            // misleading `0 B`.
            ProgressUnit::Items => match task.total_bytes {
                Some(total) if total > 0 => {
                    format!("{}/{}", task.bytes_done.min(total), total)
                }
                _ => task.bytes_done.to_string(),
            },
        },
        progress_percent: progress_percent.map(i32::from).unwrap_or(-1),
        error_text: task.last_error.clone().unwrap_or_default(),
        retry_count: i32::from(task.retry_count),
        max_retries: i32::from(task.max_retries),
        can_pause: matches!(
            task.status,
            TransferStatus::Queued | TransferStatus::Running
        ),
        can_resume: task.status == TransferStatus::Paused,
        can_retry: task.status == TransferStatus::Failed && task.retry_count < task.max_retries,
        can_cancel: !matches!(
            task.status,
            TransferStatus::Completed | TransferStatus::Cancelled
        ),
        can_remove: true,
        is_active: matches!(
            task.status,
            TransferStatus::Queued | TransferStatus::Running | TransferStatus::Paused
        ),
        is_failed: task.status == TransferStatus::Failed,
        is_completed: task.status == TransferStatus::Completed,
    }
}

fn transfer_file_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_owned()
}

/// Slint callback id for an overwrite policy (`ask`/`overwrite`/`rename`/`skip`).
pub fn overwrite_policy_id(policy: OverwritePolicy) -> &'static str {
    match policy {
        OverwritePolicy::Ask => "ask",
        OverwritePolicy::Overwrite => "overwrite",
        OverwritePolicy::Rename => "rename",
        OverwritePolicy::Skip => "skip",
    }
}

/// Parses the overwrite policy id sent by the conflict dialog callbacks.
/// `overwrite-all` is accepted as an alias so a "apply to all" choice can reuse
/// the same channel.
pub fn overwrite_policy_from_id(id: &str) -> Option<OverwritePolicy> {
    match id.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "ask" => Some(OverwritePolicy::Ask),
        "overwrite" | "overwrite-all" => Some(OverwritePolicy::Overwrite),
        "rename" => Some(OverwritePolicy::Rename),
        "skip" | "skip-all" => Some(OverwritePolicy::Skip),
        _ => None,
    }
}

/// Display label for an overwrite policy (conflict dialog radio labels).
pub fn overwrite_policy_label(policy: OverwritePolicy) -> &'static str {
    match policy {
        OverwritePolicy::Ask => "Ask",
        OverwritePolicy::Overwrite => "Overwrite",
        OverwritePolicy::Rename => "Rename",
        OverwritePolicy::Skip => "Skip",
    }
}

pub(crate) fn transfer_direction_label(direction: TransferDirection) -> &'static str {
    match direction {
        TransferDirection::Upload => "upload",
        TransferDirection::Download => "download",
    }
}

pub(crate) fn transfer_status_label(status: TransferStatus) -> &'static str {
    match status {
        TransferStatus::Queued => "queued",
        TransferStatus::Running => "running",
        TransferStatus::Paused => "paused",
        TransferStatus::Completed => "completed",
        TransferStatus::Failed => "failed",
        TransferStatus::Cancelled => "cancelled",
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use yshell_sftp::{
        OverwritePolicy, TransferDirection, TransferQueue, TransferStatus, TreeTransferReport,
    };

    use super::{
        apply_sftp_tree_report, overwrite_policy_from_id, overwrite_policy_id,
        queue_task_state_for_report, tree_transfer_status_text, update_sftp_transfer_progress,
        AppRuntime,
    };

    fn runtime() -> (tempfile::TempDir, AppRuntime) {
        let temp = tempdir().expect("tempdir");
        let runtime = AppRuntime::new(temp.path().to_path_buf()).expect("runtime");
        (temp, runtime)
    }

    #[test]
    fn overwrite_policy_ids_round_trip_for_the_conflict_dialog() {
        for policy in [
            OverwritePolicy::Ask,
            OverwritePolicy::Overwrite,
            OverwritePolicy::Rename,
            OverwritePolicy::Skip,
        ] {
            assert_eq!(
                overwrite_policy_from_id(overwrite_policy_id(policy)),
                Some(policy)
            );
        }
        assert_eq!(
            overwrite_policy_from_id("overwrite-all"),
            Some(OverwritePolicy::Overwrite)
        );
        assert_eq!(
            overwrite_policy_from_id(" Overwrite "),
            Some(OverwritePolicy::Overwrite)
        );
        assert_eq!(overwrite_policy_from_id("nope"), None);
    }

    #[test]
    fn queue_rows_and_counts_track_pause_resume_retry_and_remove() {
        let (_temp, mut runtime) = runtime();
        let first = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/report.txt".to_owned(),
            "/srv/report.txt".to_owned(),
            Some(100),
        );
        let second = runtime.enqueue_sftp_transfer(
            TransferDirection::Download,
            "/srv/logs/app.log".to_owned(),
            "/local/app.log".to_owned(),
            None,
        );
        // A real failed job retains its spec in the worker handle so Retry can
        // submit it again with the same id (BUG-12-2).
        let spec = crate::sftp_jobs::SftpJobSpec::UploadFile {
            config: yshell_ssh::SshConnectionConfig::new(
                "127.0.0.1",
                1,
                yshell_ssh::AuthMethod::Password {
                    username: "test".to_owned(),
                    password: String::new(),
                },
            ),
            local: std::path::PathBuf::from("/local/report.txt"),
            remote: "/srv/report.txt".to_owned(),
            options: yshell_sftp::TreeTransferOptions::default(),
        };
        let (tx, rx) = std::sync::mpsc::channel::<crate::sftp_jobs::SftpJob>();
        let mut handle = crate::sftp_jobs::SftpJobHandle::with_limiter(
            tx,
            std::sync::Arc::new(crate::sftp_jobs::TransferLimiter::new(1)),
        );
        assert!(handle.submit(first.clone(), spec.clone()));
        runtime.sftp_jobs = Some(handle);

        // Newest first. `enqueue` starts the next queued task, so both tasks
        // are running while the (synchronous) UI thread is not blocked in a
        // transfer.
        let rows = runtime.sftp_transfer_rows();
        assert_eq!(rows[0].id, second);
        assert_eq!(rows[0].status_id, "running");
        assert_eq!(rows[0].file_name_text, "app.log");
        assert_eq!(rows[0].progress_text, "0 B");
        assert_eq!(rows[0].progress_percent, -1);
        assert_eq!(rows[1].id, first);
        assert_eq!(rows[1].status_id, "running");
        assert!(rows[1].is_active);
        assert!(rows[1].can_pause);
        assert!(!rows[1].can_retry);

        runtime.pause_sftp_transfer(&first).expect("pause");
        let paused = runtime.sftp_transfer_rows();
        assert_eq!(paused[1].status_id, "paused");
        assert!(paused[1].can_resume);
        assert!(!paused[1].can_pause);
        assert_eq!(runtime.sftp_transfer_counts().paused, 1);
        assert_eq!(runtime.sftp_transfer_counts().active, 2);

        runtime.resume_sftp_transfer(&first).expect("resume");
        assert_eq!(runtime.sftp_transfer_rows()[1].status_id, "running");

        runtime.fail_sftp_transfer(&first, "network".to_owned());
        let failed = runtime.sftp_transfer_rows();
        assert!(failed[1].is_failed);
        assert!(failed[1].can_retry);
        assert!(failed[1].can_cancel);
        assert_eq!(failed[1].error_text, "network");
        assert_eq!(runtime.sftp_transfer_counts().failed, 1);
        assert_eq!(runtime.sftp_transfer_counts().retryable, 1);

        runtime.retry_sftp_transfer(&first).expect("retry");
        assert_eq!(runtime.sftp_transfer_rows()[1].status_id, "running");
        // The retry really resubmitted the original spec to the worker; it did
        // not just flip the queue state to Running.
        let submitted: Vec<_> = rx.try_iter().collect();
        assert_eq!(submitted.len(), 2);
        assert_eq!(submitted[1].id, first);
        assert_eq!(submitted[1].spec, spec);

        runtime
            .remove_sftp_transfer(&second)
            .expect("remove queued");
        assert_eq!(runtime.sftp_transfer_counts().total, 1);

        runtime.cancel_sftp_transfer(&first).expect("cancel");
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");
        // Cancelled rows stay removable but are not retryable.
        assert!(runtime.sftp_transfer_rows()[0].can_remove);
        assert!(!runtime.sftp_transfer_rows()[0].can_retry);
        assert!(runtime.remove_sftp_transfer("sftp-transfer-404").is_err());
    }

    #[test]
    fn retry_without_a_retained_spec_refuses_and_keeps_the_row_failed() {
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/report.txt".to_owned(),
            "/srv/report.txt".to_owned(),
            Some(100),
        );
        runtime.fail_sftp_transfer(&id, "network".to_owned());
        let projection = runtime.retry_sftp_transfer(&id).expect("retry");
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "failed");
        assert!(projection
            .status_kind
            .contains("transfer-retry-unavailable"));
        assert!(runtime.status_text.contains("no retained job details"));
        assert_eq!(runtime.sftp_transfer_counts().failed, 1);
    }

    #[test]
    fn clear_completed_reports_how_many_rows_disappeared() {
        let (_temp, mut runtime) = runtime();
        // The legacy summary row stays empty until a task exists.
        assert!(
            runtime
                .clear_completed_sftp_transfers()
                .expect("clear")
                .transfer_queue_empty
        );

        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "a".to_owned(),
            "/srv/a".to_owned(),
            Some(1),
        );
        runtime.complete_sftp_transfer(&id, 1);
        let projection = runtime.clear_completed_sftp_transfers().expect("clear");
        assert!(projection.transfer_queue_empty);
        assert_eq!(runtime.sftp_transfer_counts().total, 0);
        assert!(runtime.status_text.contains("Cleared 1 completed transfer"));
    }

    #[test]
    fn tree_progress_upgrades_the_total_and_promotes_a_queued_task() {
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/tree".to_owned(),
            "/srv/tree".to_owned(),
            None,
        );
        assert!(update_sftp_transfer_progress(
            &mut runtime.transfer_queue,
            &id,
            40,
            Some(100)
        ));
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert_eq!(row.status_id, "running");
        assert_eq!(row.progress_text, "40%");
        assert_eq!(row.progress_percent, 40);
        // A later event cannot exceed the pre-scan estimate.
        update_sftp_transfer_progress(&mut runtime.transfer_queue, &id, 130, Some(100));
        assert_eq!(runtime.sftp_transfer_rows()[0].progress_percent, 100);
        assert!(!update_sftp_transfer_progress(
            &mut runtime.transfer_queue,
            "missing",
            1,
            None
        ));
    }

    #[test]
    fn tree_reports_map_to_queue_state() {
        let mut report = TreeTransferReport {
            completed: 3,
            bytes_transferred: 1024,
            ..TreeTransferReport::default()
        };
        assert_eq!(
            queue_task_state_for_report(&report),
            (TransferStatus::Completed, None)
        );

        report
            .failed
            .push(("/srv/x".to_owned(), "permission denied".to_owned()));
        let (status, error) = queue_task_state_for_report(&report);
        assert_eq!(status, TransferStatus::Failed);
        assert!(error.expect("reason").contains("permission denied"));

        let conflicts = TreeTransferReport {
            conflicts: vec!["/srv/a".to_owned(), "/srv/b".to_owned()],
            ..TreeTransferReport::default()
        };
        let (status, error) = queue_task_state_for_report(&conflicts);
        assert_eq!(status, TransferStatus::Failed);
        assert!(error.expect("reason").contains("2 name conflict"));

        // Conflict resolved with Skip: nothing was written, so a skipped-only
        // report must not count as a completed 0 B transfer (BUG-12-1).
        let skipped = TreeTransferReport {
            skipped: 1,
            ..TreeTransferReport::default()
        };
        assert_eq!(
            queue_task_state_for_report(&skipped),
            (TransferStatus::Cancelled, None)
        );

        let cancelled = TreeTransferReport {
            cancelled: true,
            ..TreeTransferReport::default()
        };
        assert_eq!(
            queue_task_state_for_report(&cancelled),
            (TransferStatus::Cancelled, None)
        );
    }

    #[test]
    fn applying_a_tree_report_updates_the_queue_task() {
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/tree".to_owned(),
            "/srv/tree".to_owned(),
            None,
        );

        let report = TreeTransferReport {
            completed: 2,
            skipped: 1,
            bytes_transferred: 4096,
            ..TreeTransferReport::default()
        };
        apply_sftp_tree_report(&mut runtime.transfer_queue, &id, &report);
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert!(row.is_completed);
        assert_eq!(row.progress_text, "4.0 KB");

        // A single-file Rename conflict reports the actual numbered sibling;
        // the queue row must show what was really written (BUG-12-3).
        let renamed = TreeTransferReport {
            completed: 1,
            bytes_transferred: 52,
            actual_destination: Some("/srv/tree (1).txt".to_owned()),
            ..TreeTransferReport::default()
        };
        apply_sftp_tree_report(&mut runtime.transfer_queue, &id, &renamed);
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert!(row.is_completed);
        assert_eq!(row.destination_text, "/srv/tree (1).txt");

        let failing = TreeTransferReport {
            failed: vec![("/srv/tree/a".to_owned(), "io".to_owned())],
            bytes_transferred: 10,
            ..TreeTransferReport::default()
        };
        apply_sftp_tree_report(&mut runtime.transfer_queue, &id, &failing);
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert!(row.is_failed);
        assert!(row.can_retry);
        assert!(row.error_text.contains("/srv/tree/a"));

        let cancelled = TreeTransferReport {
            cancelled: true,
            ..TreeTransferReport::default()
        };
        apply_sftp_tree_report(&mut runtime.transfer_queue, &id, &cancelled);
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");
    }

    #[test]
    fn tree_status_text_counts_every_outcome() {
        let report = TreeTransferReport {
            completed: 4,
            skipped: 2,
            failed: vec![("/srv/a".to_owned(), "x".to_owned())],
            conflicts: vec!["/srv/b".to_owned()],
            bytes_transferred: 2048,
            cancelled: false,
            skipped_items: Vec::new(),
            actual_destination: None,
        };
        let text = tree_transfer_status_text(&report, TransferDirection::Download, "/local/dir");
        assert!(text.contains("Downloaded tree `/local/dir`"));
        assert!(text.contains("4 completed"));
        assert!(text.contains("2 skipped"));
        assert!(text.contains("1 failed"));
        assert!(text.contains("1 conflict"));
        assert!(text.contains("2.0 KB"));
    }

    #[test]
    fn progress_events_for_unknown_tasks_are_ignored() {
        let mut queue = TransferQueue::default();
        assert!(!update_sftp_transfer_progress(
            &mut queue, "missing", 5, None
        ));
        assert!(queue.tasks.is_empty());
    }

    #[test]
    fn move_and_delete_rows_show_item_progress_instead_of_unknown_bytes() {
        let (_temp, mut runtime) = runtime();
        let items = runtime.enqueue_sftp_transfer(
            TransferDirection::Download,
            "/srv/a".to_owned(),
            "/srv/dst/a".to_owned(),
            None,
        );
        runtime.mark_transfer_progress_unit(&items, yshell_sftp::ProgressUnit::Items);
        update_sftp_transfer_progress(&mut runtime.transfer_queue, &items, 2, Some(10));
        let row = runtime
            .sftp_transfer_rows()
            .into_iter()
            .find(|row| row.id == items)
            .expect("items row");
        assert_eq!(row.progress_text, "2/10");
        assert_eq!(row.progress_percent, 20);
        assert!(!row.progress_text.contains(" B"));

        // Byte-counted rows keep the existing percent / human-size text.
        let bytes = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/b.bin".to_owned(),
            "/srv/b.bin".to_owned(),
            None,
        );
        update_sftp_transfer_progress(&mut runtime.transfer_queue, &bytes, 65536, Some(131072));
        let row = runtime
            .sftp_transfer_rows()
            .into_iter()
            .find(|row| row.id == bytes)
            .expect("bytes row");
        assert_eq!(row.progress_text, "50%");
        assert_eq!(row.progress_percent, 50);

        // Paused item row keeps its count; completion still reads 100%.
        runtime.pause_sftp_transfer(&items).expect("pause");
        let completed = runtime
            .sftp_transfer_rows()
            .into_iter()
            .find(|row| row.id == items)
            .expect("items row");
        assert_eq!(completed.progress_text, "2/10");
        assert!(completed.can_resume);

        // Completing an item-denominated row lands on total/total (100 %),
        // not on `report.bytes_transferred` (always 0 for move/delete).
        apply_sftp_tree_report(
            &mut runtime.transfer_queue,
            &items,
            &TreeTransferReport {
                completed: 1,
                ..TreeTransferReport::default()
            },
        );
        let completed = runtime
            .sftp_transfer_rows()
            .into_iter()
            .find(|row| row.id == items)
            .expect("items row");
        assert_eq!(completed.status_id, "completed");
        assert_eq!(completed.progress_text, "10/10");
        assert_eq!(completed.progress_percent, 100);
    }

    #[test]
    fn bulk_pause_resume_cancel_and_remove_reach_the_in_flight_job_gates() {
        let (_temp, mut runtime) = runtime();
        let first = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/a.bin".to_owned(),
            "/srv/a.bin".to_owned(),
            Some(10),
        );
        let second = runtime.enqueue_sftp_transfer(
            TransferDirection::Download,
            "/srv/b.bin".to_owned(),
            "/local/b.bin".to_owned(),
            None,
        );
        let spec = crate::sftp_jobs::SftpJobSpec::UploadFile {
            config: yshell_ssh::SshConnectionConfig::new(
                "127.0.0.1",
                1,
                yshell_ssh::AuthMethod::Agent {
                    username: "test".to_owned(),
                },
            ),
            local: std::path::PathBuf::from("/local/a.bin"),
            remote: "/srv/a.bin".to_owned(),
            options: yshell_sftp::TreeTransferOptions::default(),
        };
        let (tx, rx) = std::sync::mpsc::channel::<crate::sftp_jobs::SftpJob>();
        let mut handle = crate::sftp_jobs::SftpJobHandle::with_limiter(
            tx,
            std::sync::Arc::new(crate::sftp_jobs::TransferLimiter::new(2)),
        );
        assert!(handle.submit(first.clone(), spec.clone()));
        assert!(handle.submit(second.clone(), spec));
        runtime.sftp_jobs = Some(handle);
        let jobs: Vec<_> = rx.try_iter().collect();
        assert_eq!(jobs.len(), 2);
        assert!(jobs.iter().all(|job| !job.gate.is_paused()));

        // Bulk pause must park *every* active job, not only flip queue rows.
        let paused = runtime.pause_all_sftp_transfers();
        assert!(paused.status_kind.contains("transfers-paused-all"));
        assert!(jobs.iter().all(|job| job.gate.is_paused()));
        assert_eq!(runtime.sftp_transfer_counts().paused, 2);

        // Bulk resume wakes the same gates again and returns the rows to
        // running (start_next promotes both resumed tasks).
        let resumed = runtime.resume_all_sftp_transfers();
        assert!(resumed.status_kind.contains("transfers-resumed-all"));
        assert!(jobs.iter().all(|job| !job.gate.is_paused()));
        assert_eq!(runtime.sftp_transfer_counts().running, 2);

        // Row cancel flips the worker gate's cancel state (and wakes a pause).
        runtime.cancel_sftp_transfer(&first).expect("cancel");
        assert!(jobs[0].gate.is_cancelled());
        assert!(!jobs[1].gate.is_cancelled());

        // Removing a still-active row must also stop its worker instead of
        // leaving an orphan transfer running with no row to report to.
        runtime
            .remove_sftp_transfer(&second)
            .expect("remove active");
        assert!(jobs[1].gate.is_cancelled());
        assert_eq!(runtime.sftp_transfer_counts().total, 1);
    }

    fn upload_spec(local: &str, remote: &str) -> crate::sftp_jobs::SftpJobSpec {
        crate::sftp_jobs::SftpJobSpec::UploadFile {
            config: yshell_ssh::SshConnectionConfig::new(
                "127.0.0.1",
                1,
                yshell_ssh::AuthMethod::Agent {
                    username: "test".to_owned(),
                },
            ),
            local: std::path::PathBuf::from(local),
            remote: remote.to_owned(),
            options: yshell_sftp::TreeTransferOptions::default(),
        }
    }

    /// Attaches a raw worker handle (no worker threads) so tests can inspect
    /// the jobs the runtime submits and inject worker messages directly.
    fn attach_raw_handle(
        runtime: &mut AppRuntime,
        id: &str,
        spec: crate::sftp_jobs::SftpJobSpec,
    ) -> std::sync::mpsc::Receiver<crate::sftp_jobs::SftpJob> {
        let (tx, rx) = std::sync::mpsc::channel::<crate::sftp_jobs::SftpJob>();
        let mut handle = crate::sftp_jobs::SftpJobHandle::with_limiter(
            tx,
            std::sync::Arc::new(crate::sftp_jobs::TransferLimiter::new(1)),
        );
        assert!(handle.submit(id.to_owned(), spec));
        runtime.sftp_jobs = Some(handle);
        rx
    }

    #[test]
    fn late_failed_or_completed_after_cancel_never_overwrites_terminal_rows() {
        use crate::sftp_jobs::{SftpJobMessage, SftpJobOutcome};
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/a.bin".to_owned(),
            "/srv/a.bin".to_owned(),
            Some(100),
        );
        let rx = attach_raw_handle(&mut runtime, &id, upload_spec("/local/a.bin", "/srv/a.bin"));
        let job = rx.try_recv().expect("initial submission");
        runtime.cancel_sftp_transfer(&id).expect("cancel");
        assert!(job.gate.is_cancelled());
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");

        // A genuine I/O error races the cancel: the late Failed must not turn
        // the cancelled row into failed (or attach an error text).
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Finished {
            id: id.clone(),
            outcome: SftpJobOutcome::Failed {
                reason: "connection reset by peer".to_owned(),
                report: None,
            },
        });
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert_eq!(
            row.status_id, "cancelled",
            "late Failed overwrote cancelled"
        );
        assert!(!row.is_failed);
        assert!(
            row.error_text.is_empty(),
            "late error leaked: {}",
            row.error_text
        );

        // A late Completed (the copy finished just as the user cancelled) must
        // not flip the cancelled row to completed either.
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Finished {
            id: id.clone(),
            outcome: SftpJobOutcome::Completed(TreeTransferReport {
                completed: 1,
                bytes_transferred: 100,
                ..TreeTransferReport::default()
            }),
        });
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");
        assert!(runtime.transfer_queue.tasks[0].last_error.is_none());

        // Late progress from the racing worker is ignored for terminal rows.
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Progress {
            id: id.clone(),
            bytes_done: 88,
            bytes_total: 100,
        });
        assert_eq!(runtime.sftp_transfer_rows()[0].progress_percent, 0);

        // The other direction: a completed row ignores a late Failed too.
        let done = runtime.enqueue_sftp_transfer(
            TransferDirection::Download,
            "/srv/b.bin".to_owned(),
            "/local/b.bin".to_owned(),
            Some(10),
        );
        runtime.complete_sftp_transfer(&done, 10);
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Finished {
            id: done.clone(),
            outcome: SftpJobOutcome::Failed {
                reason: "late failure".to_owned(),
                report: None,
            },
        });
        let done_row = runtime
            .sftp_transfer_rows()
            .into_iter()
            .find(|row| row.id == done)
            .expect("completed row");
        assert!(done_row.is_completed);
        assert!(!done_row.is_failed);
        assert!(done_row.error_text.is_empty());
    }

    #[test]
    fn parked_message_records_state_and_resume_resubmits_from_the_saved_offset() {
        use crate::sftp_jobs::{JobResumeState, SftpJobMessage};
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/a.bin".to_owned(),
            "/srv/a.bin".to_owned(),
            Some(100),
        );
        let rx = attach_raw_handle(&mut runtime, &id, upload_spec("/local/a.bin", "/srv/a.bin"));
        let first_job = rx.try_recv().expect("initial submission");
        runtime.pause_sftp_transfer(&id).expect("pause");
        assert!(first_job.gate.is_paused());
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "paused");

        // The worker observed the pause at 40 % and released its thread: it
        // sends a non-terminal Parked carrying the resume state.
        let state = JobResumeState {
            resume_offset: 40,
            part_paths: vec!["/srv/a.bin.yshell-part-sftp-transfer-1".to_owned()],
            ..JobResumeState::default()
        };
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Parked {
            id: id.clone(),
            report: TreeTransferReport {
                bytes_transferred: 40,
                ..TreeTransferReport::default()
            },
            resume_state: std::sync::Arc::new(state),
        });
        let row = runtime.sftp_transfer_rows()[0].clone();
        assert_eq!(row.status_id, "paused", "Parked must stay non-terminal");
        assert_eq!(row.progress_percent, 40);
        assert!(runtime.sftp_jobs.as_ref().is_some_and(|h| h.is_parked(&id)));
        assert!(
            rx.try_recv().is_err(),
            "Parked alone must not submit a new job"
        );

        // Resuming re-submits the original spec with the saved state, and the
        // row returns to running.
        runtime.resume_sftp_transfer(&id).expect("resume");
        let resumed = rx.try_recv().expect("resumed submission");
        assert_eq!(resumed.id, id);
        let resume = resumed.resume.as_ref().expect("resume state attached");
        assert_eq!(resume.resume_offset, 40);
        assert_eq!(
            resume.part_paths,
            vec!["/srv/a.bin.yshell-part-sftp-transfer-1".to_owned()]
        );
        assert!(!runtime.sftp_jobs.as_ref().unwrap().is_parked(&id));
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "running");
    }

    #[test]
    fn parked_message_arriving_after_an_early_resume_is_resubmitted_immediately() {
        use crate::sftp_jobs::{JobResumeState, SftpJobMessage};
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/a.bin".to_owned(),
            "/srv/a.bin".to_owned(),
            Some(100),
        );
        let rx = attach_raw_handle(&mut runtime, &id, upload_spec("/local/a.bin", "/srv/a.bin"));
        let first_job = rx.try_recv().expect("initial submission");
        runtime.pause_sftp_transfer(&id).expect("pause");
        assert!(first_job.gate.is_paused());

        // The user clicks Resume before the Parked message reaches the Host:
        // the pause flag is cleared in place and the row is running again.
        runtime.resume_sftp_transfer(&id).expect("early resume");
        assert!(!first_job.gate.is_paused());
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "running");

        // The worker had already unwound and its Parked message now arrives.
        // The Host must notice the row is no longer paused and submit the
        // resumed job from the state instead of leaving it stuck in parked.
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Parked {
            id: id.clone(),
            report: TreeTransferReport {
                bytes_transferred: 25,
                ..TreeTransferReport::default()
            },
            resume_state: std::sync::Arc::new(JobResumeState {
                resume_offset: 25,
                ..JobResumeState::default()
            }),
        });
        let resubmitted = rx
            .try_recv()
            .expect("Parked after early resume must resubmit");
        assert_eq!(resubmitted.id, id);
        assert_eq!(
            resubmitted.resume.as_ref().map(|state| state.resume_offset),
            Some(25)
        );
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "running");
        assert!(!runtime.sftp_jobs.as_ref().unwrap().is_parked(&id));
    }

    #[test]
    fn parked_message_for_a_cancelled_row_is_discarded_not_resumed() {
        use crate::sftp_jobs::{JobResumeState, SftpJobMessage};
        let (_temp, mut runtime) = runtime();
        let id = runtime.enqueue_sftp_transfer(
            TransferDirection::Upload,
            "/local/a.bin".to_owned(),
            "/srv/a.bin".to_owned(),
            Some(100),
        );
        let rx = attach_raw_handle(&mut runtime, &id, upload_spec("/local/a.bin", "/srv/a.bin"));
        let _first_job = rx.try_recv().expect("initial submission");
        runtime.pause_sftp_transfer(&id).expect("pause");
        runtime.cancel_sftp_transfer(&id).expect("cancel");
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");

        // The in-flight Parked message arrives after the cancel: it must not
        // leave a dormant parked job behind, and nothing is resubmitted.
        let _ = runtime.apply_sftp_job_message(SftpJobMessage::Parked {
            id: id.clone(),
            report: TreeTransferReport {
                bytes_transferred: 10,
                ..TreeTransferReport::default()
            },
            resume_state: std::sync::Arc::new(JobResumeState {
                resume_offset: 10,
                ..JobResumeState::default()
            }),
        });
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");
        assert!(!runtime.sftp_jobs.as_ref().unwrap().is_parked(&id));
        assert!(rx.try_recv().is_err(), "a cancelled row must not resubmit");
        // Resuming a cancelled row is refused by the queue state.
        runtime.resume_sftp_transfer(&id).expect("resume refused");
        assert!(rx.try_recv().is_err());
        assert_eq!(runtime.sftp_transfer_rows()[0].status_id, "cancelled");
    }
}

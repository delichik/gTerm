//! Sessions Manager: Host-authoritative "Connect All" for saved sessions.
//!
//! "Connect All" is not a Shell-side fan-out. The Host iterates the saved
//! sessions in scope (all saved sessions, or only those matching the active
//! saved-session search filter — exactly the rows the Sessions Manager shows),
//! skips sessions that are already open in a tab, and starts each remaining
//! saved session through the normal saved-session open path
//! (`open_saved_session_in_new_tab`) so the usual connect-job / prompt /
//! host-key pipeline applies unchanged.
//!
//! ## Live summary reconciliation (BUG-D1)
//!
//! `connect_all_summary_text` is **not** a frozen submission-time snapshot.
//! The Host remembers the last batch's scope label + target saved-profile ids
//! ([`ConnectAllBatch`]) and derives the summary on every projection from the
//! same live [`SavedSessionStatusRow`]s the manager rows show:
//!
//! `connected` / `connecting` / `failed` / `needs authentication` /
//! `disconnected` / `not connected`, plus the failing/N-A session names with
//! their real reasons. As async connect jobs settle (e.g. `TCP refused`), the
//! next projection moves that target from `connecting` to `failed` and the
//! summary counts follow. An already-open tab is never counted as a healthy
//! "already open": a failed, disconnected or needs-auth existing tab is
//! counted under its real state.
//!
//! Per-session *submission-time* failures (open error, interactive
//! password/host-key prompt needed, connect job worker unavailable) have no
//! settled runtime state yet (or only a half-armed prompt), so they are kept
//! in `connect_all_failures` as an honest `failed` / `needs-auth` row with a
//! reason; those entries are cleared per target when a batch runs or when the
//! saved session is opened manually. One failing session never aborts the
//! batch.

use super::sessions::collect_session_profiles;
use super::*;
use crate::session_runtime::SessionSource;
use yshell_config::SessionProfile;
use yshell_core::SessionState;

/// One saved session's live connection status, projected to the Sessions
/// Manager so each session row can show real state instead of a fabricated
/// "connected" badge.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedSessionStatusRow {
    /// Saved-session profile id (matches `SessionTreeRow.id` for session rows).
    pub session_id: String,
    /// `connected` / `connecting` / `failed` / `needs-auth` / `disconnected` /
    /// `idle` (stable ids; the Shell localizes them).
    pub state_text: String,
    /// Failure detail for `failed` / `needs-auth` rows; empty otherwise.
    pub error_text: String,
}

impl SavedSessionStatusRow {
    fn new(session_id: &str, state_text: &str, error_text: impl Into<String>) -> Self {
        Self {
            session_id: session_id.to_owned(),
            state_text: state_text.to_owned(),
            error_text: error_text.into(),
        }
    }
}

/// Metadata of the most recent Connect All batch: its scope label and the
/// exact saved profiles it targeted. `connect_all_summary_text` is derived
/// from the live status rows over these targets so it reconciles as async
/// connect jobs settle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectAllBatch {
    pub(crate) scope_text: String,
    pub(crate) target_ids: Vec<String>,
}

/// Submission-time Connect All failure for one saved profile that has no
/// settled runtime state to report yet (open error before a tab/runtime
/// exists, interactive auth needed, connect worker unavailable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectAllFailure {
    /// `failed` or `needs-auth`.
    pub(crate) state_text: &'static str,
    pub(crate) reason: String,
}

fn status_rank(state_text: &str) -> u8 {
    match state_text {
        "connected" => 5,
        "connecting" => 4,
        "failed" | "needs-auth" => 3,
        "disconnected" => 2,
        _ => 1,
    }
}

impl AppRuntime {
    /// Connect every saved session currently visible under the saved-session
    /// search filter (all saved sessions when the search is empty).
    ///
    /// Returns `Err` only when there is nothing to connect. Individual session
    /// failures never abort the batch: the returned projection reports the
    /// live per-session state breakdown in `connect_all_summary_text` and
    /// per-session state in `saved_session_status_rows`.
    pub fn connect_all_saved_sessions(&mut self) -> AppResult<AppProjection> {
        let query = self.session_search_query.trim().to_owned();
        let profiles = self.filtered_saved_session_profiles();
        if profiles.is_empty() {
            return Err(AppError::new(if query.is_empty() {
                "no saved sessions are available to connect".to_owned()
            } else {
                format!("no saved sessions match `{query}`")
            }));
        }
        let scope = if query.is_empty() {
            "all saved sessions".to_owned()
        } else {
            format!("saved sessions matching `{query}`")
        };
        Ok(self.connect_saved_sessions_batch(profiles, &scope))
    }

    /// Connect every saved session inside one folder subtree (folder-scoped
    /// Connect All). Same honest per-session outcome accounting as
    /// [`Self::connect_all_saved_sessions`].
    pub fn connect_saved_folder_sessions(&mut self, folder_id: &str) -> AppResult<AppProjection> {
        let (folder_name, profiles) = {
            let folder = self.config_document.find_folder(folder_id).ok_or_else(|| {
                AppError::new(format!(
                    "saved-session folder `{folder_id}` was not found in the saved-session tree"
                ))
            })?;
            let mut profiles = folder.sessions.clone();
            collect_session_profiles(&folder.folders, &mut profiles);
            (folder.name.clone(), profiles)
        };
        if profiles.is_empty() {
            return Err(AppError::new(format!(
                "saved-session folder `{folder_name}` has no saved sessions to connect"
            )));
        }
        let scope = format!("saved sessions in folder `{folder_name}`");
        Ok(self.connect_saved_sessions_batch(profiles, &scope))
    }

    /// Shared Connect All batch: never aborts on one session failure.
    ///
    /// No outcome counts are frozen here: the batch records its targets and
    /// lets `connect_all_live_summary_text` derive the summary from the live
    /// status rows on every projection.
    fn connect_saved_sessions_batch(
        &mut self,
        profiles: Vec<SessionProfile>,
        scope: &str,
    ) -> AppProjection {
        self.connect_all_sequence = self.connect_all_sequence.saturating_add(1);
        self.connect_all_batch = Some(ConnectAllBatch {
            scope_text: scope.to_owned(),
            target_ids: profiles.iter().map(|profile| profile.id.clone()).collect(),
        });
        for profile in &profiles {
            self.connect_all_failures.remove(&profile.id);
        }
        for profile in &profiles {
            // Already open in a tab: do not duplicate the tab. The summary is
            // derived from the live status rows, so an already-open failed /
            // disconnected / needs-auth tab is counted under that real state,
            // not as a healthy "already open".
            if self.saved_session_is_open_in_tab(&profile.id) {
                continue;
            }
            let before_password_prompt = self.pending_password_prompt.is_some();
            let before_host_key_prompt = self.pending_host_key_prompt.is_some();
            let result = self.open_saved_session_in_new_tab(&profile.id);
            let password_prompt = self
                .pending_password_prompt
                .as_ref()
                .is_some_and(|prompt| prompt.profile_id == profile.id);
            let new_host_key_prompt =
                !before_host_key_prompt && self.pending_host_key_prompt.is_some();
            let opened = self.saved_session_is_open_in_tab(&profile.id);
            // A synchronous connect (unit-test / in-process path) that failed
            // before returning leaves a Failed runtime bound to the tab; record
            // it as a failed submission (the live row reports the real runtime
            // error). Async connect jobs return with state Connecting and
            // report failures later via the normal connect-job drain / live
            // status rows.
            let immediate_failure = if opened {
                self.saved_session_immediate_failure(&profile.id)
            } else {
                None
            };

            // Submission-time outcome: `Some((state_id, honest reason))` only
            // when the attempt did not start a connection that the live
            // runtime state will report. `needs-auth` is not "failed": the
            // saved session needs the user to authenticate interactively.
            let failure: Option<(&'static str, String)> = match result {
                Err(error) => Some(("failed", error.message)),
                Ok(_) if !opened && password_prompt => {
                    // Do not leave a half-armed password prompt behind for a
                    // batch; report the session honestly as needing auth.
                    if !before_password_prompt {
                        self.pending_password_prompt = None;
                    }
                    Some((
                        "needs-auth",
                        "requires interactive authentication".to_owned(),
                    ))
                }
                Ok(_) if !opened && new_host_key_prompt => {
                    if !before_host_key_prompt {
                        self.pending_host_key_prompt = None;
                    }
                    Some(("needs-auth", "host key confirmation is required".to_owned()))
                }
                Ok(_) if !opened => Some(("failed", "connection did not start".to_owned())),
                Ok(_) => immediate_failure.map(|reason| ("failed", reason)),
            };
            if let Some((state_text, reason)) = failure {
                self.connect_all_failures
                    .insert(profile.id.clone(), ConnectAllFailure { state_text, reason });
            }
        }
        // Derive the status line from the same live rows the manager shows.
        let status_rows = self.saved_session_status_rows();
        let summary = self.connect_all_live_summary_text(&status_rows);
        let (active, failed) = self.connect_all_activity_counts(&status_rows);
        self.set_status_kind(
            "sessions-connect-all",
            summary,
            active.to_string(),
            failed.to_string(),
        );
        self.projection()
    }

    /// Derive the Connect All summary line from the live per-session status
    /// rows over the last batch's targets. Empty before any batch has run.
    ///
    /// Every target is accounted for in exactly one state bucket
    /// (`connected` / `connecting` / `failed` / `needs authentication` /
    /// `disconnected` / `not connected`), and every failed / needs-auth row
    /// contributes its name + real reason to the `Failed:` trailer.
    pub(crate) fn connect_all_live_summary_text(
        &self,
        status_rows: &[SavedSessionStatusRow],
    ) -> String {
        let Some(batch) = &self.connect_all_batch else {
            return String::new();
        };
        let total = batch.target_ids.len();
        let mut connected = 0usize;
        let mut connecting = 0usize;
        let mut failed = 0usize;
        let mut needs_auth = 0usize;
        let mut disconnected = 0usize;
        let mut idle = 0usize;
        let mut failures: Vec<(String, String)> = Vec::new();
        for profile_id in &batch.target_ids {
            let row = status_rows.iter().find(|row| row.session_id == *profile_id);
            let state = row.map(|row| row.state_text.as_str()).unwrap_or("idle");
            let reason = row
                .map(|row| row.error_text.trim().to_owned())
                .unwrap_or_default();
            let label = self
                .config_document
                .find_session(profile_id)
                .map(|profile| profile.name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| profile_id.clone());
            match state {
                "connected" => connected += 1,
                "connecting" => connecting += 1,
                "needs-auth" => {
                    needs_auth += 1;
                    failures.push((
                        label,
                        if reason.is_empty() {
                            "requires interactive authentication".to_owned()
                        } else {
                            reason
                        },
                    ));
                }
                "failed" => {
                    failed += 1;
                    failures.push((
                        label,
                        if reason.is_empty() {
                            "connection failed".to_owned()
                        } else {
                            reason
                        },
                    ));
                }
                "disconnected" => disconnected += 1,
                _ => idle += 1,
            }
        }
        let mut summary = format!(
            "Connect All ({}): {connected} connected, {connecting} connecting, {failed} failed, {needs_auth} needs authentication, {disconnected} disconnected, {idle} not connected of {total} saved session(s).",
            batch.scope_text
        );
        if !failures.is_empty() {
            let details = failures
                .iter()
                .map(|(name, reason)| format!("{name} ({reason})"))
                .collect::<Vec<_>>()
                .join("; ");
            summary.push_str(&format!(" Failed: {details}."));
        }
        summary
    }

    /// `(connected + connecting, failed + needs-auth)` counts over the last
    /// batch's live target rows (status-bar parameters for the summary kind).
    fn connect_all_activity_counts(&self, status_rows: &[SavedSessionStatusRow]) -> (usize, usize) {
        let Some(batch) = &self.connect_all_batch else {
            return (0, 0);
        };
        let mut active = 0usize;
        let mut failed = 0usize;
        for profile_id in &batch.target_ids {
            let state = status_rows
                .iter()
                .find(|row| row.session_id == *profile_id)
                .map(|row| row.state_text.as_str())
                .unwrap_or("idle");
            match state {
                "connected" | "connecting" => active += 1,
                "failed" | "needs-auth" => failed += 1,
                _ => {}
            }
        }
        (active, failed)
    }

    /// True when a runtime session for this saved profile is bound to a tab.
    /// Hydrated-but-never-opened runtimes (`hydrate_saved_sessions`) are not
    /// "open" and must not be counted as already active.
    pub(crate) fn saved_session_is_open_in_tab(&self, profile_id: &str) -> bool {
        self.sessions.iter().any(|(key, runtime)| {
            matches!(
                &runtime.source,
                SessionSource::SavedSession { profile_id: current } if current == profile_id
            ) && self
                .tabs
                .iter()
                .any(|tab| tab.session_id() == Some(key.as_str()))
        })
    }

    /// Connection error of a saved profile whose synchronous connect attempt
    /// already landed in `Failed` on its open tab; `None` otherwise (including
    /// async attempts still `Connecting`).
    fn saved_session_immediate_failure(&self, profile_id: &str) -> Option<String> {
        for (key, runtime) in &self.sessions {
            if !matches!(
                &runtime.source,
                SessionSource::SavedSession { profile_id: current } if current == profile_id
            ) {
                continue;
            }
            if !self
                .tabs
                .iter()
                .any(|tab| tab.session_id() == Some(key.as_str()))
            {
                continue;
            }
            if runtime.state == SessionState::Failed {
                let reason = runtime.connection_error.trim();
                return Some(if reason.is_empty() {
                    "connection failed".to_owned()
                } else {
                    reason.to_owned()
                });
            }
        }
        None
    }

    /// Per-saved-session live status rows for the Sessions Manager, in saved
    /// profile order. Nothing is fabricated: rows follow the real runtime
    /// states of the tabs that are actually open.
    pub(crate) fn saved_session_status_rows(&self) -> Vec<SavedSessionStatusRow> {
        let mut profiles = Vec::new();
        collect_session_profiles(&self.config_document.folders, &mut profiles);
        profiles
            .iter()
            .map(|profile| self.saved_session_status_row(profile))
            .collect()
    }

    fn saved_session_status_row(&self, profile: &SessionProfile) -> SavedSessionStatusRow {
        let batch_failure = self.connect_all_failures.get(&profile.id);
        let mut best: Option<(u8, &'static str, String)> = None;
        for (key, runtime) in &self.sessions {
            if !matches!(
                &runtime.source,
                SessionSource::SavedSession { profile_id } if profile_id == &profile.id
            ) {
                continue;
            }
            let bound = self
                .tabs
                .iter()
                .any(|tab| tab.session_id() == Some(key.as_str()));
            if !bound {
                continue;
            }
            let (state, error) = if runtime.state == SessionState::Connected {
                ("connected", String::new())
            } else if runtime.connection_in_flight
                // A `Connecting` runtime with no in-flight job and a batch
                // failure entry is a stuck/failed submission (e.g. the connect
                // worker was unavailable), not an active connection.
                || (runtime.state == SessionState::Connecting && batch_failure.is_none())
            {
                ("connecting", String::new())
            } else if runtime.state == SessionState::Failed {
                ("failed", runtime.connection_error.clone())
            } else if runtime.state == SessionState::Disconnected {
                ("disconnected", String::new())
            } else {
                ("idle", String::new())
            };
            let rank = status_rank(state);
            if best.as_ref().is_none_or(|(current, _, _)| rank > *current) {
                best = Some((rank, state, error));
            }
        }
        // A saved session waiting at the interactive password prompt is not
        // connected: report the real needs-auth state.
        let needs_auth_prompt = self
            .pending_password_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.profile_id == profile.id);
        if needs_auth_prompt
            && best
                .as_ref()
                .is_none_or(|(_, state, _)| !matches!(*state, "connected" | "connecting"))
        {
            return SavedSessionStatusRow::new(
                &profile.id,
                "needs-auth",
                "interactive authentication required",
            );
        }
        if let Some((_, state, error)) = best {
            if matches!(state, "connected" | "connecting") {
                // A live working connection wins over any older submission
                // failure entry.
                return SavedSessionStatusRow::new(&profile.id, state, error);
            }
            if state == "disconnected" {
                // The tab's real disconnected state is authoritative; a stale
                // batch entry must never hide it.
                return SavedSessionStatusRow::new(&profile.id, state, error);
            }
            // failed / idle tab: use the honest submission-time failure entry
            // when one exists (e.g. needs-auth), else the runtime's own state.
            if let Some(failure) = batch_failure {
                return SavedSessionStatusRow::new(
                    &profile.id,
                    failure.state_text,
                    failure.reason.clone(),
                );
            }
            return SavedSessionStatusRow::new(&profile.id, state, error);
        }
        if let Some(failure) = batch_failure {
            return SavedSessionStatusRow::new(
                &profile.id,
                failure.state_text,
                failure.reason.clone(),
            );
        }
        SavedSessionStatusRow::new(&profile.id, "idle", String::new())
    }
}

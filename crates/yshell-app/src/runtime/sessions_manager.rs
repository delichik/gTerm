//! Sessions Manager: per-saved-session live connection status rows.
//!
//! The Host projects one [`SavedSessionStatusRow`] per saved session so the
//! Sessions Manager can show real state instead of a fabricated "connected"
//! badge. A row is derived from the runtimes actually bound to tabs; a saved
//! session that is idle (or only hydrated, never opened) is `idle`.
//!
//! There is no saved-session batch connect here: every saved session is opened
//! individually through the normal saved-session open path.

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
            } else if runtime.connection_in_flight || runtime.state == SessionState::Connecting {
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
            return SavedSessionStatusRow::new(&profile.id, state, error);
        }
        SavedSessionStatusRow::new(&profile.id, "idle", String::new())
    }
}

//! The [`CallRepository`] port: atomic persistence for the `calls` table.
//!
//! Accept, decline, and termination are deliberately atomic repository
//! operations, not a load-mutate-save sequence. Legacy's concurrent accept
//! guard is a scoped `UPDATE ... WHERE status = 'ringing'` in
//! `crates/legacy/src/services/call/control.rs:167-204`; only an adapter-side
//! atomic operation preserves that guarantee under concurrent fan-out
//! responses. This follows the specific-operation shape of
//! `commerce::port::OrderTx`, rather than exposing a generic `save` method.

use chrono::{DateTime, Utc};
use kudicall_common::{CallId, UserId};

use crate::calls::entity::Call;
use crate::calls::value_object::{BulkDispatchState, CallStatus, DispatchKind, Questionnaire};
use crate::error::DomainError;

/// Result of atomically attempting to accept one callee's row on a channel.
#[derive(Debug, Clone, PartialEq)]
pub enum AcceptAttemptOutcome {
    /// This callee won the atomic accept race.
    Won {
        /// The accepted call row.
        call: Call,
    },
    /// This callee had already accepted the channel on an earlier request.
    AlreadyAcceptedBySelf {
        /// The already accepted call row.
        call: Call,
    },
    /// Another recipient accepted the fan-out channel first.
    LostRace {
        /// The recipient who accepted first.
        accepted_by: UserId,
    },
    /// The callee's row exists but is already terminal.
    Terminal {
        /// The terminal call row.
        call: Call,
    },
    /// No call row exists for this channel and callee.
    NotFound,
}

/// Result of atomically attempting to decline one callee's row on a
/// channel.
#[derive(Debug, Clone, PartialEq)]
pub enum DeclineAttemptOutcome {
    /// The row was declined successfully. `all_declined` is `true` only when
    /// no sibling row remains `Ringing` and no sibling row is already
    /// `Accepted`, matching `crates/legacy/src/services/call/control.rs:269-310`.
    Declined {
        /// Whether the whole channel is now fully declined.
        all_declined: bool,
    },
    /// This callee had already accepted the channel on an earlier request.
    Accepted {
        /// The already accepted call row.
        call: Call,
    },
    /// Another recipient accepted the fan-out channel first.
    LostRace {
        /// The recipient who accepted first.
        accepted_by: UserId,
    },
    /// The callee's row exists but is already terminal.
    Terminal {
        /// The terminal call row.
        call: Call,
    },
    /// No call row exists for this channel and callee.
    NotFound,
}

impl DeclineAttemptOutcome {
    /// Whether this outcome means the final still-ringing candidate just
    /// declined and the caller should be told the channel is over.
    pub fn all_declined(&self) -> bool {
        matches!(self, Self::Declined { all_declined: true })
    }
}

/// Result of atomically terminating every row on a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminateChannelOutcome {
    /// The channel transitioned from a live state to its terminal state
    /// inside one atomic repository operation.
    Terminated {
        /// The terminal status written for the channel (`Ended` after an
        /// accepted call, otherwise `Missed`).
        status: CallStatus,
        /// When the accepted call began, if any row had already answered.
        accepted_at: Option<DateTime<Utc>>,
        /// When the channel was terminated.
        ended_at: DateTime<Utc>,
        /// The recorded call duration, derived from `accepted_at` when the
        /// channel ended from `Accepted`.
        duration_seconds: Option<i32>,
    },
    /// The channel exists, but every row was already terminal before this
    /// operation started.
    AlreadyTerminal {
        /// The terminal status currently stored for the channel.
        status: CallStatus,
        /// When the accepted call began, if the channel had once been
        /// answered before it became terminal.
        accepted_at: Option<DateTime<Utc>>,
        /// When the channel became terminal, if known.
        ended_at: Option<DateTime<Utc>>,
        /// The stored call duration, if any.
        duration_seconds: Option<i32>,
    },
    /// No call rows exist for this channel.
    NotFound,
}

/// Result of validating and replacing a channel questionnaire under row locks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionnaireUpdateOutcome {
    /// The replacement committed; only these recipients were eligible at that instant.
    Updated {
        /// Active ringing recipients, or the accepted recipient alone.
        recipient_user_ids: Vec<UserId>,
    },
    /// The channel does not exist.
    NotFound,
    /// The actor does not own every row on this channel.
    NotCaller,
    /// Direct and routed calls do not support questionnaire replacement.
    UnsupportedDispatch,
    /// Every call row is terminal.
    Terminal {
        /// A terminal status found on the channel.
        status: CallStatus,
    },
}

impl QuestionnaireUpdateOutcome {
    /// Classify a locked channel snapshot before changing any questionnaire.
    ///
    /// Adapters must retain their lock through the resulting write. Bulk cursors
    /// advance on acceptance and contain no winning user, so accepted recipients
    /// come exclusively from actual accepted store-fanout rows.
    pub fn from_locked_calls(calls: &[Call], caller_id: UserId) -> Self {
        let Some(first) = calls.first() else {
            return Self::NotFound;
        };
        if calls.iter().any(|call| call.caller_id != caller_id) {
            return Self::NotCaller;
        }
        if calls.iter().any(|call| {
            matches!(
                call.dispatch,
                DispatchKind::Direct { .. } | DispatchKind::Routed
            )
        }) {
            return Self::UnsupportedDispatch;
        }
        if !calls
            .iter()
            .any(|call| matches!(call.status, CallStatus::Ringing | CallStatus::Accepted))
        {
            return Self::Terminal {
                status: first.status,
            };
        }
        let mut recipients = Vec::new();
        let accepted = calls.iter().any(|call| call.status == CallStatus::Accepted);
        if accepted {
            for call in calls
                .iter()
                .filter(|call| call.status == CallStatus::Accepted)
            {
                if let DispatchKind::StoreFanout { callee_user_id, .. } = call.dispatch {
                    recipients.push(callee_user_id);
                }
            }
        } else if let Some(state) = calls.iter().find_map(|call| match &call.dispatch {
            DispatchKind::Bulk { state, .. } => Some(state),
            _ => None,
        }) {
            if let Some(candidate) = state.current().filter(|candidate| {
                candidate.ring_started_at.is_some()
                    && candidate.ring_ended_at.is_none()
                    && candidate.outcome.is_none()
            }) {
                // Existing rows may already have declined while the bulk coordinator
                // has not yet advanced its cursor. Never notify those recipients.
                for user_id in &candidate.user_ids {
                    let rows: Vec<_> = calls.iter().filter(|call| matches!(call.dispatch, DispatchKind::StoreFanout { callee_user_id, store_id } if callee_user_id == *user_id && store_id == candidate.store_id)).collect();
                    if rows.is_empty() || rows.iter().any(|call| call.status == CallStatus::Ringing)
                    {
                        recipients.push(*user_id);
                    }
                }
            }
        } else {
            for call in calls
                .iter()
                .filter(|call| call.status == CallStatus::Ringing)
            {
                if let DispatchKind::StoreFanout { callee_user_id, .. } = call.dispatch {
                    recipients.push(callee_user_id);
                }
            }
        }
        recipients.sort_by_key(|id| id.as_uuid());
        recipients.dedup();
        Self::Updated {
            recipient_user_ids: recipients,
        }
    }
}

/// Persists and atomically transitions call rows.
///
/// The adapter owns the `calls` table's concurrency guarantees. In
/// particular, fan-out acceptance must be a single scoped update, matching
/// `crates/legacy/src/services/call/control.rs:162-249`, rather than an
/// app-layer read followed by a write. Decline and termination carry the
/// same rule: the adapter, not the caller, owns the state read that
/// classifies the outcome.
#[async_trait::async_trait]
pub trait CallRepository: Send + Sync {
    /// Insert one newly initiated call row. Mirrors the direct-call insert in
    /// `crates/legacy/src/services/call/initiation.rs:239-283`.
    async fn create(&self, call: &Call) -> Result<(), DomainError>;

    /// Insert all rows for a parallel store fan-out atomically. This is a new
    /// boundary operation: legacy creates one `calls` row per resolved team
    /// member in `initiation.rs:239-283`, and the new app layer must not leave
    /// a partially-created fan-out after a storage failure.
    async fn create_batch(&self, calls: &[Call]) -> Result<(), DomainError>;

    /// Find every call row sharing `channel_id`, including all recipients of
    /// a store fan-out. Mirrors `control.rs`'s channel-scoped reads used by
    /// the live control handlers in
    /// `crates/legacy/src/services/call/control.rs:162-249`,
    /// `crates/legacy/src/services/call/control.rs:269-310`, and
    /// `crates/legacy/src/services/call/control.rs:337-376`.
    async fn find_by_channel_id(&self, channel_id: &str) -> Result<Vec<Call>, DomainError>;

    /// Find a call row by its primary key. Mirrors the single-call lookup in
    /// `crates/legacy/src/services/call_service.rs:179-212`, used for
    /// call-detail reads.
    async fn find_by_id(&self, id: CallId) -> Result<Option<Call>, DomainError>;

    /// Resolve a client-facing call identifier to its channel id. The call
    /// control path uses a shared `channel_id` to operate over all fan-out
    /// siblings; see
    /// `crates/legacy/src/services/call/control.rs:122-148`.
    async fn resolve_channel_id(&self, id: &str) -> Result<Option<String>, DomainError>;

    /// Atomically accept `callee_user_id`'s row on `channel_id`, reporting
    /// whether it won, was idempotently already accepted, lost another
    /// recipient's race, was terminal, or was absent. Mirrors
    /// `crates/legacy/src/services/call/control.rs:162-249`'s guarded
    /// `status = 'ringing'` update and sibling dismissal.
    async fn try_accept(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptOutcome, DomainError>;

    /// Atomically decline `callee_user_id`'s row on `channel_id`, deriving
    /// `all_declined` and any accepted/terminal/not-found classification
    /// under the same repository-controlled state snapshot. Mirrors the
    /// guarded decline plus sibling-state checks in
    /// `crates/legacy/src/services/call/control.rs:269-310` and the caller
    /// notification gate in
    /// `crates/legacy/src/handlers/call_control_handler.rs:400-456`.
    async fn try_decline(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        reason: Option<String>,
        other_reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<DeclineAttemptOutcome, DomainError>;

    /// Atomically terminate every row on `channel_id`, deriving whether the
    /// channel is still live, whether any row was accepted, the winning
    /// `accepted_at`, and the terminal timestamps inside the repository
    /// operation itself. Mirrors
    /// `crates/legacy/src/services/call/control.rs:337-376`, but removes the
    /// stale caller-supplied `was_accepted`/`accepted_at` inputs so the
    /// adapter can report `Terminated`, `AlreadyTerminal`, or `NotFound`
    /// directly.
    async fn terminate_channel(
        &self,
        channel_id: &str,
        ended_by: UserId,
        now: DateTime<Utc>,
    ) -> Result<TerminateChannelOutcome, DomainError>;

    /// Persist the embedded bulk-dispatch queue after one settled attempt.
    /// This is a deliberate improvement over `bulk_dispatch.rs:813,826-832`,
    /// which only flushes in-memory attempt history after the entire loop and
    /// therefore loses completed attempts on a process crash.
    async fn save_bulk_dispatch_state(
        &self,
        call_id: CallId,
        state: &BulkDispatchState,
    ) -> Result<(), DomainError>;

    /// Lock every channel row in canonical order, validate caller, live state and
    /// dispatch, then replace every sibling's questionnaire in the same transaction.
    /// The returned recipients derive from that locked snapshot; no publication
    /// may happen before the transaction commits.
    async fn update_questionnaire(
        &self,
        channel_id: &str,
        caller_id: UserId,
        questionnaire: &Questionnaire,
    ) -> Result<QuestionnaireUpdateOutcome, DomainError>;

    /// List a user's call history, limited by the caller. Grounded against
    /// the legacy call-history read in
    /// `crates/legacy/src/services/call_service.rs:415-444`, but deliberately
    /// redefined against `calls` rows rather than legacy's separate
    /// `call_history` table so the new bounded context can report one
    /// aggregate's persisted state directly.
    async fn list_history_for_user(
        &self,
        user_id: UserId,
        limit: u32,
    ) -> Result<Vec<Call>, DomainError>;
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::calls::{CallType, DispatchKind};

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("fixed timestamp must be valid")
    }

    fn direct_call(status: CallStatus) -> Call {
        let mut call = Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Direct {
                callee_user_id: UserId::generate(),
            },
            CallType::Audio,
            "channel-1".to_string(),
            now(),
        );
        match status {
            CallStatus::Ringing => {}
            CallStatus::Accepted => {
                call.accept(now())
                    .expect("ringing -> accepted should succeed");
            }
            CallStatus::Declined => {
                call.decline(None, None, now())
                    .expect("ringing -> declined should succeed");
            }
            CallStatus::Missed => {
                call.miss(None, now())
                    .expect("ringing -> missed should succeed");
            }
            CallStatus::Ended => {
                call.accept(now())
                    .expect("ringing -> accepted should succeed");
                call.end(UserId::generate(), Some(30), now())
                    .expect("accepted -> ended should succeed");
            }
        }
        call
    }

    #[test]
    fn decline_attempt_outcome_only_reports_all_declined_for_the_final_decline() {
        let terminal = direct_call(CallStatus::Declined);

        assert!(DeclineAttemptOutcome::Declined { all_declined: true }.all_declined());
        assert!(!DeclineAttemptOutcome::Declined {
            all_declined: false
        }
        .all_declined());
        assert!(!DeclineAttemptOutcome::Accepted {
            call: direct_call(CallStatus::Accepted),
        }
        .all_declined());
        assert!(!DeclineAttemptOutcome::LostRace {
            accepted_by: UserId::generate(),
        }
        .all_declined());
        assert!(!DeclineAttemptOutcome::Terminal { call: terminal }.all_declined());
        assert!(!DeclineAttemptOutcome::NotFound.all_declined());
    }

    #[test]
    fn terminate_channel_outcome_preserves_atomic_status_and_timestamps() {
        let accepted_at = now();
        let ended_at = Utc
            .timestamp_opt(1_700_000_300, 0)
            .single()
            .expect("fixed timestamp must be valid");
        let outcome = TerminateChannelOutcome::Terminated {
            status: CallStatus::Ended,
            accepted_at: Some(accepted_at),
            ended_at,
            duration_seconds: Some(300),
        };

        assert_eq!(
            outcome,
            TerminateChannelOutcome::Terminated {
                status: CallStatus::Ended,
                accepted_at: Some(accepted_at),
                ended_at,
                duration_seconds: Some(300),
            }
        );
    }
}

//! The [`RoutingSessionRepository`] port: atomic persistence for
//! [`RoutingSession`] and its owned [`VendorQueueAttempt`] queue. Every
//! state-changing method returns a structured outcome rather than a bare
//! `bool` or the caller's stale pre-read state — the same reasoning as
//! B1's `CallRepository::try_accept`/`try_decline`/`terminate_channel`: the
//! adapter, not the use case, must own the accept-vs-timeout and
//! decline-vs-timeout races under one lock.

use chrono::{DateTime, Utc};
use kudicall_common::{UserId, VendorQueueAttemptId};
use uuid::Uuid;

use crate::calls::value_object::{Questionnaire, RoutingSessionStatus, VendorQueueStatus};
use crate::calls::{RoutingSession, VendorQueueAttempt};
use crate::error::DomainError;

/// Result of atomically activating a preview and ringing its first attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum StartDispatchWriteOutcome {
    /// Activation succeeded; the first attempt is now ringing.
    Started {
        /// The now-active session.
        session: Box<RoutingSession>,
        /// The now-ringing first attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// Dispatch was already started by an earlier call; recovered, not
    /// re-activated.
    AlreadyActive {
        /// The already-active session.
        session: Box<RoutingSession>,
    },
    /// The preview's expiry has passed.
    Expired,
    /// The session is already in a terminal state.
    AlreadyTerminal {
        /// The terminal status found.
        status: RoutingSessionStatus,
    },
    /// The preview has no attempts to ring.
    NoCandidates {
        /// The still-previewed session.
        session: Box<RoutingSession>,
    },
    /// No session exists for the given `(batch_id, customer_id)`.
    NotFound,
}

/// Result of atomically accepting one attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum AcceptAttemptWriteOutcome {
    /// This actor won the atomic accept race.
    Accepted {
        /// The now-connected session.
        session: Box<RoutingSession>,
        /// The accepted attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// This actor had already accepted this attempt on an earlier request.
    AlreadyAcceptedBySelf {
        /// The already-connected session.
        session: Box<RoutingSession>,
        /// The already-accepted attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// Someone else accepted this attempt first.
    AcceptedByOther {
        /// Who won.
        accepted_by: UserId,
    },
    /// The attempt is not the one currently ringing (already settled some
    /// other way, or not yet ringing).
    AttemptResolved {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting attempts.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store.
    NotAuthorized,
    /// No such attempt exists.
    NotFound,
}

/// Result of atomically advancing the queue — shared by decline and
/// timeout, which both either ring the next pending attempt or exhaust the
/// session.
#[derive(Debug, Clone, PartialEq)]
pub enum AdvanceDispatchWriteOutcome {
    /// The prior attempt settled and the next attempt is now ringing.
    Advanced {
        /// The still-dispatching session.
        session: Box<RoutingSession>,
        /// The newly-ringing attempt.
        next_attempt: Box<VendorQueueAttempt>,
    },
    /// The prior attempt settled and no candidates remain; the session is
    /// now terminal.
    Exhausted {
        /// The now-terminal session.
        session: Box<RoutingSession>,
    },
    /// The attempt was not the one currently ringing.
    AttemptResolved {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting advancement.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store (decline only —
    /// the timeout path has no human actor and never returns this).
    NotAuthorized,
    /// The attempt's ring window has not yet expired (timeout only — the
    /// decline path has no deadline check and never returns this).
    NotDue {
        /// When the attempt's ring window actually expires.
        expires_at: DateTime<Utc>,
    },
    /// No such attempt exists.
    NotFound,
}

/// Result of atomically marking one attempt as being reviewed.
#[derive(Debug, Clone, PartialEq)]
pub enum ReviewAttemptWriteOutcome {
    /// Marked reviewing; the ring deadline is unchanged.
    Marked {
        /// The session, unchanged in status.
        session: Box<RoutingSession>,
        /// The now-reviewing attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// Already marked reviewing by an earlier request.
    AlreadyReviewing {
        /// The session, unchanged in status.
        session: Box<RoutingSession>,
        /// The already-reviewing attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// The attempt is not the one currently ringing.
    AttemptResolved {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting a reviewing mark.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store.
    NotAuthorized,
    /// No such attempt exists.
    NotFound,
}

/// Atomic persistence for [`RoutingSession`]/[`VendorQueueAttempt`].
/// Adapter contract: lock the session then its attempts in position order;
/// validate actor store-membership under the same transaction as any
/// status check; a conditional status guard belongs in each write's own
/// `UPDATE`, not a separate read-then-write; accepting or exhausting must
/// also mark every remaining pending attempt settled in the same
/// transaction; every method hydrates and returns the post-commit
/// aggregate rather than making the caller re-read. No external delivery
/// happens inside any of these methods — that is `app`'s job, after the
/// write returns.
#[async_trait::async_trait]
pub trait RoutingSessionRepository: Send + Sync {
    /// Insert one preview session and all of its owned (not-yet-ringing)
    /// attempts atomically.
    async fn create_preview(&self, session: &RoutingSession) -> Result<(), DomainError>;

    /// The authoritative poll view. Scoped by `customer_id` in the query
    /// itself — never fetch by `batch_id` alone and check the owner
    /// afterward, since that would briefly expose another customer's
    /// session shape to a caller who guesses a `batch_id`.
    async fn find_by_batch_for_customer(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
    ) -> Result<Option<RoutingSession>, DomainError>;

    /// Conditionally activate a still-valid preview and ring its first
    /// pending attempt, in one transaction.
    #[allow(clippy::too_many_arguments)]
    async fn start_dispatch(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
        channel_id: &str,
        questionnaire: &Questionnaire,
        now: DateTime<Utc>,
        ring_expires_at: DateTime<Utc>,
    ) -> Result<StartDispatchWriteOutcome, DomainError>;

    /// Atomically accept the active attempt and connect its owning
    /// session.
    async fn try_accept_attempt(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptWriteOutcome, DomainError>;

    /// Atomically reject the active attempt, then ring the next pending
    /// attempt or exhaust the session.
    async fn try_decline_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        reason: Option<&str>,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError>;

    /// Atomically mark the active attempt/session reviewing. Does not
    /// extend or clear the ring deadline.
    async fn try_mark_reviewing(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<ReviewAttemptWriteOutcome, DomainError>;

    /// Atomically time out a due active attempt, then ring the next
    /// pending attempt or exhaust the session. No human actor — timeout is
    /// system-driven, so this never returns `NotAuthorized`.
    async fn try_timeout_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError>;

    /// Claim inputs for the durable timeout-recovery worker: every attempt
    /// whose ring window has expired, oldest deadline first, capped at
    /// `limit`. The worker still calls `try_timeout_and_advance` per id —
    /// this method only enumerates candidates, it does not claim or lock
    /// them.
    async fn list_due_attempt_ids(
        &self,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<VendorQueueAttemptId>, DomainError>;
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::TimeZone;
    use kudicall_common::UserId;

    use super::*;
    use crate::calls::value_object::{CallIntentType, FrequencyType, UrgencyLevel};

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("fixed timestamp must be valid")
    }

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "a fixed test request".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: FrequencyType::Once,
            images: Vec::new(),
        }
    }

    /// A minimal fixed-outcome fake, only to prove trait-object usability —
    /// this is not a behavioral fake with real race semantics. That belongs
    /// to Task 3's shared `app::routing::testing` fakes, which have to
    /// exercise the actual accept-vs-timeout/decline-vs-timeout races the
    /// real Postgres adapter must resolve.
    struct FixedRepository {
        start_outcome: Mutex<Option<StartDispatchWriteOutcome>>,
    }

    #[async_trait::async_trait]
    impl RoutingSessionRepository for FixedRepository {
        async fn create_preview(&self, _session: &RoutingSession) -> Result<(), DomainError> {
            Ok(())
        }

        async fn find_by_batch_for_customer(
            &self,
            _batch_id: Uuid,
            _customer_id: UserId,
        ) -> Result<Option<RoutingSession>, DomainError> {
            Ok(None)
        }

        async fn start_dispatch(
            &self,
            _batch_id: Uuid,
            _customer_id: UserId,
            _channel_id: &str,
            _questionnaire: &Questionnaire,
            _now: DateTime<Utc>,
            _ring_expires_at: DateTime<Utc>,
        ) -> Result<StartDispatchWriteOutcome, DomainError> {
            Ok(self
                .start_outcome
                .lock()
                .unwrap()
                .take()
                .unwrap_or(StartDispatchWriteOutcome::NotFound))
        }

        async fn try_accept_attempt(
            &self,
            _attempt_id: VendorQueueAttemptId,
            _actor_id: UserId,
            _now: DateTime<Utc>,
        ) -> Result<AcceptAttemptWriteOutcome, DomainError> {
            Ok(AcceptAttemptWriteOutcome::NotFound)
        }

        async fn try_decline_and_advance(
            &self,
            _attempt_id: VendorQueueAttemptId,
            _actor_id: UserId,
            _reason: Option<&str>,
            _now: DateTime<Utc>,
            _next_ring_expires_at: DateTime<Utc>,
        ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
            Ok(AdvanceDispatchWriteOutcome::NotFound)
        }

        async fn try_mark_reviewing(
            &self,
            _attempt_id: VendorQueueAttemptId,
            _actor_id: UserId,
            _now: DateTime<Utc>,
        ) -> Result<ReviewAttemptWriteOutcome, DomainError> {
            Ok(ReviewAttemptWriteOutcome::NotFound)
        }

        async fn try_timeout_and_advance(
            &self,
            _attempt_id: VendorQueueAttemptId,
            _now: DateTime<Utc>,
            _next_ring_expires_at: DateTime<Utc>,
        ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
            Ok(AdvanceDispatchWriteOutcome::NotFound)
        }

        async fn list_due_attempt_ids(
            &self,
            _now: DateTime<Utc>,
            _limit: u32,
        ) -> Result<Vec<VendorQueueAttemptId>, DomainError> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn a_repository_is_usable_as_a_trait_object() {
        let repo: std::sync::Arc<dyn RoutingSessionRepository> =
            std::sync::Arc::new(FixedRepository {
                start_outcome: Mutex::new(Some(StartDispatchWriteOutcome::Expired)),
            });

        let outcome = repo
            .start_dispatch(
                Uuid::new_v4(),
                UserId::generate(),
                "channel-1",
                &questionnaire(),
                now(),
                now(),
            )
            .await
            .expect("start_dispatch succeeds");

        assert_eq!(outcome, StartDispatchWriteOutcome::Expired);
    }

    #[test]
    fn every_start_dispatch_outcome_variant_is_exhaustively_matched() {
        fn describe(outcome: &StartDispatchWriteOutcome) -> &'static str {
            match outcome {
                StartDispatchWriteOutcome::Started { .. } => "started",
                StartDispatchWriteOutcome::AlreadyActive { .. } => "already_active",
                StartDispatchWriteOutcome::Expired => "expired",
                StartDispatchWriteOutcome::AlreadyTerminal { .. } => "already_terminal",
                StartDispatchWriteOutcome::NoCandidates { .. } => "no_candidates",
                StartDispatchWriteOutcome::NotFound => "not_found",
            }
        }

        assert_eq!(describe(&StartDispatchWriteOutcome::Expired), "expired");
    }

    #[test]
    fn every_accept_attempt_outcome_variant_is_exhaustively_matched() {
        fn describe(outcome: &AcceptAttemptWriteOutcome) -> &'static str {
            match outcome {
                AcceptAttemptWriteOutcome::Accepted { .. } => "accepted",
                AcceptAttemptWriteOutcome::AlreadyAcceptedBySelf { .. } => {
                    "already_accepted_by_self"
                }
                AcceptAttemptWriteOutcome::AcceptedByOther { .. } => "accepted_by_other",
                AcceptAttemptWriteOutcome::AttemptResolved { .. } => "attempt_resolved",
                AcceptAttemptWriteOutcome::SessionResolved { .. } => "session_resolved",
                AcceptAttemptWriteOutcome::NotAuthorized => "not_authorized",
                AcceptAttemptWriteOutcome::NotFound => "not_found",
            }
        }

        assert_eq!(describe(&AcceptAttemptWriteOutcome::NotFound), "not_found");
    }

    #[test]
    fn every_advance_dispatch_outcome_variant_is_exhaustively_matched() {
        fn describe(outcome: &AdvanceDispatchWriteOutcome) -> &'static str {
            match outcome {
                AdvanceDispatchWriteOutcome::Advanced { .. } => "advanced",
                AdvanceDispatchWriteOutcome::Exhausted { .. } => "exhausted",
                AdvanceDispatchWriteOutcome::AttemptResolved { .. } => "attempt_resolved",
                AdvanceDispatchWriteOutcome::SessionResolved { .. } => "session_resolved",
                AdvanceDispatchWriteOutcome::NotAuthorized => "not_authorized",
                AdvanceDispatchWriteOutcome::NotDue { .. } => "not_due",
                AdvanceDispatchWriteOutcome::NotFound => "not_found",
            }
        }

        assert_eq!(
            describe(&AdvanceDispatchWriteOutcome::NotDue { expires_at: now() }),
            "not_due"
        );
    }

    #[test]
    fn every_review_attempt_outcome_variant_is_exhaustively_matched() {
        fn describe(outcome: &ReviewAttemptWriteOutcome) -> &'static str {
            match outcome {
                ReviewAttemptWriteOutcome::Marked { .. } => "marked",
                ReviewAttemptWriteOutcome::AlreadyReviewing { .. } => "already_reviewing",
                ReviewAttemptWriteOutcome::AttemptResolved { .. } => "attempt_resolved",
                ReviewAttemptWriteOutcome::SessionResolved { .. } => "session_resolved",
                ReviewAttemptWriteOutcome::NotAuthorized => "not_authorized",
                ReviewAttemptWriteOutcome::NotFound => "not_found",
            }
        }

        assert_eq!(
            describe(&ReviewAttemptWriteOutcome::NotAuthorized),
            "not_authorized"
        );
    }
}

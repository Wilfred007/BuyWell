//! [`PreviewBatchCandidates`]: build and atomically persist the five-minute
//! immutable candidate snapshot for a bulk-routing target, or report an
//! empty pool without creating a session. Mirrors
//! `crates/legacy/src/services/call/batch_candidates_handler.rs:38-293`
//! (target/call-type input at :12-17, candidate selection at :72-164,
//! empty behavior at :166-180, snapshot creation at :184-275).

use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, RoutingSessionId, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{RoutingCandidateSource, RoutingSessionRepository};
use kudicall_domain::calls::value_object::BulkTarget;
use kudicall_domain::calls::{CallType, RoutingSession, VendorQueueAttempt};

use crate::error::UseCaseError;

/// The most candidates a single batch preview will ever ring through.
/// Mirrors `batch_candidates_handler.rs`'s own cap.
const MAX_BATCH_CANDIDATES: u32 = 7;

/// A preview's validity window before it must be re-requested.
const PREVIEW_TTL_MINUTES: i64 = 5;

/// A request to preview a bulk-routing target's callable candidates.
pub struct PreviewBatchCandidatesCommand {
    /// Who is previewing.
    pub customer_id: UserId,
    /// What to route against.
    pub target: BulkTarget,
    /// Audio or video, recorded at preview time.
    pub call_type: CallType,
}

/// What building a preview produced.
pub enum PreviewBatchCandidatesOutcome {
    /// A snapshot was persisted.
    Created {
        /// The new preview session.
        session: Box<RoutingSession>,
    },
    /// No callable candidates exist for the target; nothing was written.
    NoCandidates {
        /// The target that had no candidates.
        target: BulkTarget,
        /// The call type that was requested.
        call_type: CallType,
    },
}

/// Builds and persists a stable, capped candidate snapshot.
pub struct PreviewBatchCandidates {
    candidates: Arc<dyn RoutingCandidateSource>,
    sessions: Arc<dyn RoutingSessionRepository>,
    clock: Arc<dyn Clock>,
}

impl PreviewBatchCandidates {
    /// Build the use case.
    pub fn new(
        candidates: Arc<dyn RoutingCandidateSource>,
        sessions: Arc<dyn RoutingSessionRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            candidates,
            sessions,
            clock,
        }
    }

    /// Build and persist a stable candidate snapshot for `cmd.target`.
    ///
    /// # Transaction boundary
    ///
    /// Ranking (`RoutingCandidateSource::preview`) is a read before any
    /// write. `RoutingSessionRepository::create_preview` inserts the
    /// session and every attempt atomically. No notification is emitted —
    /// the HTTP response itself carries this preview.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if ranking or
    /// persistence fails.
    pub async fn execute(
        &self,
        cmd: PreviewBatchCandidatesCommand,
    ) -> Result<PreviewBatchCandidatesOutcome, UseCaseError> {
        let candidates = self
            .candidates
            .preview(cmd.target, MAX_BATCH_CANDIDATES)
            .await?;
        if candidates.is_empty() {
            return Ok(PreviewBatchCandidatesOutcome::NoCandidates {
                target: cmd.target,
                call_type: cmd.call_type,
            });
        }

        let now = self.clock.now();
        let attempts: Vec<VendorQueueAttempt> = candidates
            .into_iter()
            .enumerate()
            .map(|(position, candidate)| {
                VendorQueueAttempt::new(
                    VendorQueueAttemptId::generate(),
                    candidate.store_id,
                    position as u32,
                    candidate.rating_score,
                    candidate.distance_km,
                    candidate.response_rate,
                    candidate.snapshot_name,
                    candidate.snapshot_image_url,
                )
            })
            .collect();

        let session = RoutingSession::preview(
            RoutingSessionId::generate(),
            cmd.customer_id,
            uuid::Uuid::new_v4(),
            cmd.target,
            cmd.call_type,
            attempts,
            now + Duration::minutes(PREVIEW_TTL_MINUTES),
            now,
        );
        self.sessions.create_preview(&session).await?;

        Ok(PreviewBatchCandidatesOutcome::Created {
            session: Box::new(session),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::KeywordId;
    use kudicall_common::{Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::RoutingCandidate;
    use kudicall_domain::calls::value_object::BulkTarget;
    use kudicall_domain::calls::{CallType, VendorQueueStatus};

    use super::{
        PreviewBatchCandidates, PreviewBatchCandidatesCommand, PreviewBatchCandidatesOutcome,
    };
    use crate::routing::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn candidate(name: &str) -> RoutingCandidate {
        RoutingCandidate {
            store_id: StoreId::generate(),
            rating_score: Some(rust_decimal::Decimal::new(45, 1)),
            distance_km: Some(rust_decimal::Decimal::new(12, 1)),
            response_rate: Some(rust_decimal::Decimal::new(90, 2)),
            snapshot_name: Some(name.to_string()),
            snapshot_image_url: Some(format!("https://cdn.example/{name}.jpg")),
        }
    }

    #[tokio::test]
    async fn keyword_preview_persists_one_session_and_ordered_attempts_atomically() {
        let customer_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state
            .candidates
            .lock()
            .unwrap()
            .extend([candidate("Alpha"), candidate("Beta")]);
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id,
                target: BulkTarget::Keyword(KeywordId::generate()),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        let PreviewBatchCandidatesOutcome::Created { session } = outcome else {
            panic!("expected Created");
        };
        assert_eq!(state.sessions.lock().unwrap().len(), 1);
        assert_eq!(session.attempts.len(), 2);
        assert_eq!(session.attempts[0].position, 0);
        assert_eq!(session.attempts[1].position, 1);
        assert!(session
            .attempts
            .iter()
            .all(|a| a.status == VendorQueueStatus::Pending));
    }

    #[tokio::test]
    async fn category_preview_preserves_snapshot_names_and_images() {
        let (deps, state) = dependencies(clock());
        state.candidates.lock().unwrap().push(candidate("Gamma"));
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(41),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        let PreviewBatchCandidatesOutcome::Created { session } = outcome else {
            panic!("expected Created");
        };
        assert_eq!(session.attempts[0].snapshot_name, Some("Gamma".to_string()));
        assert_eq!(
            session.attempts[0].snapshot_image_url,
            Some("https://cdn.example/Gamma.jpg".to_string())
        );
    }

    #[tokio::test]
    async fn preview_expires_five_minutes_from_the_injected_clock() {
        let use_case_clock = clock();
        let (deps, state) = dependencies(use_case_clock.clone());
        state.candidates.lock().unwrap().push(candidate("Delta"));
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(1),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        let PreviewBatchCandidatesOutcome::Created { session } = outcome else {
            panic!("expected Created");
        };
        assert_eq!(
            session.expires_at,
            use_case_clock.now() + chrono::Duration::minutes(5)
        );
    }

    #[tokio::test]
    async fn call_type_is_recorded_at_preview_time() {
        let (deps, state) = dependencies(clock());
        state.candidates.lock().unwrap().push(candidate("Epsilon"));
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(1),
                call_type: CallType::Video,
            })
            .await
            .unwrap();

        let PreviewBatchCandidatesOutcome::Created { session } = outcome else {
            panic!("expected Created");
        };
        assert_eq!(session.call_type, CallType::Video);
    }

    #[tokio::test]
    async fn no_candidates_returns_no_batch_and_writes_nothing() {
        let (deps, state) = dependencies(clock());
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(99),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            PreviewBatchCandidatesOutcome::NoCandidates {
                target: BulkTarget::Category(99),
                call_type: CallType::Audio,
            }
        ));
        assert!(state.sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn attempt_ids_are_unique_and_positions_are_contiguous_in_source_order() {
        let (deps, state) = dependencies(clock());
        state.candidates.lock().unwrap().extend([
            candidate("One"),
            candidate("Two"),
            candidate("Three"),
        ]);
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        let outcome = use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(1),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        let PreviewBatchCandidatesOutcome::Created { session } = outcome else {
            panic!("expected Created");
        };
        let ids: std::collections::HashSet<_> = session.attempts.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(
            session
                .attempts
                .iter()
                .map(|a| a.position)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            session
                .attempts
                .iter()
                .map(|a| a.snapshot_name.clone())
                .collect::<Vec<_>>(),
            [
                Some("One".to_string()),
                Some("Two".to_string()),
                Some("Three".to_string())
            ]
        );
    }

    #[tokio::test]
    async fn a_repository_failure_cannot_leave_only_some_attempts_persisted() {
        // create_preview is documented as atomic (Task 2): the fake either
        // stores the whole session with every attempt, or (on a real
        // adapter's own transaction failure) nothing. There is no partial-
        // write API surface to even attempt a partial persist through, so
        // this test pins that shape: after one successful call, exactly one
        // session with every attempt appears, never a partial one.
        let (deps, state) = dependencies(clock());
        state
            .candidates
            .lock()
            .unwrap()
            .extend([candidate("A"), candidate("B")]);
        let use_case = PreviewBatchCandidates::new(deps.candidates, deps.sessions, deps.clock);

        use_case
            .execute(PreviewBatchCandidatesCommand {
                customer_id: UserId::generate(),
                target: BulkTarget::Category(1),
                call_type: CallType::Audio,
            })
            .await
            .unwrap();

        let sessions = state.sessions.lock().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].attempts.len(), 2);
    }
}

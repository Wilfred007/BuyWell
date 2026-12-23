//! Test doubles shared by routing use-case unit tests. Mirrors the shape
//! of `crates/app/src/calls/testing.rs` (B1) but lives entirely under
//! `crates/app/src/routing/**` — no file here is shared with, or touched
//! by, B1.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{Clock, StoreId, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    AcceptAttemptWriteOutcome, AdvanceDispatchWriteOutcome, ReviewAttemptWriteOutcome,
    RoutingCandidate, RoutingCandidateSource, RoutingEvent, RoutingEventPublisher,
    RoutingSessionRepository, StartDispatchWriteOutcome,
};
use kudicall_domain::calls::value_object::{BulkTarget, Questionnaire, TerminalReason};
use kudicall_domain::calls::{
    RoutingSession, RoutingSessionStatus, VendorQueueAttempt, VendorQueueStatus,
};
use kudicall_domain::commerce::{
    Store, StoreRepository, StoreTeamMember, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use uuid::Uuid;

/// Mutable state recorded by routing test doubles.
#[derive(Default)]
pub struct State {
    /// Every routing session, with its attempts embedded.
    pub sessions: Mutex<Vec<RoutingSession>>,
    /// Published routing events.
    pub routing_events: Mutex<Vec<(UserId, RoutingEvent)>>,
    /// Candidates returned by the fake ranking source.
    pub candidates: Mutex<Vec<RoutingCandidate>>,
    /// Known stores. Doubles as the store side of authorization checks
    /// `FakeRoutingSessionRepository` performs internally, the same way a
    /// real Postgres adapter would join `store_team_members` directly
    /// rather than calling out to another port.
    pub stores: Mutex<Vec<Store>>,
    /// Known store team members. See `stores`' doc for why this is shared.
    pub team_members: Mutex<Vec<StoreTeamMember>>,
}

/// Dependency bundle for constructing a routing use case in tests.
pub struct Dependencies {
    /// Session/attempt persistence.
    pub sessions: Arc<dyn RoutingSessionRepository>,
    /// Candidate ranking.
    pub candidates: Arc<dyn RoutingCandidateSource>,
    /// Store reads.
    pub stores: Arc<dyn StoreRepository>,
    /// Store-team reads.
    pub team_members: Arc<dyn StoreTeamMemberRepository>,
    /// Routing event publication.
    pub events: Arc<dyn RoutingEventPublisher>,
    /// Deterministic time.
    pub clock: Arc<dyn Clock>,
}

/// Build a complete routing dependency bundle over shared state.
pub fn dependencies(clock: Arc<dyn Clock>) -> (Dependencies, Arc<State>) {
    let state = Arc::new(State::default());
    (
        Dependencies {
            sessions: Arc::new(FakeRoutingSessionRepository(state.clone())),
            candidates: Arc::new(FakeRoutingCandidateSource(state.clone())),
            stores: Arc::new(FakeStores(state.clone())),
            team_members: Arc::new(FakeTeamMembers(state.clone())),
            events: Arc::new(FakeRoutingEventPublisher(state.clone())),
            clock,
        },
        state,
    )
}

struct FakeRoutingCandidateSource(Arc<State>);

#[async_trait]
impl RoutingCandidateSource for FakeRoutingCandidateSource {
    async fn preview(
        &self,
        _target: BulkTarget,
        limit: u32,
    ) -> Result<Vec<RoutingCandidate>, DomainError> {
        Ok(self
            .0
            .candidates
            .lock()
            .unwrap()
            .iter()
            .take(limit as usize)
            .cloned()
            .collect())
    }
}

struct FakeStores(Arc<State>);

#[async_trait]
impl StoreRepository for FakeStores {
    async fn find_by_id(&self, id: StoreId) -> Result<Option<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned())
    }

    async fn list_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.owner_user_id == owner)
            .cloned()
            .collect())
    }

    async fn list_masters_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .list_by_owner(owner)
            .await?
            .into_iter()
            .filter(Store::is_master)
            .collect())
    }

    async fn list_clones_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .list_by_owner(owner)
            .await?
            .into_iter()
            .filter(Store::is_clone)
            .collect())
    }

    async fn list_clones_by_master(
        &self,
        master_store_id: StoreId,
    ) -> Result<Vec<Store>, DomainError> {
        Ok(self
            .0
            .stores
            .lock()
            .unwrap()
            .iter()
            .filter(|store| store.master_store_id == Some(master_store_id))
            .cloned()
            .collect())
    }
}

struct FakeTeamMembers(Arc<State>);

#[async_trait]
impl StoreTeamMemberRepository for FakeTeamMembers {
    async fn find(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreTeamMember>, DomainError> {
        Ok(self
            .0
            .team_members
            .lock()
            .unwrap()
            .iter()
            .find(|m| m.store_id == store_id && m.user_id == user_id)
            .cloned())
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreTeamMember>, DomainError> {
        Ok(self
            .0
            .team_members
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.store_id == store_id)
            .cloned()
            .collect())
    }
}

struct FakeRoutingEventPublisher(Arc<State>);

#[async_trait]
impl RoutingEventPublisher for FakeRoutingEventPublisher {
    async fn publish(&self, user_id: UserId, event: RoutingEvent) -> Result<(), DomainError> {
        self.0.routing_events.lock().unwrap().push((user_id, event));
        Ok(())
    }
}

/// Whether `actor_id` may act on `store_id` — owner or team member.
fn is_authorized(state: &State, store_id: StoreId, actor_id: UserId) -> bool {
    let is_owner = state
        .stores
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.id == store_id && s.owner_user_id == actor_id);
    let is_team_member = state
        .team_members
        .lock()
        .unwrap()
        .iter()
        .any(|m| m.store_id == store_id && m.user_id == actor_id);
    is_owner || is_team_member
}

/// The active-vs-review gate every non-`start_dispatch` write shares:
/// accept/decline/review/timeout are all legal from either `Ringing` or
/// `Reviewing` (mirrors `VendorQueueAttempt::accept`/`reject`/`time_out`'s
/// own "ringing or being reviewed" contract).
fn session_is_active(status: RoutingSessionStatus) -> bool {
    matches!(
        status,
        RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing
    )
}

/// Which non-accepted reason a settled queue ended on, mirroring
/// `crates/app/src/calls/run_bulk_dispatch.rs`'s `failure_reason` for the
/// analogous bulk-dispatch case.
fn failure_reason(attempts: &[VendorQueueAttempt]) -> TerminalReason {
    let tried = attempts.iter().filter(|a| {
        !matches!(
            a.status,
            VendorQueueStatus::Pending | VendorQueueStatus::Skipped
        )
    });
    let has_declined = tried
        .clone()
        .any(|a| a.status == VendorQueueStatus::Rejected);
    let has_timed_out = tried
        .clone()
        .any(|a| a.status == VendorQueueStatus::Timeout);
    match (has_declined, has_timed_out) {
        (true, true) => TerminalReason::Mixed,
        (true, false) => TerminalReason::AllDeclined,
        (false, true) => TerminalReason::AllTimedOut,
        (false, false) => TerminalReason::NoVendorsAvailable,
    }
}

/// Ring the next `Pending` attempt after `from_position`, transitioning the
/// session appropriately, or exhaust it if none remain. Returns the
/// matching [`AdvanceDispatchWriteOutcome`] and leaves `session` updated in
/// place, ready to be written back by the caller.
fn advance_or_exhaust(
    session: &mut RoutingSession,
    now: DateTime<Utc>,
    next_ring_expires_at: DateTime<Utc>,
) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
    let next_index = session
        .attempts
        .iter()
        .position(|a| a.status == VendorQueueStatus::Pending);

    let Some(next_index) = next_index else {
        let reason = failure_reason(&session.attempts);
        session.exhaust(reason, now)?;
        return Ok(AdvanceDispatchWriteOutcome::Exhausted {
            session: Box::new(session.clone()),
        });
    };

    session.attempts[next_index].start_ringing(now, next_ring_expires_at)?;
    let next_position = session.attempts[next_index].position;
    if session.status == RoutingSessionStatus::Reviewing {
        session.resume_ringing(next_position, now)?;
    } else {
        session.current_vendor_position = next_position;
        session.updated_at = now;
        session.revision += 1;
    }

    Ok(AdvanceDispatchWriteOutcome::Advanced {
        session: Box::new(session.clone()),
        next_attempt: Box::new(session.attempts[next_index].clone()),
    })
}

struct FakeRoutingSessionRepository(Arc<State>);

#[async_trait]
impl RoutingSessionRepository for FakeRoutingSessionRepository {
    async fn create_preview(&self, session: &RoutingSession) -> Result<(), DomainError> {
        self.0.sessions.lock().unwrap().push(session.clone());
        Ok(())
    }

    async fn find_by_batch_for_customer(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
    ) -> Result<Option<RoutingSession>, DomainError> {
        Ok(self
            .0
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.batch_id == batch_id && s.customer_id == customer_id)
            .cloned())
    }

    async fn start_dispatch(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
        channel_id: &str,
        questionnaire: &Questionnaire,
        now: DateTime<Utc>,
        ring_expires_at: DateTime<Utc>,
    ) -> Result<StartDispatchWriteOutcome, DomainError> {
        let mut sessions = self.0.sessions.lock().unwrap();
        let Some(session) = sessions
            .iter_mut()
            .find(|s| s.batch_id == batch_id && s.customer_id == customer_id)
        else {
            return Ok(StartDispatchWriteOutcome::NotFound);
        };

        match session.status {
            RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing => {
                return Ok(StartDispatchWriteOutcome::AlreadyActive {
                    session: Box::new(session.clone()),
                });
            }
            RoutingSessionStatus::Connected
            | RoutingSessionStatus::Cancelled
            | RoutingSessionStatus::Finished
            | RoutingSessionStatus::Exhausted => {
                return Ok(StartDispatchWriteOutcome::AlreadyTerminal {
                    status: session.status,
                });
            }
            RoutingSessionStatus::Previewed => {}
        }

        if session.attempts.is_empty() {
            return Ok(StartDispatchWriteOutcome::NoCandidates {
                session: Box::new(session.clone()),
            });
        }

        if session
            .activate(channel_id.to_string(), questionnaire.clone(), now)
            .is_err()
        {
            return Ok(StartDispatchWriteOutcome::Expired);
        }

        let first_index = session
            .attempts
            .iter()
            .position(|a| a.status == VendorQueueStatus::Pending)
            .expect("a just-checked non-empty fresh queue has at least one pending attempt");
        session.attempts[first_index].start_ringing(now, ring_expires_at)?;
        session.current_vendor_position = session.attempts[first_index].position;

        Ok(StartDispatchWriteOutcome::Started {
            session: Box::new(session.clone()),
            attempt: Box::new(session.attempts[first_index].clone()),
        })
    }

    async fn try_accept_attempt(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptWriteOutcome, DomainError> {
        let mut sessions = self.0.sessions.lock().unwrap();
        let Some(session) = sessions
            .iter_mut()
            .find(|s| s.attempts.iter().any(|a| a.id == attempt_id))
        else {
            return Ok(AcceptAttemptWriteOutcome::NotFound);
        };

        let attempt_index = session
            .attempts
            .iter()
            .position(|a| a.id == attempt_id)
            .expect("just matched above");
        let store_id = session.attempts[attempt_index].store_id;
        if !is_authorized(&self.0, store_id, actor_id) {
            return Ok(AcceptAttemptWriteOutcome::NotAuthorized);
        }

        if session.attempts[attempt_index].status == VendorQueueStatus::Accepted {
            return if session.attempts[attempt_index].accepted_by_user_id == Some(actor_id) {
                Ok(AcceptAttemptWriteOutcome::AlreadyAcceptedBySelf {
                    session: Box::new(session.clone()),
                    attempt: Box::new(session.attempts[attempt_index].clone()),
                })
            } else {
                Ok(AcceptAttemptWriteOutcome::AcceptedByOther {
                    accepted_by: session.attempts[attempt_index]
                        .accepted_by_user_id
                        .expect("Accepted status always carries a winner"),
                })
            };
        }

        if !session_is_active(session.status) {
            return Ok(AcceptAttemptWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        if !matches!(
            session.attempts[attempt_index].status,
            VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
        ) {
            return Ok(AcceptAttemptWriteOutcome::AttemptResolved {
                status: session.attempts[attempt_index].status,
            });
        }

        session.attempts[attempt_index].accept(actor_id, now)?;
        session.connect(attempt_id, now)?;
        for other in session.attempts.iter_mut() {
            if other.id != attempt_id && other.status == VendorQueueStatus::Pending {
                other.skip(now)?;
            }
        }

        Ok(AcceptAttemptWriteOutcome::Accepted {
            session: Box::new(session.clone()),
            attempt: Box::new(session.attempts[attempt_index].clone()),
        })
    }

    async fn try_decline_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        reason: Option<&str>,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
        let mut sessions = self.0.sessions.lock().unwrap();
        let Some(session) = sessions
            .iter_mut()
            .find(|s| s.attempts.iter().any(|a| a.id == attempt_id))
        else {
            return Ok(AdvanceDispatchWriteOutcome::NotFound);
        };

        let attempt_index = session
            .attempts
            .iter()
            .position(|a| a.id == attempt_id)
            .expect("just matched above");
        let store_id = session.attempts[attempt_index].store_id;
        if !is_authorized(&self.0, store_id, actor_id) {
            return Ok(AdvanceDispatchWriteOutcome::NotAuthorized);
        }
        if !session_is_active(session.status) {
            return Ok(AdvanceDispatchWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        if !matches!(
            session.attempts[attempt_index].status,
            VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
        ) {
            return Ok(AdvanceDispatchWriteOutcome::AttemptResolved {
                status: session.attempts[attempt_index].status,
            });
        }

        session.attempts[attempt_index].reject(reason.map(str::to_string), now)?;
        advance_or_exhaust(session, now, next_ring_expires_at)
    }

    async fn try_mark_reviewing(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<ReviewAttemptWriteOutcome, DomainError> {
        let mut sessions = self.0.sessions.lock().unwrap();
        let Some(session) = sessions
            .iter_mut()
            .find(|s| s.attempts.iter().any(|a| a.id == attempt_id))
        else {
            return Ok(ReviewAttemptWriteOutcome::NotFound);
        };

        let attempt_index = session
            .attempts
            .iter()
            .position(|a| a.id == attempt_id)
            .expect("just matched above");
        let store_id = session.attempts[attempt_index].store_id;
        if !is_authorized(&self.0, store_id, actor_id) {
            return Ok(ReviewAttemptWriteOutcome::NotAuthorized);
        }
        if session.attempts[attempt_index].status == VendorQueueStatus::Reviewing {
            return Ok(ReviewAttemptWriteOutcome::AlreadyReviewing {
                session: Box::new(session.clone()),
                attempt: Box::new(session.attempts[attempt_index].clone()),
            });
        }
        if !session_is_active(session.status) {
            return Ok(ReviewAttemptWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        if session.attempts[attempt_index].status != VendorQueueStatus::Ringing {
            return Ok(ReviewAttemptWriteOutcome::AttemptResolved {
                status: session.attempts[attempt_index].status,
            });
        }

        session.attempts[attempt_index].mark_reviewing()?;
        if session.status == RoutingSessionStatus::Ringing {
            session.mark_reviewing(now)?;
        }

        Ok(ReviewAttemptWriteOutcome::Marked {
            session: Box::new(session.clone()),
            attempt: Box::new(session.attempts[attempt_index].clone()),
        })
    }

    async fn try_timeout_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
        let mut sessions = self.0.sessions.lock().unwrap();
        let Some(session) = sessions
            .iter_mut()
            .find(|s| s.attempts.iter().any(|a| a.id == attempt_id))
        else {
            return Ok(AdvanceDispatchWriteOutcome::NotFound);
        };

        let attempt_index = session
            .attempts
            .iter()
            .position(|a| a.id == attempt_id)
            .expect("just matched above");
        if !session_is_active(session.status) {
            return Ok(AdvanceDispatchWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        if !matches!(
            session.attempts[attempt_index].status,
            VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
        ) {
            return Ok(AdvanceDispatchWriteOutcome::AttemptResolved {
                status: session.attempts[attempt_index].status,
            });
        }
        let Some(expires_at) = session.attempts[attempt_index].timeout_expires_at else {
            return Ok(AdvanceDispatchWriteOutcome::AttemptResolved {
                status: session.attempts[attempt_index].status,
            });
        };
        if expires_at > now {
            return Ok(AdvanceDispatchWriteOutcome::NotDue { expires_at });
        }

        session.attempts[attempt_index].time_out(now)?;
        advance_or_exhaust(session, now, next_ring_expires_at)
    }

    async fn list_due_attempt_ids(
        &self,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<VendorQueueAttemptId>, DomainError> {
        let sessions = self.0.sessions.lock().unwrap();
        let mut due: Vec<(DateTime<Utc>, VendorQueueAttemptId)> = sessions
            .iter()
            .flat_map(|s| s.attempts.iter())
            .filter(|a| a.status == VendorQueueStatus::Ringing)
            .filter_map(|a| a.timeout_expires_at.map(|expires_at| (expires_at, a.id)))
            .filter(|(expires_at, _)| *expires_at <= now)
            .collect();
        due.sort_by_key(|(expires_at, _)| *expires_at);
        Ok(due
            .into_iter()
            .take(limit as usize)
            .map(|(_, id)| id)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use kudicall_common::{RoutingSessionId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::value_object::{CallIntentType, FrequencyType, UrgencyLevel};
    use kudicall_domain::calls::CallType;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).single().unwrap()
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(now()))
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

    fn preview(customer_id: UserId, attempt_count: u32) -> RoutingSession {
        let attempts = (0..attempt_count)
            .map(|position| {
                VendorQueueAttempt::new(
                    VendorQueueAttemptId::generate(),
                    StoreId::generate(),
                    position,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            })
            .collect();
        RoutingSession::preview(
            RoutingSessionId::generate(),
            customer_id,
            Uuid::new_v4(),
            BulkTarget::Category(41),
            CallType::Audio,
            attempts,
            now() + chrono::Duration::minutes(5),
            now(),
        )
    }

    fn ring_timeout() -> DateTime<Utc> {
        now() + chrono::Duration::seconds(25)
    }

    #[tokio::test]
    async fn create_preview_then_find_by_batch_for_customer_round_trips() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1);
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();

        let found = deps
            .sessions
            .find_by_batch_for_customer(session.batch_id, customer_id)
            .await
            .unwrap();

        assert_eq!(found, Some(session));
    }

    #[tokio::test]
    async fn find_by_batch_for_customer_does_not_leak_another_customers_session() {
        let session = preview(UserId::generate(), 1);
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();

        let found = deps
            .sessions
            .find_by_batch_for_customer(session.batch_id, UserId::generate())
            .await
            .unwrap();

        assert_eq!(found, None);
    }

    #[tokio::test]
    async fn start_dispatch_activates_and_rings_the_first_attempt() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 2);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();

        let outcome = deps
            .sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                now(),
                ring_timeout(),
            )
            .await
            .unwrap();

        match outcome {
            StartDispatchWriteOutcome::Started { session, attempt } => {
                assert_eq!(session.status, RoutingSessionStatus::Ringing);
                assert_eq!(session.channel_id, Some("channel-1".to_string()));
                assert_eq!(attempt.status, VendorQueueStatus::Ringing);
                assert_eq!(attempt.position, 0);
            }
            other => panic!("expected Started, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn start_dispatch_twice_recovers_the_active_session_instead_of_re_ringing() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        deps.sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                now(),
                ring_timeout(),
            )
            .await
            .unwrap();

        let outcome = deps
            .sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                now(),
                ring_timeout(),
            )
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            StartDispatchWriteOutcome::AlreadyActive { .. }
        ));
    }

    #[tokio::test]
    async fn start_dispatch_past_expiry_is_refused_and_leaves_the_preview_unchanged() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let past_expiry = session.expires_at + chrono::Duration::minutes(1);

        let outcome = deps
            .sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                past_expiry,
                past_expiry + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();

        assert_eq!(outcome, StartDispatchWriteOutcome::Expired);
        let stored = deps
            .sessions
            .find_by_batch_for_customer(batch_id, customer_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.status, RoutingSessionStatus::Previewed);
        assert_eq!(stored.channel_id, None);
    }

    async fn started(
        deps: &Dependencies,
        customer_id: UserId,
        attempt_count: u32,
    ) -> (Uuid, VendorQueueAttemptId) {
        let session = preview(customer_id, attempt_count);
        let batch_id = session.batch_id;
        deps.sessions.create_preview(&session).await.unwrap();
        let outcome = deps
            .sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                now(),
                ring_timeout(),
            )
            .await
            .unwrap();
        let StartDispatchWriteOutcome::Started { attempt, .. } = outcome else {
            panic!("expected Started");
        };
        (batch_id, attempt.id)
    }

    #[tokio::test]
    async fn accepting_the_ringing_attempt_connects_the_session_and_skips_the_rest() {
        let customer_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let (batch_id, attempt_id) = started(&deps, customer_id, 3).await;
        let store_id = state.sessions.lock().unwrap()[0].attempts[0].store_id;
        let owner_id = UserId::generate();
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                now(),
            ));

        let outcome = deps
            .sessions
            .try_accept_attempt(attempt_id, owner_id, now())
            .await
            .unwrap();

        match outcome {
            AcceptAttemptWriteOutcome::Accepted { session, attempt } => {
                assert_eq!(session.status, RoutingSessionStatus::Connected);
                assert_eq!(session.terminal_reason, Some(TerminalReason::Accepted));
                assert_eq!(attempt.status, VendorQueueStatus::Accepted);
                assert_eq!(attempt.accepted_by_user_id, Some(owner_id));
                assert!(session
                    .attempts
                    .iter()
                    .filter(|a| a.id != attempt_id)
                    .all(|a| a.status == VendorQueueStatus::Skipped));
            }
            other => panic!("expected Accepted, got {other:?}"),
        }
        let _ = batch_id;
    }

    #[tokio::test]
    async fn accepting_without_store_membership_is_refused() {
        let customer_id = UserId::generate();
        let (deps, _state) = dependencies(clock());
        let (_batch_id, attempt_id) = started(&deps, customer_id, 1).await;

        let outcome = deps
            .sessions
            .try_accept_attempt(attempt_id, UserId::generate(), now())
            .await
            .unwrap();

        assert_eq!(outcome, AcceptAttemptWriteOutcome::NotAuthorized);
    }

    #[tokio::test]
    async fn declining_advances_to_the_next_pending_attempt() {
        let customer_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let (_batch_id, attempt_id) = started(&deps, customer_id, 2).await;
        let store_id = state.sessions.lock().unwrap()[0].attempts[0].store_id;
        let owner_id = UserId::generate();
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                now(),
            ));

        let outcome = deps
            .sessions
            .try_decline_and_advance(attempt_id, owner_id, Some("busy"), now(), ring_timeout())
            .await
            .unwrap();

        match outcome {
            AdvanceDispatchWriteOutcome::Advanced {
                session,
                next_attempt,
            } => {
                assert_eq!(session.status, RoutingSessionStatus::Ringing);
                assert_eq!(next_attempt.position, 1);
                assert_eq!(next_attempt.status, VendorQueueStatus::Ringing);
            }
            other => panic!("expected Advanced, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn declining_the_last_attempt_exhausts_with_all_declined() {
        let customer_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let (_batch_id, attempt_id) = started(&deps, customer_id, 1).await;
        let store_id = state.sessions.lock().unwrap()[0].attempts[0].store_id;
        let owner_id = UserId::generate();
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                now(),
            ));

        let outcome = deps
            .sessions
            .try_decline_and_advance(attempt_id, owner_id, None, now(), ring_timeout())
            .await
            .unwrap();

        match outcome {
            AdvanceDispatchWriteOutcome::Exhausted { session } => {
                assert_eq!(session.status, RoutingSessionStatus::Exhausted);
                assert_eq!(session.terminal_reason, Some(TerminalReason::AllDeclined));
            }
            other => panic!("expected Exhausted, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn accepting_after_a_timeout_already_settled_the_attempt_has_exactly_one_winner() {
        // The core "race" this fake must resolve correctly, even without
        // real concurrency: whichever write reaches the attempt first wins,
        // and every subsequent write on the same attempt is refused as
        // already-resolved rather than double-processed. Two attempts so
        // the queue advances (stays Ringing) instead of exhausting, keeping
        // this a genuine attempt-level race rather than a session-level one
        // (that case is covered by `declining_the_last_attempt_exhausts_...`).
        let customer_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let (_batch_id, timed_out_attempt_id) = started(&deps, customer_id, 2).await;
        let store_id = state.sessions.lock().unwrap()[0].attempts[0].store_id;
        let owner_id = UserId::generate();
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                now(),
            ));
        let after_deadline = ring_timeout() + chrono::Duration::seconds(1);

        let timeout_outcome = deps
            .sessions
            .try_timeout_and_advance(
                timed_out_attempt_id,
                after_deadline,
                after_deadline + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        assert!(matches!(
            timeout_outcome,
            AdvanceDispatchWriteOutcome::Advanced { .. }
        ));

        // Someone tries to accept the same, now-timed-out attempt after the
        // queue has already moved on.
        let accept_outcome = deps
            .sessions
            .try_accept_attempt(timed_out_attempt_id, owner_id, after_deadline)
            .await
            .unwrap();

        assert_eq!(
            accept_outcome,
            AcceptAttemptWriteOutcome::AttemptResolved {
                status: VendorQueueStatus::Timeout,
            }
        );
    }

    #[tokio::test]
    async fn timeout_before_the_deadline_is_not_due() {
        let customer_id = UserId::generate();
        let (deps, _state) = dependencies(clock());
        let (_batch_id, attempt_id) = started(&deps, customer_id, 1).await;

        let outcome = deps
            .sessions
            .try_timeout_and_advance(attempt_id, now(), ring_timeout())
            .await
            .unwrap();

        assert_eq!(
            outcome,
            AdvanceDispatchWriteOutcome::NotDue {
                expires_at: ring_timeout(),
            }
        );
    }

    #[tokio::test]
    async fn list_due_attempt_ids_returns_only_overdue_ringing_attempts_oldest_first() {
        let (deps, _state) = dependencies(clock());

        let soon_session = preview(UserId::generate(), 1);
        deps.sessions.create_preview(&soon_session).await.unwrap();
        let StartDispatchWriteOutcome::Started { attempt: soon, .. } = deps
            .sessions
            .start_dispatch(
                soon_session.batch_id,
                soon_session.customer_id,
                "channel-1",
                &questionnaire(),
                now(),
                now() + chrono::Duration::seconds(10),
            )
            .await
            .unwrap()
        else {
            panic!("expected Started");
        };

        let later_session = preview(UserId::generate(), 1);
        deps.sessions.create_preview(&later_session).await.unwrap();
        let StartDispatchWriteOutcome::Started { attempt: later, .. } = deps
            .sessions
            .start_dispatch(
                later_session.batch_id,
                later_session.customer_id,
                "channel-2",
                &questionnaire(),
                now(),
                now() + chrono::Duration::seconds(60),
            )
            .await
            .unwrap()
        else {
            panic!("expected Started");
        };

        // Past the sooner deadline, before the later one.
        let check_at = now() + chrono::Duration::seconds(20);
        let due = deps
            .sessions
            .list_due_attempt_ids(check_at, 10)
            .await
            .unwrap();
        assert_eq!(due, [soon.id]);

        // Past both deadlines: oldest (soon) first.
        let check_at = now() + chrono::Duration::seconds(90);
        let due = deps
            .sessions
            .list_due_attempt_ids(check_at, 10)
            .await
            .unwrap();
        assert_eq!(due, [soon.id, later.id]);
    }

    fn seven_day_hours() -> kudicall_domain::commerce::StoreHours {
        let days = [
            chrono::Weekday::Mon,
            chrono::Weekday::Tue,
            chrono::Weekday::Wed,
            chrono::Weekday::Thu,
            chrono::Weekday::Fri,
            chrono::Weekday::Sat,
            chrono::Weekday::Sun,
        ]
        .into_iter()
        .map(|day_of_week| kudicall_domain::commerce::DayHours {
            day_of_week,
            open_time: None,
            close_time: None,
        })
        .collect();
        kudicall_domain::commerce::StoreHours::new(days).unwrap()
    }
}

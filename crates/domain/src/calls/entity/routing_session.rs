//! The [`RoutingSession`] entity: the sequential/batch vendor dispatch a
//! category or keyword call goes through when the caller previewed
//! candidates first (`POST /v1/calls/batch-candidates`). Owns its
//! [`VendorQueueAttempt`]s the same way `commerce::entity::Order` owns its
//! `OrderItem`s.

use chrono::{DateTime, Utc};
use kudicall_common::{RoutingSessionId, UserId, VendorQueueAttemptId};
use uuid::Uuid;

use crate::calls::entity::VendorQueueAttempt;
use crate::calls::value_object::{BulkTarget, Questionnaire, RoutingSessionStatus, TerminalReason};
use crate::error::DomainError;

/// Whether a routed call is audio or video. Set once ringing starts —
/// `routing_sessions.call_type` is nullable because it is unknown at
/// `Previewed` time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallType {
    /// Audio-only.
    Audio,
    /// Audio and video.
    Video,
}

impl CallType {
    /// The stable text form persisted in the `call_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            CallType::Audio => "audio",
            CallType::Video => "video",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "audio" => Some(CallType::Audio),
            "video" => Some(CallType::Video),
            _ => None,
        }
    }
}

/// A sequential/batch vendor-dispatch session. Mirrors `routing_sessions`
/// (`crates/legacy/migrations/20260715000001_create_routing_sessions.sql`,
/// `20260716000009_add_batch_dispatch_fields.sql`). Correlates to its `Call`
/// via `channel_id`, not a foreign key — see this plan's discrepancy note.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutingSession {
    /// This session's identifier.
    pub id: RoutingSessionId,
    /// The customer this session is dispatching on behalf of.
    pub customer_id: UserId,
    /// The channel id used for dispatch. Absent while the session is only a
    /// preview and set when dispatch is activated.
    pub channel_id: Option<String>,
    /// The client-facing snapshot id (`routing_sessions.batch_id`), distinct
    /// from `id` the same way `VendorQueueAttempt::id` is distinct from
    /// legacy's internal `vendor_queue.id` — this domain entity uses the
    /// stable client-facing one throughout, not a second internal id.
    pub batch_id: Uuid,
    /// What this session is dispatching against.
    pub target: BulkTarget,
    /// This session's current lifecycle state.
    pub status: RoutingSessionStatus,
    /// The queue position currently being tried.
    pub current_vendor_position: u32,
    /// The customer's confirmed pre-call questionnaire. Absent while the
    /// session is only a preview and set when dispatch is activated.
    pub questionnaire: Option<Questionnaire>,
    /// Every candidate in ring order.
    pub attempts: Vec<VendorQueueAttempt>,
    /// Monotonic revision counter for event ordering (client-visible).
    pub revision: u32,
    /// Tracks questionnaire updates during dispatch, separately from
    /// `revision`.
    pub questionnaire_revision: u32,
    /// Which attempt was accepted, once one is.
    pub accepted_attempt_id: Option<VendorQueueAttemptId>,
    /// Why the session stopped, once it has.
    pub terminal_reason: Option<TerminalReason>,
    /// Audio or video, selected when the candidate preview is created.
    pub call_type: CallType,
    /// The deadline after which this preview may no longer be activated.
    pub expires_at: DateTime<Utc>,
    /// When the candidate pool was built.
    pub created_at: DateTime<Utc>,
    /// When this session was last updated.
    pub updated_at: DateTime<Utc>,
    /// When this session concluded, if it has.
    pub finished_at: Option<DateTime<Utc>>,
}

impl RoutingSession {
    /// Build an immutable candidate snapshot in `Previewed`, revision 1.
    #[allow(clippy::too_many_arguments)]
    pub fn preview(
        id: RoutingSessionId,
        customer_id: UserId,
        batch_id: Uuid,
        target: BulkTarget,
        call_type: CallType,
        attempts: Vec<VendorQueueAttempt>,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            customer_id,
            channel_id: None,
            batch_id,
            target,
            status: RoutingSessionStatus::Previewed,
            current_vendor_position: 0,
            questionnaire: None,
            attempts,
            revision: 1,
            questionnaire_revision: 1,
            accepted_attempt_id: None,
            terminal_reason: None,
            call_type,
            expires_at,
            created_at: now,
            updated_at: now,
            finished_at: None,
        }
    }

    /// Attach the confirmed questionnaire and channel, then enter `Ringing`.
    ///
    /// Activation is only valid for an unexpired `Previewed` session. Both
    /// active-state fields are installed together so a ringing session cannot
    /// exist without either one.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] if the session is not
    /// previewed or its preview deadline has passed.
    pub fn activate(
        &mut self,
        channel_id: String,
        questionnaire: Questionnaire,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if self.status != RoutingSessionStatus::Previewed || now > self.expires_at {
            return Err(DomainError::InvalidRoutingSessionTransition {
                from: self.status,
                to: RoutingSessionStatus::Ringing,
            });
        }

        self.channel_id = Some(channel_id);
        self.questionnaire = Some(questionnaire);
        self.transition_to(RoutingSessionStatus::Ringing, None, now)
    }

    /// Record that the active attempt is being reviewed.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] unless the session is
    /// currently ringing.
    pub fn mark_reviewing(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition_to(RoutingSessionStatus::Reviewing, None, now)
    }

    /// Return from `Reviewing` to `Ringing` at the next active queue position.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] unless the session is
    /// currently being reviewed.
    pub fn resume_ringing(&mut self, position: u32, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition_to(RoutingSessionStatus::Ringing, None, now)?;
        self.current_vendor_position = position;
        Ok(())
    }

    /// Connect one accepted attempt and stamp the required terminal state.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] unless acceptance is
    /// legal from the current active state.
    pub fn connect(
        &mut self,
        attempt_id: VendorQueueAttemptId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.transition_to(
            RoutingSessionStatus::Connected,
            Some(TerminalReason::Accepted),
            now,
        )?;
        self.accepted_attempt_id = Some(attempt_id);
        Ok(())
    }

    /// Exhaust the queue with a deterministic non-accepted reason.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] if exhaustion is not
    /// legal from the current active state or `reason` is not an exhaustion
    /// reason.
    pub fn exhaust(
        &mut self,
        reason: TerminalReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if !matches!(
            reason,
            TerminalReason::AllDeclined
                | TerminalReason::AllTimedOut
                | TerminalReason::NoVendorsAvailable
                | TerminalReason::Mixed
        ) {
            return Err(DomainError::InvalidRoutingSessionTransition {
                from: self.status,
                to: RoutingSessionStatus::Exhausted,
            });
        }
        self.transition_to(RoutingSessionStatus::Exhausted, Some(reason), now)
    }

    /// Move to `next`, incrementing `revision`.
    ///
    /// Terminal transitions require a reason and non-terminal transitions
    /// reject one, preventing active sessions from carrying terminal data.
    ///
    /// # Errors
    /// [`DomainError::InvalidRoutingSessionTransition`] if `self.status`
    /// does not permit moving to `next`.
    pub fn transition_to(
        &mut self,
        next: RoutingSessionStatus,
        terminal_reason: Option<TerminalReason>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let is_terminal = matches!(
            next,
            RoutingSessionStatus::Connected
                | RoutingSessionStatus::Cancelled
                | RoutingSessionStatus::Finished
                | RoutingSessionStatus::Exhausted
        );
        if !self.status.can_transition_to(next) || is_terminal != terminal_reason.is_some() {
            return Err(DomainError::InvalidRoutingSessionTransition {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        self.updated_at = now;
        self.revision += 1;
        if let Some(reason) = terminal_reason {
            self.terminal_reason = Some(reason);
        }
        if is_terminal {
            self.finished_at = Some(now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::value_object::{CallIntentType, FrequencyType, UrgencyLevel};
    use chrono::TimeZone;
    use kudicall_common::KeywordId;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "x".repeat(100),
            urgency_level: UrgencyLevel::SomewhatUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: FrequencyType::Once,
            images: vec![],
        }
    }

    fn session() -> RoutingSession {
        RoutingSession::preview(
            RoutingSessionId::generate(),
            UserId::generate(),
            Uuid::new_v4(),
            BulkTarget::Keyword(KeywordId::generate()),
            CallType::Audio,
            vec![],
            Utc.timestamp_opt(1_700_000_300, 0).unwrap(),
            now(),
        )
    }

    #[test]
    fn a_preview_has_no_channel_or_questionnaire_but_has_call_type_and_expiry() {
        let expires_at = Utc.timestamp_opt(1_700_000_300, 0).unwrap();
        let s = RoutingSession::preview(
            RoutingSessionId::generate(),
            UserId::generate(),
            Uuid::new_v4(),
            BulkTarget::Keyword(KeywordId::generate()),
            CallType::Video,
            vec![],
            expires_at,
            now(),
        );

        assert_eq!(s.channel_id, None);
        assert_eq!(s.questionnaire, None);
        assert_eq!(s.call_type, CallType::Video);
        assert_eq!(s.expires_at, expires_at);
    }

    #[test]
    fn activation_sets_channel_and_questionnaire_and_increments_revision_once() {
        let mut s = session();
        let confirmed = questionnaire();

        s.activate("channel-1".to_string(), confirmed.clone(), now())
            .unwrap();

        assert_eq!(s.status, RoutingSessionStatus::Ringing);
        assert_eq!(s.channel_id.as_deref(), Some("channel-1"));
        assert_eq!(s.questionnaire, Some(confirmed));
        assert_eq!(s.revision, 2);
    }

    #[test]
    fn an_expired_preview_is_not_activated_by_the_entity_contract() {
        let mut s = session();
        let after_expiry = Utc.timestamp_opt(1_700_000_301, 0).unwrap();

        assert!(s
            .activate("channel-1".to_string(), questionnaire(), after_expiry)
            .is_err());
        assert_eq!(s.status, RoutingSessionStatus::Previewed);
        assert_eq!(s.channel_id, None);
        assert_eq!(s.questionnaire, None);
        assert_eq!(s.revision, 1);
    }

    #[test]
    fn ringing_may_connect_without_a_reviewing_event() {
        let mut s = session();
        let accepted_attempt_id = VendorQueueAttemptId::generate();
        s.activate("channel-1".to_string(), questionnaire(), now())
            .unwrap();

        s.connect(accepted_attempt_id, now()).unwrap();

        assert_eq!(s.status, RoutingSessionStatus::Connected);
        assert_eq!(s.accepted_attempt_id, Some(accepted_attempt_id));
        assert_eq!(s.terminal_reason, Some(TerminalReason::Accepted));
        assert_eq!(s.revision, 3);
    }

    #[test]
    fn every_terminal_transition_requires_and_stamps_a_reason() {
        let mut missing_reason = session();
        assert!(missing_reason
            .transition_to(RoutingSessionStatus::Cancelled, None, now())
            .is_err());
        assert_eq!(missing_reason.status, RoutingSessionStatus::Previewed);
        assert_eq!(missing_reason.terminal_reason, None);
        assert_eq!(missing_reason.finished_at, None);
        assert_eq!(missing_reason.revision, 1);

        let mut exhausted = session();
        exhausted
            .activate("channel-1".to_string(), questionnaire(), now())
            .unwrap();
        exhausted
            .exhaust(TerminalReason::AllTimedOut, now())
            .unwrap();
        assert_eq!(exhausted.status, RoutingSessionStatus::Exhausted);
        assert_eq!(exhausted.terminal_reason, Some(TerminalReason::AllTimedOut));
        assert_eq!(exhausted.finished_at, Some(now()));
    }

    #[test]
    fn new_sessions_are_previewed_at_revision_one() {
        let s = session();
        assert_eq!(s.status, RoutingSessionStatus::Previewed);
        assert_eq!(s.revision, 1);
        assert!(s.finished_at.is_none());
    }

    #[test]
    fn reaching_a_terminal_state_stamps_finished_at() {
        let mut s = session();
        let later = Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        s.transition_to(
            RoutingSessionStatus::Cancelled,
            Some(TerminalReason::Cancelled),
            later,
        )
        .unwrap();
        assert_eq!(s.finished_at, Some(later));
    }

    #[test]
    fn reaching_connected_is_terminal_and_stamps_finished_at_and_reason() {
        let mut s = session();
        s.transition_to(RoutingSessionStatus::Ringing, None, now())
            .unwrap();
        s.transition_to(RoutingSessionStatus::Reviewing, None, now())
            .unwrap();
        let later = Utc.timestamp_opt(1_700_000_200, 0).unwrap();
        s.transition_to(
            RoutingSessionStatus::Connected,
            Some(TerminalReason::Accepted),
            later,
        )
        .unwrap();
        assert_eq!(s.finished_at, Some(later));
        assert_eq!(s.terminal_reason, Some(TerminalReason::Accepted));
        // Connected is terminal — no further transition is legal.
        assert_eq!(
            s.transition_to(RoutingSessionStatus::Finished, None, later),
            Err(DomainError::InvalidRoutingSessionTransition {
                from: RoutingSessionStatus::Connected,
                to: RoutingSessionStatus::Finished,
            })
        );
    }

    #[test]
    fn every_successful_transition_increments_revision() {
        let mut s = session();
        assert_eq!(s.revision, 1);
        s.transition_to(RoutingSessionStatus::Ringing, None, now())
            .unwrap();
        assert_eq!(s.revision, 2);
        s.transition_to(RoutingSessionStatus::Reviewing, None, now())
            .unwrap();
        assert_eq!(s.revision, 3);
        s.transition_to(
            RoutingSessionStatus::Cancelled,
            Some(TerminalReason::Cancelled),
            now(),
        )
        .unwrap();
        assert_eq!(s.revision, 4);
    }

    #[test]
    fn a_terminal_session_cannot_transition_again() {
        let mut s = session();
        s.transition_to(
            RoutingSessionStatus::Cancelled,
            Some(TerminalReason::Cancelled),
            now(),
        )
        .unwrap();
        assert_eq!(
            s.transition_to(RoutingSessionStatus::Ringing, None, now()),
            Err(DomainError::InvalidRoutingSessionTransition {
                from: RoutingSessionStatus::Cancelled,
                to: RoutingSessionStatus::Ringing,
            })
        );
    }
}

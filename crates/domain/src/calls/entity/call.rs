//! The [`Call`] entity: the calls bounded context's central aggregate.
//! Covers all three of spec §2's direct dispatch mechanisms (`Direct`,
//! `StoreFanout`, `Bulk`) plus the `Routed` marker for calls dispatched
//! through a separate [`crate::calls::entity::RoutingSession`].

use chrono::{DateTime, Utc};
use kudicall_common::{CallId, UserId};

use crate::calls::entity::routing_session::CallType;
use crate::calls::value_object::{CallStatus, DispatchKind, Questionnaire, TerminalReason};
use crate::error::DomainError;

/// A call. Mirrors `calls`
/// (`crates/legacy/migrations/20250515120000_create_calls_table.sql` plus
/// every later `ALTER TABLE calls` — the full column history is in this
/// plan's file-structure section). `token` (the LiveKit JWT) is
/// deliberately excluded — see this plan's "Interfaces produced" note.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// This call's identifier.
    pub id: CallId,
    /// Who initiated the call.
    pub caller_id: UserId,
    /// How this call's destination is dispatched.
    pub dispatch: DispatchKind,
    /// Audio or video.
    pub call_type: CallType,
    /// The signaling channel id, shared with a `RoutingSession` when
    /// `dispatch` is `Routed`.
    pub channel_id: String,
    /// This call's current lifecycle state.
    pub status: CallStatus,
    /// The pre-call questionnaire, once confirmed. `None` for a `Direct`
    /// call, which has no questionnaire step in legacy.
    pub questionnaire: Option<Questionnaire>,
    /// When the callee accepted.
    pub accepted_at: Option<DateTime<Utc>>,
    /// When the callee declined.
    pub declined_at: Option<DateTime<Utc>>,
    /// Why the callee declined, if given.
    pub decline_reason: Option<String>,
    /// Free-text elaboration when `decline_reason` is `"other"`.
    pub other_reason: Option<String>,
    /// When the call ended.
    pub ended_at: Option<DateTime<Utc>>,
    /// Who ended it.
    pub ended_by: Option<UserId>,
    /// How long the call lasted, once ended.
    pub duration_seconds: Option<i32>,
    /// Why the call was `Missed`, when known (bulk exhaustion only — a lost
    /// accept-race sibling row or a bare hang-up has no reason string in
    /// legacy either). Always `None` for any other status.
    pub terminal_reason: Option<TerminalReason>,
    /// When the call was created.
    pub created_at: DateTime<Utc>,
}

impl Call {
    /// Build a newly initiated call, `Ringing`.
    pub fn new(
        id: CallId,
        caller_id: UserId,
        dispatch: DispatchKind,
        call_type: CallType,
        channel_id: String,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            caller_id,
            dispatch,
            call_type,
            channel_id,
            status: CallStatus::Ringing,
            questionnaire: None,
            accepted_at: None,
            declined_at: None,
            decline_reason: None,
            other_reason: None,
            ended_at: None,
            ended_by: None,
            duration_seconds: None,
            terminal_reason: None,
            created_at: now,
        }
    }

    /// This row's fixed callee for dispatch kinds that carry one.
    ///
    /// Bulk and routed calls resolve recipients outside the call row, so
    /// they return `None`.
    pub fn dispatch_callee(&self) -> Option<UserId> {
        match self.dispatch {
            DispatchKind::Direct { callee_user_id }
            | DispatchKind::StoreFanout { callee_user_id, .. } => Some(callee_user_id),
            DispatchKind::Bulk { .. } | DispatchKind::Routed => None,
        }
    }

    /// The callee answered.
    ///
    /// # Errors
    /// [`DomainError::InvalidCallTransition`] if `self.status` is not
    /// `Ringing`.
    pub fn accept(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition(CallStatus::Accepted)?;
        self.accepted_at = Some(now);
        Ok(())
    }

    /// The callee declined before answering.
    ///
    /// # Errors
    /// [`DomainError::InvalidCallTransition`] if `self.status` is not
    /// `Ringing`.
    pub fn decline(
        &mut self,
        reason: Option<String>,
        other_reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.transition(CallStatus::Declined)?;
        self.declined_at = Some(now);
        self.decline_reason = reason;
        self.other_reason = other_reason;
        Ok(())
    }

    /// Nobody accepted: a lost accept-race sibling row, a hang-up/cancel
    /// while still `Ringing`, or (bulk dispatch only) a ranked queue
    /// exhausted with no acceptance. `reason` is `Some` only for the last
    /// case — legacy has no reason string for the first two.
    ///
    /// # Errors
    /// [`DomainError::InvalidCallTransition`] if `self.status` is not
    /// `Ringing`.
    pub fn miss(
        &mut self,
        reason: Option<TerminalReason>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.transition(CallStatus::Missed)?;
        self.ended_at = Some(now);
        self.terminal_reason = reason;
        Ok(())
    }

    /// The call concluded normally, after being accepted.
    ///
    /// # Errors
    /// [`DomainError::InvalidCallTransition`] if `self.status` is not
    /// `Accepted`.
    pub fn end(
        &mut self,
        ended_by: UserId,
        duration_seconds: Option<i32>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.transition(CallStatus::Ended)?;
        self.ended_at = Some(now);
        self.ended_by = Some(ended_by);
        self.duration_seconds = duration_seconds;
        Ok(())
    }

    fn transition(&mut self, next: CallStatus) -> Result<(), DomainError> {
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidCallTransition {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn call() -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Direct {
                callee_user_id: UserId::generate(),
            },
            CallType::Audio,
            "channel-1".to_string(),
            now(),
        )
    }

    #[test]
    fn new_calls_are_ringing() {
        assert_eq!(call().status, CallStatus::Ringing);
    }

    #[test]
    fn dispatch_callee_resolves_for_direct_and_store_fanout_only() {
        let direct_callee = UserId::generate();
        let mut direct = call();
        direct.dispatch = DispatchKind::Direct {
            callee_user_id: direct_callee,
        };
        assert_eq!(direct.dispatch_callee(), Some(direct_callee));

        let fanout_callee = UserId::generate();
        direct.dispatch = DispatchKind::StoreFanout {
            store_id: kudicall_common::StoreId::generate(),
            callee_user_id: fanout_callee,
        };
        assert_eq!(direct.dispatch_callee(), Some(fanout_callee));

        direct.dispatch = DispatchKind::Bulk {
            target: crate::calls::BulkTarget::Category(41),
            state: crate::calls::BulkDispatchState {
                queue: Vec::new(),
                current_attempt_index: 0,
            },
        };
        assert_eq!(direct.dispatch_callee(), None);

        direct.dispatch = DispatchKind::Routed;
        assert_eq!(direct.dispatch_callee(), None);
    }

    #[test]
    fn accept_stamps_accepted_at() {
        let mut c = call();
        let later = Utc.timestamp_opt(1_700_000_100, 0).unwrap();
        c.accept(later).unwrap();
        assert_eq!(c.status, CallStatus::Accepted);
        assert_eq!(c.accepted_at, Some(later));
    }

    #[test]
    fn decline_stamps_declined_at_and_reason() {
        let mut c = call();
        c.decline(Some("busy".to_string()), None, now()).unwrap();
        assert_eq!(c.status, CallStatus::Declined);
        assert_eq!(c.decline_reason, Some("busy".to_string()));
    }

    #[test]
    fn end_after_accept_stamps_duration() {
        let mut c = call();
        let ender = UserId::generate();
        c.accept(now()).unwrap();
        c.end(ender, Some(42), now()).unwrap();
        assert_eq!(c.status, CallStatus::Ended);
        assert_eq!(c.ended_by, Some(ender));
        assert_eq!(c.duration_seconds, Some(42));
    }

    #[test]
    fn a_hangup_while_still_ringing_is_missed_not_ended() {
        let mut c = call();
        c.miss(None, now()).unwrap();
        assert_eq!(c.status, CallStatus::Missed);
        assert_eq!(c.terminal_reason, None);
    }

    #[test]
    fn a_bulk_exhaustion_miss_carries_its_reason() {
        let mut c = call();
        c.miss(Some(TerminalReason::AllDeclined), now()).unwrap();
        assert_eq!(c.status, CallStatus::Missed);
        assert_eq!(c.terminal_reason, Some(TerminalReason::AllDeclined));
    }

    #[test]
    fn a_declined_call_cannot_be_accepted() {
        let mut c = call();
        c.decline(None, None, now()).unwrap();
        assert_eq!(
            c.accept(now()),
            Err(DomainError::InvalidCallTransition {
                from: CallStatus::Declined,
                to: CallStatus::Accepted,
            })
        );
    }

    #[test]
    fn a_missed_call_cannot_end() {
        let mut c = call();
        c.miss(None, now()).unwrap();
        assert_eq!(
            c.end(UserId::generate(), None, now()),
            Err(DomainError::InvalidCallTransition {
                from: CallStatus::Missed,
                to: CallStatus::Ended,
            })
        );
    }

    #[test]
    fn an_ended_call_cannot_end_again() {
        let mut c = call();
        let ender = UserId::generate();
        c.accept(now()).unwrap();
        c.end(ender, None, now()).unwrap();
        assert_eq!(
            c.end(ender, None, now()),
            Err(DomainError::InvalidCallTransition {
                from: CallStatus::Ended,
                to: CallStatus::Ended,
            })
        );
    }
}

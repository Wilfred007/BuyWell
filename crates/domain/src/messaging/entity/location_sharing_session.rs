//! The [`LocationSharingSession`] entity: one user (`sharer`) live-sharing
//! their location with another (`recipient`), optionally scoped to a
//! conversation. Mirrors legacy's `location_sharing_sessions` table
//! (`crates/legacy/src/services/location_sharing_service.rs`). The raw
//! location updates themselves are not part of this entity — they are
//! ephemeral, privacy-sensitive data stored only in Redis with a TTL (see
//! [`crate::messaging::LocationUpdate`] and the `LocationUpdateStore` port),
//! never persisted to Postgres, matching legacy's own design.

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, LocationSharingSessionId, UserId};

use crate::error::DomainError;
use crate::messaging::value_object::LocationSharingStatus;

/// A live location-sharing session between two users.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationSharingSession {
    /// This session's identifier.
    pub id: LocationSharingSessionId,
    /// The conversation this session is attached to, if any.
    pub conversation_id: Option<ConversationId>,
    /// The user sharing their location.
    pub sharer_id: UserId,
    /// The user receiving it.
    pub recipient_id: UserId,
    /// This session's current lifecycle state.
    pub status: LocationSharingStatus,
    /// When sharing started.
    pub started_at: DateTime<Utc>,
    /// When sharing ended, if it has.
    pub ended_at: Option<DateTime<Utc>>,
    /// Optional hard expiry — past this instant, no further updates are
    /// accepted and a paused session cannot resume, even if never
    /// explicitly ended.
    pub expires_at: Option<DateTime<Utc>>,
}

impl LocationSharingSession {
    /// Build a fresh, active session.
    ///
    /// # Errors
    /// [`DomainError::CannotShareLocationWithSelf`] if `sharer_id` and
    /// `recipient_id` are the same user.
    pub fn new(
        id: LocationSharingSessionId,
        conversation_id: Option<ConversationId>,
        sharer_id: UserId,
        recipient_id: UserId,
        expires_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if sharer_id == recipient_id {
            return Err(DomainError::CannotShareLocationWithSelf);
        }
        Ok(Self {
            id,
            conversation_id,
            sharer_id,
            recipient_id,
            status: LocationSharingStatus::Active,
            started_at: now,
            ended_at: None,
            expires_at,
        })
    }

    /// Whether `user_id` is this session's sharer or recipient.
    pub fn is_participant(&self, user_id: UserId) -> bool {
        self.sharer_id == user_id || self.recipient_id == user_id
    }

    /// Whether `now` is past this session's `expires_at`, if it has one.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|expiry| now > expiry)
    }

    /// Whether a new location update may be posted right now: the session
    /// must be `Active` and not expired.
    pub fn accepts_updates(&self, now: DateTime<Utc>) -> bool {
        self.status == LocationSharingStatus::Active && !self.is_expired(now)
    }

    /// Suspend an active session.
    ///
    /// # Errors
    /// [`DomainError::InvalidLocationSharingTransition`] if not currently
    /// `Active`.
    pub fn pause(&mut self) -> Result<(), DomainError> {
        self.transition(LocationSharingStatus::Paused)
    }

    /// Resume a paused session.
    ///
    /// # Errors
    /// [`DomainError::InvalidLocationSharingTransition`] if not currently
    /// `Paused`. [`DomainError::LocationSharingSessionExpired`] if `now` is
    /// past `expires_at`.
    pub fn resume(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.is_expired(now) {
            return Err(DomainError::LocationSharingSessionExpired);
        }
        self.transition(LocationSharingStatus::Active)
    }

    /// End a session, from either `Active` or `Paused`.
    ///
    /// # Errors
    /// [`DomainError::InvalidLocationSharingTransition`] if already `Ended`.
    pub fn end(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition(LocationSharingStatus::Ended)?;
        self.ended_at = Some(now);
        Ok(())
    }

    fn transition(&mut self, next: LocationSharingStatus) -> Result<(), DomainError> {
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidLocationSharingTransition {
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

    fn session() -> LocationSharingSession {
        LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            Some(ConversationId::generate()),
            UserId::generate(),
            UserId::generate(),
            None,
            now(),
        )
        .unwrap()
    }

    #[test]
    fn new_rejects_sharing_with_self() {
        let user = UserId::generate();
        let err = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            user,
            user,
            None,
            now(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::CannotShareLocationWithSelf);
    }

    #[test]
    fn new_builds_an_active_session_with_no_ended_at() {
        let s = session();
        assert_eq!(s.status, LocationSharingStatus::Active);
        assert!(s.ended_at.is_none());
    }

    #[test]
    fn is_participant_checks_sharer_and_recipient() {
        let s = session();
        assert!(s.is_participant(s.sharer_id));
        assert!(s.is_participant(s.recipient_id));
        assert!(!s.is_participant(UserId::generate()));
    }

    #[test]
    fn pause_then_resume_round_trips_to_active() {
        let mut s = session();
        s.pause().unwrap();
        assert_eq!(s.status, LocationSharingStatus::Paused);
        s.resume(now()).unwrap();
        assert_eq!(s.status, LocationSharingStatus::Active);
    }

    #[test]
    fn end_from_active_stamps_ended_at() {
        let mut s = session();
        let t = now();
        s.end(t).unwrap();
        assert_eq!(s.status, LocationSharingStatus::Ended);
        assert_eq!(s.ended_at, Some(t));
    }

    #[test]
    fn end_from_paused_is_allowed() {
        let mut s = session();
        s.pause().unwrap();
        s.end(now()).unwrap();
        assert_eq!(s.status, LocationSharingStatus::Ended);
    }

    #[test]
    fn pausing_an_ended_session_is_an_error() {
        let mut s = session();
        s.end(now()).unwrap();
        let err = s.pause().unwrap_err();
        assert_eq!(
            err,
            DomainError::InvalidLocationSharingTransition {
                from: LocationSharingStatus::Ended,
                to: LocationSharingStatus::Paused,
            }
        );
    }

    #[test]
    fn resuming_a_never_paused_session_is_an_error() {
        let mut s = session();
        let err = s.resume(now()).unwrap_err();
        assert_eq!(
            err,
            DomainError::InvalidLocationSharingTransition {
                from: LocationSharingStatus::Active,
                to: LocationSharingStatus::Active,
            }
        );
    }

    #[test]
    fn resuming_past_expiry_is_expired_not_a_transition_error() {
        let expiry = now();
        let mut s = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            UserId::generate(),
            UserId::generate(),
            Some(expiry),
            expiry,
        )
        .unwrap();
        s.pause().unwrap();
        let later = expiry + chrono::Duration::seconds(1);
        let err = s.resume(later).unwrap_err();
        assert_eq!(err, DomainError::LocationSharingSessionExpired);
        assert_eq!(s.status, LocationSharingStatus::Paused);
    }

    #[test]
    fn accepts_updates_only_when_active_and_not_expired() {
        let expiry = now();
        let mut s = LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            UserId::generate(),
            UserId::generate(),
            Some(expiry),
            expiry,
        )
        .unwrap();
        assert!(s.accepts_updates(expiry));
        let later = expiry + chrono::Duration::seconds(1);
        assert!(!s.accepts_updates(later));
        s.pause().unwrap();
        assert!(!s.accepts_updates(expiry));
    }
}

//! The [`VendorQueueAttempt`] entity: one vendor's ring attempt within a
//! [`crate::calls::entity::RoutingSession`]'s candidate queue.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId, VendorQueueAttemptId};
use rust_decimal::Decimal;

use crate::calls::value_object::VendorQueueStatus;
use crate::error::DomainError;

/// One vendor's attempt within a routing session's dispatch queue. Mirrors
/// `vendor_queue`
/// (`crates/legacy/migrations/20260715000002_create_vendor_queue.sql`,
/// `20260715000003_add_timeout_expires_at_to_vendor_queue.sql`,
/// `20260716000009_add_batch_dispatch_fields.sql`). `timeout_job_id` (a
/// Redis job id) is deliberately excluded — infra scheduling state, not
/// domain identity.
#[derive(Debug, Clone, PartialEq)]
pub struct VendorQueueAttempt {
    /// This attempt's identifier (`vendor_queue.attempt_id`, the
    /// client-facing stable id — legacy also has an internal `id`; this
    /// domain entity uses only the stable one, since nothing in the new
    /// stack needs a second, less-stable identifier for the same row).
    pub id: VendorQueueAttemptId,
    /// The store being tried.
    pub store_id: StoreId,
    /// This attempt's position in the queue (0-indexed).
    pub position: u32,
    /// This attempt's current status.
    pub status: VendorQueueStatus,
    /// The store's rating at ranking time, for transparency/debugging —
    /// never re-read live once ranked.
    pub rating_score: Option<Decimal>,
    /// The store's distance from the customer at ranking time.
    pub distance_km: Option<Decimal>,
    /// The store's response rate at ranking time.
    pub response_rate: Option<Decimal>,
    /// When this attempt started ringing.
    pub ring_started_at: Option<DateTime<Utc>>,
    /// When this attempt's ring ended (accepted, declined, or timed out).
    pub ring_ended_at: Option<DateTime<Utc>>,
    /// When this attempt's ring window expires, if currently ringing.
    pub timeout_expires_at: Option<DateTime<Utc>>,
    /// The store's display name at ranking time — a snapshot, same
    /// reasoning as `commerce::entity::OrderItem::product_name`.
    pub snapshot_name: Option<String>,
    /// The store's display image URL at ranking time.
    pub snapshot_image_url: Option<String>,
    /// Which team member accepted, if any.
    pub accepted_by_user_id: Option<UserId>,
    /// Human-readable reason for a terminal state.
    pub reason: Option<String>,
}

impl VendorQueueAttempt {
    /// Build a newly queued attempt, `Pending`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: VendorQueueAttemptId,
        store_id: StoreId,
        position: u32,
        rating_score: Option<Decimal>,
        distance_km: Option<Decimal>,
        response_rate: Option<Decimal>,
        snapshot_name: Option<String>,
        snapshot_image_url: Option<String>,
    ) -> Self {
        Self {
            id,
            store_id,
            position,
            status: VendorQueueStatus::Pending,
            rating_score,
            distance_km,
            response_rate,
            ring_started_at: None,
            ring_ended_at: None,
            timeout_expires_at: None,
            snapshot_name,
            snapshot_image_url,
            accepted_by_user_id: None,
            reason: None,
        }
    }

    /// Start ringing and persist the complete response window.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this is a
    /// pending attempt with a deadline later than `now`.
    pub fn start_ringing(
        &mut self,
        now: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if expires_at <= now {
            return Err(DomainError::InvalidVendorQueueAttemptTransition {
                from: self.status,
                to: VendorQueueStatus::Ringing,
            });
        }
        self.transition_to(VendorQueueStatus::Ringing)?;
        self.ring_started_at = Some(now);
        self.timeout_expires_at = Some(expires_at);
        Ok(())
    }

    /// Record that the vendor opened the incoming-call screen.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this
    /// attempt is currently ringing.
    pub fn mark_reviewing(&mut self) -> Result<(), DomainError> {
        self.transition_to(VendorQueueStatus::Reviewing)
    }

    /// Accept this active attempt and record the team member who won it.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this
    /// attempt is ringing or being reviewed.
    pub fn accept(&mut self, user_id: UserId, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.complete(VendorQueueStatus::Accepted, now)?;
        self.accepted_by_user_id = Some(user_id);
        Ok(())
    }

    /// Reject this active attempt and retain the vendor's optional reason.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this
    /// attempt is ringing or being reviewed.
    pub fn reject(
        &mut self,
        reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.complete(VendorQueueStatus::Rejected, now)?;
        self.reason = reason;
        Ok(())
    }

    /// End this active attempt after its response deadline passes.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this
    /// attempt is ringing or being reviewed.
    pub fn time_out(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.complete(VendorQueueStatus::Timeout, now)
    }

    /// Skip an attempt that will not be rung and stamp when it was skipped.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] unless this
    /// attempt is pending.
    pub fn skip(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.complete(VendorQueueStatus::Skipped, now)
    }

    fn complete(&mut self, next: VendorQueueStatus, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.transition_to(next)?;
        self.ring_ended_at = Some(now);
        self.timeout_expires_at = None;
        Ok(())
    }

    /// Move to `next`.
    ///
    /// # Errors
    /// [`DomainError::InvalidVendorQueueAttemptTransition`] if `self.status`
    /// does not permit moving to `next`.
    pub fn transition_to(&mut self, next: VendorQueueStatus) -> Result<(), DomainError> {
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidVendorQueueAttemptTransition {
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

    fn attempt() -> VendorQueueAttempt {
        VendorQueueAttempt::new(
            VendorQueueAttemptId::generate(),
            StoreId::generate(),
            0,
            None,
            None,
            None,
            Some("Test Store".to_string()),
            None,
        )
    }

    #[test]
    fn starting_an_attempt_stamps_start_and_deadline() {
        let mut a = attempt();
        let started_at = now();
        let expires_at = started_at + chrono::Duration::seconds(30);

        a.start_ringing(started_at, expires_at).unwrap();

        assert_eq!(a.status, VendorQueueStatus::Ringing);
        assert_eq!(a.ring_started_at, Some(started_at));
        assert_eq!(a.timeout_expires_at, Some(expires_at));
        assert_eq!(a.ring_ended_at, None);
    }

    #[test]
    fn accept_reject_and_timeout_stamp_ring_end_and_clear_deadline() {
        let started_at = now();
        let deadline = started_at + chrono::Duration::seconds(30);
        let ended_at = started_at + chrono::Duration::seconds(10);

        let mut accepted = attempt();
        accepted.start_ringing(started_at, deadline).unwrap();
        accepted.accept(UserId::generate(), ended_at).unwrap();

        let mut rejected = attempt();
        rejected.start_ringing(started_at, deadline).unwrap();
        rejected
            .reject(Some("not available".to_string()), ended_at)
            .unwrap();

        let mut timed_out = attempt();
        timed_out.start_ringing(started_at, deadline).unwrap();
        timed_out.time_out(ended_at).unwrap();

        for completed in [&accepted, &rejected, &timed_out] {
            assert_eq!(completed.ring_ended_at, Some(ended_at));
            assert_eq!(completed.timeout_expires_at, None);
        }
        assert_eq!(accepted.status, VendorQueueStatus::Accepted);
        assert_eq!(rejected.status, VendorQueueStatus::Rejected);
        assert_eq!(rejected.reason.as_deref(), Some("not available"));
        assert_eq!(timed_out.status, VendorQueueStatus::Timeout);
    }

    #[test]
    fn accept_records_the_team_member_who_won() {
        let mut a = attempt();
        let started_at = now();
        let user_id = UserId::generate();
        a.start_ringing(started_at, started_at + chrono::Duration::seconds(30))
            .unwrap();

        a.accept(user_id, started_at + chrono::Duration::seconds(1))
            .unwrap();

        assert_eq!(a.accepted_by_user_id, Some(user_id));
    }

    #[test]
    fn new_attempts_are_pending() {
        assert_eq!(attempt().status, VendorQueueStatus::Pending);
    }

    #[test]
    fn pending_may_move_to_ringing() {
        let mut a = attempt();
        a.transition_to(VendorQueueStatus::Ringing).unwrap();
        assert_eq!(a.status, VendorQueueStatus::Ringing);
    }

    #[test]
    fn a_terminal_attempt_cannot_transition_again() {
        let mut a = attempt();
        a.transition_to(VendorQueueStatus::Ringing).unwrap();
        a.transition_to(VendorQueueStatus::Timeout).unwrap();
        assert_eq!(
            a.transition_to(VendorQueueStatus::Ringing),
            Err(DomainError::InvalidVendorQueueAttemptTransition {
                from: VendorQueueStatus::Timeout,
                to: VendorQueueStatus::Ringing,
            })
        );
    }
}

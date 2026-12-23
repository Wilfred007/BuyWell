//! The [`ChatRequestTarget`] entity: one candidate store notified about a
//! [`crate::messaging::entity::ChatRequest`], and its response.

use chrono::{DateTime, Utc};
use kudicall_common::{ChatRequestId, ChatRequestTargetId, StoreId};
use rust_decimal::Decimal;

use crate::error::DomainError;
use crate::messaging::value_object::ChatRequestTargetStatus;

/// One notified candidate store for a chat request.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequestTarget {
    /// This target's identifier.
    pub id: ChatRequestTargetId,
    /// The request it belongs to.
    pub request_id: ChatRequestId,
    /// The candidate store.
    pub store_id: StoreId,
    /// This store's ranking score at selection time. Meaningful only for
    /// keyword-sourced requests (from [`crate::calls::port::BulkCandidateRanker`],
    /// this project's shared vendor-eligibility ranking — see
    /// `crates/app/src/messaging/start_chat_request.rs`'s doc comment).
    /// Category-sourced targets carry `Decimal::ZERO` here — never a
    /// fabricated relevance number — with `created_at` order as the only
    /// real tie-break, since category ranking has no relevance signal
    /// available in this schema.
    pub score: Decimal,
    /// This store's response.
    pub status: ChatRequestTargetStatus,
    /// When this target was notified.
    pub notified_at: DateTime<Utc>,
    /// When this store responded, if it has.
    pub responded_at: Option<DateTime<Utc>>,
}

impl ChatRequestTarget {
    /// Build a freshly notified, pending target.
    pub fn new(
        id: ChatRequestTargetId,
        request_id: ChatRequestId,
        store_id: StoreId,
        score: Decimal,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            request_id,
            store_id,
            score,
            status: ChatRequestTargetStatus::Pending,
            notified_at: now,
            responded_at: None,
        }
    }

    /// Record this target's response.
    ///
    /// # Errors
    /// [`DomainError::ChatRequestTargetNotPending`] if not currently
    /// `Pending`.
    pub fn respond(&mut self, accepted: bool, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.status != ChatRequestTargetStatus::Pending {
            return Err(DomainError::ChatRequestTargetNotPending);
        }
        self.status = if accepted {
            ChatRequestTargetStatus::Accepted
        } else {
            ChatRequestTargetStatus::Expired
        };
        self.responded_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn target() -> ChatRequestTarget {
        ChatRequestTarget::new(
            ChatRequestTargetId::generate(),
            ChatRequestId::generate(),
            StoreId::generate(),
            dec!(1.25),
            now(),
        )
    }

    #[test]
    fn new_builds_a_pending_target() {
        let t = target();
        assert_eq!(t.status, ChatRequestTargetStatus::Pending);
        assert!(t.responded_at.is_none());
    }

    #[test]
    fn respond_accepted_transitions_to_accepted() {
        let mut t = target();
        t.respond(true, now()).unwrap();
        assert_eq!(t.status, ChatRequestTargetStatus::Accepted);
        assert_eq!(t.responded_at, Some(now()));
    }

    #[test]
    fn respond_declined_transitions_to_expired() {
        let mut t = target();
        t.respond(false, now()).unwrap();
        assert_eq!(t.status, ChatRequestTargetStatus::Expired);
    }

    #[test]
    fn responding_twice_is_an_error() {
        let mut t = target();
        t.respond(true, now()).unwrap();
        let err = t.respond(false, now()).unwrap_err();
        assert_eq!(err, DomainError::ChatRequestTargetNotPending);
    }
}

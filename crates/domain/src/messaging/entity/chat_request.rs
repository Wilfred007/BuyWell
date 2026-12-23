//! The [`ChatRequest`] entity: a customer broadcasting a first message to N
//! candidate vendors for a keyword or a store category, before any
//! conversation exists. Mirrors legacy's `keyword_category_chat_requests`
//! table (`crates/legacy/src/services/keyword_chat_service.rs`), with two
//! deliberate simplifications:
//!
//! - No `Cancelled` status — grepped the legacy service and handler, never
//!   set anywhere, dead code.
//! - No cached `initial_message_text` column on the request itself — legacy
//!   kept a denormalized "latest message" copy here purely for display;
//!   this rebuild's [`crate::messaging::entity::ChatRequestMessage`] list is
//!   the single source of truth, so a reader always joins it instead.

use chrono::{DateTime, Utc};
use kudicall_common::{ChatRequestId, ConversationId, KeywordId, StoreCategoryId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::value_object::ChatRequestStatus;

/// A customer's broadcast request for a keyword or store-category match,
/// before any vendor has accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    /// This request's identifier.
    pub id: ChatRequestId,
    /// The customer who started it.
    pub user_id: UserId,
    /// The keyword this request matches, if keyword-based.
    pub keyword_id: Option<KeywordId>,
    /// The store category this request matches, if category-based.
    pub category_id: Option<StoreCategoryId>,
    /// This request's lifecycle.
    pub status: ChatRequestStatus,
    /// The store that accepted, once assigned.
    pub assigned_store_id: Option<StoreId>,
    /// The conversation created on accept, once assigned.
    pub conversation_id: Option<ConversationId>,
    /// Past this instant, an unaccepted request is dead. Enforced at query
    /// time (matches legacy — no background sweep flips `status`).
    pub expires_at: DateTime<Utc>,
    /// When the request was created.
    pub created_at: DateTime<Utc>,
    /// When the request was last updated.
    pub updated_at: DateTime<Utc>,
}

impl ChatRequest {
    /// Build a freshly broadcast, pending request.
    ///
    /// # Errors
    /// [`DomainError::ChatRequestTargetSelectorRequired`] if neither
    /// `keyword_id` nor `category_id` is given.
    /// [`DomainError::ChatRequestTargetSelectorConflict`] if both are given
    /// — a request matches exactly one selector, matching legacy's
    /// mutually-exclusive `WHERE keyword_id = $1` / `WHERE ... AND
    /// keyword_id IS NULL` query pair.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ChatRequestId,
        user_id: UserId,
        keyword_id: Option<KeywordId>,
        category_id: Option<StoreCategoryId>,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        match (keyword_id, category_id) {
            (None, None) => return Err(DomainError::ChatRequestTargetSelectorRequired),
            (Some(_), Some(_)) => return Err(DomainError::ChatRequestTargetSelectorConflict),
            _ => {}
        }
        Ok(Self {
            id,
            user_id,
            keyword_id,
            category_id,
            status: ChatRequestStatus::Pending,
            assigned_store_id: None,
            conversation_id: None,
            expires_at,
            created_at: now,
            updated_at: now,
        })
    }

    /// Whether `now` is past this request's expiry.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now > self.expires_at
    }

    /// Record that a vendor's store accepted. `conversation_id` is not set
    /// here — the real conversation is a separate aggregate the accepting
    /// store creates immediately afterward; see [`Self::record_conversation`].
    ///
    /// # Errors
    /// [`DomainError::ChatRequestNotPending`] if not currently `Pending`.
    pub fn assign_store(
        &mut self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if self.status != ChatRequestStatus::Pending {
            return Err(DomainError::ChatRequestNotPending);
        }
        self.status = ChatRequestStatus::Assigned;
        self.assigned_store_id = Some(store_id);
        self.updated_at = now;
        Ok(())
    }

    /// Link the conversation created for this now-`Assigned` request. Called
    /// once, immediately after [`Self::assign_store`], by the same
    /// use-case invocation — not a second concurrency-guarded transition.
    pub fn record_conversation(&mut self, conversation_id: ConversationId, now: DateTime<Utc>) {
        self.conversation_id = Some(conversation_id);
        self.updated_at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn keyword_request() -> ChatRequest {
        ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            now() + Duration::minutes(10),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn new_builds_a_pending_keyword_request() {
        let r = keyword_request();
        assert_eq!(r.status, ChatRequestStatus::Pending);
        assert!(r.assigned_store_id.is_none());
    }

    #[test]
    fn new_rejects_neither_selector() {
        let err = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            None,
            None,
            now() + Duration::minutes(10),
            now(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::ChatRequestTargetSelectorRequired);
    }

    #[test]
    fn new_rejects_both_selectors() {
        let err = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            Some(StoreCategoryId::generate()),
            now() + Duration::minutes(10),
            now(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::ChatRequestTargetSelectorConflict);
    }

    #[test]
    fn assign_store_transitions_to_assigned() {
        let mut r = keyword_request();
        let store_id = StoreId::generate();
        r.assign_store(store_id, now()).unwrap();
        assert_eq!(r.status, ChatRequestStatus::Assigned);
        assert_eq!(r.assigned_store_id, Some(store_id));
        assert!(r.conversation_id.is_none());
    }

    #[test]
    fn assigning_twice_is_an_error() {
        let mut r = keyword_request();
        r.assign_store(StoreId::generate(), now()).unwrap();
        let err = r.assign_store(StoreId::generate(), now()).unwrap_err();
        assert_eq!(err, DomainError::ChatRequestNotPending);
    }

    #[test]
    fn record_conversation_sets_the_conversation_id() {
        let mut r = keyword_request();
        r.assign_store(StoreId::generate(), now()).unwrap();
        let conversation_id = ConversationId::generate();
        r.record_conversation(conversation_id, now());
        assert_eq!(r.conversation_id, Some(conversation_id));
    }

    #[test]
    fn is_expired_checks_against_now() {
        let r = keyword_request();
        assert!(!r.is_expired(now()));
        assert!(r.is_expired(now() + Duration::minutes(11)));
    }
}

//! The [`ChatRequestRepository`] port: persistence for chat requests, their
//! notified targets, and their pre-conversation messages.

use chrono::{DateTime, Utc};
use kudicall_common::{ChatRequestId, KeywordId, StoreCategoryId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::{ChatRequest, ChatRequestMessage, ChatRequestTarget};

/// Chat-request persistence.
#[async_trait::async_trait]
pub trait ChatRequestRepository: Send + Sync {
    /// Find a request by id, with no ownership scoping — callers that need
    /// scoping (e.g. [`Self::list_messages`]'s callers) check
    /// `ChatRequest::user_id` or [`Self::list_targets`] themselves.
    async fn find_by_id(&self, id: ChatRequestId) -> Result<Option<ChatRequest>, DomainError>;

    /// Every target (any response status) for a request — used to check
    /// whether an acting vendor is authorized to read it.
    async fn list_targets(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestTarget>, DomainError>;

    /// Find the caller's own still-pending, unexpired request for the same
    /// keyword or category, if one exists — a second post to the same
    /// selector appends a message to it instead of starting a new one,
    /// matching legacy's `find_active_request`.
    async fn find_active(
        &self,
        user_id: UserId,
        keyword_id: Option<KeywordId>,
        category_id: Option<StoreCategoryId>,
        now: DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError>;

    /// Candidate stores assigned to a store category, for a category-based
    /// request. Unlike keyword candidates (ranked via
    /// [`crate::calls::port::BulkCandidateRanker`], the shared vendor-
    /// eligibility ranker), this has no relevance signal to rank by in this
    /// schema — active stores in the category, excluding `requester`'s own,
    /// deterministically ordered oldest-first, capped at `cap`. See
    /// `crates/app/src/messaging/start_chat_request.rs`'s doc comment for
    /// why this lives here rather than on `BulkCandidateRanker`.
    async fn find_category_targets(
        &self,
        category_id: StoreCategoryId,
        requester: UserId,
        cap: u32,
    ) -> Result<Vec<StoreId>, DomainError>;

    /// Persist a freshly created request, its ranked targets, and its first
    /// message in one atomic write.
    async fn create(
        &self,
        request: &ChatRequest,
        targets: &[ChatRequestTarget],
        first_message: &ChatRequestMessage,
    ) -> Result<(), DomainError>;

    /// Append a message to an existing request. Caller has already checked
    /// the request is the caller's own, still pending, and unexpired.
    async fn add_message(&self, message: &ChatRequestMessage) -> Result<(), DomainError>;

    /// List every message on a request, oldest first.
    async fn list_messages(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestMessage>, DomainError>;

    /// List the caller's own pending, unexpired requests.
    async fn list_for_user(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError>;

    /// List pending, unexpired requests targeting any store `user_id` owns
    /// or is a team member of, alongside which store each one targets.
    async fn list_for_store_owner(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<(ChatRequest, StoreId)>, DomainError>;

    /// List pending, unexpired requests targeting one specific store.
    async fn list_for_store(
        &self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError>;

    /// Atomically accept a request on `store_id`'s behalf: only succeeds if
    /// the request is still `Pending`, unexpired, and `store_id` is one of
    /// its still-`Pending` targets. On success, marks the winning target
    /// `Accepted` and every other target `Expired` in the same write.
    /// Returns `None` if the conditions weren't met (already assigned,
    /// expired, or this store isn't an eligible target) — a race loss, not
    /// a server error.
    async fn accept(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError>;

    /// Persist a request's `Assigned` state (`assigned_store_id`/
    /// `conversation_id`) after the app layer has created the real
    /// conversation. Called only after [`Self::accept`] has already
    /// returned `Some`.
    async fn save(&self, request: &ChatRequest) -> Result<(), DomainError>;

    /// Mark `store_id`'s still-pending target on a request as declined.
    /// Returns `false` if the target was not found or already responded to.
    async fn decline(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<bool, DomainError>;
}

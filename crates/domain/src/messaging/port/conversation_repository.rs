//! The [`ConversationRepository`] port.

use async_trait::async_trait;
use kudicall_common::{ConversationId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::{Conversation, ConversationParticipant, ConversationSummary};

/// Persistence for conversations and their participants.
#[async_trait]
pub trait ConversationRepository: Send + Sync {
    /// Persists `conversation` and every entry in `participants` as one
    /// atomic write.
    async fn create(
        &self,
        conversation: &Conversation,
        participants: &[ConversationParticipant],
    ) -> Result<(), DomainError>;

    /// Any existing `Direct` conversation with exactly these two users as
    /// participants (order-independent). `None` if none exists yet — the
    /// caller (`CreateDirectConversation`) then creates one. There is no
    /// DB-level uniqueness backing this: under a concurrent race two direct
    /// conversations for the same pair can both persist, and this method
    /// returns whichever one the query finds first. See spec §2 for why
    /// that race is an accepted, harmless gap rather than a constraint.
    async fn find_direct_between(
        &self,
        user_a: UserId,
        user_b: UserId,
    ) -> Result<Option<Conversation>, DomainError>;

    /// Any existing `Direct` conversation between these two users that is
    /// tagged with `store_id`, order-independent. A store chat is kept apart
    /// from a personal chat with the same person, and from a chat about
    /// another store they own, so this looks at the store link too. Like
    /// [`Self::find_direct_between`] there is no uniqueness constraint behind
    /// it: it returns whichever match the query finds first.
    async fn find_direct_for_store(
        &self,
        user_a: UserId,
        user_b: UserId,
        store_id: StoreId,
    ) -> Result<Option<Conversation>, DomainError>;

    /// Scoped by both `id` and `actor_id` — a non-participant and a
    /// nonexistent id are indistinguishable, mirroring
    /// `AddressRepository::find_by_id`'s no-oracle scoping.
    async fn find_for_participant(
        &self,
        id: ConversationId,
        actor_id: UserId,
    ) -> Result<Option<Conversation>, DomainError>;

    /// Every conversation `user_id` currently participates in.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Conversation>, DomainError>;

    /// Every conversation `user_id` participates in, as chat-list rows, newest
    /// activity first (the newest undeleted message, else the creation time).
    /// `unread_count` is what `user_id` has not read: other people's undeleted
    /// messages after their read cursor, or all of them with no cursor.
    async fn list_summaries_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<ConversationSummary>, DomainError>;

    /// Every group conversation `user_id` currently participates in.
    async fn list_groups_for_user(&self, user_id: UserId)
        -> Result<Vec<Conversation>, DomainError>;

    /// Every participant of conversation `id`.
    async fn list_participants(
        &self,
        id: ConversationId,
    ) -> Result<Vec<ConversationParticipant>, DomainError>;

    /// Whether `user_id` is currently a participant of conversation `id`.
    async fn is_participant(
        &self,
        id: ConversationId,
        user_id: UserId,
    ) -> Result<bool, DomainError>;

    /// Adds a single participant to an existing conversation.
    async fn add_participant(
        &self,
        participant: &ConversationParticipant,
    ) -> Result<(), DomainError>;
}

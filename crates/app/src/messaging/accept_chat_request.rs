//! [`AcceptChatRequest`]: a vendor's store accepts a chat request, opening
//! a real conversation and sending the vendor's first reply. Mirrors
//! legacy's `accept_request_and_send_message`.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{
    ChatRequest, ChatRequestRepository, Conversation, ConversationRepository, Message, MessageBody,
    MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for accepting a chat request.
#[derive(Debug)]
pub struct AcceptChatRequestCommand {
    /// The team member accepting, on `store_id`'s behalf.
    pub vendor_user_id: UserId,
    /// The store accepting. Must be one of the request's still-pending
    /// targets.
    pub store_id: StoreId,
    /// The request being accepted.
    pub request_id: kudicall_common::ChatRequestId,
    /// The vendor's first reply, sent into the newly opened conversation.
    pub message_text: String,
}

/// The result of accepting a chat request.
#[derive(Debug)]
pub struct AcceptChatRequestOutcome {
    /// The now-`Assigned` request.
    pub request: ChatRequest,
    /// The freshly opened conversation.
    pub conversation: Conversation,
    /// The vendor's first message in it.
    pub message: Message,
}

/// Accepts a chat request on behalf of a store.
pub struct AcceptChatRequest {
    requests: Arc<dyn ChatRequestRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl AcceptChatRequest {
    /// Build the use case.
    pub fn new(
        requests: Arc<dyn ChatRequestRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            requests,
            team_members,
            conversations,
            messages,
            realtime,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::NotAuthorizedForStore`] if `cmd.vendor_user_id` is
    ///   not a member of `cmd.store_id`'s team.
    /// - [`DomainError::ChatRequestTargetNotEligible`] if `cmd.store_id` is
    ///   not currently a `Pending` target of `cmd.request_id` (already
    ///   assigned elsewhere, expired, or never targeted) — a race loss, not
    ///   a server error.
    /// - `DomainError::InvalidMessageBody` if `cmd.message_text` is empty
    ///   or too long.
    pub async fn execute(
        &self,
        cmd: AcceptChatRequestCommand,
    ) -> Result<AcceptChatRequestOutcome, UseCaseError> {
        let is_team_member = self
            .team_members
            .find(cmd.store_id, cmd.vendor_user_id)
            .await?
            .is_some();
        if !is_team_member {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let now = self.clock.now();

        let mut request = self
            .requests
            .accept(cmd.request_id, cmd.store_id, now)
            .await?
            .ok_or(DomainError::ChatRequestTargetNotEligible)?;

        let (conversation, participants) = Conversation::create_direct(
            ConversationId::generate(),
            cmd.vendor_user_id,
            request.user_id,
            now,
        )?;
        self.conversations
            .create(&conversation, &participants)
            .await?;

        let message = Message::new(
            MessageId::generate(),
            conversation.id,
            cmd.vendor_user_id,
            MessageBody::parse(&cmd.message_text)?,
            now,
        );
        self.messages.append(&message).await?;

        request.record_conversation(conversation.id, now);
        self.requests.save(&request).await?;

        // Best-effort — the request is already accepted and the
        // conversation already exists; a missed notification doesn't
        // undo either.
        if let Err(e) = self
            .realtime
            .publish(
                request.user_id,
                RealtimeEvent::ChatRequestAccepted {
                    request_id: request.id,
                    store_id: cmd.store_id,
                    conversation_id: conversation.id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish ChatRequestAccepted event: {e}");
        }
        if let Err(e) = self
            .realtime
            .publish(
                request.user_id,
                RealtimeEvent::MessageSent {
                    conversation_id: conversation.id,
                    message_id: message.id,
                    sender_id: cmd.vendor_user_id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish MessageSent event: {e}");
        }

        Ok(AcceptChatRequestOutcome {
            request,
            conversation,
            message,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestId, ChatRequestTargetId, KeywordId, TestClock};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::ChatRequestTarget;
    use kudicall_domain::realtime::RealtimeEvent as Event;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{
        FakeChatRequestRepository, FakeConversationRepository, FakeMessageRepository,
        FakeRealtimePublisher, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        request: ChatRequest,
        targets: Vec<ChatRequestTarget>,
        team_members: Vec<StoreTeamMember>,
    ) -> (AcceptChatRequest, SharedStore, Arc<FakeRealtimePublisher>) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request],
            chat_request_targets: targets,
            ..Default::default()
        }));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members,
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = AcceptChatRequest::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }),
            Arc::new(FakeMessageRepository {
                store: store.clone(),
            }),
            realtime.clone(),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, realtime)
    }

    fn pending_request_with_target(store_id: StoreId) -> (ChatRequest, ChatRequestTarget) {
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let target = ChatRequestTarget::new(
            ChatRequestTargetId::generate(),
            request.id,
            store_id,
            Default::default(),
            t0(),
        );
        (request, target)
    }

    #[tokio::test]
    async fn accepting_opens_a_conversation_and_sends_the_first_message() {
        let store_id = StoreId::generate();
        let vendor = UserId::generate();
        let (request, target) = pending_request_with_target(store_id);
        let customer = request.user_id;
        let request_id = request.id;
        let (uc, store, realtime) = build(
            request,
            vec![target],
            vec![StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
        );

        let outcome = uc
            .execute(AcceptChatRequestCommand {
                vendor_user_id: vendor,
                store_id,
                request_id,
                message_text: "Yes, we have it!".to_string(),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome.request.status,
            kudicall_domain::messaging::ChatRequestStatus::Assigned
        );
        assert_eq!(outcome.request.assigned_store_id, Some(store_id));
        assert_eq!(
            outcome.request.conversation_id,
            Some(outcome.conversation.id)
        );
        assert_eq!(store.lock().unwrap().conversations.len(), 1);
        assert_eq!(store.lock().unwrap().messages.len(), 1);

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 2);
        assert!(published.iter().all(|(user, _)| *user == customer));
        assert!(matches!(published[0].1, Event::ChatRequestAccepted { .. }));
        assert!(matches!(published[1].1, Event::MessageSent { .. }));
    }

    #[tokio::test]
    async fn accepting_an_already_assigned_request_is_rejected() {
        let store_id = StoreId::generate();
        let other_store_id = StoreId::generate();
        let vendor = UserId::generate();
        let (mut request, target) = pending_request_with_target(store_id);
        request.assign_store(other_store_id, t0()).unwrap();
        let request_id = request.id;
        let (uc, _store, _realtime) = build(
            request,
            vec![target],
            vec![StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
        );

        let err = uc
            .execute(AcceptChatRequestCommand {
                vendor_user_id: vendor,
                store_id,
                request_id,
                message_text: "too late".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestTargetNotEligible)
        ));
    }

    #[tokio::test]
    async fn accepting_on_behalf_of_a_non_targeted_store_is_rejected() {
        let store_id = StoreId::generate();
        let not_targeted = StoreId::generate();
        let vendor = UserId::generate();
        let (request, target) = pending_request_with_target(store_id);
        let request_id = request.id;
        let (uc, _store, _realtime) = build(
            request,
            vec![target],
            vec![StoreTeamMember::new(
                not_targeted,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
        );

        let err = uc
            .execute(AcceptChatRequestCommand {
                vendor_user_id: vendor,
                store_id: not_targeted,
                request_id,
                message_text: "hi".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestTargetNotEligible)
        ));
    }

    #[tokio::test]
    async fn a_non_team_member_cannot_accept_on_behalf_of_a_store() {
        let store_id = StoreId::generate();
        let (request, target) = pending_request_with_target(store_id);
        let request_id = request.id;
        let (uc, _store, _realtime) = build(request, vec![target], vec![]);

        let err = uc
            .execute(AcceptChatRequestCommand {
                vendor_user_id: UserId::generate(),
                store_id,
                request_id,
                message_text: "hi".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

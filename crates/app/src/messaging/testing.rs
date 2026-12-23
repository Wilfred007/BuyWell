//! In-memory fakes implementing the messaging ports, for use-case unit
//! tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    ChatAssignmentId, ChatRequestId, ConversationId, InstantProductOfferId, InstantServiceOfferId,
    KeywordId, LocationSharingSessionId, MessageId, StoreCategoryId, StoreId, UserId,
};
use kudicall_domain::calls::port::SfuProvider;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::port::UserRepository;
use kudicall_domain::identity::{Profile, User};
use kudicall_domain::messaging::{
    AssignmentStatus, ChatAssignment, ChatAssignmentRepository, ChatRequest, ChatRequestMessage,
    ChatRequestRepository, ChatRequestStatus, ChatRequestTarget, ChatRequestTargetStatus,
    Conversation, ConversationKind, ConversationLastMessage, ConversationParticipant,
    ConversationPerson, ConversationReadState, ConversationRepository, ConversationSummary,
    DeliveryOutcome, InstantProductOffer, InstantProductOfferRepository, InstantServiceOffer,
    InstantServiceOfferRepository, LocationSharingRepository, LocationSharingSession,
    LocationUpdate, LocationUpdateStore, Message, MessageAttachment, MessageDetail,
    MessageEngagementRepository, MessageReaction, MessageReceipt, MessageRepository, NewDelivery,
    Reaction, ReadAdvance, ReceiptRepository, ReceiptStatus, TeamMemberStatusRepository,
    TeamMemberWorkload,
};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored conversations.
    pub conversations: Vec<Conversation>,
    /// Stored conversation participants.
    pub participants: Vec<ConversationParticipant>,
    /// Stored messages.
    pub messages: Vec<Message>,
    /// Stored canonical message attachments.
    pub message_attachments: Vec<MessageAttachment>,
    /// Stored participant read cursors.
    pub read_states: Vec<ConversationReadState>,
    /// Stored idempotent reactions.
    pub reactions: Vec<MessageReaction>,
    /// Stored chat assignments (active and retired).
    pub assignments: Vec<ChatAssignment>,
    /// `(store_id, user_id) -> is_available_for_chats`. A member with no
    /// entry defaults to available, matching legacy's `COALESCE(..., true)`.
    pub availability: Vec<(StoreId, UserId, bool)>,
    /// Stored users, for [`FakeUserRepository`].
    pub users: Vec<User>,
    /// Stored location-sharing sessions.
    pub location_sessions: Vec<LocationSharingSession>,
    /// Stored location updates, in append order.
    pub location_updates: Vec<LocationUpdate>,
    /// Stored instant-product offers.
    pub instant_product_offers: Vec<InstantProductOffer>,
    /// Stored instant-service offers.
    pub instant_service_offers: Vec<InstantServiceOffer>,
    /// Stored chat requests.
    pub chat_requests: Vec<ChatRequest>,
    /// Stored chat request targets.
    pub chat_request_targets: Vec<ChatRequestTarget>,
    /// Stored chat request messages.
    pub chat_request_messages: Vec<ChatRequestMessage>,
    /// `(user_id, store_id)` pairs — a simplified stand-in for "which
    /// stores can this user see as an owner/team member", decoupled from
    /// `commerce::testing`'s richer team-member model since
    /// [`FakeChatRequestRepository::list_for_store_owner`] only needs the
    /// resolved set, not how it was derived.
    pub store_membership: Vec<(UserId, StoreId)>,
    /// `(category_id, store_id, store_owner_id)` — a simplified stand-in
    /// for `store_category_assignments` joined with `stores`, for
    /// [`FakeChatRequestRepository::find_category_targets`].
    pub category_assignments: Vec<(StoreCategoryId, StoreId, UserId)>,
    /// Stored delivery/read receipts as `(message_id, recipient_id, receipt)`.
    pub receipts: Vec<(MessageId, UserId, MessageReceipt)>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`ConversationRepository`].
pub struct FakeConversationRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl ConversationRepository for FakeConversationRepository {
    async fn create(
        &self,
        conversation: &Conversation,
        participants: &[ConversationParticipant],
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.conversations.push(conversation.clone());
        store.participants.extend(participants.iter().cloned());
        Ok(())
    }

    async fn find_direct_between(
        &self,
        user_a: UserId,
        user_b: UserId,
    ) -> Result<Option<Conversation>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .conversations
            .iter()
            .find(|c| {
                c.kind == ConversationKind::Direct
                    && store
                        .participants
                        .iter()
                        .any(|p| p.conversation_id == c.id && p.user_id == user_a)
                    && store
                        .participants
                        .iter()
                        .any(|p| p.conversation_id == c.id && p.user_id == user_b)
            })
            .cloned())
    }

    async fn find_direct_for_store(
        &self,
        user_a: UserId,
        user_b: UserId,
        store_id: StoreId,
    ) -> Result<Option<Conversation>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .conversations
            .iter()
            .find(|c| {
                c.kind == ConversationKind::Direct
                    && c.store_id == Some(store_id)
                    && store
                        .participants
                        .iter()
                        .any(|p| p.conversation_id == c.id && p.user_id == user_a)
                    && store
                        .participants
                        .iter()
                        .any(|p| p.conversation_id == c.id && p.user_id == user_b)
            })
            .cloned())
    }

    async fn find_for_participant(
        &self,
        id: ConversationId,
        actor_id: UserId,
    ) -> Result<Option<Conversation>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let is_participant = store
            .participants
            .iter()
            .any(|p| p.conversation_id == id && p.user_id == actor_id);
        if !is_participant {
            return Ok(None);
        }
        Ok(store.conversations.iter().find(|c| c.id == id).cloned())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Conversation>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let ids: Vec<ConversationId> = store
            .participants
            .iter()
            .filter(|p| p.user_id == user_id)
            .map(|p| p.conversation_id)
            .collect();
        Ok(store
            .conversations
            .iter()
            .filter(|c| ids.contains(&c.id))
            .cloned()
            .collect())
    }

    async fn list_summaries_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<ConversationSummary>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut rows: Vec<ConversationSummary> = store
            .conversations
            .iter()
            .filter(|c| {
                store
                    .participants
                    .iter()
                    .any(|p| p.conversation_id == c.id && p.user_id == user_id)
            })
            .map(|c| {
                let last = store
                    .messages
                    .iter()
                    .filter(|m| m.conversation_id == c.id && m.deleted_at.is_none())
                    .max_by_key(|m| (m.created_at, m.id.as_uuid()));
                let cursor = store
                    .read_states
                    .iter()
                    .find(|r| r.conversation_id == c.id && r.user_id == user_id)
                    .and_then(|r| {
                        store
                            .messages
                            .iter()
                            .find(|m| m.id == r.last_read_message_id)
                            .map(|m| m.created_at)
                    });
                let unread = store
                    .messages
                    .iter()
                    .filter(|m| {
                        m.conversation_id == c.id
                            && m.deleted_at.is_none()
                            && m.sender_id != user_id
                            && cursor.is_none_or(|read| m.created_at > read)
                    })
                    .count();
                let other = (c.kind == ConversationKind::Direct)
                    .then(|| {
                        store
                            .participants
                            .iter()
                            .filter(|p| p.conversation_id == c.id && p.user_id != user_id)
                            .min_by_key(|p| (p.joined_at, p.user_id.as_uuid()))
                    })
                    .flatten();
                ConversationSummary {
                    participants: Vec::new(),
                    conversation: c.clone(),
                    participant_count: u32::try_from(
                        store
                            .participants
                            .iter()
                            .filter(|p| p.conversation_id == c.id)
                            .count(),
                    )
                    .expect("fixture size"),
                    other_participant: other.map(|p| ConversationPerson {
                        id: p.user_id,
                        first_name: None,
                        last_name: None,
                        profile_image_id: None,
                    }),
                    last_message: last.map(|m| ConversationLastMessage {
                        id: m.id,
                        sender_id: m.sender_id,
                        kind: m.kind,
                        body: m.body.as_str().to_string(),
                        created_at: m.created_at,
                        status: ReceiptStatus::of(
                            store
                                .receipts
                                .iter()
                                .find(|(id, _, _)| *id == m.id)
                                .map(|(_, _, receipt)| receipt),
                        ),
                    }),
                    unread_count: u32::try_from(unread).expect("fixture size"),
                    store: None,
                    assigned_to: store
                        .assignments
                        .iter()
                        .find(|a| a.conversation_id == c.id && a.status == AssignmentStatus::Active)
                        .map(|a| a.assigned_to),
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            (b.last_activity_at(), b.conversation.id.as_uuid())
                .cmp(&(a.last_activity_at(), a.conversation.id.as_uuid()))
        });
        Ok(rows)
    }

    async fn list_groups_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<Conversation>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .conversations
            .iter()
            .filter(|conversation| {
                conversation.kind == ConversationKind::Group
                    && store.participants.iter().any(|participant| {
                        participant.conversation_id == conversation.id
                            && participant.user_id == user_id
                    })
            })
            .cloned()
            .collect())
    }

    async fn list_participants(
        &self,
        id: ConversationId,
    ) -> Result<Vec<ConversationParticipant>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .participants
            .iter()
            .filter(|p| p.conversation_id == id)
            .cloned()
            .collect())
    }

    async fn is_participant(
        &self,
        id: ConversationId,
        user_id: UserId,
    ) -> Result<bool, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .participants
            .iter()
            .any(|p| p.conversation_id == id && p.user_id == user_id))
    }

    async fn add_participant(
        &self,
        participant: &ConversationParticipant,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.participants.push(participant.clone());
        Ok(())
    }
}

/// In-memory SFU provider recording room-token mint requests.
pub struct FakeSfuProvider {
    /// Every `(identity, room)` passed to token minting.
    pub token_mints: Mutex<Vec<(String, String)>>,
    /// Client-facing SFU URL returned to callers.
    pub server_url: String,
}

impl Default for FakeSfuProvider {
    fn default() -> Self {
        Self {
            token_mints: Mutex::new(Vec::new()),
            server_url: "wss://sfu.test".to_owned(),
        }
    }
}

#[async_trait]
impl SfuProvider for FakeSfuProvider {
    async fn mint_room_token(&self, identity: &str, room: &str) -> Result<String, DomainError> {
        self.token_mints
            .lock()
            .expect("token mints mutex")
            .push((identity.to_owned(), room.to_owned()));
        Ok(format!("token:{identity}:{room}"))
    }

    fn server_url(&self) -> String {
        self.server_url.clone()
    }

    async fn dial_out_pstn(
        &self,
        room: &str,
        _phone_number: &str,
        _sim: &str,
    ) -> Result<String, DomainError> {
        Ok(room.to_owned())
    }

    async fn end_room(&self, _room: &str) -> Result<(), DomainError> {
        Ok(())
    }
}

/// In-memory [`MessageRepository`].
pub struct FakeMessageRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl MessageRepository for FakeMessageRepository {
    async fn append(&self, message: &Message) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.messages.push(message.clone());
        Ok(())
    }

    async fn append_with_attachment(
        &self,
        message: &Message,
        attachment: &MessageAttachment,
    ) -> Result<(), DomainError> {
        if attachment.message_id != message.id {
            return Err(DomainError::InvalidMessageRelation);
        }
        let mut store = self.store.lock().expect("store mutex");
        store.messages.push(message.clone());
        store.message_attachments.push(attachment.clone());
        Ok(())
    }

    async fn append_batch(
        &self,
        messages: &[(Message, Option<MessageAttachment>)],
    ) -> Result<(), DomainError> {
        if messages.iter().any(|(message, attachment)| {
            attachment
                .as_ref()
                .is_some_and(|attachment| attachment.message_id != message.id)
        }) {
            return Err(DomainError::InvalidMessageRelation);
        }
        let mut store = self.store.lock().expect("store mutex");
        store
            .messages
            .extend(messages.iter().map(|(message, _)| message.clone()));
        store.message_attachments.extend(
            messages
                .iter()
                .filter_map(|(_, attachment)| attachment.clone()),
        );
        Ok(())
    }

    async fn find_visible(
        &self,
        message_id: MessageId,
        actor_id: UserId,
    ) -> Result<Option<MessageDetail>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let Some(message) = store
            .messages
            .iter()
            .find(|message| message.id == message_id)
        else {
            return Ok(None);
        };
        if !store.participants.iter().any(|participant| {
            participant.conversation_id == message.conversation_id
                && participant.user_id == actor_id
        }) {
            return Ok(None);
        }
        Ok(Some(MessageDetail {
            message: message.clone(),
            attachment: store
                .message_attachments
                .iter()
                .find(|attachment| attachment.message_id == message_id)
                .cloned(),
            media: None,
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: store
                .receipts
                .iter()
                .find(|(id, _, _)| *id == message_id)
                .map(|(_, _, receipt)| *receipt),
        }))
    }

    async fn list_for_conversation(
        &self,
        conversation_id: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<Vec<MessageDetail>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut messages: Vec<Message> = store
            .messages
            .iter()
            .filter(|m| m.conversation_id == conversation_id)
            .cloned()
            .collect();
        // Newest-first: (created_at, id) DESC.
        messages.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));

        let start = match before {
            None => 0,
            Some(before_id) => match messages.iter().position(|m| m.id == before_id) {
                Some(idx) => idx + 1,
                None => messages.len(), // unknown cursor => empty page
            },
        };
        Ok(messages
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .map(|message| MessageDetail {
                attachment: store
                    .message_attachments
                    .iter()
                    .find(|attachment| attachment.message_id == message.id)
                    .cloned(),
                media: None,
                payment_request: None,
                money_sent: None,
                product_card: None,
                receipt: store
                    .receipts
                    .iter()
                    .find(|(id, _, _)| *id == message.id)
                    .map(|(_, _, receipt)| *receipt),
                message,
            })
            .collect())
    }

    async fn edit_text(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        replacement: kudicall_domain::messaging::MessageBody,
        edited_at: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let message = store
            .messages
            .iter_mut()
            .find(|m| m.id == message_id && m.sender_id == actor_id)
            .ok_or(DomainError::MessageNotFound)?;
        if message.kind != kudicall_domain::messaging::MessageKind::Text {
            return Err(DomainError::InvalidMessageKind);
        }
        if message.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted);
        }
        message.body = replacement;
        message.edited_at = Some(edited_at);
        Ok(MessageDetail {
            message: message.clone(),
            attachment: None,
            media: None,
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: None,
        })
    }

    async fn soft_delete(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        deleted_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let message = store
            .messages
            .iter_mut()
            .find(|m| m.id == message_id && m.sender_id == actor_id)
            .ok_or(DomainError::MessageNotFound)?;
        if message.deleted_at.is_none() {
            message.deleted_at = Some(deleted_at);
        }
        Ok(())
    }
}

/// In-memory [`ReceiptRepository`] mirroring the Postgres adapter's rules:
/// all-or-nothing validation, first timestamp wins, only new rows reported.
pub struct FakeReceiptRepository {
    /// Shared fake database.
    pub store: SharedStore,
}

#[async_trait]
impl ReceiptRepository for FakeReceiptRepository {
    async fn acknowledge_delivery(
        &self,
        conversation_id: ConversationId,
        recipient_id: UserId,
        message_ids: &[MessageId],
        at: DateTime<Utc>,
    ) -> Result<DeliveryOutcome, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if message_ids.is_empty() {
            return Err(DomainError::ReceiptRejected);
        }
        let mut senders = Vec::new();
        for id in message_ids {
            let message = store
                .messages
                .iter()
                .find(|m| m.id == *id && m.conversation_id == conversation_id)
                .ok_or(DomainError::ReceiptRejected)?;
            if message.sender_id == recipient_id {
                return Err(DomainError::ReceiptRejected);
            }
            senders.push((*id, message.sender_id));
        }
        let mut newly_delivered = Vec::new();
        for (id, sender_id) in senders {
            let exists = store
                .receipts
                .iter()
                .any(|(m, r, _)| *m == id && *r == recipient_id);
            if !exists {
                store.receipts.push((
                    id,
                    recipient_id,
                    MessageReceipt {
                        delivered_at: at,
                        read_at: None,
                    },
                ));
                newly_delivered.push(NewDelivery {
                    message_id: id,
                    sender_id,
                });
            }
        }
        Ok(DeliveryOutcome {
            accepted: message_ids.to_vec(),
            newly_delivered,
            delivered_at: at,
        })
    }
}

/// In-memory engagement repository.
pub struct FakeMessageEngagementRepository {
    /// Shared fake database.
    pub store: SharedStore,
}

#[async_trait]
impl MessageEngagementRepository for FakeMessageEngagementRepository {
    async fn advance_read(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
        through: MessageId,
        at: DateTime<Utc>,
    ) -> Result<ReadAdvance, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let target = store
            .messages
            .iter()
            .find(|m| m.id == through)
            .cloned()
            .ok_or(DomainError::MessageNotFound)?;
        let previous = store
            .read_states
            .iter()
            .find(|state| state.conversation_id == conversation_id && state.user_id == user_id)
            .and_then(|state| {
                store
                    .messages
                    .iter()
                    .find(|m| m.id == state.last_read_message_id)
            })
            .map(|m| (m.created_at, m.id));
        if let Some(previous) = previous {
            if (target.created_at, target.id) <= previous {
                let state = store
                    .read_states
                    .iter()
                    .find(|state| {
                        state.conversation_id == conversation_id && state.user_id == user_id
                    })
                    .cloned()
                    .ok_or(DomainError::MessageNotFound)?;
                return Ok(ReadAdvance {
                    state,
                    newly_read: Vec::new(),
                });
            }
        }
        match store
            .read_states
            .iter_mut()
            .find(|state| state.conversation_id == conversation_id && state.user_id == user_id)
        {
            Some(state) => {
                state.last_read_message_id = through;
                state.read_at = at;
            }
            None => store.read_states.push(ConversationReadState {
                conversation_id,
                user_id,
                last_read_message_id: through,
                read_at: at,
            }),
        }
        let direct = store
            .conversations
            .iter()
            .any(|c| c.id == conversation_id && c.kind == ConversationKind::Direct);
        let mut newly_read = Vec::new();
        if direct {
            let covered: Vec<Message> = store
                .messages
                .iter()
                .filter(|m| {
                    m.conversation_id == conversation_id
                        && m.sender_id != user_id
                        && (m.created_at, m.id) <= (target.created_at, target.id)
                        && previous.is_none_or(|p| (m.created_at, m.id) > p)
                })
                .cloned()
                .collect();
            for message in covered {
                let existing = store
                    .receipts
                    .iter_mut()
                    .find(|(id, recipient, _)| *id == message.id && *recipient == user_id);
                match existing {
                    Some((_, _, receipt)) if receipt.read_at.is_none() => {
                        receipt.read_at = Some(at);
                    }
                    Some(_) => continue,
                    None => store.receipts.push((
                        message.id,
                        user_id,
                        MessageReceipt {
                            delivered_at: at,
                            read_at: Some(at),
                        },
                    )),
                }
                newly_read.push(NewDelivery {
                    message_id: message.id,
                    sender_id: message.sender_id,
                });
            }
        }
        let state = store
            .read_states
            .iter()
            .find(|state| state.conversation_id == conversation_id && state.user_id == user_id)
            .cloned()
            .ok_or(DomainError::MessageNotFound)?;
        Ok(ReadAdvance { state, newly_read })
    }

    async fn read_state(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> Result<Option<ConversationReadState>, DomainError> {
        Ok(self
            .store
            .lock()
            .expect("store mutex")
            .read_states
            .iter()
            .find(|s| s.conversation_id == conversation_id && s.user_id == user_id)
            .cloned())
    }

    async fn add_reaction(&self, reaction: &MessageReaction) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if !store.reactions.iter().any(|r| {
            r.message_id == reaction.message_id
                && r.user_id == reaction.user_id
                && r.reaction == reaction.reaction
        }) {
            store.reactions.push(reaction.clone());
        }
        Ok(())
    }

    async fn remove_reaction(
        &self,
        message_id: MessageId,
        user_id: UserId,
        reaction: &Reaction,
    ) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .reactions
            .retain(|r| {
                !(r.message_id == message_id && r.user_id == user_id && &r.reaction == reaction)
            });
        Ok(())
    }

    async fn list_reactions(
        &self,
        message_id: MessageId,
    ) -> Result<Vec<MessageReaction>, DomainError> {
        Ok(self
            .store
            .lock()
            .expect("store mutex")
            .reactions
            .iter()
            .filter(|r| r.message_id == message_id)
            .cloned()
            .collect())
    }
}

/// In-memory [`ChatAssignmentRepository`].
pub struct FakeChatAssignmentRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl ChatAssignmentRepository for FakeChatAssignmentRepository {
    async fn current(
        &self,
        conversation_id: ConversationId,
    ) -> Result<Option<ChatAssignment>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .assignments
            .iter()
            .find(|a| {
                a.conversation_id == conversation_id
                    && a.status == kudicall_domain::messaging::AssignmentStatus::Active
            })
            .cloned())
    }

    async fn create(&self, assignment: ChatAssignment) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.assignments.push(assignment);
        Ok(())
    }

    async fn transfer(
        &self,
        current_id: ChatAssignmentId,
        conversation_id: ConversationId,
        store_id: StoreId,
        to_user_id: UserId,
        requested_by: UserId,
        _reason: String,
    ) -> Result<ChatAssignment, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let current = store
            .assignments
            .iter_mut()
            .find(|a| a.id == current_id)
            .ok_or(DomainError::ChatNotAssigned)?;
        current.mark_transferred()?;

        let next = ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            to_user_id,
            Some(requested_by),
            kudicall_domain::messaging::AssignmentType::Transfer,
            current.assigned_at,
        );
        store.assignments.push(next.clone());
        Ok(next)
    }

    async fn unassign(
        &self,
        current_id: ChatAssignmentId,
        _conversation_id: ConversationId,
        _requested_by: UserId,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let current = store
            .assignments
            .iter_mut()
            .find(|a| a.id == current_id)
            .ok_or(DomainError::ChatNotAssigned)?;
        current.mark_transferred()
    }

    async fn resolve(
        &self,
        current_id: ChatAssignmentId,
        _requested_by: UserId,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let current = store
            .assignments
            .iter_mut()
            .find(|a| a.id == current_id)
            .ok_or(DomainError::ChatNotAssigned)?;
        current.mark_resolved(current.assigned_at)
    }

    async fn unassigned_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let assigned: std::collections::HashSet<ConversationId> = store
            .assignments
            .iter()
            .filter(|a| a.status == kudicall_domain::messaging::AssignmentStatus::Active)
            .map(|a| a.conversation_id)
            .collect();
        Ok(store
            .conversations
            .iter()
            .filter(|c| c.store_id == Some(store_id) && !assigned.contains(&c.id))
            .map(|c| c.id)
            .collect())
    }

    async fn assigned_to_user(
        &self,
        user_id: UserId,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .assignments
            .iter()
            .filter(|a| {
                a.status == kudicall_domain::messaging::AssignmentStatus::Active
                    && a.assigned_to == user_id
                    && a.store_id == store_id
            })
            .map(|a| a.conversation_id)
            .collect())
    }
}

/// In-memory [`TeamMemberStatusRepository`].
pub struct FakeTeamMemberStatusRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl TeamMemberStatusRepository for FakeTeamMemberStatusRepository {
    async fn set_available_for_chats(
        &self,
        store_id: StoreId,
        user_id: UserId,
        is_available: bool,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(entry) = store
            .availability
            .iter_mut()
            .find(|(s, u, _)| *s == store_id && *u == user_id)
        {
            entry.2 = is_available;
        } else {
            store.availability.push((store_id, user_id, is_available));
        }
        Ok(())
    }

    async fn workload_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<TeamMemberWorkload>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .assignments
            .iter()
            .filter(|a| {
                a.store_id == store_id
                    && a.status == kudicall_domain::messaging::AssignmentStatus::Active
            })
            .fold(
                std::collections::HashMap::<UserId, u32>::new(),
                |mut acc, a| {
                    *acc.entry(a.assigned_to).or_insert(0) += 1;
                    acc
                },
            )
            .into_iter()
            .map(|(user_id, active_chat_count)| TeamMemberWorkload {
                user_id,
                user_name: "Test User".to_string(),
                active_chat_count,
                is_online: false,
                is_available_for_chats: store
                    .availability
                    .iter()
                    .find(|(s, u, _)| *s == store_id && *u == user_id)
                    .map(|(_, _, a)| *a)
                    .unwrap_or(true),
            })
            .collect())
    }
}

/// In-memory [`RealtimePublisher`](kudicall_domain::realtime::RealtimePublisher),
/// recording every event published.
#[derive(Default)]
pub struct FakeRealtimePublisher {
    /// Every `(user_id, event)` pair published, in order.
    pub published: Mutex<Vec<(UserId, kudicall_domain::realtime::RealtimeEvent)>>,
}

#[async_trait]
impl kudicall_domain::realtime::RealtimePublisher for FakeRealtimePublisher {
    async fn publish(
        &self,
        user_id: UserId,
        event: kudicall_domain::realtime::RealtimeEvent,
    ) -> Result<(), DomainError> {
        self.published
            .lock()
            .expect("store mutex")
            .push((user_id, event));
        Ok(())
    }
}

/// In-memory [`UserRepository`], read-only for these tests (no profile
/// mutation exercised by messaging use cases).
pub struct FakeUserRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl UserRepository for FakeUserRepository {
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.users.iter().find(|u| u.id == id).cloned())
    }

    async fn save_profile(&self, id: UserId, profile: &Profile) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let user = store
            .users
            .iter_mut()
            .find(|u| u.id == id)
            .ok_or_else(|| DomainError::Storage("user not found".to_string()))?;
        user.profile = profile.clone();
        Ok(())
    }
}

/// In-memory [`LocationSharingRepository`].
pub struct FakeLocationSharingRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl LocationSharingRepository for FakeLocationSharingRepository {
    async fn create(&self, session: &LocationSharingSession) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.location_sessions.push(session.clone());
        Ok(())
    }

    async fn find_for_sharer(
        &self,
        id: LocationSharingSessionId,
        sharer_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .location_sessions
            .iter()
            .find(|s| s.id == id && s.sharer_id == sharer_id)
            .cloned())
    }

    async fn find_for_participant(
        &self,
        id: LocationSharingSessionId,
        user_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .location_sessions
            .iter()
            .find(|s| s.id == id && s.is_participant(user_id))
            .cloned())
    }

    async fn save(&self, session: &LocationSharingSession) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let existing = store
            .location_sessions
            .iter_mut()
            .find(|s| s.id == session.id)
            .ok_or_else(|| DomainError::Storage("location session not found".to_string()))?;
        *existing = session.clone();
        Ok(())
    }

    async fn list_active_for_user(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<LocationSharingSession>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut sessions: Vec<LocationSharingSession> = store
            .location_sessions
            .iter()
            .filter(|s| {
                s.is_participant(user_id)
                    && s.status == kudicall_domain::messaging::LocationSharingStatus::Active
                    && !s.is_expired(now)
            })
            .cloned()
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.started_at));
        Ok(sessions)
    }
}

/// In-memory [`LocationUpdateStore`]. TTL is accepted but not enforced —
/// these tests never simulate the passage of enough real time for a Redis
/// TTL to matter.
pub struct FakeLocationUpdateStore {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl LocationUpdateStore for FakeLocationUpdateStore {
    async fn append(&self, update: &LocationUpdate, _ttl_secs: u64) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.location_updates.push(update.clone());
        Ok(())
    }

    async fn history(
        &self,
        session_id: LocationSharingSessionId,
    ) -> Result<Vec<LocationUpdate>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .location_updates
            .iter()
            .filter(|u| u.session_id == session_id)
            .cloned()
            .collect())
    }

    async fn clear(&self, session_id: LocationSharingSessionId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store
            .location_updates
            .retain(|u| u.session_id != session_id);
        Ok(())
    }
}

/// In-memory [`InstantProductOfferRepository`].
pub struct FakeInstantProductOfferRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl InstantProductOfferRepository for FakeInstantProductOfferRepository {
    async fn create(&self, offer: &InstantProductOffer) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.instant_product_offers.push(offer.clone());
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: InstantProductOfferId,
    ) -> Result<Option<InstantProductOffer>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .instant_product_offers
            .iter()
            .find(|o| o.id == id)
            .cloned())
    }

    async fn find_for_participant(
        &self,
        id: InstantProductOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantProductOffer>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let Some(offer) = store.instant_product_offers.iter().find(|o| o.id == id) else {
            return Ok(None);
        };
        let is_participant = store
            .participants
            .iter()
            .any(|p| p.conversation_id == offer.conversation_id && p.user_id == user_id);
        Ok(is_participant.then(|| offer.clone()))
    }

    async fn save(&self, offer: &InstantProductOffer) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let existing = store
            .instant_product_offers
            .iter_mut()
            .find(|o| o.id == offer.id)
            .ok_or_else(|| DomainError::Storage("instant product offer not found".to_string()))?;
        *existing = offer.clone();
        Ok(())
    }
}

/// In-memory [`InstantServiceOfferRepository`].
pub struct FakeInstantServiceOfferRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl InstantServiceOfferRepository for FakeInstantServiceOfferRepository {
    async fn create(&self, offer: &InstantServiceOffer) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.instant_service_offers.push(offer.clone());
        Ok(())
    }

    async fn find_for_participant(
        &self,
        id: InstantServiceOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantServiceOffer>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let Some(offer) = store.instant_service_offers.iter().find(|o| o.id == id) else {
            return Ok(None);
        };
        let is_participant = store
            .participants
            .iter()
            .any(|p| p.conversation_id == offer.conversation_id && p.user_id == user_id);
        Ok(is_participant.then(|| offer.clone()))
    }

    async fn save(&self, offer: &InstantServiceOffer) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let existing = store
            .instant_service_offers
            .iter_mut()
            .find(|o| o.id == offer.id)
            .ok_or_else(|| DomainError::Storage("instant service offer not found".to_string()))?;
        *existing = offer.clone();
        Ok(())
    }
}

/// In-memory [`ChatRequestRepository`].
pub struct FakeChatRequestRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl ChatRequestRepository for FakeChatRequestRepository {
    async fn find_active(
        &self,
        user_id: UserId,
        keyword_id: Option<KeywordId>,
        category_id: Option<StoreCategoryId>,
        now: chrono::DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .chat_requests
            .iter()
            .find(|r| {
                r.user_id == user_id
                    && r.status == ChatRequestStatus::Pending
                    && !r.is_expired(now)
                    && r.keyword_id == keyword_id
                    && r.category_id == category_id
            })
            .cloned())
    }

    async fn find_by_id(&self, id: ChatRequestId) -> Result<Option<ChatRequest>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.chat_requests.iter().find(|r| r.id == id).cloned())
    }

    async fn list_targets(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestTarget>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .chat_request_targets
            .iter()
            .filter(|t| t.request_id == request_id)
            .cloned()
            .collect())
    }

    async fn find_category_targets(
        &self,
        category_id: StoreCategoryId,
        requester: UserId,
        cap: u32,
    ) -> Result<Vec<StoreId>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .category_assignments
            .iter()
            .filter(|(c, _, owner)| *c == category_id && *owner != requester)
            .map(|(_, store_id, _)| *store_id)
            .take(cap as usize)
            .collect())
    }

    async fn create(
        &self,
        request: &ChatRequest,
        targets: &[ChatRequestTarget],
        first_message: &ChatRequestMessage,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.chat_requests.push(request.clone());
        store.chat_request_targets.extend(targets.iter().cloned());
        store.chat_request_messages.push(first_message.clone());
        Ok(())
    }

    async fn add_message(&self, message: &ChatRequestMessage) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.chat_request_messages.push(message.clone());
        Ok(())
    }

    async fn list_messages(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestMessage>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut messages: Vec<ChatRequestMessage> = store
            .chat_request_messages
            .iter()
            .filter(|m| m.request_id == request_id)
            .cloned()
            .collect();
        messages.sort_by_key(|m| m.created_at);
        Ok(messages)
    }

    async fn list_for_user(
        &self,
        user_id: UserId,
        now: chrono::DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .chat_requests
            .iter()
            .filter(|r| {
                r.user_id == user_id && r.status == ChatRequestStatus::Pending && !r.is_expired(now)
            })
            .cloned()
            .collect())
    }

    async fn list_for_store_owner(
        &self,
        user_id: UserId,
        now: chrono::DateTime<Utc>,
    ) -> Result<Vec<(ChatRequest, StoreId)>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let store_ids: Vec<StoreId> = store
            .store_membership
            .iter()
            .filter(|(u, _)| *u == user_id)
            .map(|(_, s)| *s)
            .collect();
        let mut out = Vec::new();
        for request in &store.chat_requests {
            if request.status != ChatRequestStatus::Pending || request.is_expired(now) {
                continue;
            }
            for target in store.chat_request_targets.iter().filter(|t| {
                t.request_id == request.id
                    && t.status == ChatRequestTargetStatus::Pending
                    && store_ids.contains(&t.store_id)
            }) {
                out.push((request.clone(), target.store_id));
            }
        }
        Ok(out)
    }

    async fn list_for_store(
        &self,
        store_id: StoreId,
        now: chrono::DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .chat_requests
            .iter()
            .filter(|r| {
                r.status == ChatRequestStatus::Pending
                    && !r.is_expired(now)
                    && store.chat_request_targets.iter().any(|t| {
                        t.request_id == r.id
                            && t.store_id == store_id
                            && t.status == ChatRequestTargetStatus::Pending
                    })
            })
            .cloned()
            .collect())
    }

    async fn accept(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: chrono::DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let eligible = store.chat_request_targets.iter().any(|t| {
            t.request_id == request_id
                && t.store_id == store_id
                && t.status == ChatRequestTargetStatus::Pending
        });
        let is_pending_and_fresh = store
            .chat_requests
            .iter()
            .find(|r| r.id == request_id)
            .map(|r| r.status == ChatRequestStatus::Pending && !r.is_expired(now))
            .unwrap_or(false);
        if !eligible || !is_pending_and_fresh {
            return Ok(None);
        }

        for target in store
            .chat_request_targets
            .iter_mut()
            .filter(|t| t.request_id == request_id)
        {
            let accepted = target.store_id == store_id;
            let _ = target.respond(accepted, now);
        }

        let request = store
            .chat_requests
            .iter_mut()
            .find(|r| r.id == request_id)
            .expect("checked pending above");
        request.assign_store(store_id, now)?;
        Ok(Some(request.clone()))
    }

    async fn save(&self, request: &ChatRequest) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let existing = store
            .chat_requests
            .iter_mut()
            .find(|r| r.id == request.id)
            .ok_or_else(|| DomainError::Storage("chat request not found".to_string()))?;
        *existing = request.clone();
        Ok(())
    }

    async fn decline(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: chrono::DateTime<Utc>,
    ) -> Result<bool, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        let Some(target) = store
            .chat_request_targets
            .iter_mut()
            .find(|t| t.request_id == request_id && t.store_id == store_id)
        else {
            return Ok(false);
        };
        if target.status != ChatRequestTargetStatus::Pending {
            return Ok(false);
        }
        target.respond(false, now)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_are_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _conversations: &dyn ConversationRepository = &FakeConversationRepository {
            store: store.clone(),
        };
        let _messages: &dyn MessageRepository = &FakeMessageRepository {
            store: store.clone(),
        };
        let _users: &dyn UserRepository = &FakeUserRepository {
            store: store.clone(),
        };
        let _location_sessions: &dyn LocationSharingRepository = &FakeLocationSharingRepository {
            store: store.clone(),
        };
        let _location_updates: &dyn LocationUpdateStore = &FakeLocationUpdateStore {
            store: store.clone(),
        };
        let _instant_products: &dyn InstantProductOfferRepository =
            &FakeInstantProductOfferRepository {
                store: store.clone(),
            };
        let _instant_services: &dyn InstantServiceOfferRepository =
            &FakeInstantServiceOfferRepository {
                store: store.clone(),
            };
        let _chat_requests: &dyn ChatRequestRepository = &FakeChatRequestRepository { store };
        let _realtime: &dyn kudicall_domain::realtime::RealtimePublisher =
            &FakeRealtimePublisher::default();
    }
}

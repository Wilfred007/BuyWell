//! [`CreateDirectConversation`]: start, or resume, a 1:1 conversation
//! between the caller and another user, or between the caller and a store.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, StoreId, UserId};
use kudicall_domain::commerce::{StoreRepository, StoreStatus};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::messaging::{Conversation, ConversationRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Who the caller wants a direct conversation with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectTarget {
    /// A specific user.
    User(UserId),
    /// A store. The server picks the other participant: the store's owner.
    Store(StoreId),
}

/// Input for starting (or resuming) a direct conversation.
#[derive(Debug)]
pub struct CreateDirectConversationCommand {
    /// The caller — always the authenticated actor's own id.
    pub actor_id: UserId,
    /// The other side.
    pub target: DirectTarget,
}

/// Starts a direct conversation with another user or with a store, or returns
/// the existing one — de-duplicated at the app level, not by a database
/// constraint (spec §2).
pub struct CreateDirectConversation {
    conversations: Arc<dyn ConversationRepository>,
    users: Arc<dyn UserRepository>,
    stores: Arc<dyn StoreRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateDirectConversation {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        users: Arc<dyn UserRepository>,
        stores: Arc<dyn StoreRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            conversations,
            users,
            stores,
            clock,
        }
    }

    /// Start or resume the conversation.
    ///
    /// For a store target the other participant is the store's owner, and the
    /// conversation is tagged with the store. It is resumed only when the same
    /// pair already has a conversation about **this** store, so chats about the
    /// owner's other stores stay separate.
    ///
    /// # Errors
    /// - [`UseCaseError::TargetUserNotFound`] if a user target does not resolve
    ///   to a real user.
    /// - [`DomainError::StoreNotFound`] if a store target does not exist or is
    ///   suspended.
    /// - [`DomainError::InvalidParticipants`] if the caller targets themselves,
    ///   or the store they own.
    pub async fn execute(
        &self,
        cmd: CreateDirectConversationCommand,
    ) -> Result<Conversation, UseCaseError> {
        match cmd.target {
            DirectTarget::User(other) => self.with_user(cmd.actor_id, other).await,
            DirectTarget::Store(store_id) => self.with_store(cmd.actor_id, store_id).await,
        }
    }

    async fn with_user(&self, actor: UserId, other: UserId) -> Result<Conversation, UseCaseError> {
        if let Some(existing) = self.conversations.find_direct_between(actor, other).await? {
            return Ok(existing);
        }

        self.users
            .find_by_id(other)
            .await?
            .ok_or(UseCaseError::TargetUserNotFound { user_id: other })?;

        let (conversation, participants) = Conversation::create_direct(
            ConversationId::generate(),
            actor,
            other,
            self.clock.now(),
        )?;
        self.conversations
            .create(&conversation, &participants)
            .await?;
        Ok(conversation)
    }

    async fn with_store(
        &self,
        actor: UserId,
        store_id: StoreId,
    ) -> Result<Conversation, UseCaseError> {
        let store = self
            .stores
            .find_by_id(store_id)
            .await?
            .filter(|store| store.status == StoreStatus::Active)
            .ok_or(DomainError::StoreNotFound)?;
        let owner = store.owner_user_id;
        // Chatting with your own store is the same mistake as chatting with
        // yourself, and create_direct refuses it too; refuse it before any
        // lookup so the answer does not depend on existing rows.
        if owner == actor {
            return Err(DomainError::InvalidParticipants.into());
        }

        if let Some(existing) = self
            .conversations
            .find_direct_for_store(actor, owner, store_id)
            .await?
        {
            return Ok(existing);
        }

        let (mut conversation, participants) = Conversation::create_direct(
            ConversationId::generate(),
            actor,
            owner,
            self.clock.now(),
        )?;
        conversation.store_id = Some(store_id);
        self.conversations
            .create(&conversation, &participants)
            .await?;
        Ok(conversation)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::StoreId;
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::{DayHours, Store as CommerceStore, StoreHours, StoreType};
    use kudicall_domain::identity::PhoneNumber;
    use kudicall_domain::DomainError;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreRepository};
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use crate::messaging::testing::{FakeConversationRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(known_users: Vec<UserId>) -> (CreateDirectConversation, SharedStore) {
        let (uc, store, _) = build_with_stores(known_users);
        (uc, store)
    }

    fn build_with_stores(
        known_users: Vec<UserId>,
    ) -> (
        CreateDirectConversation,
        SharedStore,
        Arc<Mutex<CommerceDb>>,
    ) {
        let commerce_db = Arc::new(Mutex::new(CommerceDb::default()));
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });

        let users_vec = known_users
            .into_iter()
            .map(|id| {
                kudicall_domain::identity::User::register(
                    id,
                    PhoneNumber::parse("+2348012345678").unwrap(),
                    t0(),
                )
            })
            .collect();
        let identity_store = Arc::new(Mutex::new(IdentityStore {
            users: users_vec,
            ..Default::default()
        }));
        let users: Arc<dyn UserRepository> = Arc::new(FakeUserRepository {
            store: identity_store,
        });

        let stores: Arc<dyn StoreRepository> = Arc::new(InMemoryStoreRepository {
            db: commerce_db.clone(),
        });
        let uc = CreateDirectConversation::new(
            conversations,
            users,
            stores,
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, commerce_db)
    }

    #[tokio::test]
    async fn creates_a_fresh_conversation_for_a_new_pair() {
        let actor = UserId::generate();
        let other = UserId::generate();
        let (uc, store) = build(vec![other]);

        let conversation = uc
            .execute(CreateDirectConversationCommand {
                actor_id: actor,
                target: DirectTarget::User(other),
            })
            .await
            .unwrap();

        assert_eq!(store.lock().unwrap().conversations.len(), 1);
        assert_eq!(store.lock().unwrap().participants.len(), 2);
        assert_eq!(conversation.creator_id, actor);
    }

    #[tokio::test]
    async fn a_second_call_for_the_same_pair_returns_the_same_conversation() {
        let actor = UserId::generate();
        let other = UserId::generate();
        let (uc, store) = build(vec![other]);

        let first = uc
            .execute(CreateDirectConversationCommand {
                actor_id: actor,
                target: DirectTarget::User(other),
            })
            .await
            .unwrap();
        // Reversed argument order — dedup must be order-independent.
        let second = uc
            .execute(CreateDirectConversationCommand {
                actor_id: other,
                target: DirectTarget::User(actor),
            })
            .await
            .unwrap();

        assert_eq!(first.id, second.id);
        assert_eq!(store.lock().unwrap().conversations.len(), 1);
    }

    #[tokio::test]
    async fn rejects_a_nonexistent_other_user() {
        let actor = UserId::generate();
        let nonexistent = UserId::generate();
        let (uc, _store) = build(vec![]);

        let err = uc
            .execute(CreateDirectConversationCommand {
                actor_id: actor,
                target: DirectTarget::User(nonexistent),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::TargetUserNotFound { user_id } if user_id == nonexistent
        ));
    }

    #[tokio::test]
    async fn rejects_starting_a_conversation_with_yourself() {
        let actor = UserId::generate();
        let (uc, _store) = build(vec![actor]);

        let err = uc
            .execute(CreateDirectConversationCommand {
                actor_id: actor,
                target: DirectTarget::User(actor),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidParticipants)
        ));
    }

    /// A store never open, so no test depends on hours logic.
    fn closed_week() -> StoreHours {
        StoreHours::new(
            [
                chrono::Weekday::Mon,
                chrono::Weekday::Tue,
                chrono::Weekday::Wed,
                chrono::Weekday::Thu,
                chrono::Weekday::Fri,
                chrono::Weekday::Sat,
                chrono::Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    /// A store owned by `owner`, in status `status`, registered in `db`.
    fn seed_store(db: &Arc<Mutex<CommerceDb>>, owner: UserId, status: StoreStatus) -> StoreId {
        let id = StoreId::generate();
        let mut store = CommerceStore::new(
            id,
            owner,
            "Ada Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            t0(),
        );
        store.status = status;
        db.lock().unwrap().stores.push(store);
        id
    }

    #[tokio::test]
    async fn a_store_target_opens_a_conversation_with_its_owner_tagged_with_the_store() {
        let (buyer, owner) = (UserId::generate(), UserId::generate());
        let (uc, store, db) = build_with_stores(vec![owner]);
        let store_id = seed_store(&db, owner, StoreStatus::Active);

        let conversation = uc
            .execute(CreateDirectConversationCommand {
                actor_id: buyer,
                target: DirectTarget::Store(store_id),
            })
            .await
            .unwrap();

        assert_eq!(conversation.store_id, Some(store_id));
        assert_eq!(conversation.creator_id, buyer);
        let participants: Vec<_> = store
            .lock()
            .unwrap()
            .participants
            .iter()
            .map(|p| p.user_id)
            .collect();
        assert!(participants.contains(&buyer) && participants.contains(&owner));
    }

    #[tokio::test]
    async fn asking_again_for_the_same_store_resumes_and_another_store_is_its_own_chat() {
        let (buyer, owner) = (UserId::generate(), UserId::generate());
        let (uc, store, db) = build_with_stores(vec![owner]);
        let shop = seed_store(&db, owner, StoreStatus::Active);
        let other_shop = seed_store(&db, owner, StoreStatus::Active);
        let ask = |target| CreateDirectConversationCommand {
            actor_id: buyer,
            target,
        };

        let first = uc.execute(ask(DirectTarget::Store(shop))).await.unwrap();
        let again = uc.execute(ask(DirectTarget::Store(shop))).await.unwrap();
        assert_eq!(first.id, again.id);

        let other = uc
            .execute(ask(DirectTarget::Store(other_shop)))
            .await
            .unwrap();
        assert_ne!(
            other.id, first.id,
            "another store of the same owner is its own chat"
        );

        assert_eq!(store.lock().unwrap().conversations.len(), 2);
    }

    #[tokio::test]
    async fn an_unknown_or_suspended_store_is_not_found() {
        let (buyer, owner) = (UserId::generate(), UserId::generate());
        let (uc, _store, db) = build_with_stores(vec![owner]);
        let suspended = seed_store(&db, owner, StoreStatus::Suspended);

        for target in [StoreId::generate(), suspended] {
            let err = uc
                .execute(CreateDirectConversationCommand {
                    actor_id: buyer,
                    target: DirectTarget::Store(target),
                })
                .await
                .unwrap_err();
            assert!(matches!(
                err,
                UseCaseError::Domain(DomainError::StoreNotFound)
            ));
        }
    }

    #[tokio::test]
    async fn the_owner_cannot_start_a_chat_with_their_own_store() {
        let owner = UserId::generate();
        let (uc, store, db) = build_with_stores(vec![owner]);
        let shop = seed_store(&db, owner, StoreStatus::Active);

        let err = uc
            .execute(CreateDirectConversationCommand {
                actor_id: owner,
                target: DirectTarget::Store(shop),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidParticipants)
        ));
        assert!(store.lock().unwrap().conversations.is_empty());
    }
}

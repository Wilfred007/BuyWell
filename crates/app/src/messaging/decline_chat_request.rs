//! [`DeclineChatRequest`]: a vendor's store declines a chat request.

use std::sync::Arc;

use kudicall_common::{ChatRequestId, Clock, StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::ChatRequestRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Declines a chat request on behalf of a store.
pub struct DeclineChatRequest {
    requests: Arc<dyn ChatRequestRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    clock: Arc<dyn Clock>,
}

impl DeclineChatRequest {
    /// Build the use case.
    pub fn new(
        requests: Arc<dyn ChatRequestRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            requests,
            team_members,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::NotAuthorizedForStore`] if `actor_id` is not a
    ///   member of `store_id`'s team.
    /// - [`DomainError::ChatRequestTargetNotPending`] if `store_id` was
    ///   never targeted on `request_id`, or has already responded.
    pub async fn execute(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        actor_id: UserId,
    ) -> Result<(), UseCaseError> {
        let is_team_member = self.team_members.find(store_id, actor_id).await?.is_some();
        if !is_team_member {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let declined = self
            .requests
            .decline(request_id, store_id, self.clock.now())
            .await?;
        if !declined {
            return Err(DomainError::ChatRequestTargetNotPending.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestTargetId, KeywordId, TestClock};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::{ChatRequest, ChatRequestTarget, ChatRequestTargetStatus};

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn a_team_member_declining_marks_the_target_expired() {
        let store_id = StoreId::generate();
        let vendor = UserId::generate();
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
        let request_id = request.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request],
            chat_request_targets: vec![target],
            ..Default::default()
        }));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = DeclineChatRequest::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        uc.execute(request_id, store_id, vendor).await.unwrap();
        assert_eq!(
            store.lock().unwrap().chat_request_targets[0].status,
            ChatRequestTargetStatus::Expired
        );
    }

    #[tokio::test]
    async fn declining_a_non_targeted_store_is_rejected() {
        let store_id = StoreId::generate();
        let vendor = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = DeclineChatRequest::new(
            Arc::new(FakeChatRequestRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(ChatRequestId::generate(), store_id, vendor)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestTargetNotPending)
        ));
    }

    #[tokio::test]
    async fn a_non_team_member_cannot_decline_on_behalf_of_a_store() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let commerce_db = Arc::new(Mutex::new(CommerceDb::default()));
        let uc = DeclineChatRequest::new(
            Arc::new(FakeChatRequestRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(
                ChatRequestId::generate(),
                StoreId::generate(),
                UserId::generate(),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

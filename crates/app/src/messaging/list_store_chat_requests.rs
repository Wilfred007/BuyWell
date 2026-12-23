//! [`ListStoreChatRequests`]: pending chat requests targeting one specific
//! store.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{ChatRequest, ChatRequestRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Lists pending chat requests targeting one store.
pub struct ListStoreChatRequests {
    requests: Arc<dyn ChatRequestRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    clock: Arc<dyn Clock>,
}

impl ListStoreChatRequests {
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
    /// [`DomainError::NotAuthorizedForStore`] if `actor_id` is not a member
    /// of `store_id`'s team. Any team member may view incoming requests —
    /// unlike [`crate::messaging::get_team_workload::GetTeamWorkload`], this
    /// isn't gated to `Owner`/`Manager`, since accepting one is a normal
    /// staff action.
    pub async fn execute(
        &self,
        store_id: StoreId,
        actor_id: UserId,
    ) -> Result<Vec<ChatRequest>, UseCaseError> {
        let is_team_member = self.team_members.find(store_id, actor_id).await?.is_some();
        if !is_team_member {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        Ok(self
            .requests
            .list_for_store(store_id, self.clock.now())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestId, ChatRequestTargetId, KeywordId, TestClock, UserId};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::{ChatRequest, ChatRequestTarget};

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn a_team_member_sees_requests_targeting_their_store_only() {
        let store_id = StoreId::generate();
        let other_store_id = StoreId::generate();
        let member = UserId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request.clone()],
            chat_request_targets: vec![ChatRequestTarget::new(
                ChatRequestTargetId::generate(),
                request.id,
                store_id,
                Default::default(),
                t0(),
            )],
            ..Default::default()
        }));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![
                StoreTeamMember::new(store_id, member, TeamRole::Staff, t0()),
                // Also on the other store's team, so the second assertion
                // below exercises "no matching requests", not "not
                // authorized" — that's covered separately.
                StoreTeamMember::new(other_store_id, member, TeamRole::Staff, t0()),
            ],
            ..Default::default()
        }));
        let uc = ListStoreChatRequests::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        assert_eq!(uc.execute(store_id, member).await.unwrap().len(), 1);
        assert_eq!(uc.execute(other_store_id, member).await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_stranger_is_rejected() {
        let store_id = StoreId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let commerce_db = Arc::new(Mutex::new(CommerceDb::default()));
        let uc = ListStoreChatRequests::new(
            Arc::new(FakeChatRequestRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc.execute(store_id, UserId::generate()).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

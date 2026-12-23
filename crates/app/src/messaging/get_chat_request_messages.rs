//! [`GetChatRequestMessages`]: read a chat request's pre-conversation
//! messages. Authorized for the request's own customer, or a team member of
//! any of its targeted stores — mirrors legacy's `get_request_messages`.

use std::sync::Arc;

use kudicall_common::{ChatRequestId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{ChatRequestMessage, ChatRequestRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Reads a chat request's messages.
pub struct GetChatRequestMessages {
    requests: Arc<dyn ChatRequestRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl GetChatRequestMessages {
    /// Build the use case.
    pub fn new(
        requests: Arc<dyn ChatRequestRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
    ) -> Self {
        Self {
            requests,
            team_members,
        }
    }

    /// # Errors
    /// [`DomainError::ChatRequestNotFound`] if the request does not exist,
    /// or `actor_id` is neither the request's own customer nor a team
    /// member of any of its targeted stores. The two cases are
    /// indistinguishable to the caller, matching this crate's usual
    /// not-found/not-authorized convention.
    pub async fn execute(
        &self,
        request_id: ChatRequestId,
        actor_id: UserId,
    ) -> Result<Vec<ChatRequestMessage>, UseCaseError> {
        let request = self
            .requests
            .find_by_id(request_id)
            .await?
            .ok_or(DomainError::ChatRequestNotFound)?;

        if request.user_id != actor_id {
            let targets = self.requests.list_targets(request_id).await?;
            let mut is_targeted_vendor = false;
            for target in targets {
                if self
                    .team_members
                    .find(target.store_id, actor_id)
                    .await?
                    .is_some()
                {
                    is_targeted_vendor = true;
                    break;
                }
            }
            if !is_targeted_vendor {
                return Err(DomainError::ChatRequestNotFound.into());
            }
        }

        Ok(self.requests.list_messages(request_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestMessageId, ChatRequestTargetId, KeywordId, StoreId};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::{ChatRequest, ChatRequestMessage, ChatRequestTarget};

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        request: ChatRequest,
        targets: Vec<ChatRequestTarget>,
        messages: Vec<ChatRequestMessage>,
        team_members: Vec<StoreTeamMember>,
    ) -> GetChatRequestMessages {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request],
            chat_request_targets: targets,
            chat_request_messages: messages,
            ..Default::default()
        }));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members,
            ..Default::default()
        }));
        GetChatRequestMessages::new(
            Arc::new(FakeChatRequestRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
        )
    }

    #[tokio::test]
    async fn the_requesting_customer_can_read_their_own_messages() {
        let customer = UserId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            customer,
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let message =
            ChatRequestMessage::new(ChatRequestMessageId::generate(), request.id, "hi", t0())
                .unwrap();
        let request_id = request.id;
        let uc = build(request, vec![], vec![message], vec![]);

        let messages = uc.execute(request_id, customer).await.unwrap();
        assert_eq!(messages.len(), 1);
    }

    #[tokio::test]
    async fn a_team_member_of_a_targeted_store_can_read_it() {
        let customer = UserId::generate();
        let vendor = UserId::generate();
        let store_id = StoreId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            customer,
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
        let uc = build(
            request,
            vec![target],
            vec![],
            vec![StoreTeamMember::new(
                store_id,
                vendor,
                TeamRole::Staff,
                t0(),
            )],
        );

        assert!(uc.execute(request_id, vendor).await.is_ok());
    }

    #[tokio::test]
    async fn a_stranger_is_rejected() {
        let customer = UserId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            customer,
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let request_id = request.id;
        let uc = build(request, vec![], vec![], vec![]);

        let err = uc
            .execute(request_id, UserId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestNotFound)
        ));
    }
}

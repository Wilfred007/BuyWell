//! [`GetCircleWithMembers`]: read one circle plus its full member list.
//! Requires the caller to actually be a member — a circle's membership list
//! is not visible to non-members, regardless of `is_private`.

use std::sync::Arc;

use kudicall_common::{CircleId, UserId};
use kudicall_domain::contacts::{CircleMembership, ContactCircle, ContactCircleRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// A circle plus its full member list.
#[derive(Debug)]
pub struct CircleWithMembers {
    /// The circle.
    pub circle: ContactCircle,
    /// Its members.
    pub members: Vec<CircleMembership>,
}

/// Reads one circle and its members, gated on the caller being a member.
pub struct GetCircleWithMembers {
    repo: Arc<dyn ContactCircleRepository>,
}

impl GetCircleWithMembers {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactCircleRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// - [`DomainError::CircleNotFound`] if `circle_id` does not exist.
    /// - [`DomainError::NotCircleMember`] if `caller_id` is not a member.
    pub async fn execute(
        &self,
        circle_id: CircleId,
        caller_id: UserId,
    ) -> Result<CircleWithMembers, UseCaseError> {
        let circle = self
            .repo
            .find_by_id(circle_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::CircleNotFound))?;
        self.repo
            .find_membership(circle_id, caller_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::NotCircleMember))?;
        let members = self.repo.list_members(circle_id).await?;
        Ok(CircleWithMembers { circle, members })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactCircleRepository, Store};
    use chrono::{TimeZone, Utc};
    use kudicall_domain::contacts::{CircleMembership, CircleName, CircleRole, CircleType};
    use std::sync::Mutex;

    fn seed() -> (Arc<Mutex<Store>>, CircleId, UserId) {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let circle_id = CircleId::generate();
        let member_id = UserId::generate();
        let circle = ContactCircle::create(
            circle_id,
            member_id,
            CircleName::parse("Test").unwrap(),
            None,
            CircleType::Personal,
            true,
            None,
            now,
        );
        let store = Arc::new(Mutex::new(Store {
            circles: vec![circle],
            memberships: vec![CircleMembership::new(
                circle_id,
                member_id,
                CircleRole::Admin,
                member_id,
                now,
            )],
            ..Default::default()
        }));
        (store, circle_id, member_id)
    }

    #[tokio::test]
    async fn a_member_can_read_the_circle_and_its_members() {
        let (store, circle_id, member_id) = seed();
        let uc = GetCircleWithMembers::new(Arc::new(FakeContactCircleRepository { store }));
        let result = uc.execute(circle_id, member_id).await.unwrap();
        assert_eq!(result.circle.id, circle_id);
        assert_eq!(result.members.len(), 1);
    }

    #[tokio::test]
    async fn a_non_member_is_rejected() {
        let (store, circle_id, _member_id) = seed();
        let uc = GetCircleWithMembers::new(Arc::new(FakeContactCircleRepository { store }));
        let err = uc.execute(circle_id, UserId::generate()).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotCircleMember)
        ));
    }

    #[tokio::test]
    async fn an_unknown_circle_is_rejected() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = GetCircleWithMembers::new(Arc::new(FakeContactCircleRepository { store }));
        let err = uc
            .execute(CircleId::generate(), UserId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CircleNotFound)
        ));
    }
}

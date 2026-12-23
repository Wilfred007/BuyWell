//! [`CreateCircle`]: create a contact circle; the creator becomes its
//! `Admin` member.

use std::sync::Arc;

use kudicall_common::{CircleId, Clock, UserId};
use kudicall_domain::contacts::{
    CircleMembership, CircleName, CircleRole, CircleType, ContactCircle, ContactCircleRepository,
};

use crate::error::UseCaseError;

/// Input for creating a circle.
#[derive(Debug)]
pub struct CreateCircleCommand {
    /// The caller — becomes the circle's `Admin` member.
    pub creator_id: UserId,
    /// The circle's display name (validated here into a `CircleName`).
    pub name: String,
    /// Optional free-text description.
    pub description: Option<String>,
    /// Classification.
    pub circle_type: CircleType,
    /// Whether the circle is private.
    pub is_private: bool,
    /// Member cap; `None` uses `ContactCircle::DEFAULT_MAX_MEMBERS`.
    pub max_members: Option<i32>,
}

/// Creates a contact circle and its founding membership.
pub struct CreateCircle {
    repo: Arc<dyn ContactCircleRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateCircle {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn ContactCircleRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// # Errors
    /// [`kudicall_domain::error::DomainError::InvalidCircleName`] if
    /// `cmd.name` is empty or too long.
    pub async fn execute(&self, cmd: CreateCircleCommand) -> Result<ContactCircle, UseCaseError> {
        let name = CircleName::parse(&cmd.name)?;
        let now = self.clock.now();
        let circle = ContactCircle::create(
            CircleId::generate(),
            cmd.creator_id,
            name,
            cmd.description,
            cmd.circle_type,
            cmd.is_private,
            cmd.max_members,
            now,
        );
        let creator_membership = CircleMembership::new(
            circle.id,
            cmd.creator_id,
            CircleRole::Admin,
            cmd.creator_id,
            now,
        );
        self.repo.create(&circle, &creator_membership).await?;
        Ok(circle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactCircleRepository, Store};
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn uc(store: Arc<Mutex<Store>>) -> CreateCircle {
        CreateCircle::new(
            Arc::new(FakeContactCircleRepository { store }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn creates_with_default_capacity_when_unset() {
        let store = Arc::new(Mutex::new(Store::default()));
        let circle = uc(store)
            .execute(CreateCircleCommand {
                creator_id: UserId::generate(),
                name: "Family".to_string(),
                description: None,
                circle_type: CircleType::Family,
                is_private: true,
                max_members: None,
            })
            .await
            .unwrap();
        assert_eq!(circle.max_members, ContactCircle::DEFAULT_MAX_MEMBERS);
    }

    #[tokio::test]
    async fn rejects_an_empty_name() {
        let store = Arc::new(Mutex::new(Store::default()));
        let err = uc(store)
            .execute(CreateCircleCommand {
                creator_id: UserId::generate(),
                name: "   ".to_string(),
                description: None,
                circle_type: CircleType::Personal,
                is_private: true,
                max_members: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidCircleName)
        ));
    }

    #[tokio::test]
    async fn the_creator_is_recorded_as_admin() {
        let store = Arc::new(Mutex::new(Store::default()));
        let creator_id = UserId::generate();
        let circle = uc(store.clone())
            .execute(CreateCircleCommand {
                creator_id,
                name: "Family".to_string(),
                description: None,
                circle_type: CircleType::Family,
                is_private: true,
                max_members: None,
            })
            .await
            .unwrap();
        let s = store.lock().unwrap();
        assert_eq!(s.memberships.len(), 1);
        assert_eq!(s.memberships[0].circle_id, circle.id);
        assert_eq!(s.memberships[0].member_id, creator_id);
        assert_eq!(s.memberships[0].role, CircleRole::Admin);
    }
}

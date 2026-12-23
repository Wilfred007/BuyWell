//! [`ListUserCircles`]: list the circles the caller belongs to.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::contacts::{ContactCircle, ContactCircleRepository};

use crate::error::UseCaseError;

/// Lists a user's contact circles.
pub struct ListUserCircles {
    repo: Arc<dyn ContactCircleRepository>,
}

impl ListUserCircles {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactCircleRepository>) -> Self {
        Self { repo }
    }

    /// List every circle `user_id` belongs to.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<ContactCircle>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactCircleRepository, Store};
    use chrono::{TimeZone, Utc};
    use kudicall_domain::contacts::{CircleMembership, CircleName, CircleRole, CircleType};
    use std::sync::Mutex;

    #[tokio::test]
    async fn lists_only_circles_the_user_belongs_to() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let user_id = UserId::generate();
        let mine = ContactCircle::create(
            kudicall_common::CircleId::generate(),
            user_id,
            CircleName::parse("Mine").unwrap(),
            None,
            CircleType::Personal,
            true,
            None,
            now,
        );
        let not_mine = ContactCircle::create(
            kudicall_common::CircleId::generate(),
            UserId::generate(),
            CircleName::parse("Not mine").unwrap(),
            None,
            CircleType::Personal,
            true,
            None,
            now,
        );
        let store = Arc::new(Mutex::new(Store {
            circles: vec![mine.clone(), not_mine],
            memberships: vec![CircleMembership::new(
                mine.id,
                user_id,
                CircleRole::Admin,
                user_id,
                now,
            )],
            ..Default::default()
        }));
        let uc = ListUserCircles::new(Arc::new(FakeContactCircleRepository { store }));
        let circles = uc.execute(user_id).await.unwrap();
        assert_eq!(circles.len(), 1);
        assert_eq!(circles[0].id, mine.id);
    }
}

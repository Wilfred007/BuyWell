//! [`AddCircleMember`]: add a registered user to a circle. Only an `Admin`
//! or `Moderator` member may add someone.

use std::sync::Arc;

use kudicall_common::{CircleId, Clock, UserId};
use kudicall_domain::contacts::{CircleMembership, CircleRole, ContactCircleRepository};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::UserRepository;

use crate::error::UseCaseError;

/// Input for adding a member.
pub struct AddCircleMemberCommand {
    /// The circle to add to.
    pub circle_id: CircleId,
    /// The acting member — must be `Admin`/`Moderator` in this circle.
    pub actor_id: UserId,
    /// The user to add — must be a real, existing user.
    pub target_user_id: UserId,
}

/// Adds a registered user to a circle as a plain `Member`.
pub struct AddCircleMember {
    circles: Arc<dyn ContactCircleRepository>,
    users: Arc<dyn UserRepository>,
    clock: Arc<dyn Clock>,
}

impl AddCircleMember {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        circles: Arc<dyn ContactCircleRepository>,
        users: Arc<dyn UserRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            circles,
            users,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::NotCircleMember`] if the actor is not a member of
    ///   `cmd.circle_id`.
    /// - [`DomainError::InsufficientCircleRole`] if the actor is a plain
    ///   `Member`.
    /// - [`DomainError::CircleNotFound`] if the circle vanished between the
    ///   membership check and the capacity check — should not happen, but
    ///   the port allows it in principle.
    /// - [`DomainError::CircleCapacityExceeded`] if the circle is already at
    ///   `max_members`.
    /// - [`UseCaseError::TargetUserNotFound`] if `cmd.target_user_id` does
    ///   not resolve to a real user.
    pub async fn execute(&self, cmd: AddCircleMemberCommand) -> Result<(), UseCaseError> {
        let actor_membership = self
            .circles
            .find_membership(cmd.circle_id, cmd.actor_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::NotCircleMember))?;
        if !actor_membership.role.can_add_members() {
            return Err(UseCaseError::Domain(DomainError::InsufficientCircleRole));
        }

        let circle = self
            .circles
            .find_by_id(cmd.circle_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::CircleNotFound))?;
        let count = self.circles.member_count(cmd.circle_id).await?;
        if count >= i64::from(circle.max_members) {
            return Err(UseCaseError::Domain(DomainError::CircleCapacityExceeded));
        }

        self.users.find_by_id(cmd.target_user_id).await?.ok_or(
            UseCaseError::TargetUserNotFound {
                user_id: cmd.target_user_id,
            },
        )?;

        let membership = CircleMembership::new(
            cmd.circle_id,
            cmd.target_user_id,
            CircleRole::Member,
            cmd.actor_id,
            self.clock.now(),
        );
        self.circles.add_member(&membership).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactCircleRepository, Store as CircleStore};
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(capacity: i32, actor_role: CircleRole) -> (AddCircleMember, CircleId, UserId, UserId) {
        let circle_id = CircleId::generate();
        let actor_id = UserId::generate();
        let target_id = UserId::generate();

        let circle_store = Arc::new(Mutex::new(CircleStore {
            circles: vec![kudicall_domain::contacts::ContactCircle::create(
                circle_id,
                actor_id,
                kudicall_domain::contacts::CircleName::parse("Test").unwrap(),
                None,
                kudicall_domain::contacts::CircleType::Personal,
                true,
                Some(capacity),
                t0(),
            )],
            memberships: vec![CircleMembership::new(
                circle_id,
                actor_id,
                actor_role,
                actor_id,
                t0(),
            )],
            ..Default::default()
        }));

        let target_user = User::register(
            target_id,
            PhoneNumber::parse("+2348012345678").unwrap(),
            t0(),
        );
        let identity_store = Arc::new(Mutex::new(IdentityStore {
            users: vec![target_user],
            ..Default::default()
        }));

        let uc = AddCircleMember::new(
            Arc::new(FakeContactCircleRepository {
                store: circle_store,
            }),
            Arc::new(FakeUserRepository {
                store: identity_store,
            }),
            Arc::new(TestClock::new(t0())),
        );
        (uc, circle_id, actor_id, target_id)
    }

    #[tokio::test]
    async fn admin_can_add_an_existing_user() {
        let (uc, circle_id, actor_id, target_id) = build(1000, CircleRole::Admin);
        uc.execute(AddCircleMemberCommand {
            circle_id,
            actor_id,
            target_user_id: target_id,
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_plain_member_cannot_add_someone() {
        let (uc, circle_id, actor_id, target_id) = build(1000, CircleRole::Member);
        let err = uc
            .execute(AddCircleMemberCommand {
                circle_id,
                actor_id,
                target_user_id: target_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InsufficientCircleRole)
        ));
    }

    #[tokio::test]
    async fn a_non_member_actor_is_rejected() {
        let (uc, circle_id, _actor_id, target_id) = build(1000, CircleRole::Admin);
        let stranger = UserId::generate();
        let err = uc
            .execute(AddCircleMemberCommand {
                circle_id,
                actor_id: stranger,
                target_user_id: target_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotCircleMember)
        ));
    }

    #[tokio::test]
    async fn a_full_circle_is_rejected() {
        let (uc, circle_id, actor_id, target_id) = build(1, CircleRole::Admin);
        let err = uc
            .execute(AddCircleMemberCommand {
                circle_id,
                actor_id,
                target_user_id: target_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CircleCapacityExceeded)
        ));
    }

    #[tokio::test]
    async fn a_nonexistent_target_user_is_rejected() {
        let (uc, circle_id, actor_id, _target_id) = build(1000, CircleRole::Admin);
        let nonexistent = UserId::generate();
        let err = uc
            .execute(AddCircleMemberCommand {
                circle_id,
                actor_id,
                target_user_id: nonexistent,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(err, UseCaseError::TargetUserNotFound { user_id } if user_id == nonexistent)
        );
    }
}

//! [`RemoveTeamMember`]: revoke a user's membership on a store's team.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{CommerceUnitOfWork, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for removing a team member.
#[derive(Debug)]
pub struct RemoveTeamMemberCommand {
    /// The caller — must be an `Owner` of the store.
    pub actor_user_id: UserId,
    /// The store to remove a member from.
    pub store_id: StoreId,
    /// The member being removed.
    pub target_user_id: UserId,
}

/// Removes a team membership. Requires the caller to be an `Owner`. The
/// store's last-`Owner` invariant is enforced by `CommerceTx::
/// remove_team_member` itself, not duplicated here.
pub struct RemoveTeamMember {
    members: Arc<dyn StoreTeamMemberRepository>,
    uow: Arc<dyn CommerceUnitOfWork>,
}

impl RemoveTeamMember {
    /// Build the use case over the given repository and unit of work.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        uow: Arc<dyn CommerceUnitOfWork>,
    ) -> Self {
        Self { members, uow }
    }

    /// # Errors
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not an
    ///   `Owner` of `cmd.store_id`.
    /// - [`DomainError::TeamMemberNotFound`] if `cmd.target_user_id` has no
    ///   membership on this store.
    /// - [`DomainError::CannotRemoveLastOwner`] if removing the target would
    ///   leave the store with zero `Owner`s.
    pub async fn execute(&self, cmd: RemoveTeamMemberCommand) -> Result<(), UseCaseError> {
        let actor_membership = self.members.find(cmd.store_id, cmd.actor_user_id).await?;
        let allowed = actor_membership
            .map(|m| m.role.can_manage_team())
            .unwrap_or(false);
        if !allowed {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        if self
            .members
            .find(cmd.store_id, cmd.target_user_id)
            .await?
            .is_none()
        {
            return Err(DomainError::TeamMemberNotFound.into());
        }

        let mut tx = self.uow.begin().await?;
        tx.remove_team_member(cmd.store_id, cmd.target_user_id)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryCommerceUnitOfWork, InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> RemoveTeamMember {
        RemoveTeamMember::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryCommerceUnitOfWork { db }),
        )
    }

    #[tokio::test]
    async fn owner_can_remove_a_manager() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        let manager = UserId::generate();
        {
            let mut d = db.lock().unwrap();
            d.team_members
                .push(StoreTeamMember::new(store_id, owner, TeamRole::Owner, t0()));
            d.team_members.push(StoreTeamMember::new(
                store_id,
                manager,
                TeamRole::Manager,
                t0(),
            ));
        }
        uc(db.clone())
            .execute(RemoveTeamMemberCommand {
                actor_user_id: owner,
                store_id,
                target_user_id: manager,
            })
            .await
            .unwrap();
        assert_eq!(db.lock().unwrap().team_members.len(), 1);
    }

    #[tokio::test]
    async fn removing_the_last_owner_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            owner,
            TeamRole::Owner,
            t0(),
        ));
        let err = uc(db.clone())
            .execute(RemoveTeamMemberCommand {
                actor_user_id: owner,
                store_id,
                target_user_id: owner,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CannotRemoveLastOwner)
        ));
        assert_eq!(db.lock().unwrap().team_members.len(), 1);
    }

    #[tokio::test]
    async fn removing_an_unknown_member_is_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            owner,
            TeamRole::Owner,
            t0(),
        ));
        let err = uc(db)
            .execute(RemoveTeamMemberCommand {
                actor_user_id: owner,
                store_id,
                target_user_id: UserId::generate(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::TeamMemberNotFound)
        ));
    }

    #[tokio::test]
    async fn manager_cannot_remove_a_team_member() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        let staff = UserId::generate();
        {
            let mut d = db.lock().unwrap();
            d.team_members.push(StoreTeamMember::new(
                store_id,
                manager,
                TeamRole::Manager,
                t0(),
            ));
            d.team_members
                .push(StoreTeamMember::new(store_id, staff, TeamRole::Staff, t0()));
        }
        let err = uc(db)
            .execute(RemoveTeamMemberCommand {
                actor_user_id: manager,
                store_id,
                target_user_id: staff,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

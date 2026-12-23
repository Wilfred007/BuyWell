//! [`AddTeamMember`]: grant a user a role on a store's team.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::commerce::{
    CommerceUnitOfWork, StoreTeamMember, StoreTeamMemberRepository, TeamRole,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for adding a team member.
#[derive(Debug)]
pub struct AddTeamMemberCommand {
    /// The caller — must be an `Owner` of the store.
    pub actor_user_id: UserId,
    /// The store to add a member to.
    pub store_id: StoreId,
    /// The user being granted access.
    pub target_user_id: UserId,
    /// Their role.
    pub role: TeamRole,
}

/// Adds a team membership. Requires the caller to be an `Owner`.
pub struct AddTeamMember {
    members: Arc<dyn StoreTeamMemberRepository>,
    uow: Arc<dyn CommerceUnitOfWork>,
    clock: Arc<dyn Clock>,
}

impl AddTeamMember {
    /// Build the use case over the given repository, unit of work, and clock.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        uow: Arc<dyn CommerceUnitOfWork>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            uow,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not an
    ///   `Owner` of `cmd.store_id`.
    /// - [`DomainError::DuplicateTeamMember`] if `cmd.target_user_id` already
    ///   has a membership on this store.
    pub async fn execute(
        &self,
        cmd: AddTeamMemberCommand,
    ) -> Result<StoreTeamMember, UseCaseError> {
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
            .is_some()
        {
            return Err(DomainError::DuplicateTeamMember.into());
        }

        let member =
            StoreTeamMember::new(cmd.store_id, cmd.target_user_id, cmd.role, self.clock.now());
        let mut tx = self.uow.begin().await?;
        tx.add_team_member(&member).await?;
        tx.commit().await?;
        Ok(member)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryCommerceUnitOfWork, InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seed_owner(db: &Arc<Mutex<Db>>, store_id: StoreId, owner: UserId) {
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            owner,
            TeamRole::Owner,
            t0(),
        ));
    }

    fn uc(db: Arc<Mutex<Db>>) -> AddTeamMember {
        AddTeamMember::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryCommerceUnitOfWork { db: db.clone() }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn owner_can_add_a_manager() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        seed_owner(&db, store_id, owner);
        let target = UserId::generate();
        let member = uc(db.clone())
            .execute(AddTeamMemberCommand {
                actor_user_id: owner,
                store_id,
                target_user_id: target,
                role: TeamRole::Manager,
            })
            .await
            .unwrap();
        assert_eq!(member.role, TeamRole::Manager);
        assert_eq!(db.lock().unwrap().team_members.len(), 2);
    }

    #[tokio::test]
    async fn manager_cannot_add_a_team_member() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let manager = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            manager,
            TeamRole::Manager,
            t0(),
        ));
        let err = uc(db)
            .execute(AddTeamMemberCommand {
                actor_user_id: manager,
                store_id,
                target_user_id: UserId::generate(),
                role: TeamRole::Staff,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn adding_an_existing_member_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        seed_owner(&db, store_id, owner);
        let target = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            target,
            TeamRole::Staff,
            t0(),
        ));
        let err = uc(db)
            .execute(AddTeamMemberCommand {
                actor_user_id: owner,
                store_id,
                target_user_id: target,
                role: TeamRole::Manager,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::DuplicateTeamMember)
        ));
    }
}

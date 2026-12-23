//! [`UpdateStoreHours`]: replace a store's weekly open/close schedule.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{CommerceUnitOfWork, StoreHours, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for updating a store's hours.
#[derive(Debug)]
pub struct UpdateStoreHoursCommand {
    /// The caller.
    pub actor_user_id: UserId,
    /// The store to update.
    pub store_id: StoreId,
    /// The new weekly schedule.
    pub hours: StoreHours,
}

/// Replaces a store's weekly hours. Requires the caller to be an `Owner` or
/// `Manager` of the store.
pub struct UpdateStoreHours {
    members: Arc<dyn StoreTeamMemberRepository>,
    uow: Arc<dyn CommerceUnitOfWork>,
}

impl UpdateStoreHours {
    /// Build the use case over the given repository and unit of work.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        uow: Arc<dyn CommerceUnitOfWork>,
    ) -> Self {
        Self { members, uow }
    }

    /// # Errors
    /// [`DomainError::NotAuthorizedForStore`] if the caller is not an
    /// `Owner`/`Manager` of `cmd.store_id`.
    pub async fn execute(&self, cmd: UpdateStoreHoursCommand) -> Result<(), UseCaseError> {
        let membership = self.members.find(cmd.store_id, cmd.actor_user_id).await?;
        let allowed = membership
            .map(|m| m.role.can_manage_products())
            .unwrap_or(false);
        if !allowed {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let mut tx = self.uow.begin().await?;
        tx.update_store_hours(cmd.store_id, &cmd.hours).await?;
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
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_domain::commerce::{DayHours, Store, StoreTeamMember, StoreType, TeamRole};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn week(open: bool) -> StoreHours {
        StoreHours::new(
            [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: if open {
                    chrono::NaiveTime::from_hms_opt(9, 0, 0)
                } else {
                    None
                },
                close_time: if open {
                    chrono::NaiveTime::from_hms_opt(17, 0, 0)
                } else {
                    None
                },
            })
            .collect(),
        )
        .unwrap()
    }

    fn seed_store(db: &Arc<Mutex<Db>>, owner: UserId) -> StoreId {
        let store = Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            week(false),
            t0(),
        );
        let id = store.id;
        let mut d = db.lock().unwrap();
        d.stores.push(store);
        d.team_members
            .push(StoreTeamMember::new(id, owner, TeamRole::Owner, t0()));
        id
    }

    fn uc(db: Arc<Mutex<Db>>) -> UpdateStoreHours {
        UpdateStoreHours::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryCommerceUnitOfWork { db }),
        )
    }

    #[tokio::test]
    async fn owner_may_update_hours() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_store(&db, owner);
        uc(db.clone())
            .execute(UpdateStoreHoursCommand {
                actor_user_id: owner,
                store_id,
                hours: week(true),
            })
            .await
            .unwrap();
        assert_eq!(
            db.lock().unwrap().stores[0].hours.days()[0].open_time,
            chrono::NaiveTime::from_hms_opt(9, 0, 0)
        );
    }

    #[tokio::test]
    async fn a_non_member_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_store(&db, owner);
        let err = uc(db)
            .execute(UpdateStoreHoursCommand {
                actor_user_id: UserId::generate(),
                store_id,
                hours: week(true),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn staff_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_store(&db, owner);
        let staff = UserId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            staff,
            TeamRole::Staff,
            t0(),
        ));
        let err = uc(db)
            .execute(UpdateStoreHoursCommand {
                actor_user_id: staff,
                store_id,
                hours: week(true),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

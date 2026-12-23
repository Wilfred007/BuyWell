//! [`CreateStore`]: create a store; the creator becomes its first `Owner`.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::commerce::{
    CommerceUnitOfWork, Store, StoreHours, StoreTeamMember, StoreType, TeamRole,
};
use kudicall_domain::promotion::ActivityActionType;

use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// Input for creating a store.
#[derive(Debug)]
pub struct CreateStoreCommand {
    /// The caller — becomes the store's first `Owner`.
    pub owner_user_id: UserId,
    /// The store's display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Whether this store sells goods or services.
    pub store_type: StoreType,
    /// The store's weekly open/close schedule.
    pub hours: StoreHours,
}

/// Creates a store and its founding `Owner` membership, atomically.
pub struct CreateStore {
    uow: Arc<dyn CommerceUnitOfWork>,
    clock: Arc<dyn Clock>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl CreateStore {
    /// Build the use case over the given unit of work and clock.
    pub fn new(uow: Arc<dyn CommerceUnitOfWork>, clock: Arc<dyn Clock>) -> Self {
        Self {
            uow,
            clock,
            activity: None,
        }
    }

    /// Also record a `StoreCreated` activity event for the owner.
    /// Additive and optional so existing callers/tests are unaffected
    /// until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// Create `cmd`'s store, opening the store's `Owner` membership for
    /// `cmd.owner_user_id` in the same transaction.
    pub async fn execute(&self, cmd: CreateStoreCommand) -> Result<Store, UseCaseError> {
        let now = self.clock.now();
        let store = Store::new(
            StoreId::generate(),
            cmd.owner_user_id,
            cmd.name,
            cmd.description,
            cmd.store_type,
            cmd.hours,
            now,
        );
        let owner_membership =
            StoreTeamMember::new(store.id, cmd.owner_user_id, TeamRole::Owner, now);

        let mut tx = self.uow.begin().await?;
        tx.create_store(&store).await?;
        tx.add_team_member(&owner_membership).await?;
        tx.commit().await?;

        if let Some(activity) = &self.activity {
            activity
                .record(cmd.owner_user_id, ActivityActionType::StoreCreated)
                .await;
        }

        Ok(store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryCommerceUnitOfWork};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::DayHours;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn closed_week() -> StoreHours {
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
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> CreateStore {
        CreateStore::new(
            Arc::new(InMemoryCommerceUnitOfWork { db }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn creates_an_active_store() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner_user_id = UserId::generate();
        let store = uc(db)
            .execute(CreateStoreCommand {
                owner_user_id,
                name: "Ada's Fabrics".to_string(),
                description: None,
                store_type: StoreType::Product,
                hours: closed_week(),
            })
            .await
            .unwrap();
        assert_eq!(store.owner_user_id, owner_user_id);
        assert_eq!(store.name, "Ada's Fabrics");
    }

    #[tokio::test]
    async fn the_creator_is_recorded_as_owner() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner_user_id = UserId::generate();
        let store = uc(db.clone())
            .execute(CreateStoreCommand {
                owner_user_id,
                name: "Ada's Fabrics".to_string(),
                description: None,
                store_type: StoreType::Product,
                hours: closed_week(),
            })
            .await
            .unwrap();
        let d = db.lock().unwrap();
        assert_eq!(d.team_members.len(), 1);
        assert_eq!(d.team_members[0].store_id, store.id);
        assert_eq!(d.team_members[0].user_id, owner_user_id);
        assert_eq!(d.team_members[0].role, TeamRole::Owner);
    }
}

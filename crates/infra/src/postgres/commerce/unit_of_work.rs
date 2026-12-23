//! `PgCommerceUnitOfWork`/`PgCommerceTx`: the Postgres implementation of the
//! commerce transaction. `remove_team_member` locks every team row for the
//! store (`ORDER BY user_id FOR UPDATE`, the canonical lock
//! ordering) before counting remaining owners, so two concurrent removals of
//! different owners cannot both succeed and leave the store ownerless.

use async_trait::async_trait;
use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{
    CommerceTx, CommerceUnitOfWork, DayHours, Store, StoreHours, StoreTeamMember, TeamRole,
};
use kudicall_domain::error::DomainError;
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;

/// Postgres-backed [`CommerceUnitOfWork`].
pub struct PgCommerceUnitOfWork {
    pool: PgPool,
}

impl PgCommerceUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl CommerceUnitOfWork for PgCommerceUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn CommerceTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgCommerceTx { tx }))
    }
}

/// A live Postgres commerce transaction.
pub struct PgCommerceTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl CommerceTx for PgCommerceTx {
    async fn find_store_for_update(
        &mut self,
        store_id: StoreId,
    ) -> Result<Option<Store>, DomainError> {
        #[derive(sqlx::FromRow)]
        struct LockedStoreRow {
            id: uuid::Uuid,
            owner_user_id: uuid::Uuid,
            master_store_id: Option<uuid::Uuid>,
            name: String,
            description: Option<String>,
            store_type: String,
            status: String,
            created_at: chrono::DateTime<chrono::Utc>,
            updated_at: chrono::DateTime<chrono::Utc>,
        }

        let row = sqlx::query_as::<_, LockedStoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE id = $1
            FOR UPDATE
            "#,
        )
        .bind(store_id.as_uuid())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };

        #[derive(sqlx::FromRow)]
        struct HoursRow {
            day_of_week: i16,
            open_time: Option<chrono::NaiveTime>,
            close_time: Option<chrono::NaiveTime>,
        }

        let rows = sqlx::query_as::<_, HoursRow>(
            r#"
            SELECT day_of_week, open_time, close_time
            FROM store_hours
            WHERE store_id = $1
            ORDER BY day_of_week
            "#,
        )
        .bind(store_id.as_uuid())
        .fetch_all(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        let days = rows
            .into_iter()
            .map(|day| {
                let day_of_week = match day.day_of_week {
                    0 => chrono::Weekday::Mon,
                    1 => chrono::Weekday::Tue,
                    2 => chrono::Weekday::Wed,
                    3 => chrono::Weekday::Thu,
                    4 => chrono::Weekday::Fri,
                    5 => chrono::Weekday::Sat,
                    6 => chrono::Weekday::Sun,
                    _ => {
                        return Err(DomainError::Storage(format!(
                            "bad day_of_week: {}",
                            day.day_of_week
                        )))
                    }
                };
                Ok(DayHours {
                    day_of_week,
                    open_time: day.open_time,
                    close_time: day.close_time,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        let hours = StoreHours::new(days)
            .map_err(|_| DomainError::Storage("invalid stored hours".to_string()))?;
        let store_type =
            kudicall_domain::commerce::StoreType::parse(&row.store_type).ok_or_else(|| {
                DomainError::Storage(format!("unknown store_type: {}", row.store_type))
            })?;
        let status = kudicall_domain::commerce::StoreStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown store status: {}", row.status)))?;

        Ok(Some(Store {
            id: StoreId::from_uuid(row.id),
            owner_user_id: UserId::from_uuid(row.owner_user_id),
            master_store_id: row.master_store_id.map(StoreId::from_uuid),
            name: row.name,
            description: row.description,
            store_type,
            hours,
            status,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn create_store(&mut self, store: &Store) -> Result<(), DomainError> {
        sqlx::query(
            r#"
            INSERT INTO stores (
                id, owner_user_id, master_store_id, name, description,
                store_type, status, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
        )
        .bind(store.id.as_uuid())
        .bind(store.owner_user_id.as_uuid())
        .bind(store.master_store_id.map(|id| id.as_uuid()))
        .bind(&store.name)
        .bind(&store.description)
        .bind(store.store_type.as_str())
        .bind(store.status.as_str())
        .bind(store.created_at)
        .bind(store.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        for day in store.hours.days() {
            sqlx::query!(
                r#"
                INSERT INTO store_hours (store_id, day_of_week, open_time, close_time)
                VALUES ($1, $2, $3, $4)
                "#,
                store.id.as_uuid(),
                day.day_of_week.num_days_from_monday() as i16,
                day.open_time,
                day.close_time,
            )
            .execute(&mut *self.tx)
            .await
            .map_err(map_sqlx)?;
        }
        Ok(())
    }

    async fn add_team_member(&mut self, member: &StoreTeamMember) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO store_team_members (store_id, user_id, role, created_at)
            VALUES ($1, $2, $3, $4)
            "#,
            member.store_id.as_uuid(),
            member.user_id.as_uuid(),
            member.role.as_str(),
            member.created_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove_team_member(
        &mut self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<(), DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT user_id, role
            FROM store_team_members
            WHERE store_id = $1
            ORDER BY user_id
            FOR UPDATE
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let target_role = rows
            .iter()
            .find(|r| r.user_id == user_id.as_uuid())
            .map(|r| r.role.clone());
        if let Some(role) = target_role {
            if role == TeamRole::Owner.as_str() {
                let remaining_owners = rows
                    .iter()
                    .filter(|r| {
                        r.role == TeamRole::Owner.as_str() && r.user_id != user_id.as_uuid()
                    })
                    .count();
                if remaining_owners == 0 {
                    return Err(DomainError::CannotRemoveLastOwner);
                }
            }
        }

        sqlx::query!(
            r#"
            DELETE FROM store_team_members
            WHERE store_id = $1 AND user_id = $2
            "#,
            store_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn update_store_hours(
        &mut self,
        store_id: StoreId,
        hours: &StoreHours,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM store_hours WHERE store_id = $1",
            store_id.as_uuid(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        for day in hours.days() {
            sqlx::query!(
                r#"
                INSERT INTO store_hours (store_id, day_of_week, open_time, close_time)
                VALUES ($1, $2, $3, $4)
                "#,
                store_id.as_uuid(),
                day.day_of_week.num_days_from_monday() as i16,
                day.open_time,
                day.close_time,
            )
            .execute(&mut *self.tx)
            .await
            .map_err(map_sqlx)?;
        }
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        let this = *self;
        this.tx.commit().await.map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_domain::commerce::{DayHours, StoreRepository as _, StoreType};

    async fn seed_user(pool: &PgPool, id: UserId) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            format!("+234{}", &id.to_string()[..10]),
        )
        .execute(pool)
        .await
        .unwrap();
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

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_store_inserts_store_and_hours(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let store = Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            now,
        );

        let uow = PgCommerceUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_store(&store).await.unwrap();
        tx.commit().await.unwrap();

        let repo = crate::postgres::commerce::PgStoreRepository::new(pool);
        let found = repo.find_by_id(store.id).await.unwrap().unwrap();
        assert_eq!(found.hours.days().len(), 7);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn clone_creation_writes_no_order_or_ledger_relationships(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let master = Store::new(
            StoreId::generate(),
            owner,
            "Master".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            now,
        );
        let uow = PgCommerceUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_store(&master).await.unwrap();
        tx.add_team_member(&StoreTeamMember::new(
            master.id,
            owner,
            TeamRole::Owner,
            now,
        ))
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let order_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orders")
            .fetch_one(&pool)
            .await
            .unwrap();
        let transaction_count_before: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
                .fetch_one(&pool)
                .await
                .unwrap();
        let entry_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_entries")
            .fetch_one(&pool)
            .await
            .unwrap();

        let mut tx = uow.begin().await.unwrap();
        let locked_master = tx.find_store_for_update(master.id).await.unwrap().unwrap();
        let clone =
            Store::clone_from(&locked_master, StoreId::generate(), owner, None, None, now).unwrap();
        tx.create_store(&clone).await.unwrap();
        tx.add_team_member(&StoreTeamMember::new(clone.id, owner, TeamRole::Owner, now))
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let order_count_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orders")
            .fetch_one(&pool)
            .await
            .unwrap();
        let transaction_count_after: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ledger_transactions")
                .fetch_one(&pool)
                .await
                .unwrap();
        let entry_count_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ledger_entries")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(order_count_after, order_count_before);
        assert_eq!(transaction_count_after, transaction_count_before);
        assert_eq!(entry_count_after, entry_count_before);

        let repo = crate::postgres::commerce::PgStoreRepository::new(pool);
        let persisted = repo.find_by_id(clone.id).await.unwrap().unwrap();
        assert_eq!(persisted.master_store_id, Some(master.id));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn database_rejects_using_a_clone_as_a_master(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let master_id = StoreId::generate();
        let clone_id = StoreId::generate();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status) VALUES ($1, $2, 'Master', 'product', 'active')",
        )
        .bind(master_id.as_uuid())
        .bind(owner.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, master_store_id, name, store_type, status) VALUES ($1, $2, $3, 'Clone', 'product', 'active')",
        )
        .bind(clone_id.as_uuid())
        .bind(owner.as_uuid())
        .bind(master_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

        let error = sqlx::query(
            "INSERT INTO stores (id, owner_user_id, master_store_id, name, store_type, status) VALUES ($1, $2, $3, 'Nested', 'product', 'active')",
        )
        .bind(StoreId::generate().as_uuid())
        .bind(owner.as_uuid())
        .bind(clone_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap_err();
        assert_eq!(
            error
                .as_database_error()
                .and_then(|db| db.code())
                .as_deref(),
            Some("23514")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn removing_the_last_owner_is_refused(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = StoreId::generate();
        sqlx::query!(
            r#"
            INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
            VALUES ($1, $2, 'store', 'product', 'active', now(), now())
            "#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, 'owner', now())",
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let uow = PgCommerceUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        let err = tx.remove_team_member(store_id, owner).await.unwrap_err();
        assert!(matches!(err, DomainError::CannotRemoveLastOwner));
        tx.commit().await.unwrap();

        let members = sqlx::query!(
            "SELECT COUNT(*) AS \"count!\" FROM store_team_members WHERE store_id = $1",
            store_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(members.count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn removing_a_non_owner_when_owner_remains_succeeds(pool: PgPool) {
        let owner = UserId::generate();
        let manager = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, manager).await;
        let store_id = StoreId::generate();
        sqlx::query!(
            r#"
            INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
            VALUES ($1, $2, 'store', 'product', 'active', now(), now())
            "#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        for (user, role) in [(owner, "owner"), (manager, "manager")] {
            sqlx::query!(
                "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, $3, now())",
                store_id.as_uuid(),
                user.as_uuid(),
                role,
            )
            .execute(&pool)
            .await
            .unwrap();
        }

        let uow = PgCommerceUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.remove_team_member(store_id, manager).await.unwrap();
        tx.commit().await.unwrap();

        let members = sqlx::query!(
            "SELECT COUNT(*) AS \"count!\" FROM store_team_members WHERE store_id = $1",
            store_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(members.count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_store_hours_replaces_the_week(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let store = Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            now,
        );
        let uow = PgCommerceUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_store(&store).await.unwrap();
        tx.commit().await.unwrap();

        let mut open_days: Vec<DayHours> = closed_week().days().to_vec();
        open_days[0].open_time = chrono::NaiveTime::from_hms_opt(9, 0, 0);
        open_days[0].close_time = chrono::NaiveTime::from_hms_opt(17, 0, 0);
        let new_hours = StoreHours::new(open_days).unwrap();

        let mut tx = uow.begin().await.unwrap();
        tx.update_store_hours(store.id, &new_hours).await.unwrap();
        tx.commit().await.unwrap();

        let repo = crate::postgres::commerce::PgStoreRepository::new(pool);
        let found = repo.find_by_id(store.id).await.unwrap().unwrap();
        assert_eq!(
            found.hours.days()[0].open_time,
            chrono::NaiveTime::from_hms_opt(9, 0, 0)
        );
    }
}

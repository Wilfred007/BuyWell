//! `PgStoreRepository`: the Postgres adapter for read-only store lookups.

use async_trait::async_trait;
use chrono::Weekday;
use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{
    DayHours, Store, StoreHours, StoreRepository, StoreStatus, StoreType,
};
use kudicall_domain::error::DomainError;
use sqlx::{FromRow, PgPool};

use crate::postgres::map_sqlx;

/// Postgres-backed [`StoreRepository`].
pub struct PgStoreRepository {
    pool: PgPool,
}

#[derive(FromRow)]
struct StoreRow {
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

impl PgStoreRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn load_hours(&self, store_id: StoreId) -> Result<StoreHours, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT day_of_week, open_time, close_time
            FROM store_hours
            WHERE store_id = $1
            ORDER BY day_of_week
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let days = rows
            .into_iter()
            .map(|row| {
                let day_of_week = weekday_from_i16(row.day_of_week).ok_or_else(|| {
                    DomainError::Storage(format!("bad day_of_week: {}", row.day_of_week))
                })?;
                Ok(DayHours {
                    day_of_week,
                    open_time: row.open_time,
                    close_time: row.close_time,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        StoreHours::new(days).map_err(|_| DomainError::Storage("invalid stored hours".to_string()))
    }

    async fn hydrate(&self, row: StoreRow) -> Result<Store, DomainError> {
        let store_type = StoreType::parse(&row.store_type).ok_or_else(|| {
            DomainError::Storage(format!("unknown store_type: {}", row.store_type))
        })?;
        let status = StoreStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown store status: {}", row.status)))?;
        let id = StoreId::from_uuid(row.id);
        Ok(Store {
            id,
            owner_user_id: UserId::from_uuid(row.owner_user_id),
            master_store_id: row.master_store_id.map(StoreId::from_uuid),
            name: row.name,
            description: row.description,
            store_type,
            hours: self.load_hours(id).await?,
            status,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    async fn hydrate_all(&self, rows: Vec<StoreRow>) -> Result<Vec<Store>, DomainError> {
        let mut stores = Vec::with_capacity(rows.len());
        for row in rows {
            stores.push(self.hydrate(row).await?);
        }
        Ok(stores)
    }
}

/// `chrono::Weekday::num_days_from_monday()`'s inverse — `store_hours.day_of_week`
/// is stored as that same 0=Mon..6=Sun convention.
fn weekday_from_i16(n: i16) -> Option<Weekday> {
    match n {
        0 => Some(Weekday::Mon),
        1 => Some(Weekday::Tue),
        2 => Some(Weekday::Wed),
        3 => Some(Weekday::Thu),
        4 => Some(Weekday::Fri),
        5 => Some(Weekday::Sat),
        6 => Some(Weekday::Sun),
        _ => None,
    }
}

#[async_trait]
impl StoreRepository for PgStoreRepository {
    async fn find_by_id(&self, id: StoreId) -> Result<Option<Store>, DomainError> {
        let row = sqlx::query_as::<_, StoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE id = $1
            "#,
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(self.hydrate(row).await?))
    }

    async fn list_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let rows = sqlx::query_as::<_, StoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE owner_user_id = $1
            ORDER BY created_at
            "#,
        )
        .bind(owner.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        self.hydrate_all(rows).await
    }

    async fn list_masters_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let rows = sqlx::query_as::<_, StoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE owner_user_id = $1
              AND master_store_id IS NULL
              AND status = 'active'
            ORDER BY created_at DESC, id
            "#,
        )
        .bind(owner.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        self.hydrate_all(rows).await
    }

    async fn list_clones_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError> {
        let rows = sqlx::query_as::<_, StoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE owner_user_id = $1
              AND master_store_id IS NOT NULL
              AND status = 'active'
            ORDER BY created_at DESC, id
            "#,
        )
        .bind(owner.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        self.hydrate_all(rows).await
    }

    async fn list_clones_by_master(
        &self,
        master_store_id: StoreId,
    ) -> Result<Vec<Store>, DomainError> {
        let rows = sqlx::query_as::<_, StoreRow>(
            r#"
            SELECT id, owner_user_id, master_store_id, name, description,
                   store_type, status, created_at, updated_at
            FROM stores
            WHERE master_store_id = $1
              AND status = 'active'
            ORDER BY created_at DESC, id
            "#,
        )
        .bind(master_store_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        self.hydrate_all(rows).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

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

    async fn insert_store(pool: &PgPool, store: &Store) {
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
        .execute(pool)
        .await
        .unwrap();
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
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn finds_a_store_with_its_hours(pool: PgPool) {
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
        insert_store(&pool, &store).await;

        let repo = PgStoreRepository::new(pool);
        let found = repo.find_by_id(store.id).await.unwrap().unwrap();
        assert_eq!(found.name, "Ada's Fabrics");
        assert_eq!(found.hours.days().len(), 7);
    }

    /// Legacy-imported stores kept only the weekdays that had an open window.
    /// The backfill migration must make them loadable without touching the
    /// hours they already have.
    #[sqlx::test(migrations = "../../migrations")]
    async fn the_backfill_makes_an_imported_store_with_partial_hours_loadable(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at) \
             VALUES ($1, $2, 'Imported', 'product', 'active', now(), now())",
        )
        .bind(store_id)
        .bind(owner.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        // the only imported day: Monday, 09:00 to 17:00
        sqlx::query(
            "INSERT INTO store_hours (store_id, day_of_week, open_time, close_time) \
             VALUES ($1, 0, '09:00', '17:00')",
        )
        .bind(store_id)
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgStoreRepository::new(pool.clone());
        // before: the store cannot be loaded at all
        assert!(repo.list_masters_by_owner(owner).await.is_err());

        // `migrate!` already ran it on the empty database; run it again now that
        // the imported rows exist. It is idempotent.
        sqlx::raw_sql(include_str!(
            "../../../../../migrations/20261007000002_backfill_closed_store_hours.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();

        let stores = repo.list_masters_by_owner(owner).await.unwrap();
        assert_eq!(stores.len(), 1);
        let days = stores[0].hours.days();
        assert_eq!(days.len(), 7);
        let monday = days.iter().find(|d| d.day_of_week == Weekday::Mon).unwrap();
        assert_eq!(
            monday.open_time.map(|t| t.to_string()).as_deref(),
            Some("09:00:00")
        );
        assert_eq!(
            monday.close_time.map(|t| t.to_string()).as_deref(),
            Some("17:00:00")
        );
        assert!(days
            .iter()
            .filter(|d| d.day_of_week != Weekday::Mon)
            .all(|d| d.open_time.is_none() && d.close_time.is_none()));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_store_is_none(pool: PgPool) {
        let repo = PgStoreRepository::new(pool);
        assert!(repo
            .find_by_id(StoreId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_by_owner_scopes_correctly(pool: PgPool) {
        let owner = UserId::generate();
        let stranger = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, stranger).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        insert_store(
            &pool,
            &Store::new(
                StoreId::generate(),
                owner,
                "Owner's Store".to_string(),
                None,
                StoreType::Product,
                closed_week(),
                now,
            ),
        )
        .await;
        insert_store(
            &pool,
            &Store::new(
                StoreId::generate(),
                stranger,
                "Stranger's Store".to_string(),
                None,
                StoreType::Product,
                closed_week(),
                now,
            ),
        )
        .await;

        let repo = PgStoreRepository::new(pool);
        let found = repo.list_by_owner(owner).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Owner's Store");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn hierarchy_queries_separate_roots_clones_and_owners(pool: PgPool) {
        let owner = UserId::generate();
        let stranger = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, stranger).await;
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
        let clone = Store::clone_from(
            &master,
            StoreId::generate(),
            owner,
            Some("Branch".to_string()),
            None,
            now,
        )
        .unwrap();
        let stranger_master = Store::new(
            StoreId::generate(),
            stranger,
            "Other".to_string(),
            None,
            StoreType::Service,
            closed_week(),
            now,
        );
        insert_store(&pool, &master).await;
        insert_store(&pool, &clone).await;
        insert_store(&pool, &stranger_master).await;

        let repo = PgStoreRepository::new(pool);
        assert_eq!(
            repo.list_masters_by_owner(owner).await.unwrap(),
            vec![master.clone()]
        );
        assert_eq!(
            repo.list_clones_by_owner(owner).await.unwrap(),
            vec![clone.clone()]
        );
        assert_eq!(
            repo.list_clones_by_master(master.id).await.unwrap(),
            vec![clone]
        );
        assert!(repo
            .list_clones_by_owner(stranger)
            .await
            .unwrap()
            .is_empty());
    }
}

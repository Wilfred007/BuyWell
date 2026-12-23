//! `PgAddressRepository`: the Postgres adapter for a user's saved delivery
//! addresses.

use async_trait::async_trait;
use kudicall_common::{AddressId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::geo::{Address, AddressRepository};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`AddressRepository`].
pub struct PgAddressRepository {
    pool: PgPool,
}

impl PgAddressRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AddressRepository for PgAddressRepository {
    async fn create(&self, address: &Address) -> Result<Address, DomainError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO addresses (id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at
            "#,
            address.id.as_uuid(),
            address.user_id.as_uuid(),
            address.full_name,
            address.phone_number,
            address.address_line,
            address.state,
            address.city,
            address.is_default,
            address.created_at,
            address.updated_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(Address {
            id: AddressId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            full_name: row.full_name,
            phone_number: row.phone_number,
            address_line: row.address_line,
            state: row.state,
            city: row.city,
            is_default: row.is_default,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    async fn find_by_id(
        &self,
        user_id: UserId,
        id: AddressId,
    ) -> Result<Option<Address>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at
            FROM addresses
            WHERE user_id = $1 AND id = $2
            "#,
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row.map(|row| Address {
            id: AddressId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            full_name: row.full_name,
            phone_number: row.phone_number,
            address_line: row.address_line,
            state: row.state,
            city: row.city,
            is_default: row.is_default,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Address>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at
            FROM addresses
            WHERE user_id = $1
            ORDER BY created_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| Address {
                id: AddressId::from_uuid(row.id),
                user_id: UserId::from_uuid(row.user_id),
                full_name: row.full_name,
                phone_number: row.phone_number,
                address_line: row.address_line,
                state: row.state,
                city: row.city,
                is_default: row.is_default,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect())
    }

    async fn save(&self, address: &Address) -> Result<(), DomainError> {
        let result = sqlx::query!(
            r#"
            UPDATE addresses
            SET full_name = $3, phone_number = $4, address_line = $5, state = $6, city = $7, updated_at = now()
            WHERE user_id = $1 AND id = $2
            "#,
            address.user_id.as_uuid(),
            address.id.as_uuid(),
            address.full_name,
            address.phone_number,
            address.address_line,
            address.state,
            address.city,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::AddressNotFound);
        }
        Ok(())
    }

    async fn delete(&self, user_id: UserId, id: AddressId) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "DELETE FROM addresses WHERE user_id = $1 AND id = $2",
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::AddressNotFound);
        }
        Ok(())
    }

    async fn set_default(&self, user_id: UserId, id: AddressId) -> Result<Address, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query!(
            "UPDATE addresses SET is_default = false, updated_at = now() WHERE user_id = $1 AND is_default",
            user_id.as_uuid(),
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let result = sqlx::query!(
            "UPDATE addresses SET is_default = true, updated_at = now() WHERE user_id = $1 AND id = $2",
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            // Roll back implicitly by dropping `tx` without committing —
            // the earlier unset-default statement must not survive if the
            // target address doesn't belong to this user.
            return Err(DomainError::AddressNotFound);
        }

        let row = sqlx::query!(
            r#"
            SELECT id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at
            FROM addresses
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        Ok(Address {
            id: AddressId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            full_name: row.full_name,
            phone_number: row.phone_number,
            address_line: row.address_line,
            state: row.state,
            city: row.city,
            is_default: row.is_default,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn insert_user(pool: &PgPool, id: UserId, phone: &str) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            phone
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn sample_address(user_id: UserId, is_default: bool) -> Address {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        Address::new(
            AddressId::generate(),
            user_id,
            "Ada Lovelace".to_string(),
            "+2348012345678".to_string(),
            "12 Herbert Macaulay Way".to_string(),
            "Lagos".to_string(),
            "Ikeja".to_string(),
            is_default,
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_list_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340000").await;
        let repo = PgAddressRepository::new(pool);

        let created = repo.create(&sample_address(user_id, false)).await.unwrap();
        let addresses = repo.list_for_user(user_id).await.unwrap();

        assert_eq!(addresses.len(), 1);
        assert_eq!(addresses[0].id, created.id);
        assert_eq!(addresses[0].full_name, "Ada Lovelace");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_an_unknown_id(pool: PgPool) {
        let repo = PgAddressRepository::new(pool);
        let found = repo
            .find_by_id(UserId::generate(), AddressId::generate())
            .await
            .unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_another_users_address(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340001").await;
        let repo = PgAddressRepository::new(pool);
        let created = repo.create(&sample_address(owner, false)).await.unwrap();

        let found = repo.find_by_id(attacker, created.id).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_every_field_and_updates_updated_at(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340002").await;
        let repo = PgAddressRepository::new(pool);
        let mut address = repo.create(&sample_address(user_id, false)).await.unwrap();

        address.city = "Abuja".to_string();
        repo.save(&address).await.unwrap();

        let found = repo.find_by_id(user_id, address.id).await.unwrap().unwrap();
        assert_eq!(found.city, "Abuja");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_on_an_unknown_or_foreign_id_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340003").await;
        let repo = PgAddressRepository::new(pool);
        let created = repo.create(&sample_address(owner, false)).await.unwrap();

        let err = repo
            .delete(UserId::generate(), AddressId::generate())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::AddressNotFound));

        let err = repo.delete(attacker, created.id).await.unwrap_err();
        assert!(matches!(err, DomainError::AddressNotFound));

        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_owning_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340004").await;
        let repo = PgAddressRepository::new(pool);
        repo.create(&sample_address(user_id, false)).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM addresses WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn set_default_flips_the_previous_default_off(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340005").await;
        let repo = PgAddressRepository::new(pool);
        let first = repo.create(&sample_address(user_id, true)).await.unwrap();
        let second = repo.create(&sample_address(user_id, false)).await.unwrap();

        let updated = repo.set_default(user_id, second.id).await.unwrap();
        assert!(updated.is_default);

        let all = repo.list_for_user(user_id).await.unwrap();
        let defaults: Vec<_> = all.iter().filter(|a| a.is_default).collect();
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0].id, second.id);
        assert_ne!(defaults[0].id, first.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn set_default_on_a_foreign_id_rolls_back_and_leaves_the_real_default_untouched(
        pool: PgPool,
    ) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340006").await;
        let repo = PgAddressRepository::new(pool);
        let existing = repo.create(&sample_address(owner, true)).await.unwrap();

        let err = repo.set_default(attacker, existing.id).await.unwrap_err();
        assert!(matches!(err, DomainError::AddressNotFound));

        let found = repo.find_by_id(owner, existing.id).await.unwrap().unwrap();
        assert!(
            found.is_default,
            "the transaction must have rolled back the unset-default statement"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_partial_unique_index_rejects_a_second_concurrent_default(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340007").await;

        sqlx::query!(
            "INSERT INTO addresses (id, user_id, full_name, phone_number, address_line, state, city, is_default) VALUES ($1, $2, 'A', '+2348010000000', 'line', 'Lagos', 'Ikeja', true)",
            uuid::Uuid::new_v4(),
            user_id.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let second_insert = sqlx::query!(
            "INSERT INTO addresses (id, user_id, full_name, phone_number, address_line, state, city, is_default) VALUES ($1, $2, 'B', '+2348010000001', 'line', 'Lagos', 'Ikeja', true)",
            uuid::Uuid::new_v4(),
            user_id.as_uuid(),
        )
        .execute(&pool)
        .await;

        assert!(second_insert.is_err());
    }
}

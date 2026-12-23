//! `PgContactDiscoveryRepository`: the Postgres adapter for phone-based
//! contact discovery. Implements both `ContactDiscoveryRepository` (the
//! contacts app layer's port) and `PhoneHashRegistrar` (identity's
//! `VerifyOtp` registers a verified phone through this same adapter) — one
//! table, one struct, two ports.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::contacts::{
    ContactDiscoveryProfile, ContactDiscoveryRepository, MatchedUser, PhoneHash, PhoneHashRegistrar,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::PhoneNumber;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ContactDiscoveryRepository`] and [`PhoneHashRegistrar`].
pub struct PgContactDiscoveryRepository {
    pool: PgPool,
}

impl PgContactDiscoveryRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ContactDiscoveryRepository for PgContactDiscoveryRepository {
    async fn find_by_user(
        &self,
        user_id: UserId,
    ) -> Result<Option<ContactDiscoveryProfile>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT user_id, phone_hash, discoverable_by_phone, contact_sync_enabled, last_synced_at
            FROM contact_discovery_profiles
            WHERE user_id = $1
            "#,
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else { return Ok(None) };
        let phone_hash = PhoneHash::parse(&row.phone_hash)
            .map_err(|_| DomainError::Storage("stored phone_hash failed to parse".to_string()))?;

        Ok(Some(ContactDiscoveryProfile {
            user_id,
            phone_hash,
            discoverable_by_phone: row.discoverable_by_phone,
            contact_sync_enabled: row.contact_sync_enabled,
            last_synced_at: row.last_synced_at,
        }))
    }

    async fn upsert_settings(&self, profile: &ContactDiscoveryProfile) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE contact_discovery_profiles
            SET discoverable_by_phone = $2, contact_sync_enabled = $3, updated_at = now()
            WHERE user_id = $1
            "#,
            profile.user_id.as_uuid(),
            profile.discoverable_by_phone,
            profile.contact_sync_enabled,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_discoverable_by_hashes(
        &self,
        hashes: &[PhoneHash],
    ) -> Result<Vec<MatchedUser>, DomainError> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let hash_strings: Vec<String> = hashes.iter().map(|h| h.as_str().to_string()).collect();
        let rows = sqlx::query!(
            r#"
            SELECT u.id, u.first_name, u.last_name, u.profile_image_id, cdp.phone_hash
            FROM contact_discovery_profiles cdp
            JOIN users u ON u.id = cdp.user_id
            WHERE cdp.phone_hash = ANY($1::text[]) AND cdp.discoverable_by_phone = true
            "#,
            &hash_strings,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let matched_hash = PhoneHash::parse(&row.phone_hash).map_err(|_| {
                    DomainError::Storage("stored phone_hash failed to parse".to_string())
                })?;
                Ok(MatchedUser {
                    user_id: UserId::from_uuid(row.id),
                    first_name: row.first_name,
                    last_name: row.last_name,
                    profile_image_id: row.profile_image_id,
                    matched_hash,
                })
            })
            .collect()
    }
}

#[async_trait]
impl PhoneHashRegistrar for PgContactDiscoveryRepository {
    async fn register(&self, user_id: UserId, phone: &PhoneNumber) -> Result<(), DomainError> {
        let hash = PhoneHash::from_phone_number(phone);
        sqlx::query!(
            r#"
            INSERT INTO contact_discovery_profiles (user_id, phone_hash)
            VALUES ($1, $2)
            ON CONFLICT (user_id) DO UPDATE SET phone_hash = EXCLUDED.phone_hash, updated_at = now()
            "#,
            user_id.as_uuid(),
            hash.as_str(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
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

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_user_returns_none_for_an_unknown_user(pool: PgPool) {
        let repo = PgContactDiscoveryRepository::new(pool);
        assert!(repo
            .find_by_user(UserId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn register_then_find_by_user_round_trips_with_defaults(pool: PgPool) {
        let id = UserId::generate();
        insert_user(&pool, id, "+2348012340000").await;
        let repo = PgContactDiscoveryRepository::new(pool);
        let phone = PhoneNumber::parse("+2348012340000").unwrap();
        repo.register(id, &phone).await.unwrap();

        let profile = repo.find_by_user(id).await.unwrap().unwrap();
        assert_eq!(profile.phone_hash, PhoneHash::from_phone_number(&phone));
        assert!(profile.discoverable_by_phone);
        assert!(!profile.contact_sync_enabled);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn registering_twice_is_idempotent(pool: PgPool) {
        let id = UserId::generate();
        insert_user(&pool, id, "+2348012340001").await;
        let repo = PgContactDiscoveryRepository::new(pool);
        let phone = PhoneNumber::parse("+2348012340001").unwrap();
        repo.register(id, &phone).await.unwrap();
        repo.register(id, &phone).await.unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM contact_discovery_profiles WHERE user_id = $1"#,
            id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_discoverable_by_hashes_excludes_non_discoverable_and_non_matching(pool: PgPool) {
        let discoverable_id = UserId::generate();
        let hidden_id = UserId::generate();
        insert_user(&pool, discoverable_id, "+2348012340002").await;
        insert_user(&pool, hidden_id, "+2348012340003").await;
        sqlx::query!(
            "UPDATE users SET profile_image_id = 'img-abc' WHERE id = $1",
            discoverable_id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let repo = PgContactDiscoveryRepository::new(pool);

        let discoverable_phone = PhoneNumber::parse("+2348012340002").unwrap();
        let hidden_phone = PhoneNumber::parse("+2348012340003").unwrap();
        repo.register(discoverable_id, &discoverable_phone)
            .await
            .unwrap();
        repo.register(hidden_id, &hidden_phone).await.unwrap();
        repo.upsert_settings(&ContactDiscoveryProfile {
            user_id: hidden_id,
            phone_hash: PhoneHash::from_phone_number(&hidden_phone),
            discoverable_by_phone: false,
            contact_sync_enabled: false,
            last_synced_at: None,
        })
        .await
        .unwrap();

        let unrelated_hash =
            PhoneHash::from_phone_number(&PhoneNumber::parse("+2348099999999").unwrap());
        let matches = repo
            .find_discoverable_by_hashes(&[
                PhoneHash::from_phone_number(&discoverable_phone),
                PhoneHash::from_phone_number(&hidden_phone),
                unrelated_hash,
            ])
            .await
            .unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].user_id, discoverable_id);
        assert_eq!(matches[0].profile_image_id.as_deref(), Some("img-abc"));
    }
}

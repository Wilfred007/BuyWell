//! PostgreSQL presence-settings adapter.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use kudicall_domain::privacy::{PresenceSettings, PresenceSettingsRepository};
use kudicall_domain::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// PostgreSQL-backed [`PresenceSettingsRepository`].
pub struct PgPresenceSettingsRepository {
    pool: PgPool,
}

impl PgPresenceSettingsRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PresenceSettingsRepository for PgPresenceSettingsRepository {
    async fn get_or_default(&self, user_id: UserId) -> Result<PresenceSettings, DomainError> {
        let row = sqlx::query_scalar!(
            "SELECT share_presence FROM user_presence_settings WHERE user_id = $1",
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(match row {
            Some(share_presence) => PresenceSettings {
                user_id,
                share_presence,
            },
            None => PresenceSettings::default_for(user_id),
        })
    }

    async fn save(
        &self,
        settings: &PresenceSettings,
        at: DateTime<Utc>,
    ) -> Result<PresenceSettings, DomainError> {
        let share_presence = sqlx::query_scalar!(
            r#"
            INSERT INTO user_presence_settings (user_id, share_presence, updated_at)
            VALUES ($1, $2, $3)
            ON CONFLICT (user_id) DO UPDATE
            SET share_presence = EXCLUDED.share_presence,
                updated_at = EXCLUDED.updated_at
            RETURNING share_presence
            "#,
            settings.user_id.as_uuid(),
            settings.share_presence,
            at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(PresenceSettings {
            user_id: settings.user_id,
            share_presence,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::privacy::fixture::user;

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp")
    }

    async fn rows(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM user_presence_settings")
            .fetch_one(pool)
            .await
            .expect("count")
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn with_no_row_the_default_is_sharing_and_reading_writes_nothing(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgPresenceSettingsRepository::new(pool.clone());

        let settings = repo.get_or_default(u).await.unwrap();

        assert!(settings.share_presence);
        assert_eq!(rows(&pool).await, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn saving_false_then_true_round_trips_in_one_row(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgPresenceSettingsRepository::new(pool.clone());

        let off = repo
            .save(
                &PresenceSettings {
                    user_id: u,
                    share_presence: false,
                },
                at(),
            )
            .await
            .unwrap();
        assert!(!off.share_presence);
        assert!(!repo.get_or_default(u).await.unwrap().share_presence);

        let on = repo
            .save(&PresenceSettings::default_for(u), at())
            .await
            .unwrap();
        assert!(on.share_presence);
        assert!(repo.get_or_default(u).await.unwrap().share_presence);
        assert_eq!(rows(&pool).await, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn one_users_setting_never_affects_another(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgPresenceSettingsRepository::new(pool.clone());

        repo.save(
            &PresenceSettings {
                user_id: a,
                share_presence: false,
            },
            at(),
        )
        .await
        .unwrap();

        assert!(repo.get_or_default(b).await.unwrap().share_presence);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_user_removes_their_setting(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgPresenceSettingsRepository::new(pool.clone());
        repo.save(
            &PresenceSettings {
                user_id: u,
                share_presence: false,
            },
            at(),
        )
        .await
        .unwrap();

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(u.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(rows(&pool).await, 0);
    }
}

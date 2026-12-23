//! `PgNotificationPreferencesRepository`: the Postgres adapter for per-user
//! notification preferences.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{NotificationPreferences, NotificationPreferencesRepository};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`NotificationPreferencesRepository`].
pub struct PgNotificationPreferencesRepository {
    pool: PgPool,
}

impl PgNotificationPreferencesRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl NotificationPreferencesRepository for PgNotificationPreferencesRepository {
    async fn get_or_default(
        &self,
        user_id: UserId,
    ) -> Result<NotificationPreferences, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT order_status_updates, promotional_offers, product_alerts,
                   post_activities, chat_messages, wallet_transactions
            FROM notification_preferences
            WHERE user_id = $1
            "#,
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(match row {
            Some(row) => NotificationPreferences {
                user_id,
                order_status_updates: row.order_status_updates,
                promotional_offers: row.promotional_offers,
                product_alerts: row.product_alerts,
                post_activities: row.post_activities,
                chat_messages: row.chat_messages,
                wallet_transactions: row.wallet_transactions,
            },
            None => NotificationPreferences::default_for(user_id),
        })
    }

    async fn update(
        &self,
        prefs: &NotificationPreferences,
    ) -> Result<NotificationPreferences, DomainError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO notification_preferences (
                user_id, order_status_updates, promotional_offers, product_alerts,
                post_activities, chat_messages, wallet_transactions
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (user_id) DO UPDATE SET
                order_status_updates = EXCLUDED.order_status_updates,
                promotional_offers = EXCLUDED.promotional_offers,
                product_alerts = EXCLUDED.product_alerts,
                post_activities = EXCLUDED.post_activities,
                chat_messages = EXCLUDED.chat_messages,
                wallet_transactions = EXCLUDED.wallet_transactions,
                updated_at = now()
            RETURNING order_status_updates, promotional_offers, product_alerts,
                      post_activities, chat_messages, wallet_transactions
            "#,
            prefs.user_id.as_uuid(),
            prefs.order_status_updates,
            prefs.promotional_offers,
            prefs.product_alerts,
            prefs.post_activities,
            prefs.chat_messages,
            prefs.wallet_transactions,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(NotificationPreferences {
            user_id: prefs.user_id,
            order_status_updates: row.order_status_updates,
            promotional_offers: row.promotional_offers,
            product_alerts: row.product_alerts,
            post_activities: row.post_activities,
            chat_messages: row.chat_messages,
            wallet_transactions: row.wallet_transactions,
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

    #[sqlx::test(migrations = "../../migrations")]
    async fn get_or_default_for_an_unseeded_user_is_all_true_and_writes_nothing(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340010").await;
        let repo = PgNotificationPreferencesRepository::new(pool);

        let prefs = repo.get_or_default(user_id).await.unwrap();
        assert!(prefs.wallet_transactions);
        assert!(prefs.chat_messages);

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM notification_preferences WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_then_get_or_default_round_trips_a_partial_change(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340011").await;
        let repo = PgNotificationPreferencesRepository::new(pool);

        let mut prefs = NotificationPreferences::default_for(user_id);
        prefs.wallet_transactions = false;
        repo.update(&prefs).await.unwrap();

        let fetched = repo.get_or_default(user_id).await.unwrap();
        assert!(!fetched.wallet_transactions);
        assert!(fetched.chat_messages);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_second_update_does_not_clobber_unrelated_columns(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340012").await;
        let repo = PgNotificationPreferencesRepository::new(pool);

        let mut first = NotificationPreferences::default_for(user_id);
        first.wallet_transactions = false;
        repo.update(&first).await.unwrap();

        let mut second = repo.get_or_default(user_id).await.unwrap();
        second.chat_messages = false;
        repo.update(&second).await.unwrap();

        let fetched = repo.get_or_default(user_id).await.unwrap();
        assert!(!fetched.wallet_transactions);
        assert!(!fetched.chat_messages);
        assert!(fetched.order_status_updates);
    }
}

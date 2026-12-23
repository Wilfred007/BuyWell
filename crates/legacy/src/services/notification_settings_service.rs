use crate::errors::AppError;
use crate::models::store::notification_settings::{
    UpdateNotificationSettingsRequest, UserNotificationSettings,
};
use sqlx::{PgPool, Row};
use std::sync::Arc;
use uuid::Uuid;

pub struct NotificationSettingsService {
    db: Arc<PgPool>,
}

impl NotificationSettingsService {
    pub fn new(db: Arc<PgPool>) -> Self {
        Self { db }
    }

    /// Get notification settings for a user. Creates default settings if none exist.
    pub async fn get_settings(&self, user_id: Uuid) -> Result<UserNotificationSettings, AppError> {
        let settings = sqlx::query(
            r#"
            SELECT 
                user_id, order_status_updates, promotional_offers, product_alerts, 
                post_activities, chat_messages, wallet_transactions, created_at, updated_at
            FROM user_notification_settings
            WHERE user_id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&*self.db)
        .await?;

        match settings {
            Some(row) => Ok(UserNotificationSettings {
                user_id: row.get("user_id"),
                order_status_updates: row.get("order_status_updates"),
                promotional_offers: row.get("promotional_offers"),
                product_alerts: row.get("product_alerts"),
                post_activities: row.get("post_activities"),
                chat_messages: row.get("chat_messages"),
                wallet_transactions: row.get("wallet_transactions"),
                created_at: row.get("created_at"),
                updated_at: row.get("updated_at"),
            }),
            None => {
                let row = sqlx::query(
                    r#"
                    INSERT INTO user_notification_settings (user_id)
                    VALUES ($1)
                    RETURNING user_id, order_status_updates, promotional_offers, product_alerts, 
                              post_activities, chat_messages, wallet_transactions, created_at, updated_at
                    "#
                )
                .bind(user_id)
                .fetch_one(&*self.db)
                .await?;

                Ok(UserNotificationSettings {
                    user_id: row.get("user_id"),
                    order_status_updates: row.get("order_status_updates"),
                    promotional_offers: row.get("promotional_offers"),
                    product_alerts: row.get("product_alerts"),
                    post_activities: row.get("post_activities"),
                    chat_messages: row.get("chat_messages"),
                    wallet_transactions: row.get("wallet_transactions"),
                    created_at: row.get("created_at"),
                    updated_at: row.get("updated_at"),
                })
            }
        }
    }

    /// Update notification settings for a user
    pub async fn update_settings(
        &self,
        user_id: Uuid,
        req: UpdateNotificationSettingsRequest,
    ) -> Result<UserNotificationSettings, AppError> {
        let row = sqlx::query(
            r#"
            INSERT INTO user_notification_settings (
                user_id, order_status_updates, promotional_offers, product_alerts, 
                post_activities, chat_messages, wallet_transactions
            )
            VALUES ($1, COALESCE($2, TRUE), COALESCE($3, TRUE), COALESCE($4, TRUE), 
                    COALESCE($5, TRUE), COALESCE($6, TRUE), COALESCE($7, TRUE))
            ON CONFLICT (user_id) DO UPDATE SET
                order_status_updates = COALESCE($2, user_notification_settings.order_status_updates),
                promotional_offers = COALESCE($3, user_notification_settings.promotional_offers),
                product_alerts = COALESCE($4, user_notification_settings.product_alerts),
                post_activities = COALESCE($5, user_notification_settings.post_activities),
                chat_messages = COALESCE($6, user_notification_settings.chat_messages),
                wallet_transactions = COALESCE($7, user_notification_settings.wallet_transactions),
                updated_at = NOW()
            RETURNING user_id, order_status_updates, promotional_offers, product_alerts, 
                      post_activities, chat_messages, wallet_transactions, created_at, updated_at
            "#
        )
        .bind(user_id)
        .bind(req.order_status_updates)
        .bind(req.promotional_offers)
        .bind(req.product_alerts)
        .bind(req.post_activities)
        .bind(req.chat_messages)
        .bind(req.wallet_transactions)
        .fetch_one(&*self.db)
        .await?;

        Ok(UserNotificationSettings {
            user_id: row.get("user_id"),
            order_status_updates: row.get("order_status_updates"),
            promotional_offers: row.get("promotional_offers"),
            product_alerts: row.get("product_alerts"),
            post_activities: row.get("post_activities"),
            chat_messages: row.get("chat_messages"),
            wallet_transactions: row.get("wallet_transactions"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        })
    }

    /// Check if a specific notification type is enabled for a user
    pub async fn is_enabled(&self, user_id: Uuid, column_name: &str) -> bool {
        let query = format!(
            "SELECT {} FROM user_notification_settings WHERE user_id = $1",
            column_name
        );

        let result = sqlx::query(&query)
            .bind(user_id)
            .fetch_optional(&*self.db)
            .await;

        match result {
            Ok(Some(row)) => row.get::<bool, _>(0),
            _ => true,
        }
    }
}

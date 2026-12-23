use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct UserNotificationSettings {
    pub user_id: Uuid,
    pub order_status_updates: bool,
    pub promotional_offers: bool,
    pub product_alerts: bool,
    pub post_activities: bool,
    pub chat_messages: bool,
    pub wallet_transactions: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct UpdateNotificationSettingsRequest {
    pub order_status_updates: Option<bool>,
    pub promotional_offers: Option<bool>,
    pub product_alerts: Option<bool>,
    pub post_activities: Option<bool>,
    pub chat_messages: Option<bool>,
    pub wallet_transactions: Option<bool>,
}

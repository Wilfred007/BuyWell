use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "varchar")]
pub enum NotificationType {
    #[sqlx(rename = "TEAM_INVITE")]
    TeamInvite,
    #[sqlx(rename = "ROLE_CHANGE")]
    RoleChange,
    #[sqlx(rename = "PERMISSION_CHANGE")]
    PermissionChange,
    #[sqlx(rename = "STORE_CLONED")]
    StoreCloned,
    #[sqlx(rename = "MEMBER_REMOVED")]
    MemberRemoved,
    #[sqlx(rename = "STORE_UPDATE")]
    StoreUpdate,
    #[sqlx(rename = "SYSTEM_ALERT")]
    SystemAlert,
    #[sqlx(rename = "WALLET_DEPOSIT")]
    WalletDeposit,
    #[sqlx(rename = "WALLET_WITHDRAWAL")]
    WalletWithdrawal,
    #[sqlx(rename = "WALLET_TRANSFER_SENT")]
    WalletTransferSent,
    #[sqlx(rename = "WALLET_TRANSFER_RECEIVED")]
    WalletTransferReceived,
    #[sqlx(rename = "WALLET_LOW_BALANCE")]
    WalletLowBalance,
    #[sqlx(rename = "CHAT_MESSAGE")]
    ChatMessage,
    #[sqlx(rename = "INCOMING_CALL")]
    IncomingCall,
    #[sqlx(rename = "PRODUCT_LIKE")]
    ProductLike,
    #[sqlx(rename = "PRODUCT_UPDATE")]
    ProductUpdate,
}

impl NotificationType {
    pub fn as_str(&self) -> &str {
        match self {
            NotificationType::TeamInvite => "TEAM_INVITE",
            NotificationType::RoleChange => "ROLE_CHANGE",
            NotificationType::PermissionChange => "PERMISSION_CHANGE",
            NotificationType::StoreCloned => "STORE_CLONED",
            NotificationType::MemberRemoved => "MEMBER_REMOVED",
            NotificationType::StoreUpdate => "STORE_UPDATE",
            NotificationType::SystemAlert => "SYSTEM_ALERT",
            NotificationType::WalletDeposit => "WALLET_DEPOSIT",
            NotificationType::WalletWithdrawal => "WALLET_WITHDRAWAL",
            NotificationType::WalletTransferSent => "WALLET_TRANSFER_SENT",
            NotificationType::WalletTransferReceived => "WALLET_TRANSFER_RECEIVED",
            NotificationType::WalletLowBalance => "WALLET_LOW_BALANCE",
            NotificationType::ChatMessage => "CHAT_MESSAGE",
            NotificationType::IncomingCall => "INCOMING_CALL",
            NotificationType::ProductLike => "PRODUCT_LIKE",
            NotificationType::ProductUpdate => "PRODUCT_UPDATE",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Notification {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Option<Uuid>,
    pub notification_type: NotificationType,
    pub title: String,
    pub message: String,
    pub metadata: Option<JsonValue>,
    pub is_read: bool,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct NotificationCreateRequest {
    pub user_id: Uuid,
    pub store_id: Option<Uuid>,
    pub notification_type: String,
    #[validate(length(min = 1, max = 255, message = "Title is required"))]
    pub title: String,
    #[validate(length(min = 1, max = 1000, message = "Message is required"))]
    pub message: String,
    pub metadata: Option<JsonValue>,
}

#[derive(Debug, Deserialize)]
pub struct NotificationQuery {
    pub user_id: Option<Uuid>,
    pub store_id: Option<Uuid>,
    pub notification_type: Option<String>,
    pub is_read: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NotificationDto {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Option<Uuid>,
    pub store_name: Option<String>,
    pub notification_type: String,
    pub title: String,
    pub message: String,
    pub metadata: Option<JsonValue>,
    pub is_read: bool,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NotificationListResponse {
    pub notifications: Vec<NotificationDto>,
    pub total_count: i64,
    pub unread_count: i64,
}

#[derive(Debug, Deserialize)]
pub struct MarkAsReadRequest {
    pub notification_ids: Vec<Uuid>,
}

// src/models/wallet.rs
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, Clone, FromRow)]
pub struct Wallet {
    pub id: Uuid,
    pub user_id: Uuid,
    pub account_number: String,
    pub bank_name: String,
    pub account_name: String,
    pub balance: f64,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub bank_code: Option<String>,
    pub account_reference: Option<String>,
    pub id_type: Option<String>,
    pub id_number: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct NewWallet {
    pub user_id: Uuid,
    pub id_type: String,   // "BVN" or "NIN"
    pub id_number: String, // The actual BVN or NIN number
}

#[derive(Debug, Serialize, Deserialize, Clone, FromRow)]
pub struct UserSavedCard {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub authorization_code: String,
    pub signature: String,
    pub authorization_json: serde_json::Value,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone, FromRow)]
pub struct UserSavedBankAccount {
    pub id: Uuid,
    pub user_id: Uuid,
    pub bank_name: String,
    pub bank_code: String,
    pub account_number: String,
    pub account_name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone, sqlx::FromRow)]
pub struct PaymentRequest {
    pub id: uuid::Uuid,
    pub seller_id: uuid::Uuid,
    pub buyer_id: uuid::Uuid,
    pub amount: f64,
    pub status: String, // pending, approved, rejected
    pub metadata: Option<serde_json::Value>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// Set when payment request was created from chat
    pub conversation_id: Option<uuid::Uuid>,
    /// The chat message that represents this request/sent in the thread
    pub message_id: Option<uuid::Uuid>,
}

#[derive(Debug, Serialize, Deserialize, Clone, sqlx::FromRow)]
pub struct WalletTransaction {
    pub id: uuid::Uuid,
    pub user_id: uuid::Uuid,
    pub r#type: String, // credit, debit, withdrawal, deposit, transfer_in, transfer_out
    pub amount: f64,
    pub status: String,
    pub reference: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TransactionParty {
    pub id: uuid::Uuid,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub profile_image_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TransactionHistoryItem {
    pub id: uuid::Uuid,
    pub transaction_type: String, // wallet_funding, wallet_withdrawal, transfer_out, transfer_in, sale, purchase
    pub amount: f64,
    pub status: String,
    pub description: String,
    pub reference: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    // Additional fields for specific transaction types
    pub recipient_account_number: Option<String>,
    pub recipient_name: Option<String>,
    pub sender_account_number: Option<String>,
    pub sender_name: Option<String>,
    pub payment_request_id: Option<uuid::Uuid>,
    pub counterpart_user_id: Option<uuid::Uuid>,
    pub counterpart_name: Option<String>,
    // Nested objects as requested
    pub sender: Option<TransactionParty>,
    pub recipient: Option<TransactionParty>,
    pub sender_id: Option<uuid::Uuid>,
    pub recipient_id: Option<uuid::Uuid>,
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Status of an order edit proposal
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Approved,
    Rejected,
    Expired,
}

impl ProposalStatus {
    pub fn as_str(&self) -> &str {
        match self {
            ProposalStatus::Pending => "pending",
            ProposalStatus::Approved => "approved",
            ProposalStatus::Rejected => "rejected",
            ProposalStatus::Expired => "expired",
        }
    }
}

/// Main order edit proposal entity
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct OrderEditProposal {
    pub id: Uuid,
    pub order_id: Uuid,
    pub store_id: Uuid,
    pub proposed_by_user_id: Uuid,
    pub status: String,
    pub proposed_changes: serde_json::Value,
    pub reason: Option<String>,
    pub rejection_reason: Option<String>,
    pub old_total_amount: f64,
    pub new_total_amount: f64,
    pub amount_difference: f64,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub responded_at: Option<DateTime<Utc>>,
}

/// Type of change for an order item
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeType {
    Added,
    Removed,
    Modified,
}

impl ChangeType {
    pub fn as_str(&self) -> &str {
        match self {
            ChangeType::Added => "added",
            ChangeType::Removed => "removed",
            ChangeType::Modified => "modified",
        }
    }
}

/// Individual item change in a proposal
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct OrderEditProposalItem {
    pub id: Uuid,
    pub proposal_id: Uuid,
    pub change_type: String,
    pub product_id: i32,
    pub product_name: String,
    pub old_quantity: Option<i32>,
    pub new_quantity: Option<i32>,
    pub old_price: Option<f64>,
    pub new_price: Option<f64>,
    pub old_line_total: Option<f64>,
    pub new_line_total: Option<f64>,
    pub created_at: DateTime<Utc>,
}

/// Request to create an order edit proposal
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CreateProposalRequest {
    pub reason: Option<String>,
    pub changes: ProposalChanges,
}

/// Structure of proposed changes
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalChanges {
    #[serde(default)]
    pub items_to_add: Vec<ProposalItemChange>,
    #[serde(default)]
    pub items_to_remove: Vec<ProposalItemChange>,
    #[serde(default)]
    pub items_to_modify: Vec<ProposalItemChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_address_change: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_notes_change: Option<String>,
}

/// Individual item change in a proposal request
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalItemChange {
    pub product_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>, // For added items
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i32>, // For added items
}

/// Response for a single proposal item change
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalItemResponse {
    pub change_type: String,
    pub product_id: i32,
    pub product_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_line_total: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_line_total: Option<f64>,
}

/// Full proposal response with details
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalResponse {
    pub id: Uuid,
    pub order_id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub status: String,
    pub reason: Option<String>,
    pub rejection_reason: Option<String>,
    pub old_total_amount: f64,
    pub new_total_amount: f64,
    pub amount_difference: f64,
    pub item_changes: Vec<ProposalItemResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_address_change: Option<DeliveryAddressChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_notes_change: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responded_at: Option<DateTime<Utc>>,
}

/// Delivery address change details
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeliveryAddressChange {
    pub old_address: String,
    pub new_address: String,
}

/// Request to approve a proposal
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApproveProposalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_reference: Option<String>, // If additional payment was made
}

/// Request to reject a proposal
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RejectProposalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Summary response for listing proposals
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalSummaryResponse {
    pub id: Uuid,
    pub order_id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    pub status: String,
    pub amount_difference: f64,
    pub items_count_change: i32, // Positive = items added, negative = items removed
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// List of proposals response
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProposalListResponse {
    pub proposals: Vec<ProposalSummaryResponse>,
    pub total_count: i64,
}

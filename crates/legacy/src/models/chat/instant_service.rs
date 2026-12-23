use serde::{Deserialize, Serialize};
use uuid::Uuid;
use chrono::{DateTime, Utc};
use bigdecimal::BigDecimal;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceMessageDto {
    pub id: Uuid,
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub store_id: Uuid,

    pub service_name: String,
    pub description: Option<String>,
    pub pricing_type: String,
    pub base_price: BigDecimal,
    pub min_price: BigDecimal,
    pub max_price: Option<BigDecimal>,
    pub service_image_id: Option<String>,
    pub image_url: Option<String>,
    pub category_name: String,

    pub source_context: String,
    pub call_id: Option<Uuid>,
    pub created_by_user_id: Uuid,
    pub handled_by_team_member_id: Option<Uuid>,

    pub complimentary_groups: Vec<InstantServiceComplimentaryGroupDto>,
    pub extras_groups: Vec<InstantServiceExtrasGroupDto>,

    pub status: String,
    pub responded_at: Option<DateTime<Utc>>,
    pub response_note: Option<String>,
    pub expires_at: DateTime<Utc>,

    pub order_id: Option<Uuid>,
    pub conversion_value: Option<f64>,
    pub converted_at: Option<DateTime<Utc>>,

    pub saved_service_id: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceComplimentaryGroupDto {
    pub group_id: i32,
    pub group_name: String,
    pub min_selections: i32,
    pub max_selections: i32,
    pub items: Vec<InstantServiceItemDto>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceExtrasGroupDto {
    pub group_id: i32,
    pub group_name: String,
    pub items: Vec<InstantServiceItemDto>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceItemDto {
    pub id: i32,
    pub name: String,
    pub price: f64,
    pub image_url: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SendInstantServiceRequest {
    pub conversation_id: Option<Uuid>,
    pub recipient_id: Option<Uuid>,
    pub store_id: Option<Uuid>,
    
    // Core service info
    pub service_name: String,
    pub service_description: Option<String>,
    pub pricing_type: String,
    pub base_price: Option<BigDecimal>,
    pub min_price: Option<BigDecimal>,
    pub max_price: Option<BigDecimal>,
    pub service_image_id: Option<String>,
    pub category_name: Option<String>,

    pub existing_service_id: Option<i32>,
    pub call_id: Option<Uuid>,

    // Add-ons
    pub complimentary: Option<Vec<InstantServiceGroupRequest>>,
    pub extras: Option<Vec<InstantServiceGroupRequest>>,
    pub complimentary_group_ids: Option<Vec<InstantServiceGroupRef>>,
    pub extras_group_ids: Option<Vec<i32>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceGroupRequest {
    pub group_name: String,
    pub min_selections: i32,
    pub max_selections: i32,
    pub items: Vec<InstantServiceItemRequest>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceItemRequest {
    pub name: String,
    pub price: BigDecimal,
    pub image_id: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantServiceGroupRef {
    pub group_id: i32,
    pub min_selections: i32,
    pub max_selections: i32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RespondToInstantServiceRequest {
    pub action: String, // "accept", "reject"
    pub note: Option<String>,
    pub selected_items: Option<Vec<i32>>, // Selected item IDs from the groups
}

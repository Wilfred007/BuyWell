use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

/// Database model for instant product messages
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct InstantProductMessage {
    pub id: Uuid,
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub store_id: Uuid,

    // Product details
    pub product_name: String,
    pub price: BigDecimal,
    pub product_image_id: Option<String>,
    pub product_description: Option<String>,
    pub category_name: String,

    // Tracking tags (for analytics)
    pub source_context: String, // 'call' or 'chat'
    pub call_id: Option<Uuid>,
    pub created_by_user_id: Uuid,
    pub handled_by_team_member_id: Option<Uuid>,

    // Persistence
    pub save_to_db: Option<bool>,
    pub saved_product_id: Option<i32>,

    // Response tracking
    pub status: Option<String>, // 'pending', 'accepted', 'rejected', 'expired'
    pub responded_at: Option<DateTime<Utc>>,
    pub response_note: Option<String>,

    // Conversion tracking
    pub order_id: Option<Uuid>,
    pub conversion_value: Option<BigDecimal>,
    pub converted_at: Option<DateTime<Utc>>,

    // Expiration
    pub expires_at: DateTime<Utc>,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Item details for creating groups
#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct InstantProductItemRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Item name is required and cannot exceed 255 characters"
    ))]
    pub name: String,

    pub price: BigDecimal,
}

/// Complimentary group with items
#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct InstantProductComplimentaryGroupRequest {
    #[validate(length(min = 1, max = 255, message = "Group name is required"))]
    pub group_name: String,

    #[validate(range(min = 0, message = "Minimum selections must be 0 or greater"))]
    pub min_selections: i32,

    #[validate(range(min = 0, message = "Maximum selections must be 0 or greater"))]
    pub max_selections: i32,

    #[validate]
    pub items: Vec<InstantProductItemRequest>,
}

/// Extras group with items
#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct InstantProductExtrasGroupRequest {
    #[validate(length(min = 1, max = 255, message = "Group name is required"))]
    pub group_name: String,

    #[validate]
    pub items: Vec<InstantProductItemRequest>,
}

/// Reference to existing complimentary group
#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct InstantProductComplimentaryGroupReference {
    pub group_id: i32,

    #[validate(range(min = 0, message = "Minimum selections must be 0 or greater"))]
    pub min_selections: i32,

    #[validate(range(min = 0, message = "Maximum selections must be 0 or greater"))]
    pub max_selections: i32,
}

/// Request to send instant product message
#[derive(Debug, Deserialize, Validate)]
pub struct SendInstantProductRequest {
    pub conversation_id: Option<Uuid>,
    #[serde(default)]
    pub recipient_id: Option<Uuid>,
    #[serde(default)]
    pub store_id: Option<Uuid>,
    #[serde(default)]
    pub call_id: Option<Uuid>,
    /// Alternative to call_id: channel_id (resolved server-side to call_id)
    #[serde(default)]
    pub channel_id: Option<String>,

    /// When set, this references an existing catalog product (products.id)
    /// The instant product will mirror its details and link back via saved_product_id.
    #[serde(default)]
    pub existing_product_id: Option<i32>,

    // Product details
    #[validate(length(
        min = 1,
        max = 255,
        message = "Product name is required and cannot exceed 255 characters"
    ))]
    pub product_name: String,

    pub price: BigDecimal,

    pub product_image_id: Option<String>, // Cloudflare image ID from upload
    pub product_description: Option<String>,
    pub category_name: Option<String>,

    // Option 1: Create new groups/items
    #[serde(default)]
    #[validate]
    pub complimentary: Option<Vec<InstantProductComplimentaryGroupRequest>>,

    #[serde(default)]
    #[validate]
    pub extras: Option<Vec<InstantProductExtrasGroupRequest>>,

    // Option 2: Reference existing groups
    #[serde(default)]
    #[validate]
    pub complimentary_group_ids: Option<Vec<InstantProductComplimentaryGroupReference>>,

    #[serde(default)]
    pub extras_group_ids: Option<Vec<i32>>,

    // Persistence flag
    pub save_to_db: Option<bool>,
}

/// Request to respond to instant product
#[derive(Debug, Deserialize, Validate)]
pub struct RespondToInstantProductRequest {
    #[validate(length(min = 1, message = "Action is required"))]
    #[validate(custom = "validate_action")]
    pub action: String, // 'accept' or 'reject'

    pub note: Option<String>,
}

fn validate_action(action: &str) -> Result<(), validator::ValidationError> {
    if action != "accept" && action != "reject" {
        return Err(validator::ValidationError::new("invalid_action"));
    }
    Ok(())
}

/// Item in a group (for response)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantProductItemDto {
    pub id: i32,
    pub name: String,
    pub price: BigDecimal,
    pub image_url: Option<String>,
}

/// Complimentary group with items (for response)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantProductComplimentaryGroupDto {
    pub group_id: i32,
    pub group_name: String,
    pub min_selections: i32,
    pub max_selections: i32,
    pub items: Vec<InstantProductItemDto>,
}

/// Extras group with items (for response)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InstantProductExtrasGroupDto {
    pub group_id: i32,
    pub group_name: String,
    pub items: Vec<InstantProductItemDto>,
}

/// Full instant product details (for response)
#[derive(Debug, Serialize, Deserialize)]
pub struct InstantProductMessageDto {
    pub id: Uuid,
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub store_id: Uuid,

    // Product details
    pub product_name: String,
    pub price: BigDecimal,
    /// Raw Cloudflare image ID (if stored)
    pub product_image_id: Option<String>,
    pub image_url: Option<String>,
    pub product_description: Option<String>,
    pub category_name: String,

    // Tracking info
    pub source_context: String,
    pub call_id: Option<Uuid>,
    pub created_by_user_id: Uuid,
    pub handled_by_team_member_id: Option<Uuid>,

    // Groups/Items
    pub complimentary_groups: Vec<InstantProductComplimentaryGroupDto>,
    pub extras_groups: Vec<InstantProductExtrasGroupDto>,

    // Status
    pub status: Option<String>,
    pub responded_at: Option<DateTime<Utc>>,
    pub response_note: Option<String>,
    pub expires_at: DateTime<Utc>,

    // Conversion
    pub order_id: Option<Uuid>,
    pub conversion_value: Option<f64>,
    pub converted_at: Option<DateTime<Utc>>,

    // Metadata
    pub save_to_db: Option<bool>,
    pub saved_product_id: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Request to mark instant product as converted
#[derive(Debug, Deserialize)]
pub struct MarkInstantProductConvertedRequest {
    pub order_id: Uuid,
    pub transaction_id: Option<Uuid>,
    pub conversion_value: BigDecimal,
}

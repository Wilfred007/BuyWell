use super::ProductBrief;
use crate::models::item::GroupBrief;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct ProductComplimentaryGroup {
    pub group_id: i32,
    #[validate(range(min = 0, message = "Minimum selections must be 0 or greater"))]
    pub min_selections: i32,
    #[validate(range(min = 0, message = "Maximum selections must be 0 or greater"))]
    pub max_selections: i32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductExtrasGroup {
    pub group_id: i32,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct Product {
    pub id: i32,
    pub store_id: Uuid,
    pub product_name: String,
    pub price: f64,
    pub category_id: i32,
    pub status: String,
    pub quantity: Option<i32>, // Product quantity
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub needs_typesense_sync: bool,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub approval_status: String,
    pub approval_reason: Option<String>,
    pub approved_by: Option<Uuid>,
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct CreateProductRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Product name is required and cannot exceed 255 characters"
    ))]
    pub product_name: String,

    #[validate(range(min = 0.0, message = "Price must be greater than or equal to 0"))]
    pub price: f64,

    #[validate(range(min = 1, message = "Category ID is required"))]
    pub category_id: i32,

    #[validate(length(min = 1, message = "Status is required"))]
    pub status: String,

    pub description: Option<String>,

    #[validate]
    pub complimentary_groups: Option<Vec<ProductComplimentaryGroup>>,

    pub extras_groups: Option<Vec<ProductExtrasGroup>>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct UpdateProductRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Product name cannot exceed 255 characters"
    ))]
    pub product_name: Option<String>,

    #[validate(range(min = 0.0, message = "Price must be greater than or equal to 0"))]
    pub price: Option<f64>,

    pub category_id: Option<i32>,

    pub status: Option<String>,

    #[validate(range(min = 0, message = "Quantity must be greater than or equal to 0"))]
    pub quantity: Option<i32>,

    pub description: Option<String>,

    #[validate]
    pub complimentary_groups: Option<Vec<ProductComplimentaryGroup>>,

    pub extras_groups: Option<Vec<ProductExtrasGroup>>,

    pub remove_images: Option<Vec<String>>,
    pub add_images: Option<Vec<String>>,
}

// ProductBrief variant for groups (images without id)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductBriefInGroup {
    pub id: i32,
    pub product_name: String,
    pub images: Vec<ProductImageBrief>,
    pub price: f64,
    pub category_name: String,
    pub status: String,
    pub description: Option<String>,
}

impl From<ProductBrief> for ProductBriefInGroup {
    fn from(brief: ProductBrief) -> Self {
        ProductBriefInGroup {
            id: brief.id,
            product_name: brief.product_name,
            images: brief
                .images
                .into_iter()
                .map(ProductImageBrief::from)
                .collect(),
            price: brief.price,
            category_name: brief.category_name,
            status: brief.status,
            description: brief.description,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductGroupInfo {
    pub group: GroupBrief,
    pub min_selections: i32,
    pub max_selections: i32,
    pub products: Vec<ProductBriefInGroup>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductResponse {
    pub id: i32,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_logo_url: Option<String>,
    pub product_name: String,
    pub price: f64,
    pub category_id: i32,
    pub category_name: String,
    pub status: String,
    pub quantity: Option<i32>,
    pub description: Option<String>,
    pub complimentary_groups: Vec<ProductGroupInfo>,
    pub extras_groups: Vec<GroupBriefWithProducts>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProductsListResponse {
    pub products: Vec<ProductResponse>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductImageDetails {
    pub id: String,
    pub url: String,
    pub filename: String,
}

// Image type without id for use in groups (complimentary_groups and extras_groups)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductImageBrief {
    pub url: String,
    pub filename: String,
}

impl From<ProductImageDetails> for ProductImageBrief {
    fn from(details: ProductImageDetails) -> Self {
        ProductImageBrief {
            url: details.url,
            filename: details.filename,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ProductWithImageResponse {
    pub product: ProductResponse,
    pub image: Option<ProductImageDetails>,
}

// Product with mutiple images
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductWithImagesResponse {
    pub product: ProductResponse,
    pub images: Vec<ProductImageDetails>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GroupBriefWithProducts {
    pub id: i32,
    pub name: String,
    pub products: Vec<ProductBriefInGroup>,
}

#[derive(Debug, Serialize, Clone)]
pub struct ProductsWithImagesListResponse {
    pub products: Vec<ProductWithImagesResponse>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct RemoveProductImagesRequest {
    #[validate(length(min = 1, message = "At least one image ID is required"))]
    pub image_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RemoveProductImagesResponse {
    pub message: String,
    pub removed_images: Vec<String>,
    pub remaining_images: Vec<ProductImageDetails>,
}

// Approval request and response models
#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct ApproveProductRequest {
    #[validate(length(min = 1, message = "Approval reason is required"))]
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct DeclineProductRequest {
    #[validate(length(min = 1, message = "Decline reason is required"))]
    pub reason: String,
}

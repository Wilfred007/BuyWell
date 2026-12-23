use crate::models::item::GroupBrief;
use crate::models::product::{GroupBriefWithProducts, ProductBriefInGroup};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct Service {
    pub id: i32,
    pub store_id: Uuid,
    pub service_name: String,
    pub category_id: i32,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub base_price: Option<bigdecimal::BigDecimal>,
    pub min_price: Option<bigdecimal::BigDecimal>,
    pub max_price: Option<bigdecimal::BigDecimal>,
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
pub struct ServiceComplimentaryGroup {
    pub group_id: i32,
    #[validate(range(min = 0, message = "Minimum selections must be 0 or greater"))]
    pub min_selections: i32,
    #[validate(range(min = 0, message = "Maximum selections must be 0 or greater"))]
    pub max_selections: i32,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct ServiceExtrasGroup {
    pub group_id: i32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceGroupInfo {
    pub group: GroupBrief,
    pub min_selections: i32,
    pub max_selections: i32,
    pub products: Vec<ProductBriefInGroup>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct CreateServiceRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Service name is required and cannot exceed 255 characters"
    ))]
    pub service_name: String,

    #[validate(range(min = 1, message = "Category ID is required"))]
    pub category_id: i32,

    pub description: Option<String>,

    #[validate(length(min = 1, message = "Pricing type is required"))]
    pub pricing_type: String,

    #[validate(length(min = 1, message = "Status is required"))]
    pub status: String,

    // New pricing fields
    pub base_price: Option<f64>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,

    #[serde(default)]
    #[validate]
    pub packages: Option<Vec<CreatePackageRequest>>,

    #[validate]
    pub complimentary_groups: Option<Vec<ServiceComplimentaryGroup>>,

    pub extras_groups: Option<Vec<ServiceExtrasGroup>>,

    // Optional image URL for service
    pub item_image_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct UpdateServiceRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Service name cannot exceed 255 characters"
    ))]
    pub service_name: Option<String>,

    pub category_id: Option<i32>,

    pub description: Option<String>,

    #[validate(length(min = 1, message = "Pricing type must be 'hourly', 'fixed_price', or 'range'"))]
    pub pricing_type: Option<String>,

    pub status: Option<String>,

    // New pricing fields
    pub base_price: Option<f64>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,

    pub remove_images: Option<Vec<String>>,
    pub add_images: Option<Vec<String>>,

    #[validate]
    pub packages: Option<Vec<PackageUpdate>>,

    #[validate]
    pub complimentary_groups: Option<Vec<ServiceComplimentaryGroup>>,

    #[validate]
    pub extras_groups: Option<Vec<ServiceExtrasGroup>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceResponse {
    pub id: i32,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_logo_url: Option<String>,
    pub service_name: String,
    pub category_id: i32,
    pub category_name: String,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub base_price: f64,
    pub min_price: f64,
    pub max_price: Option<f64>,
    pub packages: Vec<ServicePackageResponse>,
    pub complimentary_groups: Vec<ServiceGroupInfo>,
    pub extras_groups: Vec<GroupBriefWithProducts>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ServicesListResponse {
    pub services: Vec<ServiceResponse>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceImageDetails {
    pub id: String,
    pub url: String,
    pub filename: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceImageBrief {
    pub url: String,
    pub filename: String,
}

impl From<ServiceImageDetails> for ServiceImageBrief {
    fn from(details: ServiceImageDetails) -> Self {
        ServiceImageBrief {
            url: details.url,
            filename: details.filename,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ServiceWithImageResponse {
    pub service: ServiceResponse,
    pub image: Option<ServiceImageDetails>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceWithImagesResponse {
    pub service: ServiceResponse,
    pub images: Vec<ServiceImageDetails>,
}

#[derive(Debug, Serialize, Clone)]
pub struct ServicesWithImagesListResponse {
    pub services: Vec<ServiceWithImagesResponse>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct RemoveServiceImagesRequest {
    #[validate(length(min = 1, message = "At least one image ID is required"))]
    pub image_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RemoveServiceImagesResponse {
    pub message: String,
    pub removed_images: Vec<String>,
    pub remaining_images: Vec<ServiceImageDetails>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ServiceImage {
    pub id: i32,
    pub service_id: i32,
    pub image_id: String,
    pub image_order: i32,
    pub created_at: DateTime<Utc>,
}

// Approval request models
#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct ApproveServiceRequest {
    #[validate(length(min = 1, message = "Approval reason is required"))]
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct DeclineServiceRequest {
    #[validate(length(min = 1, message = "Decline reason is required"))]
    pub reason: String,
}

// Service Package Models
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ServicePackage {
    pub id: i32,
    pub service_id: i32,
    pub package_name: String,
    pub package_description: Option<String>,
    pub package_price: f64,
    pub package_status: String,
    pub image_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServicePackageResponse {
    pub id: i32,
    pub service_id: i32,
    pub package_name: String,
    pub package_description: Option<String>,
    pub package_price: f64,
    pub package_status: String,
    pub image: Option<ServiceImageDetails>,
    pub image_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct CreatePackageRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Package name is required and cannot exceed 255 characters"
    ))]
    pub package_name: String,

    pub package_description: Option<String>,

    #[validate(range(
        min = 0.0,
        message = "Package price must be greater than or equal to 0"
    ))]
    pub package_price: f64,

    #[validate(length(min = 1, message = "Package status is required"))]
    pub package_status: String,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct UpdatePackageRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Package name cannot exceed 255 characters"
    ))]
    pub package_name: Option<String>,

    pub package_description: Option<String>,

    #[validate(range(
        min = 0.0,
        message = "Package price must be greater than or equal to 0"
    ))]
    pub package_price: Option<f64>,

    pub package_status: Option<String>,
}

// Package update structure for service updates
// If id is None, it's a new package to create
// If id is Some, it's an existing package to update
#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct PackageUpdate {
    pub id: Option<i32>, // None for new packages, Some(id) for updates

    #[validate(length(
        min = 1,
        max = 255,
        message = "Package name is required and cannot exceed 255 characters"
    ))]
    pub package_name: String,

    pub package_description: Option<String>,

    #[validate(range(
        min = 0.0,
        message = "Package price must be greater than or equal to 0"
    ))]
    pub package_price: f64,

    #[validate(length(min = 1, message = "Package status is required"))]
    pub package_status: String,
}

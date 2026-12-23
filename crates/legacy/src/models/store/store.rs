use crate::models::store::store_rating::RatingDistribution;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "store_type")]
pub enum StoreType {
    Product,
    Service,
}

// Add new enum for store hierarchy
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "varchar")]
pub enum StoreHierarchyType {
    #[sqlx(rename = "master")]
    Master,
    #[sqlx(rename = "clone")]
    Clone,
}

impl StoreHierarchyType {
    pub fn as_str(&self) -> &str {
        match self {
            StoreHierarchyType::Master => "master",
            StoreHierarchyType::Clone => "clone",
        }
    }
}

impl StoreType {
    /// Returns the string representation of the store type.
    pub fn as_str(&self) -> &str {
        match self {
            StoreType::Product => "Product",
            StoreType::Service => "Service",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct Store {
    pub id: Uuid,
    pub owner_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub logo_url: Option<String>,
    pub banner_url: Option<String>,
    pub contact_email: Option<String>,
    pub store_type: StoreType,
    pub settings: Option<JsonValue>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub logo_image_id: Option<String>,
    pub banner_image_id: Option<String>,
    pub location: Option<JsonValue>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub master_store_id: Option<Uuid>,
    pub store_hierarchy_type: Option<StoreHierarchyType>,
    pub cloned_profile_fields: Option<JsonValue>,
    pub suspension_reason: Option<String>,
    pub needs_typesense_sync: bool,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub is_hidden: bool,
}

#[derive(Debug, Deserialize)]
pub struct StoreCreationRequest {
    pub name: String,
    pub description: Option<String>,
    pub logo_image_id: Option<String>,
    pub banner_image_id: Option<String>,
    pub contact_email: Option<String>,
    pub store_type: String,
    pub location: Option<Vec<String>>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub category_ids: Option<Vec<i32>>, // Store category IDs
}

// Add new request for store cloning
#[derive(Debug, Deserialize, Validate)]
pub struct StoreCloneRequest {
    // #[validate(length(min = 1, max = 255, message = "Store name is required"))]
    pub name: Option<String>,
    pub description: Option<String>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct StoreUpdateRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub contact_email: Option<String>,
    pub store_type: Option<String>,
    pub logo_image_id: Option<String>,
    pub banner_image_id: Option<String>,
    pub location: Option<JsonValue>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub settings: Option<JsonValue>,
    pub category_ids: Option<Vec<i32>>, // Store category IDs to update
}

#[derive(Debug, Deserialize)]
pub struct ToggleStoreVisibilityRequest {
    pub is_hidden: bool,
}

// Store Category Models
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoreCategory {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoreCategoryMapping {
    pub id: i32,
    pub store_id: Uuid,
    pub category_id: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoryRequest {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoryResponse {
    pub id: i32,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub is_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_count: Option<i64>, // Number of stores in this category
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreWithCategories {
    #[serde(flatten)]
    pub store: Store,
    pub categories: Vec<StoreCategoryResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreDto {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub logo_image_url: Option<String>,
    pub contact_email: Option<String>,
    pub store_type: String,
    pub location: Option<JsonValue>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub distance_km: Option<f64>,
    pub status: String,
    // New cloning fields for DTO
    pub master_store_id: Option<Uuid>,
    pub store_hierarchy_type: String,
    pub cloned_profile_fields: Option<JsonValue>,
    pub suspension_reason: Option<String>,
    pub is_clone: bool,
    pub created_at: DateTime<Utc>,
    pub category_ids: Option<Vec<i32>>,
    pub category_names: Option<Vec<String>>,
    pub labels: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCloneResponse {
    pub clone_store: StoreDto,
    pub master_store: StoreDto,
    pub cloned_fields: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreHierarchyResponse {
    pub master_store: StoreDto,
    pub clone_stores: Vec<StoreDto>,
    pub total_clones: i64,
}

// New models for stores-by-category endpoint
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreByCategoryResponse {
    pub category_id: i32,
    pub category_name: String,
    pub store_count: i64,
    pub stores: Vec<StoreDto>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoresByCategoriesResponse {
    pub categories: Vec<StoreByCategoryResponse>,
    pub total_categories: i64,
    pub total_stores: i64,
}

// Models for vendors by category endpoint
#[derive(Debug, Serialize, Deserialize)]
pub struct VendorByCategoryResponse {
    pub category: CategoryInfo,
    pub vendors: Vec<VendorInfo>,
    pub total_vendors: i64,
    pub total_products: i64,
    pub total_services: i64,
    pub total_reviews: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryInfo {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VendorInfo {
    pub store: StoreDto,
    pub services: Vec<ServiceBrief>,
    pub products: Vec<crate::models::product::ProductBrief>,
    pub reviews: VendorReviewsInfo,
}

// New response models for separate category tab endpoints
#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryProductsResponse {
    pub products: Vec<crate::models::product::ProductBrief>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryServicesResponse {
    pub services: Vec<ServiceBrief>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryReviewsResponse {
    pub reviews: Vec<StoreReviewBrief>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaginationMeta {
    pub current_page: i32,
    pub last_page: i32,
    pub total: i64,
    pub per_page: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ServiceBrief {
    pub id: i32,
    pub service_name: String,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub images: Vec<crate::models::service::ServiceImageBrief>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VendorReviewsInfo {
    pub reviews: Vec<StoreReviewBrief>,
    pub total_count: i64,
    pub average_rating: f64,
    pub rating_distribution: RatingDistribution,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreReviewBrief {
    pub id: Uuid,
    pub user_id: Uuid,
    pub rating: f64,
    pub review_text: Option<String>,
    pub user_name: Option<String>,
    pub user_profile_image_url: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl StoreDto {
    pub fn from(store: Store) -> Self {
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let logo_image_url = store
            .logo_image_id
            .as_ref()
            .map(|id| format!("{}/{}/public", delivery_url, id));

        StoreDto {
            id: store.id,
            name: store.name,
            description: store.description,
            logo_image_url,
            contact_email: store.contact_email,
            store_type: store.store_type.as_str().to_string(),
            location: store.location,
            address: store.address,
            latitude: store.latitude,
            longitude: store.longitude,
            distance_km: None,
            status: store.status,
            master_store_id: store.master_store_id,
            store_hierarchy_type: store
                .store_hierarchy_type
                .map(|t| t.as_str().to_string())
                .unwrap_or_else(|| "master".to_string()),
            cloned_profile_fields: store.cloned_profile_fields,
            suspension_reason: store.suspension_reason,
            is_clone: store.store_hierarchy_type == Some(StoreHierarchyType::Clone),
            created_at: store.created_at,
            category_ids: None,
            category_names: None,
            labels: None,
        }
    }

    pub fn from_with_categories(
        store: Store,
        category_ids: Option<Vec<i32>>,
        category_names: Option<Vec<String>>,
    ) -> Self {
        Self::from_with_categories_and_labels(store, category_ids, category_names, None)
    }

    pub fn from_with_categories_and_labels(
        store: Store,
        category_ids: Option<Vec<i32>>,
        category_names: Option<Vec<String>>,
        labels: Option<Vec<String>>,
    ) -> Self {
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let logo_image_url = store
            .logo_image_id
            .as_ref()
            .map(|id| format!("{}/{}/public", delivery_url, id));

        StoreDto {
            id: store.id,
            name: store.name,
            description: store.description,
            logo_image_url,
            contact_email: store.contact_email,
            store_type: store.store_type.as_str().to_string(),
            location: store.location,
            address: store.address,
            latitude: store.latitude,
            longitude: store.longitude,
            distance_km: None,
            status: store.status,
            master_store_id: store.master_store_id,
            store_hierarchy_type: store
                .store_hierarchy_type
                .map(|t| t.as_str().to_string())
                .unwrap_or_else(|| "master".to_string()),
            cloned_profile_fields: store.cloned_profile_fields,
            suspension_reason: store.suspension_reason,
            is_clone: store.store_hierarchy_type == Some(StoreHierarchyType::Clone),
            created_at: store.created_at,
            category_ids,
            category_names,
            labels,
        }
    }
}

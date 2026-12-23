use crate::models::product::{CategoryResponse, ProductWithImagesResponse};
use crate::models::service::ServiceWithImagesResponse;
use crate::models::store::store_hours::StoreHoursSettingsDto;
use crate::models::store::store_rating::{RatingDistribution, StoreReviewDto};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Comprehensive store details response
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreDetailsResponse {
    pub store: StoreInfoResponse,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<AllProductsSection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_services: Option<AllServicesSection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<CategoryWithProductsResponse>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_categories: Option<Vec<CategoryWithServicesResponse>>,
    pub reviews: StoreReviewsSection,
    pub pagination: StoreDetailsPagination,
}

/// All products section with pagination
#[derive(Debug, Serialize, Deserialize)]
pub struct AllProductsSection {
    pub products: Vec<ProductWithImagesResponse>,
    pub total_products: i64,
    pub has_more_products: bool,
}

/// All services section with pagination
#[derive(Debug, Serialize, Deserialize)]
pub struct AllServicesSection {
    pub services: Vec<ServiceWithImagesResponse>,
    pub total_services: i64,
    pub has_more_services: bool,
}

/// Store information including location and address
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreInfoResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub store_type: String, // "Product" or "Service"
    pub location: String,
    pub address: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub owner_id: Uuid,
    pub master_store_id: Option<Uuid>,
    pub store_hierarchy_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo_image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening_hours: Option<StoreHoursSettingsDto>,
    pub is_currently_open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Category with its associated products
#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryWithProductsResponse {
    pub category: CategoryResponse,
    pub products: Vec<ProductWithImagesResponse>,
}

/// Category with its associated services
#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryWithServicesResponse {
    pub category: CategoryResponse,
    pub services: Vec<ServiceWithImagesResponse>,
}

/// Store reviews section with pagination
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreReviewsSection {
    pub reviews: Vec<StoreReviewDto>,
    pub rating_distribution: RatingDistribution,
    pub total_reviews: i64,
    pub average_rating: f64,
    pub has_more_reviews: bool,
}

/// Pagination information for the store details endpoint
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreDetailsPagination {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<AllProductsPagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_services: Option<AllServicesPagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<CategoryPagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_categories: Option<CategoryPagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub products_per_category: Option<ProductsPerCategoryPagination>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub services_per_category: Option<ServicesPerCategoryPagination>,
    pub reviews: ReviewPagination,
}

/// All products pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct AllProductsPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub total_products: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// Products per category pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct ProductsPerCategoryPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// All services pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct AllServicesPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub total_services: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// Services per category pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct ServicesPerCategoryPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// Category pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub total_categories: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// Review pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct ReviewPagination {
    pub current_page: i64,
    pub per_page: i64,
    pub total_reviews: i64,
    pub has_next_page: bool,
    pub has_previous_page: bool,
}

/// Request parameters for store details endpoint
#[derive(Debug, Deserialize)]
pub struct StoreDetailsQuery {
    // Search query
    pub search: Option<String>,

    // Type filter: "products" or "services"
    #[serde(rename = "type")]
    pub type_filter: Option<String>,

    // All products pagination
    pub all_page: Option<i64>,
    pub all_limit: Option<i64>,

    // All services pagination
    pub all_services_page: Option<i64>,
    pub all_services_limit: Option<i64>,

    // Category pagination
    pub category_page: Option<i64>,
    pub category_limit: Option<i64>,

    // Products per category pagination
    pub products_per_category_page: Option<i64>,
    pub products_per_category_limit: Option<i64>,

    // Services per category pagination
    pub services_per_category_page: Option<i64>,
    pub services_per_category_limit: Option<i64>,

    // Review pagination
    pub review_page: Option<i64>,
    pub review_limit: Option<i64>,
}

impl Default for StoreDetailsQuery {
    fn default() -> Self {
        Self {
            search: None,
            type_filter: None,
            all_page: Some(1),
            all_limit: Some(10),
            all_services_page: Some(1),
            all_services_limit: Some(10),
            category_page: Some(1),
            category_limit: Some(10),
            products_per_category_page: Some(1),
            products_per_category_limit: Some(5),
            services_per_category_page: Some(1),
            services_per_category_limit: Some(5),
            review_page: Some(1),
            review_limit: Some(10),
        }
    }
}

/// Helper struct for internal use when fetching category data
#[derive(Debug)]
pub struct CategoryWithProductCount {
    pub category: CategoryResponse,
    pub total_products: i64,
}

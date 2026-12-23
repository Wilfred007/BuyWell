use crate::models::product::{GroupBriefWithProducts, ProductGroupInfo};
use crate::models::service::ServiceGroupInfo;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Simplified product representation for items endpoint
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ItemProduct {
    pub id: i32,
    pub store_id: Uuid,
    pub product_name: String,
    pub price: f64,
    pub category_id: i32,
    pub category_name: String,
    pub status: String,
    pub quantity: Option<i32>,
    pub description: Option<String>,
    pub images: Vec<ItemImage>,
    pub complimentary_groups: Vec<ProductGroupInfo>,
    pub extras_groups: Vec<GroupBriefWithProducts>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Simplified service representation for items endpoint
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ItemService {
    pub id: i32,
    pub store_id: Uuid,
    pub service_name: String,
    pub category_id: i32,
    pub category_name: String,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub images: Vec<ItemImage>,
    pub packages: Vec<ItemPackage>,
    pub complimentary_groups: Vec<ServiceGroupInfo>,
    pub extras_groups: Vec<GroupBriefWithProducts>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Image representation for items
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ItemImage {
    pub id: String,
    pub url: String,
    pub filename: String,
}

/// Package representation for items
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ItemPackage {
    pub id: i32,
    pub package_name: String,
    pub package_description: Option<String>,
    pub package_price: f64,
    pub package_status: String,
    pub package_image: Option<ItemImage>,
}

/// Category items container
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CategoryItems {
    pub count: i32,
    pub products: Vec<ItemProduct>,
    pub services: Vec<ItemService>,
}

/// Items response grouped by category
#[derive(Debug, Serialize, Deserialize)]
pub struct ItemsResponse {
    pub items: std::collections::HashMap<String, CategoryItems>,
    pub pagination: PaginationInfo,
}

/// Pagination information
#[derive(Debug, Serialize, Deserialize)]
pub struct PaginationInfo {
    pub page: i64,
    pub limit: i64,
    pub total: i64,
    pub total_pages: i64,
}

impl PaginationInfo {
    pub fn new(page: i64, limit: i64, total: i64) -> Self {
        let total_pages = if limit > 0 {
            (total as f64 / limit as f64).ceil() as i64
        } else {
            0
        };
        Self {
            page,
            limit,
            total,
            total_pages,
        }
    }
}

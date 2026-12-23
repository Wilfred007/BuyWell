use crate::config::Config;
use crate::errors::AppError;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::info;

#[derive(Clone, Debug)]
pub struct TypesenseService {
    client: Client,
    config: Config,
}

// Typesense collection schema for products
#[derive(Serialize, Deserialize)]
pub struct ProductSchema {
    name: String,
    fields: Vec<SchemaField>,
}

// Typesense collection schema for stores
#[derive(Serialize, Deserialize)]
pub struct StoreSchema {
    name: String,
    fields: Vec<SchemaField>,
}

// Typesense collection schema for admin products
#[derive(Serialize, Deserialize)]
pub struct AdminProductSchema {
    name: String,
    fields: Vec<SchemaField>,
}

#[derive(Serialize, Deserialize)]
pub struct SchemaField {
    name: String,
    #[serde(rename = "type")]
    field_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    facet: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    optional: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_dim: Option<u32>,
}

// NEW: TypesenseStoreDoc for store collection
#[derive(Debug, Serialize, Deserialize)]
pub struct TypesenseStoreDoc {
    pub id: String,
    pub store_name: String,
    pub description: String,
    pub store_location: [f64; 2], // [lat, lng]
    pub store_address: String,
    pub store_rating: Option<f64>,
    pub is_store_open: bool,
    pub response_time_hours: Option<f64>,
    pub total_products: i32,
    pub created_at: i64,
    pub average_price: Option<f64>,
    pub is_verified: bool,
    pub delivery_options: Vec<String>, // ["free", "express", "bulk"]
    pub store_image_url: Option<String>,
    pub contact_phone: Option<String>,
    pub business_hours: Option<String>,
    pub store_keywords: Vec<String>, // Store labels/keywords for search
}

// UPDATED: TypesenseProductDoc for product collection - simplified
#[derive(Debug, Serialize, Deserialize)]
pub struct TypesenseProductDoc {
    // Core product fields
    pub id: String,
    pub product_name: String,
    pub description: String,
    pub price: f64,
    pub category_id: String,
    pub category_name: String, // Category name for better search

    // Minimal store reference (for joining when needed)
    pub store_id: String,
    pub user_id: String,
    pub store_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_location: Option<[f64; 2]>, // [latitude, longitude]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_embedding: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_urls: Option<Vec<String>>,
    pub created_at: i64,
    pub view_count: i32,     // For trending (default: 0)
    pub purchase_count: i32, // For bestsellers (default: 0)
    pub sales_velocity: f64, // Sales per day (default: 0.0)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount_percentage: Option<f64>, // For flash sales
    pub is_featured: bool,   // Admin curated (default: false)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_type: Option<String>,
}

// Admin item document for admin collection (supports both products and services)
#[derive(Debug, Serialize, Deserialize)]
pub struct TypesenseAdminProductDoc {
    pub id: String,        // product/service id as string
    pub item_type: String, // "product" or "service"
    pub item_name: String, // product_name or service_name
    pub store_name: String,
    pub price: f64,             // product_price or min_price for services
    pub max_price: Option<f64>, // For services with price range
    pub units_sold: i32,        // 0 for services, actual count for products
    pub revenue: f64,
    pub store_category: String, // Comma-separated category names
    pub store_status: String,   // available, out_of_stock, suspended
    pub store_type: String,     // Product or Service
    pub store_id: String,
    pub item_status: String,            // Product/Service status field
    pub store_logo_url: Option<String>, // Store logo URL
    pub image_urls: Vec<String>,        // Product or service image URLs
    pub pricing_type: Option<String>,   // For services: hourly, fixed_price, range
}

fn serialize_as_string<S>(value: &String, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(value)
}

impl TypesenseService {
    pub fn new(config: Config) -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(10)) // 10 second timeout
            .connect_timeout(std::time::Duration::from_secs(5)) // 5 second connect timeout
            .build()
            .expect("Failed to build HTTP client");
        Self { client, config }
    }

    // Initialize Typesense with required collections
    pub async fn init(&self) -> Result<(), AppError> {
        // Create collections only if they don't exist
        self.create_stores_collection_if_not_exists().await?;
        self.create_products_collection_if_not_exists().await?;
        self.create_admin_products_collection_if_not_exists()
            .await?;
        Ok(())
    }

    // Create stores collection only if it doesn't exist
    async fn create_stores_collection_if_not_exists(&self) -> Result<(), AppError> {
        match self.get_collection("stores").await {
            Ok(_) => {
                info!("Stores collection already exists, skipping creation");
                Ok(())
            }
            Err(_) => {
                info!("Creating stores collection...");
                self.create_stores_collection().await
            }
        }
    }

    // Create products collection only if it doesn't exist
    async fn create_products_collection_if_not_exists(&self) -> Result<(), AppError> {
        match self.get_collection("products").await {
            Ok(_) => {
                info!("Products collection already exists, skipping creation");
                Ok(())
            }
            Err(_) => {
                info!("Creating products collection...");
                self.create_products_collection().await
            }
        }
    }

    // Create admin products collection only if it doesn't exist
    async fn create_admin_products_collection_if_not_exists(&self) -> Result<(), AppError> {
        match self.get_collection("admin_products").await {
            Ok(collection_info) => {
                // Check if schema has the old field names that need migration
                let collection_str = serde_json::to_string(&collection_info).unwrap_or_default();
                if collection_str.contains("product_status")
                    || collection_str.contains("product_name")
                    || collection_str.contains("product_price")
                {
                    info!(
                        "Admin products collection has old schema, recreating with new schema..."
                    );
                    self.create_admin_products_collection().await
                } else {
                    info!("Admin products collection already exists with correct schema, skipping creation");
                    Ok(())
                }
            }
            Err(_) => {
                info!("Creating admin products collection...");
                self.create_admin_products_collection().await
            }
        }
    }

    // Create the stores collection with proper schema
    async fn create_stores_collection(&self) -> Result<(), AppError> {
        let schema = StoreSchema {
            name: "stores".to_string(),
            fields: vec![
                SchemaField {
                    name: "id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "description".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_location".to_string(),
                    field_type: "geopoint".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_address".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_rating".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "is_store_open".to_string(),
                    field_type: "bool".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "response_time_hours".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "total_products".to_string(),
                    field_type: "int32".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "created_at".to_string(),
                    field_type: "int64".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "average_price".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "is_verified".to_string(),
                    field_type: "bool".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "delivery_options".to_string(),
                    field_type: "string[]".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_image_url".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(false),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "contact_phone".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "business_hours".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(false),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_keywords".to_string(),
                    field_type: "string[]".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "user_id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
            ],
        };

        // Delete existing collection if it exists (to handle schema changes)
        let _ = self.delete_collection("stores").await;

        // Create collection
        let url = format!("{}/collections", self.config.typesense.host);

        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(&schema)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to create Typesense stores collection: {}",
                    e
                ))
            })?;

        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to create Typesense stores collection: {}",
                error_text
            )))
        }
    }

    // Create the products collection with proper schema
    async fn create_products_collection(&self) -> Result<(), AppError> {
        let schema = ProductSchema {
            name: "products".to_string(),
            fields: vec![
                SchemaField {
                    name: "id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "product_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "description".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "price".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "category_id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "category_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "image_urls".to_string(),
                    field_type: "string[]".to_string(),
                    facet: Some(false),
                    index: Some(false),
                    optional: Some(true),
                    num_dim: None,
                },
                // Minimal store reference
                SchemaField {
                    name: "store_id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_location".to_string(),
                    field_type: "geopoint".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                // Product-specific metrics
                SchemaField {
                    name: "created_at".to_string(),
                    field_type: "int64".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "view_count".to_string(),
                    field_type: "int32".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "purchase_count".to_string(),
                    field_type: "int32".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "sales_velocity".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "discount_percentage".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "is_featured".to_string(),
                    field_type: "bool".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "feature_type".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
            ],
        };

        // Delete existing collection if it exists (to handle schema changes)
        let _ = self.delete_collection("products").await;

        // Create collection
        let url = format!("{}/collections", self.config.typesense.host);

        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(&schema)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to create Typesense collection: {}",
                    e
                ))
            })?;

        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to create Typesense collection: {}",
                error_text
            )))
        }
    }

    // Create the admin products collection with proper schema
    async fn create_admin_products_collection(&self) -> Result<(), AppError> {
        let schema = AdminProductSchema {
            name: "admin_products".to_string(),
            fields: vec![
                SchemaField {
                    name: "id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "item_type".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "item_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_name".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "price".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "max_price".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "units_sold".to_string(),
                    field_type: "int32".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "revenue".to_string(),
                    field_type: "float".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_category".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_status".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_type".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_id".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "item_status".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(false),
                    num_dim: None,
                },
                SchemaField {
                    name: "store_logo_url".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(false),
                    index: Some(false),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "image_urls".to_string(),
                    field_type: "string[]".to_string(),
                    facet: Some(false),
                    index: Some(false),
                    optional: Some(true),
                    num_dim: None,
                },
                SchemaField {
                    name: "pricing_type".to_string(),
                    field_type: "string".to_string(),
                    facet: Some(true),
                    index: Some(true),
                    optional: Some(true),
                    num_dim: None,
                },
            ],
        };

        // Delete existing collection if it exists (to handle schema changes)
        let _ = self.delete_collection("admin_products").await;

        // Create collection
        let url = format!("{}/collections", self.config.typesense.host);

        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(&schema)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to create Typesense admin products collection: {}",
                    e
                ))
            })?;

        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to create Typesense admin products collection: {}",
                error_text
            )))
        }
    }

    // Get a collection by name
    async fn get_collection(&self, name: &str) -> Result<serde_json::Value, AppError> {
        let url = format!("{}/collections/{}", self.config.typesense.host, name);

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to get Typesense collection: {}", e))
            })?;

        if response.status().is_success() {
            let collection = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!(
                    "Failed to parse Typesense collection response: {}",
                    e
                ))
            })?;
            Ok(collection)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to get Typesense collection: {}",
                error_text
            )))
        }
    }

    pub async fn index_product(&self, doc: &TypesenseProductDoc) -> Result<(), AppError> {
        let url = format!(
            "{}/collections/products/documents?action=upsert",
            self.config.typesense.host
        );
        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(doc)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to index product: {}", e))
            })?;
        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to index product: {}",
                error_text
            )))
        }
    }

    // Index admin product document
    pub async fn index_admin_product(
        &self,
        doc: &TypesenseAdminProductDoc,
    ) -> Result<(), AppError> {
        let url = format!(
            "{}/collections/admin_products/documents?action=upsert",
            self.config.typesense.host
        );
        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(doc)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to index admin product: {}", e))
            })?;

        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to index admin product: {}",
                error_text
            )))
        }
    }

    // NEW: Index store document
    pub async fn index_store(&self, doc: &TypesenseStoreDoc) -> Result<(), AppError> {
        let url = format!(
            "{}/collections/stores/documents?action=upsert",
            self.config.typesense.host
        );
        let response = self
            .client
            .post(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .json(doc)
            .send()
            .await
            .map_err(|e| AppError::ExternalServiceError(format!("Failed to index store: {}", e)))?;

        if response.status().is_success() {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to index store: {}",
                error_text
            )))
        }
    }

    /// Search stores for **keyword assignment**, with fuzziness switched off.
    ///
    /// This is deliberately not the same search a user gets. A person typing
    /// into a search box should still find "Landmark Stores" when they type
    /// "landmrk", so [`search_stores_with_filters_paginated`] keeps Typesense's
    /// defaults. Deciding which vendors *belong* to a category is a different
    /// question, and the defaults answer it wrongly:
    ///
    /// - `num_typos` defaults to 2, so the keyword "land" also matches `band`,
    ///   `sand`, `hand` and `lane`.
    /// - `prefix` defaults to true, so "land" matches `landlord` and
    ///   `landscaping` — different businesses entirely.
    /// - `drop_tokens_threshold` defaults to dropping words when a multi-word
    ///   query returns little, so the keyword "real estate" would quietly fall
    ///   back to matching just "estate".
    ///
    /// All three are turned off here. `query_by` also includes `description`
    /// (owner decision, 2026-08-23 — see migration
    /// 20260823060000_add_require_available_product_category_rule.sql's
    /// sibling investigation): name-only exact matching left auto-link almost
    /// entirely non-functional (26 of 14,625 possible store×keyword pairs
    /// matched on production; 37 with description included), because real
    /// vendor names rarely contain a keyword verbatim. Still whole-word exact
    /// (no typos, no prefix) — the residual risk is a vendor's own blurb
    /// mentioning a word it doesn't actually sell ("we don't do land sales"
    /// would still match "land"), a much narrower failure mode than the fuzzy
    /// name matching this function was built to replace.
    pub async fn search_stores_for_keyword_assignment(
        &self,
        query: &str,
        filters: Vec<String>,
        per_page: usize,
        page: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/stores/documents/search",
            self.config.typesense.host
        );

        let combined_filter = if filters.is_empty() {
            String::new()
        } else {
            filters.join(" && ")
        };

        let search_params = serde_json::json!({
            "q": query,
            "query_by": "store_name,description",
            "filter_by": combined_filter,
            "sort_by": "_text_match:desc",
            "per_page": per_page,
            "page": page,
            "num_typos": 0,
            "prefix": false,
            "drop_tokens_threshold": 0,
            "typo_tokens_threshold": 0,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Store keyword search failed: {}", e))
            })?;

        if response.status().is_success() {
            response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse store keyword search: {}", e))
            })
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Store keyword search failed: {}",
                error_text
            )))
        }
    }

    // NEW: Search stores with filters
    pub async fn search_stores_with_filters(
        &self,
        query: &str,
        filters: Vec<String>,
        sort_by: &str,
        limit: usize,
    ) -> Result<serde_json::Value, AppError> {
        self.search_stores_with_filters_paginated(query, filters, sort_by, limit, 1)
            .await
    }

    pub async fn search_stores_with_filters_paginated(
        &self,
        query: &str,
        filters: Vec<String>,
        sort_by: &str,
        per_page: usize,
        page: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/stores/documents/search",
            self.config.typesense.host
        );

        let combined_filter = if filters.is_empty() {
            String::new()
        } else {
            filters.join(" && ")
        };

        let search_params = serde_json::json!({
            "q": if query.is_empty() { "*" } else { query },
            "query_by": "store_name,description",
            "filter_by": combined_filter,
            "sort_by": sort_by,
            "per_page": per_page,
            "page": page,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| AppError::ExternalServiceError(format!("Store search failed: {}", e)))?;

        if response.status().is_success() {
            let results = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse store search results: {}", e))
            })?;
            Ok(results)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Store search failed: {}",
                error_text
            )))
        }
    }

    // NEW: Geo search stores
    pub async fn geo_search_stores(
        &self,
        query: &str,
        lat: f64,
        lng: f64,
        radius_km: f64,
        filters: Option<Vec<String>>,
        limit: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/stores/documents/search",
            self.config.typesense.host
        );

        // Use Typesense's built-in geo filtering with radius
        let geo_filter = format!("store_location:({}, {}, {} km)", lat, lng, radius_km);

        // Combine geo filter with any additional filters
        let combined_filter = match filters {
            Some(additional_filters) if !additional_filters.is_empty() => {
                let additional_filter = additional_filters.join(" && ");
                format!("{} && {}", geo_filter, additional_filter)
            }
            _ => geo_filter,
        };

        let search_params = serde_json::json!({
            "q": if query.is_empty() { "*" } else { query },
            "query_by": "store_name,description",
            "filter_by": combined_filter,
            "sort_by": format!("store_location({}, {}):asc", lat, lng), // Sort by distance
            "per_page": limit,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Store geo search failed: {}", e))
            })?;

        if response.status().is_success() {
            let results = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse store geo search results: {}", e))
            })?;
            Ok(results)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Store geo search failed: {}",
                error_text
            )))
        }
    }

    // NEW: Search products with filters (updated for new schema)
    pub async fn search_products_with_filters(
        &self,
        query: &str,
        filters: Vec<String>,
        sort_by: &str,
        limit: usize,
    ) -> Result<serde_json::Value, AppError> {
        self.search_products_with_filters_paginated(query, filters, sort_by, limit, 1)
            .await
    }

    /// Search products for **keyword assignment**, with fuzziness switched off.
    ///
    /// The counterpart to [`search_stores_for_keyword_assignment`], and needed
    /// for the same reason. Once a vendor's eligibility depends on holding a
    /// product tagged to the keyword, a fuzzy product match is a way back in for
    /// exactly the vendors the category filter excluded: "land" is two edits
    /// from "laun", so with the defaults a laundry's "Laundry basket" tags
    /// itself to the Land keyword and the laundry qualifies again.
    ///
    /// Matches whole words against the product **name** only. Description is
    /// excluded deliberately — a delivery note mentioning a word is not a
    /// statement about what is for sale.
    pub async fn search_products_for_keyword_assignment(
        &self,
        query: &str,
        filters: Vec<String>,
        per_page: usize,
        page: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/products/documents/search",
            self.config.typesense.host
        );

        let combined_filter = if filters.is_empty() {
            String::new()
        } else {
            filters.join(" && ")
        };

        let search_params = serde_json::json!({
            "q": query,
            "query_by": "product_name",
            "filter_by": combined_filter,
            "sort_by": "_text_match:desc",
            "per_page": per_page,
            "page": page,
            "num_typos": 0,
            "prefix": false,
            "drop_tokens_threshold": 0,
            "typo_tokens_threshold": 0,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Product keyword search failed: {}", e))
            })?;

        if response.status().is_success() {
            response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse product keyword search: {}", e))
            })
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Product keyword search failed: {}",
                error_text
            )))
        }
    }

    pub async fn search_products_with_filters_paginated(
        &self,
        query: &str,
        filters: Vec<String>,
        sort_by: &str,
        per_page: usize,
        page: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/products/documents/search",
            self.config.typesense.host
        );

        let combined_filter = if filters.is_empty() {
            String::new()
        } else {
            filters.join(" && ")
        };

        let search_params = serde_json::json!({
            "q": if query.is_empty() { "*" } else { query },
            "query_by": "product_name,description", // Removed category_name as it may not be indexed in the collection
            "filter_by": combined_filter,
            "sort_by": sort_by,
            "per_page": per_page,
            "page": page,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| AppError::ExternalServiceError(format!("Product search failed: {}", e)))?;

        if response.status().is_success() {
            let results = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse product search results: {}", e))
            })?;
            Ok(results)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Product search failed: {}",
                error_text
            )))
        }
    }

    // NEW: Geo search products
    pub async fn geo_search_products(
        &self,
        query: &str,
        lat: f64,
        lng: f64,
        radius_km: f64,
        filters: Option<Vec<String>>,
        limit: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/products/documents/search",
            self.config.typesense.host
        );

        // Use Typesense's built-in geo filtering with radius
        let geo_filter = format!("store_location:({}, {}, {} km)", lat, lng, radius_km);

        // Combine geo filter with any additional filters
        let combined_filter = match filters {
            Some(additional_filters) if !additional_filters.is_empty() => {
                let additional_filter = additional_filters.join(" && ");
                format!("{} && {}", geo_filter, additional_filter)
            }
            _ => geo_filter,
        };

        let search_params = serde_json::json!({
            "q": if query.is_empty() { "*" } else { query },
            "query_by": "product_name,description",
            "filter_by": combined_filter,
            "sort_by": format!("store_location({}, {}):asc", lat, lng), // Sort by distance
            "per_page": limit,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Product geo search failed: {}", e))
            })?;

        if response.status().is_success() {
            let results = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!("Failed to parse product geo search results: {}", e))
            })?;
            Ok(results)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Product geo search failed: {}",
                error_text
            )))
        }
    }

    // Delete a product document from Typesense
    pub async fn delete_product(&self, product_id: &str) -> Result<(), AppError> {
        let url = format!(
            "{}/collections/products/documents/{}",
            self.config.typesense.host, product_id
        );

        let response = self
            .client
            .delete(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to delete product from Typesense: {}",
                    e
                ))
            })?;

        // Don't treat 404 as an error since the document might not exist
        if response.status().is_success() || response.status() == 404 {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to delete product from Typesense: {}",
                error_text
            )))
        }
    }

    // Delete a store document from Typesense
    pub async fn delete_store(&self, store_id: &str) -> Result<(), AppError> {
        let url = format!(
            "{}/collections/stores/documents/{}",
            self.config.typesense.host, store_id
        );

        let response = self
            .client
            .delete(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to delete store from Typesense: {}",
                    e
                ))
            })?;

        // Don't treat 404 as an error since the document might not exist
        if response.status().is_success() || response.status() == 404 {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to delete store from Typesense: {}",
                error_text
            )))
        }
    }

    // Delete a service document from Typesense
    pub async fn delete_service(&self, service_id: &str) -> Result<(), AppError> {
        // Services are in the products collection with prefix "service-"
        let document_id = format!("service-{}", service_id);
        let url = format!(
            "{}/collections/products/documents/{}",
            self.config.typesense.host, document_id
        );

        let response = self
            .client
            .delete(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to delete service from Typesense: {}",
                    e
                ))
            })?;

        if response.status().is_success() || response.status() == 404 {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to delete service from Typesense: {}",
                error_text
            )))
        }
    }

    // Add this helper method if it doesn't exist
    async fn delete_collection(&self, name: &str) -> Result<(), AppError> {
        let url = format!("{}/collections/{}", self.config.typesense.host, name);

        let response = self
            .client
            .delete(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to delete Typesense collection: {}",
                    e
                ))
            })?;

        // Don't treat 404 as an error since the collection might not exist
        if response.status().is_success() || response.status() == 404 {
            Ok(())
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Failed to delete Typesense collection: {}",
                error_text
            )))
        }
    }

    /// Search admin products with filters
    pub async fn search_admin_products(
        &self,
        query: &str,
        filters: Vec<String>,
        sort_by: &str,
        limit: usize,
        page: usize,
    ) -> Result<serde_json::Value, AppError> {
        let url = format!(
            "{}/collections/admin_products/documents/search",
            self.config.typesense.host
        );

        let combined_filter = if filters.is_empty() {
            String::new()
        } else {
            filters.join(" && ")
        };

        let search_params = serde_json::json!({
            "q": if query.is_empty() { "*" } else { query },
            "query_by": "item_name,store_name",  // Search by item name (product/service) and store name
            "filter_by": combined_filter,
            "sort_by": sort_by,
            "per_page": limit,
            "page": page,
        });

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&search_params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Admin product search failed: {}", e))
            })?;

        if response.status().is_success() {
            let results = response.json::<serde_json::Value>().await.map_err(|e| {
                AppError::ParseError(format!(
                    "Failed to parse admin product search results: {}",
                    e
                ))
            })?;
            Ok(results)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Admin product search failed: {}",
                error_text
            )))
        }
    }

    /// Search products using natural language query with Typesense
    pub async fn natural_language_search_products(
        &self,
        query: &str,
        limit: usize,
        filter_by: Option<String>,
        sort_by: Option<String>,
    ) -> Result<serde_json::Value, AppError> {
        let mut params = vec![
            ("q".to_string(), query.to_string()),
            (
                "query_by".to_string(),
                "product_name,description".to_string(),
            ),
            ("per_page".to_string(), limit.to_string()),
            ("page".to_string(), "1".to_string()),
        ];

        // Add filter_by if provided and not empty
        if let Some(filter) = filter_by {
            if !filter.trim().is_empty() {
                params.push(("filter_by".to_string(), filter));
            }
        }

        // Add sort_by if provided and not empty
        if let Some(sort) = sort_by {
            if !sort.trim().is_empty() {
                params.push(("sort_by".to_string(), sort));
            }
        }

        let url = format!(
            "{}/collections/products/documents/search",
            self.config.typesense.host
        );

        let response = self
            .client
            .get(&url)
            .header("X-TYPESENSE-API-KEY", &self.config.typesense.api_key)
            .query(&params)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Typesense request failed: {}", e))
            })?;

        if response.status().is_success() {
            let search_result: serde_json::Value = response.json().await.map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to parse Typesense response: {}", e))
            })?;
            Ok(search_result)
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            Err(AppError::ExternalServiceError(format!(
                "Typesense search failed: {}",
                error_text
            )))
        }
    }
}

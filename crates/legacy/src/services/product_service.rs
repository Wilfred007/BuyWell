use crate::errors::AppError;
use crate::models::item::GroupBrief;
use crate::models::product::{
    CategoriesListResponse, CategoryLabel, CategoryResponse, CategoryWithLabels,
    CreateCategoryRequest, CreateProductRequest, GroupBriefWithProducts, Product, ProductBrief,
    ProductBriefInGroup, ProductCategory, ProductGroupInfo, ProductImageDetails, ProductResponse,
    ProductWithImagesResponse, ProductsListResponse, ProductsWithImagesListResponse,
    RemoveProductImagesRequest, RemoveProductImagesResponse, UpdateCategoryRequest,
    UpdateProductRequest,
};
use crate::models::store::notification::NotificationCreateRequest;
use crate::services::cloudflare_service::CloudflareService;
use crate::services::{NotificationService, ProductLikeService};
use futures::stream::StreamExt;
use serde_json::json;
use sqlx::{postgres::PgQueryResult, PgPool, QueryBuilder};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::info;
use uuid::Uuid as OtherUuid;

// Internal struct for query results that include category name
#[derive(sqlx::FromRow)]
pub struct ProductWithCategory {
    pub id: i32,
    pub store_id: OtherUuid,
    pub product_name: String,
    pub price: f64,
    pub category_id: i32,
    pub status: String,
    pub quantity: Option<i32>,
    pub description: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub category_name: String,
    pub store_name: String,
    pub store_logo_image_id: Option<String>,
}

pub struct ProductService;

impl ProductService {
    pub fn new() -> Self {
        Self
    }

    // Helper function to fetch images for multiple products
    async fn fetch_product_images(
        db: &PgPool,
        product_ids: &[i32],
        cloudflare_service: &CloudflareService,
    ) -> Result<HashMap<i32, Vec<ProductImageDetails>>, AppError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let images = sqlx::query!(
            r#"
            SELECT product_id, image_id, display_order
            FROM product_images
            WHERE product_id = ANY($1)
            ORDER BY product_id, display_order
            "#,
            product_ids
        )
        .fetch_all(db)
        .await?;

        let mut images_map: HashMap<i32, Vec<ProductImageDetails>> = HashMap::new();
        for image in images {
            let image_details = ProductImageDetails {
                id: image.image_id.clone(),
                url: cloudflare_service.get_image_url(&image.image_id),
                filename: format!("product_image_{}.jpg", image.image_id),
            };

            images_map
                .entry(image.product_id)
                .or_insert_with(Vec::new)
                .push(image_details);
        }

        Ok(images_map)
    }
    /// Helper method to convert a Product entity to a ProductResponse
    pub async fn get_product_response(
        db: &PgPool,
        product: Product,
    ) -> Result<ProductResponse, AppError> {
        // Get category information from user_categories
        let category = sqlx::query!(
            "SELECT id, name, description, icon, created_at, updated_at FROM user_categories WHERE id = $1",
            product.category_id
        )
        .fetch_optional(db)
        .await?;

        // Fetch store name and logo
        let store_info = sqlx::query!(
            "SELECT name, logo_image_id FROM stores WHERE id = $1",
            product.store_id
        )
        .fetch_optional(db)
        .await?;

        let store_name: String;
        let store_logo_url: Option<String>;
        {
            let config_inner = crate::config::Config::from_env();
            let resolved = store_info
                .map(|s| {
                    let logo_url = s.logo_image_id.as_ref()
                        .map(|id| format!("{}/{}/public", config_inner.cloudflare.delivery_url, id));
                    (s.name, logo_url)
                })
                .unwrap_or_else(|| ("Unknown Store".to_string(), None));
            store_name = resolved.0;
            store_logo_url = resolved.1;
        }

        let category_response = category.map(|cat| {
            let config = crate::config::Config::from_env();
            let icon_url = cat
                .icon
                .as_ref()
                .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

            CategoryResponse {
                id: cat.id,
                name: cat.name,
                description: cat.description,
                icon: cat.icon,
                icon_url,
                is_active: true, // user categories are always active
                created_at: cat.created_at,
                updated_at: cat.updated_at,
            }
        });

        // Get the Cloudflare service to generate image URL
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config.clone());

        let complimentary_rows = sqlx::query!(
            r#"
            SELECT pcg.group_id, pcg.min_selections, pcg.max_selections, g.name
            FROM product_complimentary_groups pcg
            JOIN groups g ON pcg.group_id = g.id
            WHERE pcg.product_id = $1
            "#,
            product.id
        )
        .fetch_all(db)
        .await?;

        // Collect all complimentary group IDs
        let complimentary_group_ids: Vec<i32> =
            complimentary_rows.iter().map(|row| row.group_id).collect();

        // Fetch products for all complimentary groups in one query
        let complimentary_products_rows = if !complimentary_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &complimentary_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all complimentary products
        let complimentary_product_ids: Vec<i32> = complimentary_products_rows
            .iter()
            .map(|row| row.id)
            .collect();
        let complimentary_images_map =
            Self::fetch_product_images(db, &complimentary_product_ids, &cloudflare_service).await?;

        // Create a map of complimentary group_id to products
        let mut complimentary_group_products_map: HashMap<i32, Vec<ProductBrief>> = HashMap::new();
        for row in complimentary_products_rows {
            let price = row
                .price_str
                .expect("Price should not be NULL")
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let images = complimentary_images_map
                .get(&row.id)
                .cloned()
                .unwrap_or_default();

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images,
                price,
                category_name: row
                    .category_name
                    .unwrap_or_else(|| "Uncategorized".to_string()),
                status: row.status,
                description: row.description,
            };

            complimentary_group_products_map
                .entry(row.group_id)
                .or_default()
                .push(product_brief);
        }

        // Build complimentary groups with products (converting ProductBrief to ProductBriefInGroup)
        let complimentary_groups: Vec<ProductGroupInfo> = complimentary_rows
            .into_iter()
            .map(|row| {
                let products: Vec<ProductBriefInGroup> = complimentary_group_products_map
                    .get(&row.group_id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(ProductBriefInGroup::from)
                    .collect();

                ProductGroupInfo {
                    group: GroupBrief {
                        id: row.group_id,
                        name: row.name,
                    },
                    min_selections: row.min_selections,
                    max_selections: row.max_selections,
                    products,
                }
            })
            .collect();

        // Fetch extras groups with products
        let extras_rows = sqlx::query!(
            r#"
            SELECT peg.group_id, g.name
            FROM product_extras_groups peg
            JOIN groups g ON peg.group_id = g.id
            WHERE peg.product_id = $1
            "#,
            product.id
        )
        .fetch_all(db)
        .await?;

        // Collect all extras group IDs
        let extras_group_ids: Vec<i32> = extras_rows.iter().map(|row| row.group_id).collect();

        // Fetch products for all extras groups in one query
        let extras_products_rows = if !extras_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &extras_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all extras products
        let extras_product_ids: Vec<i32> = extras_products_rows.iter().map(|row| row.id).collect();
        let extras_images_map =
            Self::fetch_product_images(db, &extras_product_ids, &cloudflare_service).await?;

        // Create a map of extras group_id to products
        let mut extras_group_products_map: HashMap<i32, Vec<ProductBrief>> = HashMap::new();
        for row in extras_products_rows {
            let price = row
                .price_str
                .expect("Price should not be NULL")
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let images = extras_images_map.get(&row.id).cloned().unwrap_or_default();

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images,
                price,
                category_name: row
                    .category_name
                    .unwrap_or_else(|| "Uncategorized".to_string()),
                status: row.status,
                description: row.description,
            };

            extras_group_products_map
                .entry(row.group_id)
                .or_default()
                .push(product_brief);
        }

        // Build extras groups with products (converting ProductBrief to ProductBriefInGroup)
        let extras_groups: Vec<GroupBriefWithProducts> = extras_rows
            .into_iter()
            .map(|row| {
                let products: Vec<ProductBriefInGroup> = extras_group_products_map
                    .get(&row.group_id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(ProductBriefInGroup::from)
                    .collect();

                GroupBriefWithProducts {
                    id: row.group_id,
                    name: row.name,
                    products,
                }
            })
            .collect();

        let product_response = ProductResponse {
            id: product.id,
            store_id: product.store_id,
            store_name,
            store_logo_url,
            product_name: product.product_name,
            price: product.price,
            category_id: product.category_id,
            category_name: category_response
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "Unknown Category".to_string()),
            status: product.status,
            quantity: product.quantity,
            description: product.description,
            complimentary_groups,
            extras_groups,
            created_at: product.created_at,
            updated_at: product.updated_at,
        };

        Ok(product_response)
    }

    pub async fn fetch_product_groups(
        db: &PgPool,
        product_ids: &[i32],
    ) -> Result<HashMap<i32, (Vec<ProductGroupInfo>, Vec<GroupBriefWithProducts>)>, AppError> {
        // Get the Cloudflare service to generate image URL
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config);

        // Fetch complimentary groups for all product IDs
        let complimentary_rows = sqlx::query!(
            r#"
            SELECT pcg.product_id, pcg.group_id, pcg.min_selections, pcg.max_selections, g.name
            FROM product_complimentary_groups pcg
            JOIN groups g ON pcg.group_id = g.id
            WHERE pcg.product_id = ANY($1)
            "#,
            product_ids
        )
        .fetch_all(db)
        .await?;

        // Group complimentary groups by product_id
        let mut complimentary_map: HashMap<i32, Vec<ProductGroupInfo>> = HashMap::new();

        // Collect all complimentary group IDs
        let complimentary_group_ids: Vec<i32> =
            complimentary_rows.iter().map(|row| row.group_id).collect();

        // Fetch products for all complimentary groups
        let complimentary_products_rows = if !complimentary_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.price::TEXT AS price_str, p.description, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &complimentary_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all complimentary products
        let complimentary_product_ids: Vec<i32> = complimentary_products_rows
            .iter()
            .map(|row| row.id)
            .collect();
        let complimentary_images_map =
            Self::fetch_product_images(db, &complimentary_product_ids, &cloudflare_service).await?;

        // Create a map of complimentary group_id to products
        let mut complimentary_group_products_map: HashMap<i32, Vec<ProductBrief>> = HashMap::new();
        for row in complimentary_products_rows {
            let price = row
                .price_str
                .expect("Price should not be NULL")
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let images = complimentary_images_map
                .get(&row.id)
                .cloned()
                .unwrap_or_default();

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images,
                price,
                category_name: row
                    .category_name
                    .unwrap_or_else(|| "Uncategorized".to_string()),
                status: row.status,
                description: row.description,
            };

            complimentary_group_products_map
                .entry(row.group_id)
                .or_default()
                .push(product_brief);
        }

        for row in complimentary_rows {
            let products: Vec<ProductBriefInGroup> = complimentary_group_products_map
                .get(&row.group_id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(ProductBriefInGroup::from)
                .collect();

            let group_info = ProductGroupInfo {
                group: GroupBrief {
                    id: row.group_id,
                    name: row.name,
                },
                min_selections: row.min_selections,
                max_selections: row.max_selections,
                products,
            };
            complimentary_map
                .entry(row.product_id)
                .or_default()
                .push(group_info);
        }

        // Fetch extras groups for all product IDs
        let extras_rows = sqlx::query!(
            r#"
            SELECT peg.product_id, peg.group_id, g.name
            FROM product_extras_groups peg
            JOIN groups g ON peg.group_id = g.id
            WHERE peg.product_id = ANY($1)
            "#,
            product_ids
        )
        .fetch_all(db)
        .await?;

        // Group extras groups by product_id
        let mut extras_map: HashMap<i32, Vec<GroupBriefWithProducts>> = HashMap::new();

        // Collect all extras group IDs
        let extras_group_ids: Vec<i32> = extras_rows.iter().map(|row| row.group_id).collect();

        // Fetch products for all extras groups
        let extras_products_rows = if !extras_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.price::TEXT AS price_str, p.description, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &extras_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all extras products
        let extras_product_ids: Vec<i32> = extras_products_rows.iter().map(|row| row.id).collect();
        let extras_images_map =
            Self::fetch_product_images(db, &extras_product_ids, &cloudflare_service).await?;

        // Create a map of extras group_id to products
        let mut extras_group_products_map: HashMap<i32, Vec<ProductBrief>> = HashMap::new();
        for row in extras_products_rows {
            let price = row
                .price_str
                .expect("Price should not be NULL")
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let images = extras_images_map.get(&row.id).cloned().unwrap_or_default();

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images,
                price,
                category_name: row
                    .category_name
                    .unwrap_or_else(|| "Uncategorized".to_string()),
                status: row.status,
                description: row.description,
            };

            extras_group_products_map
                .entry(row.group_id)
                .or_default()
                .push(product_brief);
        }

        for row in extras_rows {
            let products: Vec<ProductBriefInGroup> = extras_group_products_map
                .get(&row.group_id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(ProductBriefInGroup::from)
                .collect();

            let group_brief = GroupBriefWithProducts {
                id: row.group_id,
                name: row.name,
                products,
            };
            extras_map
                .entry(row.product_id)
                .or_default()
                .push(group_brief);
        }

        // Combine into a single HashMap
        let mut result = HashMap::new();
        for &product_id in product_ids {
            let complimentary = complimentary_map
                .get(&product_id)
                .cloned()
                .unwrap_or_else(Vec::new);
            let extras = extras_map
                .get(&product_id)
                .cloned()
                .unwrap_or_else(Vec::new);
            result.insert(product_id, (complimentary, extras));
        }

        Ok(result)
    }

    pub async fn create_product(
        db: &PgPool,
        store_id: OtherUuid,
        user_id: OtherUuid,
        req: CreateProductRequest,
    ) -> Result<Product, AppError> {
        // Verify category exists and belongs to the authenticated user
        let category_exists = sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM user_categories WHERE id = $1 AND user_id = $2)",
            req.category_id,
            user_id
        )
        .fetch_one(db)
        .await?;

        if !category_exists.unwrap_or(false) {
            return Err(AppError::NotFoundError(
                "Category not found or does not belong to user".to_string(),
            ));
        }

        // Validate product status
        let status = req.status.trim().to_string();
        if status != "Available" && status != "Out of stock" {
            return Err(AppError::BadRequestError(
                "Invalid product status. Must be 'Available' or 'Out of stock'".to_string(),
            ));
        }

        // Start a transaction to ensure atomicity
        let mut tx = db.begin().await?;

        // Insert the product with default approval_status = 'pending'
        let product = sqlx::query_as!(
        Product,
        r#"
        INSERT INTO products (
            store_id, product_name, price, category_id, status, description, approval_status, quantity
        ) VALUES ($1, $2, $3, $4, $5, $6, 'pending', 1)
        RETURNING id, store_id as "store_id: OtherUuid", product_name, price, category_id, 
                  status, quantity, description, created_at, updated_at, needs_typesense_sync, last_synced_at,
                  approval_status, approval_reason, approved_by, approved_at
        "#,
        store_id,
        req.product_name,
        req.price as f64,
        req.category_id,
        status,
        req.description
    )
    .fetch_one(&mut *tx)
    .await?;

        // Insert complimentary groups (if provided)
        if let Some(comp_groups) = req.complimentary_groups {
            for group in comp_groups {
                sqlx::query!(
                    r#"
                INSERT INTO product_complimentary_groups (
                    product_id, group_id, min_selections, max_selections
                ) VALUES ($1, $2, $3, $4)
                "#,
                    product.id,
                    group.group_id,
                    group.min_selections,
                    group.max_selections
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Insert extras groups (if provided)
        if let Some(extras_groups) = req.extras_groups {
            for group in extras_groups {
                sqlx::query!(
                    r#"
                INSERT INTO product_extras_groups (
                    product_id, group_id
                ) VALUES ($1, $2)
                "#,
                    product.id,
                    group.group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Commit the transaction
        tx.commit().await?;

        info!("Product created: {}", product.id);
        Ok(product)
    }

    pub async fn update_product(
        db: &PgPool,
        product_id: i32,
        store_id: OtherUuid,
        user_id: OtherUuid,
        req: UpdateProductRequest,
        notification_service: Arc<NotificationService>,
        product_like_service: Arc<ProductLikeService>,
    ) -> Result<Product, AppError> {
        // Check if product exists and belongs to the store
        let existing_product = sqlx::query_as!(
        Product,
        "SELECT id, store_id as \"store_id: OtherUuid\", product_name, price, category_id, status, quantity, description, needs_typesense_sync, last_synced_at, created_at, updated_at,
         approval_status, approval_reason, approved_by, approved_at
         FROM products 
         WHERE id = $1 AND store_id = $2",
        product_id,
        store_id
    )
    .fetch_optional(db)
    .await?;

        let existing_product = match existing_product {
            Some(p) => p,
            None => {
                return Err(AppError::NotFoundError(
                    "Product not found or does not belong to this store".to_string(),
                ));
            }
        };

        let old_price = existing_product.price;
        let old_status = existing_product.status.clone();

        // Validate category if provided
        if let Some(category_id) = req.category_id {
            let category_exists = sqlx::query_scalar!(
                "SELECT EXISTS(SELECT 1 FROM user_categories WHERE id = $1 AND user_id = $2)",
                category_id,
                user_id
            )
            .fetch_one(db)
            .await?;

            if !category_exists.unwrap_or(false) {
                return Err(AppError::NotFoundError(
                    "Category not found or does not belong to user".to_string(),
                ));
            }
        }

        // Validate status if provided
        if let Some(status) = &req.status {
            let status = status.trim();
            if status != "Available" && status != "Out of stock" {
                return Err(AppError::BadRequestError(
                    "Invalid product status. Must be 'Available' or 'Out of stock'".to_string(),
                ));
            }
        }

        // Validate quantity if provided
        if let Some(quantity) = req.quantity {
            if quantity < 0 {
                return Err(AppError::BadRequestError(
                    "Quantity must be greater than or equal to 0".to_string(),
                ));
            }
            // If quantity is 0 and status is not explicitly set to "Out of stock", update status
            if quantity == 0 && req.status.is_none() {
                // We'll handle this in the UPDATE query by setting status based on quantity
            }
        }

        // Validate complimentary groups if provided
        if let Some(comp_groups) = &req.complimentary_groups {
            for group in comp_groups {
                // Check that the group exists
                let group_exists =
                    sqlx::query!("SELECT id FROM groups WHERE id = $1", group.group_id)
                        .fetch_optional(db)
                        .await?;

                if group_exists.is_none() {
                    return Err(AppError::NotFoundError(format!(
                        "Group with ID {} not found",
                        group.group_id
                    )));
                }

                // Check that min <= max
                if group.min_selections > group.max_selections {
                    return Err(AppError::BadRequestError(format!(
                        "Minimum selections ({}) cannot be greater than maximum selections ({})",
                        group.min_selections, group.max_selections
                    )));
                }
            }
        }

        // Validate extras groups if provided
        if let Some(extras_groups) = &req.extras_groups {
            for group in extras_groups {
                // Check that the group exists
                let group_exists =
                    sqlx::query!("SELECT id FROM groups WHERE id = $1", group.group_id)
                        .fetch_optional(db)
                        .await?;

                if group_exists.is_none() {
                    return Err(AppError::NotFoundError(format!(
                        "Group with ID {} not found",
                        group.group_id
                    )));
                }
            }
        }

        let mut tx = db.begin().await?;

        // Update product fields
        let product = sqlx::query_as!(
        Product,
        r#"
        UPDATE products SET
            product_name = COALESCE($1, product_name),
            price = COALESCE($2, price),
            category_id = COALESCE($3, category_id),
            status = CASE 
                WHEN $5::integer IS NOT NULL AND $5::integer = 0 THEN 'Out of stock'
                WHEN $5::integer IS NOT NULL AND $5::integer > 0 AND status = 'Out of stock' THEN 'Available'
                ELSE COALESCE($4, status)
            END,
            quantity = COALESCE($5::integer, quantity),
            description = CASE WHEN $6::text IS NULL THEN description ELSE $6 END,
            updated_at = NOW()
        WHERE id = $7 AND store_id = $8
        RETURNING id, store_id as "store_id: OtherUuid", product_name, price, category_id, 
                  status, quantity, description, created_at, updated_at, needs_typesense_sync, last_synced_at,
                  approval_status, approval_reason, approved_by, approved_at
        "#,
        req.product_name,
        req.price as Option<f64>,
        req.category_id,
        req.status,
        req.quantity as Option<i32>,
        req.description,
        product_id,
        store_id
    )
    .fetch_one(&mut *tx)
    .await?;

        // Update complimentary groups if provided
        if let Some(comp_groups) = req.complimentary_groups {
            // Delete existing complimentary groups
            sqlx::query!(
                "DELETE FROM product_complimentary_groups WHERE product_id = $1",
                product_id
            )
            .execute(&mut *tx)
            .await?;

            // Insert new complimentary groups
            for group in comp_groups {
                sqlx::query!(
                    r#"
                INSERT INTO product_complimentary_groups (
                    product_id, group_id, min_selections, max_selections
                ) VALUES ($1, $2, $3, $4)
                "#,
                    product_id,
                    group.group_id,
                    group.min_selections,
                    group.max_selections
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Update extras groups if provided
        if let Some(extras_groups) = req.extras_groups {
            // Delete existing extras groups
            sqlx::query!(
                "DELETE FROM product_extras_groups WHERE product_id = $1",
                product_id
            )
            .execute(&mut *tx)
            .await?;

            // Insert new extras groups
            for group in extras_groups {
                sqlx::query!(
                    r#"
                INSERT INTO product_extras_groups (
                    product_id, group_id
                ) VALUES ($1, $2)
                "#,
                    product_id,
                    group.group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Remove specified images
        if let Some(remove_images) = &req.remove_images {
            if !remove_images.is_empty() {
                sqlx::query!(
                    "DELETE FROM product_images WHERE product_id = $1 AND image_id = ANY($2)",
                    product_id,
                    remove_images
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Add new images
        if let Some(add_images) = &req.add_images {
            if !add_images.is_empty() {
                // Get current maximum display_order
                let max_display_order = sqlx::query!(
                    "SELECT COALESCE(MAX(display_order), -1) as max_order 
                 FROM product_images 
                 WHERE product_id = $1",
                    product_id
                )
                .fetch_one(&mut *tx)
                .await?
                .max_order
                .unwrap_or(-1);

                // Filter out images that already exist for this product
                let existing_image_ids = sqlx::query_scalar::<_, String>(
                    "SELECT image_id 
                 FROM product_images 
                 WHERE product_id = $1 AND image_id = ANY($2)",
                )
                .bind(product_id)
                .bind(add_images)
                .fetch_all(&mut *tx)
                .await?;

                let new_images_only: Vec<&String> = add_images
                    .iter()
                    .filter(|id| !existing_image_ids.contains(id))
                    .collect();

                if !new_images_only.is_empty() {
                    let mut query_builder = QueryBuilder::new(
                        "INSERT INTO product_images (product_id, image_id, display_order) VALUES ",
                    );
                    for (i, image_id) in new_images_only.iter().enumerate() {
                        if i > 0 {
                            query_builder.push(", ");
                        }
                        query_builder.push("(");
                        query_builder.push_bind(product_id);
                        query_builder.push(", ");
                        query_builder.push_bind((*image_id).clone());
                        query_builder.push(", ");
                        query_builder.push_bind(max_display_order + 1 + i as i32);
                        query_builder.push(")");
                    }
                    query_builder.build().execute(&mut *tx).await?;
                }
            }
        }

        tx.commit().await?;

        // --- Post-Update Notification logic ---
        let new_price = product.price;
        let new_status = product.status.clone();
        let product_name = product.product_name.clone();

        // 1. Check for Price Drop
        let is_price_drop = new_price < old_price;
        // 2. Check for Restock
        let is_restock = old_status == "Out of stock" && new_status == "Available";

        if is_price_drop || is_restock {
            let notification_service = notification_service.clone();
            let product_like_service = product_like_service.clone();
            let product_id = product.id;
            let product_name = product_name.clone();

            tokio::spawn(async move {
                // Get all users who liked this product
                match product_like_service.get_product_liker_ids(product_id).await {
                    Ok(user_ids) => {
                        for user_id in user_ids {
                            let (title, message) = if is_price_drop && is_restock {
                                ("Product Price Drop & Restock".to_string(), format!("Great news! {} is back in stock and the price has dropped to ₦{:.2}!", product_name, new_price))
                            } else if is_price_drop {
                                (
                                    "Price Drop Alert".to_string(),
                                    format!(
                                        "The price of {} has dropped to ₦{:.2}!",
                                        product_name, new_price
                                    ),
                                )
                            } else {
                                (
                                    "Back in Stock".to_string(),
                                    format!("Good news! {} is back in stock!", product_name),
                                )
                            };

                            let notification_request = NotificationCreateRequest {
                                user_id,
                                store_id: None,
                                notification_type: "PRODUCT_UPDATE".to_string(),
                                title,
                                message,
                                metadata: Some(json!({
                                    "product_id": product_id,
                                    "product_name": product_name,
                                    "new_price": new_price,
                                    "event_type": if is_price_drop && is_restock { "both" } else if is_price_drop { "price_drop" } else { "restock" }
                                })),
                            };

                            let _ = notification_service
                                .create_notification(notification_request)
                                .await;
                        }
                    }
                    Err(e) => {
                        tracing::error!(
                            "Failed to fetch likers for product update notification: {}",
                            e
                        );
                    }
                }
            });
        }

        info!("Product updated: {}", product.id);
        Ok(product)
    }

    pub async fn delete_product(
        db: &PgPool,
        product_id: i32,
        store_id: OtherUuid,
    ) -> Result<PgQueryResult, AppError> {
        // Check if product exists and belongs to the store
        let product = sqlx::query_as!(
            Product,
            "SELECT id, store_id as \"store_id: OtherUuid\", product_name, price, category_id, status, quantity, description, last_synced_at, needs_typesense_sync, created_at, updated_at,
             approval_status, approval_reason, approved_by, approved_at
             FROM products WHERE id = $1 AND store_id = $2",
            product_id,
            store_id
        )
        .fetch_optional(db)
        .await?;

        if product.is_none() {
            return Err(AppError::NotFoundError("Product not found".to_string()));
        }

        let result = sqlx::query!(
            "DELETE FROM products WHERE id = $1 AND store_id = $2",
            product_id,
            store_id
        )
        .execute(db)
        .await?;

        info!("Product deleted: {}", product_id);
        Ok(result)
    }

    pub async fn get_product(db: &PgPool, product_id: i32) -> Result<ProductResponse, AppError> {
        let product = sqlx::query_as!(
            ProductWithCategory,
            r#"
            SELECT 
                p.id,
                p.store_id,
                p.product_name,
                p.price::float8 AS price,
                p.category_id,
                p.status,
                p.quantity,
                p.description,
                p.created_at,
                p.updated_at,
                uc.name AS category_name,
                COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                st.logo_image_id AS store_logo_image_id
            FROM products p
            JOIN user_categories uc ON p.category_id = uc.id
            LEFT JOIN stores st ON p.store_id = st.id
            LEFT JOIN (
                SELECT CAST(s.id AS TEXT) AS store_id_str,
                       CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                FROM stores s
                JOIN users u ON s.owner_id = u.id
                LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
            ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
            WHERE p.id = $1
            "#,
            product_id
        )
        .fetch_optional(db)
        .await?;

        if let Some(p) = product {
            let config = crate::config::Config::from_env();
            let cloudflare_service = CloudflareService::new(config.clone());
            let store_logo_url = p.store_logo_image_id.as_ref()
                .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

            // Fetch groups for this product
            let groups_map = Self::fetch_product_groups(db, &[p.id]).await?;
            let (complimentary_groups, extras_groups) = groups_map
                .get(&p.id)
                .cloned()
                .unwrap_or((Vec::new(), Vec::new()));
            let product_response = ProductResponse {
                id: p.id,
                store_id: p.store_id,
                store_name: p.store_name,
                store_logo_url,
                product_name: p.product_name,
                price: p.price,
                category_id: p.category_id,
                category_name: p.category_name,
                status: p.status,
                quantity: p.quantity,
                description: p.description,
                complimentary_groups,
                extras_groups,
                created_at: p.created_at,
                updated_at: p.updated_at,
            };
            Ok(product_response)
        } else {
            Err(AppError::NotFoundError(
                "Product not found or belongs to a non-verified store".to_string(),
            ))
        }
    }

    /// Get a single product with its images (used by ProductSentInCall so WebSocket payload has image URLs)
    pub async fn get_product_with_images(
        db: &PgPool,
        product_id: i32,
    ) -> Result<ProductWithImagesResponse, AppError> {
        let product = sqlx::query_as!(
            ProductWithCategory,
            r#"
            SELECT 
                p.id,
                p.store_id,
                p.product_name,
                p.price::float8 AS price,
                p.category_id,
                p.status,
                p.quantity,
                p.description,
                p.created_at,
                p.updated_at,
                uc.name AS category_name,
                COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                st.logo_image_id AS store_logo_image_id
            FROM products p
            JOIN user_categories uc ON p.category_id = uc.id
            LEFT JOIN stores st ON p.store_id = st.id
            WHERE p.id = $1
            "#,
            product_id
        )
        .fetch_optional(db)
        .await?;

        if let Some(p) = product {
            let config = crate::config::Config::from_env();
            let cloudflare_service = CloudflareService::new(config.clone());
            let store_logo_url = p.store_logo_image_id.as_ref()
                .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

            // Fetch groups for this product
            let groups_map = Self::fetch_product_groups(db, &[p.id]).await?;
            let (complimentary_groups, extras_groups) = groups_map
                .get(&p.id)
                .cloned()
                .unwrap_or((Vec::new(), Vec::new()));

            // Fetch images for this product
            let images_map =
                Self::fetch_product_images(db, &[p.id], &cloudflare_service).await?;
            let images = images_map.get(&p.id).cloned().unwrap_or_default();

            let product_response = ProductResponse {
                id: p.id,
                store_id: p.store_id,
                store_name: p.store_name,
                store_logo_url,
                product_name: p.product_name,
                price: p.price,
                category_id: p.category_id,
                category_name: p.category_name,
                status: p.status,
                quantity: p.quantity,
                description: p.description,
                complimentary_groups,
                extras_groups,
                created_at: p.created_at,
                updated_at: p.updated_at,
            };

            Ok(ProductWithImagesResponse {
                product: product_response,
                images,
            })
        } else {
            Err(AppError::NotFoundError(
                "Product not found or belongs to a non-verified store".to_string(),
            ))
        }
    }

    pub async fn get_store_products(
        db: &PgPool,
        store_id: OtherUuid,
        page: i64,
        limit: i64,
        category_id: Option<i32>,
    ) -> Result<ProductsWithImagesListResponse, AppError> {
        let offset = (page - 1) * limit;
        // Query products
        let products = if let Some(cat_id) = category_id {
            sqlx::query_as!(
                ProductWithCategory,
                r#"
                SELECT
                    p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price as "price!",
                    p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                    uc.name as category_name,
                    COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                    st.logo_image_id AS store_logo_image_id
                FROM products p
                JOIN user_categories uc ON p.category_id = uc.id
                LEFT JOIN stores st ON p.store_id = st.id
                WHERE p.store_id = $1 AND p.category_id = $2
                ORDER BY p.created_at DESC
                LIMIT $3 OFFSET $4
                "#,
                store_id,
                cat_id,
                limit,
                offset
            )
            .fetch_all(db)
            .await?
        } else {
            sqlx::query_as!(
                ProductWithCategory,
                r#"
                SELECT
                    p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price as "price!",
                    p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                    uc.name as category_name,
                    COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                    st.logo_image_id AS store_logo_image_id
                FROM products p
                JOIN user_categories uc ON p.category_id = uc.id
                LEFT JOIN stores st ON p.store_id = st.id
                WHERE p.store_id = $1
                ORDER BY p.created_at DESC
                LIMIT $2 OFFSET $3
                "#,
                store_id,
                limit,
                offset
            )
            .fetch_all(db)
            .await?
        };
        // Count total products
        let total = if let Some(cat_id) = category_id {
            sqlx::query!(
                "SELECT COUNT(*) as count FROM products WHERE store_id = $1 AND category_id = $2",
                store_id,
                cat_id
            )
            .fetch_one(db)
            .await?
            .count
            .unwrap_or(0)
        } else {
            sqlx::query!(
                "SELECT COUNT(*) as count FROM products WHERE store_id = $1",
                store_id
            )
            .fetch_one(db)
            .await?
            .count
            .unwrap_or(0)
        };

        // Get the Cloudflare service to generate image URLs
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config.clone());

        // Fetch images for all products in one query with streaming
        let product_ids: Vec<i32> = products.iter().map(|p| p.id).collect();
        let mut images_map: HashMap<i32, Vec<ProductImageDetails>> = HashMap::new();
        if !product_ids.is_empty() {
            let mut stream = sqlx::query!(
                r#"
                SELECT 
                    product_id,
                    json_agg(
                        json_build_object(
                            'image_id', image_id,
                            'display_order', display_order
                        ) ORDER BY display_order
                    ) as images
                FROM product_images
                WHERE product_id = ANY($1)
                GROUP BY product_id
                "#,
                &product_ids
            )
            .fetch(db);

            while let Some(row) = stream.next().await {
                let row = row?;
                let images: Vec<serde_json::Value> = match row.images {
                    Some(serde_json::Value::Array(arr)) => arr,
                    _ => Vec::new(),
                };
                let image_details: Vec<ProductImageDetails> = images
                    .into_iter()
                    .map(|img| {
                        let image_id = img["image_id"].as_str().unwrap().to_string();
                        let image_url = cloudflare_service.get_image_url(&image_id);
                        ProductImageDetails {
                            id: image_id.clone(),
                            url: image_url,
                            filename: format!("product_image_{}.jpg", image_id),
                        }
                    })
                    .collect();
                images_map.insert(row.product_id, image_details);
            }
        }

        // Fetch groups for all products in one go
        let groups_map = Self::fetch_product_groups(db, &product_ids).await?;

        // Create product responses
        let product_responses = products
            .into_iter()
            .map(|p| {
                let (complimentary_groups, extras_groups) = groups_map
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_else(|| (Vec::new(), Vec::new()));
                let images = images_map.get(&p.id).cloned().unwrap_or_default();
                let store_logo_url = p.store_logo_image_id.as_ref()
                    .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));
                ProductWithImagesResponse {
                    product: ProductResponse {
                        id: p.id,
                        store_id: p.store_id,
                        store_name: p.store_name,
                        store_logo_url,
                        product_name: p.product_name,
                        price: p.price,
                        category_id: p.category_id,
                        category_name: p.category_name,
                        status: p.status,
                        quantity: p.quantity,
                        description: p.description,
                        complimentary_groups,
                        extras_groups,
                        created_at: p.created_at,
                        updated_at: p.updated_at,
                    },
                    images,
                }
            })
            .collect::<Vec<ProductWithImagesResponse>>();

        Ok(ProductsWithImagesListResponse {
            products: product_responses,
            total,
            page,
            limit,
        })
    }

    pub async fn get_categories(db: &PgPool) -> Result<CategoriesListResponse, AppError> {
        let categories = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE is_active = true ORDER BY name"
        )
        .fetch_all(db)
        .await?;

        // Get config to generate icon URLs
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let category_responses: Vec<CategoryResponse> = categories
            .into_iter()
            .map(|c| {
                let icon_url = c
                    .icon
                    .as_ref()
                    .map(|id| format!("{}/{}/public", delivery_url, id));

                CategoryResponse {
                    id: c.id,
                    name: c.name,
                    description: c.description,
                    icon: c.icon,
                    icon_url,
                    is_active: c.is_active,
                    created_at: c.created_at,
                    updated_at: c.updated_at,
                }
            })
            .collect();

        let total = category_responses.len() as i64;
        Ok(CategoriesListResponse {
            categories: category_responses,
            total,
        })
    }

    /// Search products by category - supports public search across all stores
    /// Only shows products from KYC-verified sellers
    pub async fn search_products_by_category(
        db: &PgPool,
        category_id: i32,
        page: i64,
        limit: i64,
        keyword: Option<String>,
    ) -> Result<ProductsListResponse, AppError> {
        let offset = (page - 1) * limit;
        // Base query components
        let mut base_query = String::from(
            "SELECT 
                p.id,
                p.store_id,
                p.product_name,
                p.price::float8 AS price,
                p.category_id,
                p.status,
                p.quantity,
                p.description,
                p.created_at,
                p.updated_at,
                uc.name AS category_name,
                COALESCE(st.name, 'Unknown Store') AS store_name,
                st.logo_image_id AS store_logo_image_id
             FROM products p
             JOIN user_categories uc ON p.category_id = uc.id
             LEFT JOIN stores st ON p.store_id = st.id
             LEFT JOIN (
                 SELECT CAST(s.id AS TEXT) AS store_id_str,
                        CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                 FROM stores s
                 JOIN users u ON s.owner_id = u.id
                 LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
             ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
             WHERE store_check.is_kyc_verified = true",
        );

        // Add category filter if specified
        if category_id > 0 {
            base_query.push_str(" AND p.category_id = $1");
        }

        // Add keyword search if provided
        if keyword.is_some() {
            if category_id > 0 {
                base_query.push_str(" AND (p.product_name ILIKE $4 OR p.description ILIKE $4)");
            } else {
                base_query.push_str(" AND (p.product_name ILIKE $3 OR p.description ILIKE $3)");
            }
        }

        // Add order by and pagination
        if category_id > 0 {
            base_query.push_str(" ORDER BY p.created_at DESC LIMIT $2 OFFSET $3");
        } else {
            base_query.push_str(" ORDER BY p.created_at DESC LIMIT $1 OFFSET $2");
        }

        // Execute the query with or without keyword
        let products = if category_id > 0 {
            if let Some(search_term) = &keyword {
                let search_pattern = format!("%{}%", search_term);
                sqlx::query_as::<_, ProductWithCategory>(&base_query)
                    .bind(category_id)
                    .bind(limit)
                    .bind(offset)
                    .bind(search_pattern)
                    .fetch_all(db)
                    .await?
            } else {
                sqlx::query_as::<_, ProductWithCategory>(&base_query)
                    .bind(category_id)
                    .bind(limit)
                    .bind(offset)
                    .fetch_all(db)
                    .await?
            }
        } else {
            if let Some(search_term) = &keyword {
                let search_pattern = format!("%{}%", search_term);
                sqlx::query_as::<_, ProductWithCategory>(&base_query)
                    .bind(limit)
                    .bind(offset)
                    .bind(search_pattern)
                    .fetch_all(db)
                    .await?
            } else {
                sqlx::query_as::<_, ProductWithCategory>(&base_query)
                    .bind(limit)
                    .bind(offset)
                    .fetch_all(db)
                    .await?
            }
        };

        // Count total products matching this query (with KYC verification)
        let total = if category_id > 0 {
            if let Some(search_term) = &keyword {
                let search_pattern = format!("%{}%", search_term);
                sqlx::query!(
                    r#"
                    SELECT COUNT(*) as count
                    FROM products p
                    LEFT JOIN (
                        SELECT CAST(s.id AS TEXT) AS store_id_str,
                               CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                        FROM stores s
                        JOIN users u ON s.owner_id = u.id
                        LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
                    ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
                    WHERE store_check.is_kyc_verified = true
                    AND p.category_id = $1
                    AND (p.product_name ILIKE $2 OR p.description ILIKE $2)
                    "#,
                    category_id,
                    search_pattern
                )
                .fetch_one(db)
                .await?
                .count
                .unwrap_or(0)
            } else {
                sqlx::query!(
                    r#"
                    SELECT COUNT(*) as count
                    FROM products p
                    LEFT JOIN (
                        SELECT CAST(s.id AS TEXT) AS store_id_str,
                               CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                        FROM stores s
                        JOIN users u ON s.owner_id = u.id
                        LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
                    ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
                    WHERE store_check.is_kyc_verified = true
                    AND p.category_id = $1
                    "#,
                    category_id
                )
                .fetch_one(db)
                .await?
                .count
                .unwrap_or(0)
            }
        } else {
            if let Some(search_term) = &keyword {
                let search_pattern = format!("%{}%", search_term);
                sqlx::query!(
                    r#"
                    SELECT COUNT(*) as count
                    FROM products p
                    LEFT JOIN (
                        SELECT CAST(s.id AS TEXT) AS store_id_str,
                               CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                        FROM stores s
                        JOIN users u ON s.owner_id = u.id
                        LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
                    ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
                    WHERE store_check.is_kyc_verified = true
                    AND (p.product_name ILIKE $1 OR p.description ILIKE $1)
                    "#,
                    search_pattern
                )
                .fetch_one(db)
                .await?
                .count
                .unwrap_or(0)
            } else {
                sqlx::query!(
                    r#"
                    SELECT COUNT(*) as count
                    FROM products p
                    LEFT JOIN (
                        SELECT CAST(s.id AS TEXT) AS store_id_str,
                               CASE WHEN kv.status = 'Verified' THEN true ELSE false END AS is_kyc_verified
                        FROM stores s
                        JOIN users u ON s.owner_id = u.id
                        LEFT JOIN kyc_verifications kv ON u.id = kv.user_id
                    ) AS store_check ON CAST(p.store_id AS TEXT) = store_check.store_id_str
                    WHERE store_check.is_kyc_verified = true
                    "#
                )
                .fetch_one(db)
                .await?
                .count
                .unwrap_or(0)
            }
        };

        // Get the Cloudflare service to generate image URLs
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config.clone());

        // Fetch groups for all products in one go
        let product_ids: Vec<i32> = products.iter().map(|p| p.id).collect();
        let groups_map = Self::fetch_product_groups(db, &product_ids).await?;

        // Create product responses
        let product_responses = products
            .into_iter()
            .map(|p| {
                let (complimentary_groups, extras_groups) = groups_map
                    .get(&p.id)
                    .cloned()
                    .unwrap_or((Vec::new(), Vec::new()));
                let store_logo_url = p.store_logo_image_id.as_ref()
                    .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

                ProductResponse {
                    id: p.id,
                    store_id: p.store_id,
                    store_name: p.store_name,
                    store_logo_url,
                    product_name: p.product_name,
                    price: p.price,
                    category_id: p.category_id,
                    category_name: p.category_name,
                    status: p.status,
                    quantity: p.quantity,
                    description: p.description,
                    complimentary_groups,
                    extras_groups,
                    created_at: p.created_at,
                    updated_at: p.updated_at,
                }
            })
            .collect();

        Ok(ProductsListResponse {
            products: product_responses,
            total,
            page,
            limit,
        })
    }

    /// Create a new product category
    pub async fn create_category(
        db: &PgPool,
        request: CreateCategoryRequest,
    ) -> Result<ProductCategory, AppError> {
        // Check if category with this name already exists
        let existing_category = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE LOWER(name) = LOWER($1)",
            request.name
        )
        .fetch_optional(db)
        .await?;

        if let Some(_category) = existing_category {
            return Err(AppError::BadRequestError(format!(
                "Category '{}' already exists",
                request.name
            )));
        }

        // Create new category
        let category = sqlx::query_as!(
            ProductCategory,
            "INSERT INTO product_categories (name, description, icon, is_active) VALUES ($1, $2, $3, $4) RETURNING id, name, description, icon, is_active, created_at, updated_at",
            request.name,
            request.description,
            request.icon,
            true
        )
        .fetch_one(db)
        .await?;

        info!(
            "New category created: {} (ID: {})",
            category.name, category.id
        );
        Ok(category)
    }

    /// Update an existing product category
    pub async fn update_category(
        db: &PgPool,
        category_id: i32,
        request: UpdateCategoryRequest,
    ) -> Result<ProductCategory, AppError> {
        // Check if category exists
        let existing_category = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE id = $1",
            category_id
        )
        .fetch_optional(db)
        .await?;

        if existing_category.is_none() {
            return Err(AppError::NotFoundError("Category not found".to_string()));
        }

        // Check if another category with this name already exists (excluding current category)
        if let Some(ref name) = request.name {
            let existing_name_category = sqlx::query_as!(
                ProductCategory,
                "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE LOWER(name) = LOWER($1) AND id != $2",
                name,
                category_id
            )
            .fetch_optional(db)
            .await?;

            if let Some(_category) = existing_name_category {
                return Err(AppError::BadRequestError(format!(
                    "Category '{}' already exists",
                    name
                )));
            }
        }

        // Update category
        let category = sqlx::query_as!(
            ProductCategory,
            "UPDATE product_categories SET 
                name = COALESCE($2, name),
                description = COALESCE($3, description),
                icon = COALESCE($4, icon),
                is_active = COALESCE($5, is_active),
                updated_at = CURRENT_TIMESTAMP
            WHERE id = $1 
            RETURNING id, name, description, icon, is_active, created_at, updated_at",
            category_id,
            request.name,
            request.description,
            request.icon,
            request.is_active
        )
        .fetch_one(db)
        .await?;

        info!("Category updated: {} (ID: {})", category.name, category.id);
        Ok(category)
    }

    /// Soft delete a product category (set is_active to false)
    pub async fn delete_category(db: &PgPool, category_id: i32) -> Result<(), AppError> {
        // Check if category exists
        let existing_category = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE id = $1",
            category_id
        )
        .fetch_optional(db)
        .await?;

        if existing_category.is_none() {
            return Err(AppError::NotFoundError("Category not found".to_string()));
        }

        // Check if any products are using this category
        let product_count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM products WHERE category_id = $1",
            category_id
        )
        .fetch_one(db)
        .await?;

        if let Some(count) = product_count {
            if count > 0 {
                return Err(AppError::BadRequestError(
                    "Cannot delete category that is being used by products".to_string(),
                ));
            }
        }

        // Soft delete the category
        sqlx::query!(
            "UPDATE product_categories SET is_active = false, updated_at = CURRENT_TIMESTAMP WHERE id = $1",
            category_id
        )
        .execute(db)
        .await?;

        info!("Category soft deleted (ID: {})", category_id);
        Ok(())
    }

    /// Get a single category by ID
    pub async fn get_category_by_id(
        db: &PgPool,
        category_id: i32,
    ) -> Result<ProductCategory, AppError> {
        let category = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE id = $1",
            category_id
        )
        .fetch_optional(db)
        .await?;

        match category {
            Some(category) => Ok(category),
            None => Err(AppError::NotFoundError("Category not found".to_string())),
        }
    }

    /// Get products by category with store-specific filtering
    pub async fn get_products_by_store_category(
        db: &PgPool,
        store_id: uuid::Uuid,
        category_id: i32,
        page: i64,
        limit: i64,
    ) -> Result<ProductsListResponse, AppError> {
        let offset = (page - 1) * limit;

        // Verify the category exists in user_categories
        let category_available = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
                SELECT 1 FROM user_categories 
                WHERE id = $1
            )",
        )
        .bind(category_id)
        .fetch_one(db)
        .await?;

        if !category_available {
            return Err(AppError::NotFoundError(
                "Category not available for this store".to_string(),
            ));
        }

        // Get products for this store and category
        let products = sqlx::query_as!(
            ProductWithCategory,
            r#"SELECT 
                p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price, 
                p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                uc.name as category_name,
                COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                st.logo_image_id AS store_logo_image_id
               FROM products p
               JOIN user_categories uc ON p.category_id = uc.id
               LEFT JOIN stores st ON p.store_id = st.id
               WHERE p.store_id = $1 AND p.category_id = $2
               ORDER BY p.created_at DESC
               LIMIT $3 OFFSET $4"#,
            store_id,
            category_id,
            limit,
            offset
        )
        .fetch_all(db)
        .await?;

        // Get total count
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM products WHERE store_id = $1 AND category_id = $2",
            store_id,
            category_id
        )
        .fetch_one(db)
        .await?
        .unwrap_or(0);

        // Convert to ProductResponse
        let config = crate::config::Config::from_env();
        let product_responses: Vec<ProductResponse> = products
            .into_iter()
            .map(|p| {
                let store_logo_url = p.store_logo_image_id.as_ref()
                    .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));
                ProductResponse {
                    id: p.id,
                    store_id: p.store_id,
                    store_name: p.store_name,
                    store_logo_url,
                    product_name: p.product_name,
                    price: p.price,
                    category_id: p.category_id,
                    category_name: p.category_name,
                    status: p.status,
                    quantity: p.quantity,
                    description: p.description,
                    complimentary_groups: Vec::new(), // Simplified for this method
                    extras_groups: Vec::new(),
                    created_at: p.created_at,
                    updated_at: p.updated_at,
                }
            })
            .collect();

        Ok(ProductsListResponse {
            products: product_responses,
            total,
            page,
            limit,
        })
    }

    /// Add a label to an existing category (admin only)
    pub async fn add_category_label(
        db: &PgPool,
        category_id: i32,
        label: String,
    ) -> Result<CategoryLabel, AppError> {
        // Verify the category exists
        let category = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE id = $1",
            category_id
        )
        .fetch_optional(db)
        .await?;

        // Return error if category doesn't exist
        if category.is_none() {
            return Err(AppError::NotFoundError(format!(
                "Category with ID {} not found",
                category_id
            )));
        }

        // Check if this label already exists for this category
        let existing_label = sqlx::query_as!(
            CategoryLabel,
            "SELECT * FROM category_labels WHERE category_id = $1 AND LOWER(label) = LOWER($2)",
            category_id,
            label
        )
        .fetch_optional(db)
        .await?;

        if let Some(lbl) = existing_label {
            return Err(AppError::BadRequestError(format!(
                "Label '{}' already exists for this category",
                lbl.label
            )));
        }

        // Add the label
        let label_record = sqlx::query_as!(
            CategoryLabel,
            "INSERT INTO category_labels (category_id, label) VALUES ($1, $2) RETURNING *",
            category_id,
            label
        )
        .fetch_one(db)
        .await?;

        info!(
            "New label added: {} to category ID: {}",
            label_record.label, category_id
        );
        Ok(label_record)
    }

    /// Get all categories with their labels (admin endpoint)
    pub async fn get_categories_with_labels(
        db: &PgPool,
    ) -> Result<Vec<CategoryWithLabels>, AppError> {
        // Get all categories
        let categories = sqlx::query_as!(
            ProductCategory,
            "SELECT id, name, description, icon, is_active, created_at, updated_at FROM product_categories WHERE is_active = true ORDER BY name"
        )
        .fetch_all(db)
        .await?;

        // For each category, get its labels
        let mut result = Vec::new();

        for category in categories {
            let labels = sqlx::query_as!(
                CategoryLabel,
                "SELECT * FROM category_labels WHERE category_id = $1 ORDER BY label",
                category.id
            )
            .fetch_all(db)
            .await?;

            let label_strings = labels.iter().map(|l| l.label.clone()).collect();

            result.push(CategoryWithLabels {
                id: category.id,
                name: category.name,
                description: category.description,
                labels: label_strings,
                created_at: category.created_at,
                updated_at: category.updated_at,
            });
        }

        Ok(result)
    }

    /// Get all products for Typesense synchronization
    pub async fn get_all_products(db: &PgPool) -> Result<Vec<Product>, AppError> {
        let products = sqlx::query_as!(
            Product,
            "SELECT id, store_id as \"store_id: uuid::Uuid\", product_name, price, category_id, status, quantity, description, created_at, needs_typesense_sync, last_synced_at, updated_at,
             approval_status, approval_reason, approved_by, approved_at
             FROM products WHERE status = 'Available' ORDER BY created_at DESC"
        )
        .fetch_all(db)
        .await?;

        Ok(products)
    }

    pub async fn remove_product_images(
        db: &PgPool,
        product_id: i32,
        store_id: OtherUuid,
        req: RemoveProductImagesRequest,
    ) -> Result<RemoveProductImagesResponse, AppError> {
        // First, verify the product exists and belongs to the store
        let product = sqlx::query_as!(
            Product, "SELECT id, store_id as \"store_id: OtherUuid\", product_name, price, category_id, status, quantity, description, created_at, updated_at, needs_typesense_sync, last_synced_at,
             approval_status, approval_reason, approved_by, approved_at
             FROM products WHERE id = $1 AND store_id = $2",
            product_id, store_id
        )
        .fetch_optional(db)
        .await?;

        let product = product.ok_or(AppError::NotFoundError("Product not found".to_string()))?;

        // Get current product images
        let current_images = sqlx::query!(
            "SELECT image_id FROM product_images WHERE product_id = $1",
            product_id
        )
        .fetch_all(db)
        .await?;

        // Filter image IDs to only those that exist for this product
        let existing_image_ids: Vec<String> = current_images
            .iter()
            .map(|img| img.image_id.clone())
            .collect();

        let valid_remove_ids: Vec<String> = req
            .image_ids
            .into_iter()
            .filter(|id| existing_image_ids.contains(id))
            .collect();

        if valid_remove_ids.is_empty() {
            return Err(AppError::BadRequestError(
                "No valid image IDs provided for removal".to_string(),
            ));
        }

        // Remove the specified images from the database
        let mut tx = db.begin().await?;

        sqlx::query!(
            "DELETE FROM product_images WHERE image_id = ANY($1) AND product_id = $2",
            &valid_remove_ids,
            product_id
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        // Get remaining images after removal
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config);

        let remaining_images = sqlx::query!(
            "SELECT image_id, display_order FROM product_images WHERE product_id = $1 ORDER BY display_order",
            product_id
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|row| {
            let image_url = cloudflare_service.get_image_url(&row.image_id);
            ProductImageDetails {
                id: row.image_id.clone(),
                url: image_url,
                filename: format!("product_image_{}.jpg", row.image_id),
            }
        })
        .collect();

        Ok(RemoveProductImagesResponse {
            message: format!("Successfully removed {} image(s)", valid_remove_ids.len()),
            removed_images: valid_remove_ids,
            remaining_images,
        })
    }

    /// Get all categories (now global)
    pub async fn get_user_categories(
        db: &PgPool,
        user_id: uuid::Uuid,
    ) -> Result<Vec<CategoryResponse>, AppError> {
        // Return all active global categories from user_categories
        let categories = sqlx::query!(
            "SELECT id, name, description, icon, created_at, updated_at 
             FROM user_categories 
             ORDER BY created_at DESC"
        )
        .fetch_all(db)
        .await?;

        // Get config to generate icon URLs
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let category_responses: Vec<CategoryResponse> = categories
            .into_iter()
            .map(|category| {
                let icon_url = category
                    .icon
                    .as_ref()
                    .map(|id| format!("{}/{}/public", delivery_url, id));

                CategoryResponse {
                    id: category.id,
                    name: category.name,
                    description: category.description,
                    icon: category.icon,
                    icon_url,
                    is_active: true, // user categories are always active
                    created_at: category.created_at,
                    updated_at: category.updated_at,
                }
            })
            .collect();

        Ok(category_responses)
    }
}

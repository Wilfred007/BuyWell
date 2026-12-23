use crate::errors::AppError;
use crate::models::item::GroupBrief;
use crate::models::product::{
    CategoriesListResponse, CategoryResponse, GroupBriefWithProducts, ProductBrief,
    ProductBriefInGroup,
};
use crate::models::service::{
    CreatePackageRequest, CreateServiceRequest, RemoveServiceImagesRequest,
    RemoveServiceImagesResponse, Service, ServiceGroupInfo, ServiceImageDetails,
    ServicePackageResponse, ServiceResponse, ServiceWithImagesResponse, ServicesListResponse,
    ServicesWithImagesListResponse, UpdatePackageRequest, UpdateServiceRequest,
};
use crate::services::cloudflare_service::CloudflareService;
use bigdecimal::{BigDecimal, FromPrimitive, ToPrimitive};
use sqlx::{postgres::PgQueryResult, PgPool, QueryBuilder};
use std::collections::HashMap;
use tracing::info;
use uuid::Uuid as OtherUuid;

/// Helper function to extract image_id from Cloudflare URL
/// Expected formats:
/// - https://imagedelivery.net/account_hash/image_id/public
/// - https://imagedelivery.net/account_hash/image_id/variant_name
fn extract_image_id_from_url(url: &str) -> Option<String> {
    let parts: Vec<&str> = url.split('/').collect();
    if parts.len() >= 5 {
        // Get the second-to-last part (image_id is before /public or /variant)
        Some(parts[parts.len() - 2].to_string())
    } else {
        None
    }
}

// Internal struct for query results that include category name
#[derive(sqlx::FromRow)]
struct ServiceWithCategory {
    pub id: i32,
    pub store_id: OtherUuid,
    pub service_name: String,
    pub category_id: i32,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub base_price: Option<BigDecimal>,
    pub min_price: Option<BigDecimal>,
    pub max_price: Option<BigDecimal>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub category_name: String,
    pub store_name: String,
    pub store_logo_image_id: Option<String>,
}

pub struct ServiceService;

impl ServiceService {
    pub fn new() -> Self {
        Self
    }

    // Helper function to fetch images for multiple services
    async fn fetch_service_images(
        db: &PgPool,
        service_ids: &[i32],
        cloudflare_service: &CloudflareService,
    ) -> Result<HashMap<i32, Vec<ServiceImageDetails>>, AppError> {
        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let images = sqlx::query!(
            r#"
            SELECT service_id, image_id, image_order
            FROM service_images
            WHERE service_id = ANY($1)
            ORDER BY service_id, image_order
            "#,
            service_ids
        )
        .fetch_all(db)
        .await?;

        let mut images_map: HashMap<i32, Vec<ServiceImageDetails>> = HashMap::new();
        for image in images {
            let image_details = ServiceImageDetails {
                id: image.image_id.clone(),
                url: cloudflare_service.get_image_url(&image.image_id),
                filename: format!("service_image_{}.jpg", image.image_id),
            };

            images_map
                .entry(image.service_id)
                .or_insert_with(Vec::new)
                .push(image_details);
        }

        Ok(images_map)
    }

    // Helper function to fetch packages for multiple services
    async fn fetch_service_packages(
        db: &PgPool,
        service_ids: &[i32],
        cloudflare_service: &CloudflareService,
    ) -> Result<HashMap<i32, Vec<ServicePackageResponse>>, AppError> {
        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let packages = sqlx::query!(
            r#"
            SELECT id, service_id, package_name, package_description, package_price, 
                   package_status, image_id, created_at, updated_at
            FROM service_packages
            WHERE service_id = ANY($1)
            ORDER BY service_id, id
            "#,
            service_ids
        )
        .fetch_all(db)
        .await?;

        let mut packages_map: HashMap<i32, Vec<ServicePackageResponse>> = HashMap::new();
        for package in packages {
            let image = package
                .image_id
                .as_ref()
                .map(|image_id| ServiceImageDetails {
                    id: image_id.clone(),
                    url: cloudflare_service.get_image_url(image_id),
                    filename: format!("package_image_{}.jpg", image_id),
                });

            let image_url = image.as_ref().map(|img| img.url.clone());

            let package_response = ServicePackageResponse {
                id: package.id,
                service_id: package.service_id,
                package_name: package.package_name,
                package_description: package.package_description,
                package_price: package.package_price.to_f64().unwrap_or(0.0),
                package_status: package.package_status,
                image,
                image_url,
                created_at: package.created_at,
                updated_at: package.updated_at,
            };

            packages_map
                .entry(package.service_id)
                .or_insert_with(Vec::new)
                .push(package_response);
        }

        Ok(packages_map)
    }

    // Helper function to fetch groups for multiple services
    async fn fetch_service_groups(
        db: &PgPool,
        service_ids: &[i32],
    ) -> Result<HashMap<i32, (Vec<ServiceGroupInfo>, Vec<GroupBriefWithProducts>)>, AppError> {
        use crate::models::service::ServiceGroupInfo;

        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        // Fetch complimentary groups for all service IDs
        let complimentary_rows = sqlx::query!(
            r#"
            SELECT scg.service_id, scg.group_id, scg.min_selections, scg.max_selections, g.name, g.description
            FROM service_complimentary_groups scg
            JOIN groups g ON scg.group_id = g.id
            WHERE scg.service_id = ANY($1)
            "#,
            service_ids
        )
        .fetch_all(db)
        .await?;

        // Group complimentary groups by service_id
        let mut complimentary_map: HashMap<i32, Vec<ServiceGroupInfo>> = HashMap::new();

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

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images: vec![],
                price,
                category_name: row.category_name.unwrap(),
                status: row.status,
                description: row.description,
            };

            complimentary_group_products_map
                .entry(row.group_id)
                .or_insert_with(Vec::new)
                .push(product_brief);
        }

        // Build complimentary groups with products (converting ProductBrief to ProductBriefInGroup)
        for row in complimentary_rows {
            let products: Vec<ProductBriefInGroup> = complimentary_group_products_map
                .get(&row.group_id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(ProductBriefInGroup::from)
                .collect();

            let group_info = ServiceGroupInfo {
                group: GroupBrief {
                    id: row.group_id,
                    name: row.name,
                },
                min_selections: row.min_selections,
                max_selections: row.max_selections,
                products,
            };

            complimentary_map
                .entry(row.service_id)
                .or_insert_with(Vec::new)
                .push(group_info);
        }

        // Fetch extras groups for all service IDs
        let extras_rows = sqlx::query!(
            r#"
            SELECT seg.service_id, seg.group_id, g.name
            FROM service_extras_groups seg
            JOIN groups g ON seg.group_id = g.id
            WHERE seg.service_id = ANY($1)
            "#,
            service_ids
        )
        .fetch_all(db)
        .await?;

        // Group extras groups by service_id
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

            let product_brief = ProductBrief {
                id: row.id,
                product_name: row.product_name,
                images: vec![],
                price,
                category_name: row.category_name.unwrap(),
                status: row.status,
                description: row.description,
            };

            extras_group_products_map
                .entry(row.group_id)
                .or_insert_with(Vec::new)
                .push(product_brief);
        }

        // Build extras groups with products (converting ProductBrief to ProductBriefInGroup)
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
                .entry(row.service_id)
                .or_insert_with(Vec::new)
                .push(group_brief);
        }

        // Combine both maps
        let mut result: HashMap<i32, (Vec<ServiceGroupInfo>, Vec<GroupBriefWithProducts>)> =
            HashMap::new();
        for &service_id in service_ids {
            let complimentary = complimentary_map
                .get(&service_id)
                .cloned()
                .unwrap_or_default();
            let extras = extras_map.get(&service_id).cloned().unwrap_or_default();
            result.insert(service_id, (complimentary, extras));
        }

        Ok(result)
    }

    /// Helper method to convert a Service entity to a ServiceResponse
    pub async fn get_service_response(
        db: &PgPool,
        service: Service,
        config: &crate::config::Config,
    ) -> Result<ServiceResponse, AppError> {
        use futures::future::try_join_all;

        // Get category information from user_categories
        let category = sqlx::query!(
            "SELECT name FROM user_categories WHERE id = $1",
            service.category_id
        )
        .fetch_optional(db)
        .await?;

        let category_name = category
            .map(|cat| cat.name)
            .unwrap_or_else(|| "Unknown Category".to_string());

        // Fetch store name and logo
        let store_info = sqlx::query!(
            "SELECT name, logo_image_id FROM stores WHERE id = $1",
            service.store_id
        )
        .fetch_optional(db)
        .await?;

        let store_name: String;
        let store_logo_url: Option<String>;
        {
            let (sn, sl) = store_info
                .map(|s| {
                    let logo_url = s.logo_image_id.as_ref()
                        .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));
                    (s.name, logo_url)
                })
                .unwrap_or_else(|| ("Unknown Store".to_string(), None));
            store_name = sn;
            store_logo_url = sl;
        }

        // Get CloudflareService for image URLs
        let cloudflare_service = CloudflareService::new(config.clone());

        // Fetch complimentary groups
        let complimentary_rows = sqlx::query!(
            r#"
            SELECT scg.group_id, scg.min_selections, scg.max_selections, g.name, g.description
            FROM service_complimentary_groups scg
            JOIN groups g ON scg.group_id = g.id
            WHERE scg.service_id = $1
            "#,
            service.id
        )
        .fetch_all(db)
        .await?;

        let complimentary_groups = try_join_all(complimentary_rows.into_iter().map(|row| async move {
            // Fetch products for this group
            let products = sqlx::query!(
                r#"
                SELECT p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = $1
                "#,
                row.group_id
            )
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|product_row| {
                let price = product_row
                    .price_str
                    .expect("Price should not be NULL")
                    .parse::<f64>()
                    .map_err(|e| AppError::InternalServerError(format!("Failed to parse price: {}", e)))?;
                Ok::<_, AppError>(ProductBrief {
                    id: product_row.id,
                    product_name: product_row.product_name,
                    images: vec![], // Images can be fetched if needed
                    price,
                    category_name: product_row.category_name.unwrap(),
                    status: product_row.status,
                    description: product_row.description,
                })
            })
            .collect::<Result<Vec<ProductBrief>, AppError>>()?;

            // Convert ProductBrief to ProductBriefInGroup (images without id)
            let products_in_group: Vec<ProductBriefInGroup> = products
                .into_iter()
                .map(ProductBriefInGroup::from)
                .collect();

            Ok::<_, AppError>(ServiceGroupInfo {
                group: GroupBrief {
                    id: row.group_id,
                    name: row.name,
                },
                min_selections: row.min_selections,
                max_selections: row.max_selections,
                products: products_in_group,
            })
        }))
        .await?;

        // Fetch extras groups with products
        let extras_rows = sqlx::query!(
            r#"
            SELECT seg.group_id, g.name
            FROM service_extras_groups seg
            JOIN groups g ON seg.group_id = g.id
            WHERE seg.service_id = $1
            "#,
            service.id
        )
        .fetch_all(db)
        .await?;

        let extras_groups = try_join_all(extras_rows.into_iter().map(|row| async move {
            // Fetch products for this group
            let products = sqlx::query!(
                r#"
                SELECT p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = $1
                "#,
                row.group_id
            )
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|product_row| {
                let price = product_row
                    .price_str
                    .expect("Price should not be NULL")
                    .parse::<f64>()
                    .map_err(|e| AppError::InternalServerError(format!("Failed to parse price: {}", e)))?;
                Ok::<_, AppError>(ProductBrief {
                    id: product_row.id,
                    product_name: product_row.product_name,
                    images: vec![], // Images can be fetched if needed
                    price,
                    category_name: product_row.category_name.unwrap(),
                    status: product_row.status,
                    description: product_row.description,
                })
            })
            .collect::<Result<Vec<ProductBrief>, AppError>>()?;

            // Convert ProductBrief to ProductBriefInGroup (images without id)
            let products_in_group: Vec<ProductBriefInGroup> = products
                .into_iter()
                .map(ProductBriefInGroup::from)
                .collect();

            Ok::<_, AppError>(GroupBriefWithProducts {
                id: row.group_id,
                name: row.name,
                products: products_in_group,
            })
        }))
        .await?;

        // Fetch packages for the service
        let packages_map =
            Self::fetch_service_packages(db, &[service.id], &cloudflare_service).await?;
        let packages = packages_map.get(&service.id).cloned().unwrap_or_default();

        Ok(ServiceResponse {
            id: service.id,
            store_id: service.store_id,
            store_name,
            store_logo_url,
            service_name: service.service_name,
            category_id: service.category_id,
            category_name,
            description: service.description,
            pricing_type: service.pricing_type,
            status: service.status,
            base_price: service.base_price.as_ref().and_then(|v| v.to_f64()).unwrap_or(0.0),
            min_price: service.min_price.as_ref().and_then(|v| v.to_f64()).unwrap_or(0.0),
            max_price: service.max_price.as_ref().and_then(|p| p.to_f64()),
            packages,
            complimentary_groups,
            extras_groups,
            created_at: service.created_at,
            updated_at: service.updated_at,
        })
    }

    pub async fn create_service(
        db: &PgPool,
        store_id: OtherUuid,
        user_id: OtherUuid,
        req: CreateServiceRequest,
        package_images: Vec<String>,
        config: &crate::config::Config,
    ) -> Result<Service, AppError> {
        // Validate that the store exists and belongs to the user
        let store = sqlx::query!(
            "SELECT store_type::text as store_type FROM stores WHERE id = $1 AND owner_id = $2",
            store_id,
            user_id
        )
        .fetch_optional(db)
        .await?;

        let store = store.ok_or(AppError::NotFoundError("Store not found".to_string()))?;

        // Validate that the store is a service store
        // if store.store_type != Some("Service".to_string()) {
        //     return Err(AppError::BadRequestError("Services can only be created for Service type stores".to_string()));
        // }

        // Validate that the category exists
        let category_exists = sqlx::query!(
            "SELECT id FROM user_categories WHERE id = $1",
            req.category_id
        )
        .fetch_optional(db)
        .await?;

        if category_exists.is_none() {
            return Err(AppError::BadRequestError("Category not found".to_string()));
        }

        // Validate pricing_type
        let pricing_type = req.pricing_type.trim().to_string();
        if pricing_type != "hourly" && pricing_type != "fixed_price" && pricing_type != "range" {
            return Err(AppError::BadRequestError(
                "Invalid pricing type. Must be 'hourly', 'fixed_price', or 'range'".to_string(),
            ));
        }

        // Validate service status
        let status = req.status.trim().to_string();
        if status != "Available" && status != "Unavailable" {
            return Err(AppError::BadRequestError(
                "Invalid service status. Must be 'Available' or 'Unavailable'".to_string(),
            ));
        }

        // Start a transaction to ensure atomicity
        let mut tx = db.begin().await?;

        let service_data = sqlx::query!(
            r#"
            INSERT INTO services (store_id, service_name, category_id, description, pricing_type, status, base_price, min_price, max_price)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING id, store_id, service_name, category_id, description, pricing_type, status, created_at, updated_at, approval_status, approval_reason, approved_by, approved_at, needs_typesense_sync, last_synced_at, base_price, min_price, max_price
            "#,
            store_id,
            req.service_name,
            req.category_id,
            req.description,
            pricing_type,
            status,
            BigDecimal::from_f64(req.base_price.unwrap_or(0.0)).unwrap_or_default(),
            BigDecimal::from_f64(req.min_price.unwrap_or(0.0)).unwrap_or_default(),
            req.max_price.and_then(BigDecimal::from_f64)
        )
        .fetch_one(&mut *tx)
        .await?;

        let service = Service {
            id: service_data.id,
            store_id: service_data.store_id,
            service_name: service_data.service_name,
            category_id: service_data.category_id,
            description: service_data.description,
            pricing_type: service_data.pricing_type,
            status: service_data.status,
            base_price: service_data.base_price,
            min_price: service_data.min_price,
            max_price: service_data.max_price,
            created_at: service_data.created_at,
            updated_at: service_data.updated_at,
            needs_typesense_sync: service_data.needs_typesense_sync.unwrap_or(true),
            last_synced_at: service_data.last_synced_at,
            approval_status: service_data.approval_status,
            approval_reason: service_data.approval_reason,
            approved_by: service_data.approved_by,
            approved_at: service_data.approved_at,
        };

        // Insert complimentary groups (if provided)
        if let Some(comp_groups) = req.complimentary_groups {
            for group in comp_groups {
                sqlx::query!(
                    r#"
                    INSERT INTO service_complimentary_groups (
                        service_id, group_id, min_selections, max_selections
                    ) VALUES ($1, $2, $3, $4)
                    "#,
                    service.id,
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
                    INSERT INTO service_extras_groups (
                        service_id, group_id
                    ) VALUES ($1, $2)
                    "#,
                    service.id,
                    group.group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Insert item_image_url if provided
        if let Some(ref image_url) = req.item_image_url {
            // Extract image_id from Cloudflare URL
            // Expected format: https://.../image_id/public or https://.../image_id/variant
            if let Some(image_id) = extract_image_id_from_url(image_url) {
                sqlx::query!(
                    "INSERT INTO service_images (service_id, image_id, image_order) VALUES ($1, $2, $3)",
                    service.id,
                    image_id,
                    0 // First image
                )
                .execute(&mut *tx)
                .await?;
            } else {
                log::warn!("Could not extract image_id from item_image_url: {}", image_url);
            }
        }

        // Create packages if provided
        if let Some(packages) = req.packages {
            for (index, package) in packages.iter().enumerate() {
                let package_status = package.package_status.trim().to_string();
                if package_status != "available" && package_status != "unavailable" {
                    return Err(AppError::BadRequestError(format!(
                        "Invalid package status for package '{}'. Must be 'available' or 'unavailable'",
                        package.package_name
                    )));
                }

                let image_id = package_images.get(index).cloned();

                sqlx::query!(
                    r#"
                    INSERT INTO service_packages (
                        service_id, package_name, package_description, package_price, package_status, image_id
                    ) VALUES ($1, $2, $3, $4, $5, $6)
                    "#,
                    service.id,
                    package.package_name,
                    package.package_description,
                    BigDecimal::from_f64(package.package_price).unwrap_or_default(),
                    package_status,
                    image_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Commit the transaction
        tx.commit().await?;

        info!("Service created with ID: {}", service.id);
        Ok(service)
    }

    pub async fn update_service(
        db: &PgPool,
        service_id: i32,
        store_id: OtherUuid,
        req: UpdateServiceRequest,
        package_images: Vec<String>,
        config: &crate::config::Config,
    ) -> Result<Service, AppError> {
        // Check if service exists and belongs to the store
        let existing_service = sqlx::query!(
            "SELECT id FROM services WHERE id = $1 AND store_id = $2",
            service_id,
            store_id
        )
        .fetch_optional(db)
        .await?;

        if existing_service.is_none() {
            return Err(AppError::NotFoundError("Service not found".to_string()));
        }

        // Validate pricing_type if provided
        if let Some(ref pricing_type) = req.pricing_type {
            let pricing_type = pricing_type.trim();
            if pricing_type != "hourly" && pricing_type != "fixed_price" && pricing_type != "range" {
                return Err(AppError::BadRequestError(
                    "Invalid pricing type. Must be 'hourly', 'fixed_price', or 'range'".to_string(),
                ));
            }
        }

        // Validate category if provided
        if let Some(category_id) = req.category_id {
            let category_exists =
                sqlx::query!("SELECT id FROM user_categories WHERE id = $1", category_id)
                    .fetch_optional(db)
                    .await?;

            if category_exists.is_none() {
                return Err(AppError::BadRequestError("Category not found".to_string()));
            }
        }

        // Validate service status if provided
        if let Some(ref status) = req.status {
            let status = status.trim();
            if status != "Available" && status != "Unavailable" {
                return Err(AppError::BadRequestError(
                    "Invalid service status. Must be 'Available' or 'Unavailable'".to_string(),
                ));
            }
        }

        let mut query_builder = QueryBuilder::new("UPDATE services SET ");
        let mut has_updates = false;

        if let Some(service_name) = &req.service_name {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("service_name = ");
            query_builder.push_bind(service_name);
            has_updates = true;
        }

        if let Some(category_id) = req.category_id {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("category_id = ");
            query_builder.push_bind(category_id);
            has_updates = true;
        }

        if let Some(description) = &req.description {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("description = ");
            query_builder.push_bind(description);
            has_updates = true;
        }

        if let Some(pricing_type) = &req.pricing_type {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("pricing_type = ");
            query_builder.push_bind(pricing_type);
            has_updates = true;
        }

        if let Some(status) = &req.status {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("status = ");
            query_builder.push_bind(status);
            has_updates = true;
        }

        if let Some(base_price) = req.base_price {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("base_price = ");
            query_builder.push_bind(BigDecimal::from_f64(base_price).unwrap_or_default());
            has_updates = true;
        }

        if let Some(min_price) = req.min_price {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("min_price = ");
            query_builder.push_bind(BigDecimal::from_f64(min_price).unwrap_or_default());
            has_updates = true;
        }

        if let Some(max_price) = req.max_price {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("max_price = ");
            query_builder.push_bind(BigDecimal::from_f64(max_price));
            has_updates = true;
        }

        if !has_updates {
            return Err(AppError::BadRequestError("No fields to update".to_string()));
        }

        query_builder.push(", needs_typesense_sync = true, updated_at = NOW() WHERE id = ");
        query_builder.push_bind(service_id);
        query_builder.push(" AND store_id = ");
        query_builder.push_bind(store_id);
        query_builder.push(" RETURNING id, store_id, service_name, category_id, description, pricing_type, status, created_at, updated_at, needs_typesense_sync, last_synced_at, approval_status, approval_reason, approved_by, approved_at, base_price, min_price, max_price");

        let service = query_builder
            .build_query_as::<Service>()
            .fetch_one(db)
            .await?;

        // Handle image updates
        if let Some(remove_images) = req.remove_images {
            if !remove_images.is_empty() {
                sqlx::query!(
                    "DELETE FROM service_images WHERE service_id = $1 AND image_id = ANY($2)",
                    service_id,
                    &remove_images
                )
                .execute(db)
                .await?;
            }
        }

        if let Some(add_images) = req.add_images {
            if !add_images.is_empty() {
                // Check current image count
                let current_count = sqlx::query!(
                    "SELECT COUNT(*) as count FROM service_images WHERE service_id = $1",
                    service_id
                )
                .fetch_one(db)
                .await?;

                let new_total = current_count.count.unwrap_or(0) + add_images.len() as i64;
                if new_total > 5 {
                    return Err(AppError::BadRequestError(
                        "A service cannot have more than 5 images".to_string(),
                    ));
                }

                for (index, image_id) in add_images.iter().enumerate() {
                    sqlx::query!(
                        "INSERT INTO service_images (service_id, image_id, image_order) VALUES ($1, $2, $3)",
                        service_id,
                        image_id,
                        index as i32
                    )
                    .execute(db)
                    .await?;
                }
            }
        }

        // Update complimentary groups if provided
        if let Some(comp_groups) = req.complimentary_groups {
            // Delete existing complimentary groups
            sqlx::query!(
                "DELETE FROM service_complimentary_groups WHERE service_id = $1",
                service_id
            )
            .execute(db)
            .await?;

            // Insert new complimentary groups
            for group in comp_groups {
                sqlx::query!(
                    r#"
                    INSERT INTO service_complimentary_groups (
                        service_id, group_id, min_selections, max_selections
                    ) VALUES ($1, $2, $3, $4)
                    "#,
                    service_id,
                    group.group_id,
                    group.min_selections,
                    group.max_selections
                )
                .execute(db)
                .await?;
            }
        }

        // Update extras groups if provided
        if let Some(extras_groups) = req.extras_groups {
            // Delete existing extras groups
            sqlx::query!(
                "DELETE FROM service_extras_groups WHERE service_id = $1",
                service_id
            )
            .execute(db)
            .await?;

            // Insert new extras groups
            for group in extras_groups {
                sqlx::query!(
                    r#"
                    INSERT INTO service_extras_groups (
                        service_id, group_id
                    ) VALUES ($1, $2)
                    "#,
                    service_id,
                    group.group_id
                )
                .execute(db)
                .await?;
            }
        }

        // Handle package updates if provided
        if let Some(packages) = req.packages {
            // Validate package statuses
            for package in &packages {
                let package_status = package.package_status.trim().to_string();
                if package_status != "available" && package_status != "unavailable" {
                    return Err(AppError::BadRequestError(format!(
                        "Invalid package status for package '{}'. Must be 'available' or 'unavailable'",
                        package.package_name
                    )));
                }
            }

            // Process each package
            for (index, package) in packages.iter().enumerate() {
                let package_status = package.package_status.trim().to_string();
                let image_id = package_images.get(index).cloned();

                match package.id {
                    None => {
                        // Create new package
                        sqlx::query!(
                            r#"
                            INSERT INTO service_packages (
                                service_id, package_name, package_description, package_price, package_status, image_id
                            ) VALUES ($1, $2, $3, $4, $5, $6)
                            "#,
                            service_id,
                            package.package_name,
                            package.package_description,
                            BigDecimal::from_f64(package.package_price).unwrap_or_default(),
                            package_status,
                            image_id
                        )
                        .execute(db)
                        .await?;
                    }
                    Some(package_id) => {
                        // Update existing package - verify it belongs to this service
                        let existing_package = sqlx::query!(
                            "SELECT id FROM service_packages WHERE id = $1 AND service_id = $2",
                            package_id,
                            service_id
                        )
                        .fetch_optional(db)
                        .await?;

                        if existing_package.is_none() {
                            return Err(AppError::NotFoundError(format!(
                                "Package with ID {} not found for this service",
                                package_id
                            )));
                        }

                        // Build update query dynamically
                        let mut query_builder = QueryBuilder::new("UPDATE service_packages SET ");
                        let mut has_updates = false;

                        query_builder.push("package_name = ");
                        query_builder.push_bind(&package.package_name);
                        has_updates = true;

                        if has_updates {
                            query_builder.push(", ");
                        }
                        query_builder.push("package_description = ");
                        query_builder.push_bind(&package.package_description);
                        has_updates = true;

                        if has_updates {
                            query_builder.push(", ");
                        }
                        query_builder.push("package_price = ");
                        query_builder.push_bind(
                            BigDecimal::from_f64(package.package_price).unwrap_or_default(),
                        );
                        has_updates = true;

                        if has_updates {
                            query_builder.push(", ");
                        }
                        query_builder.push("package_status = ");
                        query_builder.push_bind(&package_status);
                        has_updates = true;

                        if has_updates {
                            query_builder.push(", ");
                        }
                        query_builder.push("image_id = ");
                        query_builder.push_bind(&image_id);
                        has_updates = true;

                        query_builder.push(", updated_at = NOW() WHERE id = ");
                        query_builder.push_bind(package_id);
                        query_builder.push(" AND service_id = ");
                        query_builder.push_bind(service_id);

                        query_builder.build().execute(db).await?;
                    }
                }
            }
        }

        info!("Service updated with ID: {}", service.id);
        Ok(service)
    }

    pub async fn delete_service(
        db: &PgPool,
        service_id: i32,
        store_id: OtherUuid,
    ) -> Result<PgQueryResult, AppError> {
        let result = sqlx::query!(
            "DELETE FROM services WHERE id = $1 AND store_id = $2",
            service_id,
            store_id
        )
        .execute(db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Service not found".to_string()));
        }

        info!("Service deleted with ID: {}", service_id);
        Ok(result)
    }

    pub async fn get_service(
        db: &PgPool,
        service_id: i32,
        config: &crate::config::Config,
    ) -> Result<ServiceResponse, AppError> {
        let service_with_category = sqlx::query_as!(
            ServiceWithCategory,
            r#"
            SELECT 
                s.id, s.store_id, s.service_name, s.category_id, s.description,
                s.pricing_type, s.status, s.base_price, s.min_price, s.max_price,
                s.created_at, s.updated_at,
                uc.name as category_name,
                COALESCE(st.name, 'Unknown Store') AS "store_name!: String",
                st.logo_image_id AS store_logo_image_id
            FROM services s
            LEFT JOIN user_categories uc ON s.category_id = uc.id
            LEFT JOIN stores st ON s.store_id = st.id
            WHERE s.id = $1
            "#,
            service_id
        )
        .fetch_optional(db)
        .await?;

        let service_with_category = service_with_category
            .ok_or_else(|| AppError::NotFoundError("Service not found".to_string()))?;

        // Fetch packages and groups
        let cloudflare_service = CloudflareService::new(config.clone());
        let packages_map =
            Self::fetch_service_packages(db, &[service_id], &cloudflare_service).await?;
        let packages = packages_map.get(&service_id).cloned().unwrap_or_default();
        let groups_map = Self::fetch_service_groups(db, &[service_id]).await?;
        let (complimentary_groups, extras_groups) =
            groups_map.get(&service_id).cloned().unwrap_or_default();

        let store_logo_url = service_with_category.store_logo_image_id.as_ref()
            .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

        Ok(ServiceResponse {
            id: service_with_category.id,
            store_id: service_with_category.store_id,
            store_name: service_with_category.store_name,
            store_logo_url,
            service_name: service_with_category.service_name,
            category_id: service_with_category.category_id,
            category_name: service_with_category.category_name,
            description: service_with_category.description,
            pricing_type: service_with_category.pricing_type,
            status: service_with_category.status,
            base_price: service_with_category.base_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
            min_price: service_with_category.min_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
            max_price: service_with_category.max_price.as_ref().and_then(|b| b.to_f64()),
            packages,
            complimentary_groups,
            extras_groups,
            created_at: service_with_category.created_at,
            updated_at: service_with_category.updated_at,
        })
    }

    pub async fn get_store_services(
        db: &PgPool,
        store_id: OtherUuid,
        page: i64,
        limit: i64,
        category_id: Option<i32>,
        config: &crate::config::Config,
    ) -> Result<ServicesWithImagesListResponse, AppError> {
        let offset = (page - 1) * limit;

        let mut query_builder = QueryBuilder::new(
            r#"
            SELECT 
                s.id, s.store_id, s.service_name, s.category_id, s.description,
                s.pricing_type, s.status, s.base_price, s.min_price, s.max_price,
                s.created_at, s.updated_at,
                uc.name as category_name,
                COALESCE(st.name, 'Unknown Store') AS store_name,
                st.logo_image_id AS store_logo_image_id
            FROM services s
            LEFT JOIN user_categories uc ON s.category_id = uc.id
            LEFT JOIN stores st ON s.store_id = st.id
            WHERE s.store_id = 
            "#,
        );
        query_builder.push_bind(store_id);

        if let Some(cat_id) = category_id {
            query_builder.push(" AND s.category_id = ");
            query_builder.push_bind(cat_id);
        }

        query_builder.push(" ORDER BY s.created_at DESC LIMIT ");
        query_builder.push_bind(limit);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset);

        let services_with_category = query_builder
            .build_query_as::<ServiceWithCategory>()
            .fetch_all(db)
            .await?;

        // Get total count
        let mut count_query = QueryBuilder::new("SELECT COUNT(*) FROM services WHERE store_id = ");
        count_query.push_bind(store_id);

        if let Some(cat_id) = category_id {
            count_query.push(" AND category_id = ");
            count_query.push_bind(cat_id);
        }

        let total_result = count_query
            .build_query_scalar::<i64>()
            .fetch_one(db)
            .await?;

        // Fetch images for all services
        let service_ids: Vec<i32> = services_with_category.iter().map(|s| s.id).collect();
        let cloudflare_service = CloudflareService::new(config.clone());
        let images_map = Self::fetch_service_images(db, &service_ids, &cloudflare_service).await?;

        // Fetch packages for all services
        let packages_map =
            Self::fetch_service_packages(db, &service_ids, &cloudflare_service).await?;

        // Fetch groups for all services
        let groups_map = Self::fetch_service_groups(db, &service_ids).await?;

        let services_with_images: Vec<ServiceWithImagesResponse> = services_with_category
            .into_iter()
            .map(|service| {
                let images = images_map.get(&service.id).cloned().unwrap_or_default();
                let packages = packages_map.get(&service.id).cloned().unwrap_or_default();
                let (complimentary_groups, extras_groups) =
                    groups_map.get(&service.id).cloned().unwrap_or_default();

                let store_logo_url = service.store_logo_image_id.as_ref()
                    .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

                ServiceWithImagesResponse {
                    service: ServiceResponse {
                        id: service.id,
                        store_id: service.store_id,
                        store_name: service.store_name,
                        store_logo_url,
                        service_name: service.service_name,
                        category_id: service.category_id,
                        category_name: service.category_name,
                        description: service.description,
                        pricing_type: service.pricing_type,
                        status: service.status,
                        base_price: service.base_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
                        min_price: service.min_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
                        max_price: service.max_price.as_ref().and_then(|b| b.to_f64()),
                        packages,
                        complimentary_groups,
                        extras_groups,
                        created_at: service.created_at,
                        updated_at: service.updated_at,
                    },
                    images,
                }
            })
            .collect();

        Ok(ServicesWithImagesListResponse {
            services: services_with_images,
            total: total_result,
            page,
            limit,
        })
    }

    pub async fn search_services_by_category(
        db: &PgPool,
        category_id: i32,
        page: i64,
        limit: i64,
        keyword: Option<String>,
        config: &crate::config::Config,
    ) -> Result<ServicesListResponse, AppError> {
        let offset = (page - 1) * limit;

        let mut query_builder = QueryBuilder::new(
            r#"
            SELECT 
                s.id, s.store_id, s.service_name, s.category_id, s.description,
                s.pricing_type, s.status, s.base_price, s.min_price, s.max_price,
                s.created_at, s.updated_at,
                uc.name as category_name,
                COALESCE(st.name, 'Unknown Store') AS store_name,
                st.logo_image_id AS store_logo_image_id
            FROM services s
            LEFT JOIN user_categories uc ON s.category_id = uc.id
            LEFT JOIN stores st ON s.store_id = st.id
            WHERE s.category_id = 
            "#,
        );
        query_builder.push_bind(category_id);

        if let Some(keyword) = &keyword {
            query_builder.push(" AND (s.service_name ILIKE ");
            query_builder.push_bind(format!("%{}%", keyword));
            query_builder.push(" OR s.description ILIKE ");
            query_builder.push_bind(format!("%{}%", keyword));
            query_builder.push(")");
        }

        query_builder.push(" ORDER BY s.created_at DESC LIMIT ");
        query_builder.push_bind(limit);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset);

        let services_with_category = query_builder
            .build_query_as::<ServiceWithCategory>()
            .fetch_all(db)
            .await?;

        // Get total count
        let mut count_query =
            QueryBuilder::new("SELECT COUNT(*) FROM services WHERE category_id = ");
        count_query.push_bind(category_id);

        if let Some(keyword) = &keyword {
            count_query.push(" AND (service_name ILIKE ");
            count_query.push_bind(format!("%{}%", keyword));
            count_query.push(" OR description ILIKE ");
            count_query.push_bind(format!("%{}%", keyword));
            count_query.push(")");
        }

        let total_result = count_query
            .build_query_scalar::<i64>()
            .fetch_one(db)
            .await?;

        // Fetch packages and groups for all services
        let service_ids: Vec<i32> = services_with_category.iter().map(|s| s.id).collect();
        let cloudflare_service = CloudflareService::new(config.clone());
        let packages_map =
            Self::fetch_service_packages(db, &service_ids, &cloudflare_service).await?;
        let groups_map = Self::fetch_service_groups(db, &service_ids).await?;

        let services: Vec<ServiceResponse> = services_with_category
            .into_iter()
            .map(|service| {
                let packages = packages_map.get(&service.id).cloned().unwrap_or_default();
                let (complimentary_groups, extras_groups) =
                    groups_map.get(&service.id).cloned().unwrap_or_default();

                let store_logo_url = service.store_logo_image_id.as_ref()
                    .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

                ServiceResponse {
                    id: service.id,
                    store_id: service.store_id,
                    store_name: service.store_name,
                    store_logo_url,
                    service_name: service.service_name,
                    category_id: service.category_id,
                    category_name: service.category_name,
                    description: service.description,
                    pricing_type: service.pricing_type,
                    status: service.status,
                    base_price: service.base_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
                    min_price: service.min_price.as_ref().and_then(|b| b.to_f64()).unwrap_or(0.0),
                    max_price: service.max_price.as_ref().and_then(|b| b.to_f64()),
                    packages,
                    complimentary_groups,
                    extras_groups,
                    created_at: service.created_at,
                    updated_at: service.updated_at,
                }
            })
            .collect();

        Ok(ServicesListResponse {
            services,
            total: total_result,
            page,
            limit,
        })
    }

    pub async fn remove_service_images(
        db: &PgPool,
        service_id: i32,
        store_id: OtherUuid,
        req: RemoveServiceImagesRequest,
        config: &crate::config::Config,
    ) -> Result<RemoveServiceImagesResponse, AppError> {
        // Verify service exists and belongs to store
        let service_exists = sqlx::query!(
            "SELECT id FROM services WHERE id = $1 AND store_id = $2",
            service_id,
            store_id
        )
        .fetch_optional(db)
        .await?;

        if service_exists.is_none() {
            return Err(AppError::NotFoundError("Service not found".to_string()));
        }

        // Remove the specified images
        let result = sqlx::query!(
            "DELETE FROM service_images WHERE service_id = $1 AND image_id = ANY($2) RETURNING image_id",
            service_id,
            &req.image_ids
        )
        .fetch_all(db)
        .await?;

        let removed_images: Vec<String> = result.into_iter().map(|row| row.image_id).collect();

        // Get remaining images
        let remaining_images_data = sqlx::query!(
            "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order",
            service_id
        )
        .fetch_all(db)
        .await?;

        let cloudflare_service = CloudflareService::new(config.clone());
        let remaining_images: Vec<ServiceImageDetails> = remaining_images_data
            .into_iter()
            .map(|row| ServiceImageDetails {
                id: row.image_id.clone(),
                url: cloudflare_service.get_image_url(&row.image_id),
                filename: format!("service_image_{}.jpg", row.image_id),
            })
            .collect();

        Ok(RemoveServiceImagesResponse {
            message: format!("Successfully removed {} image(s)", removed_images.len()),
            removed_images,
            remaining_images,
        })
    }

    pub async fn get_all_services(db: &PgPool) -> Result<Vec<Service>, AppError> {
        let services_data = sqlx::query!(
            "SELECT id, store_id, service_name, category_id, description, pricing_type, status, base_price, min_price, max_price, created_at, updated_at, needs_typesense_sync, last_synced_at, approval_status, approval_reason, approved_by, approved_at FROM services"
        )
        .fetch_all(db)
        .await?;

        let services = services_data
            .into_iter()
            .map(|row| Service {
                id: row.id,
                store_id: row.store_id,
                service_name: row.service_name,
                category_id: row.category_id,
                description: row.description,
                pricing_type: row.pricing_type,
                status: row.status,
                base_price: row.base_price,
                min_price: row.min_price,
                max_price: row.max_price,
                created_at: row.created_at,
                updated_at: row.updated_at,
                needs_typesense_sync: row.needs_typesense_sync.unwrap_or(true),
                last_synced_at: row.last_synced_at,
                approval_status: row.approval_status,
                approval_reason: row.approval_reason,
                approved_by: row.approved_by,
                approved_at: row.approved_at,
            })
            .collect();

        Ok(services)
    }

    // Get categories (reuse from product service since they share the same categories)
    pub async fn get_categories(db: &PgPool) -> Result<CategoriesListResponse, AppError> {
        let categories = sqlx::query!(
            "SELECT id, name, description, icon, created_at, updated_at FROM user_categories ORDER BY name"
        )
        .fetch_all(db)
        .await?;

        // Get config to generate icon URLs
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let category_responses: Vec<CategoryResponse> = categories
            .into_iter()
            .map(|cat| {
                let icon_url = cat
                    .icon
                    .as_ref()
                    .map(|id| format!("{}/{}/public", delivery_url, id));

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
            })
            .collect();

        let total = category_responses.len() as i64;
        Ok(CategoriesListResponse {
            categories: category_responses,
            total,
        })
    }

    // Package CRUD operations
    pub async fn create_package(
        db: &PgPool,
        service_id: i32,
        store_id: OtherUuid,
        req: CreatePackageRequest,
        image_id: Option<String>,
        config: &crate::config::Config,
    ) -> Result<ServicePackageResponse, AppError> {
        // Verify service exists and belongs to store
        let service = sqlx::query!(
            "SELECT id, store_id FROM services WHERE id = $1",
            service_id
        )
        .fetch_optional(db)
        .await?;

        if service.is_none() {
            return Err(AppError::NotFoundError(format!(
                "Service with ID {} not found",
                service_id
            )));
        }

        let service_store_id = service.unwrap().store_id;
        if service_store_id != store_id {
            return Err(AppError::ForbiddenError(format!(
                "Service {} belongs to a different store. You can only create packages for services in your store.",
                service_id
            )));
        }

        // Validate package status
        let package_status = req.package_status.trim().to_string();
        if package_status != "available" && package_status != "unavailable" {
            return Err(AppError::BadRequestError(
                "Invalid package status. Must be 'available' or 'unavailable'".to_string(),
            ));
        }

        let package = sqlx::query!(
            r#"
            INSERT INTO service_packages (service_id, package_name, package_description, package_price, package_status, image_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, service_id, package_name, package_description, package_price, package_status, image_id, created_at, updated_at
            "#,
            service_id,
            req.package_name,
            req.package_description,
            BigDecimal::from_f64(req.package_price).unwrap_or_default(),
            package_status,
            image_id
        )
        .fetch_one(db)
        .await?;

        // Convert to ServicePackageResponse with formatted image URL
        let cloudflare_service = CloudflareService::new(config.clone());
        let image = package
            .image_id
            .as_ref()
            .map(|image_id| ServiceImageDetails {
                id: image_id.clone(),
                url: cloudflare_service.get_image_url(image_id),
                filename: format!("package_image_{}.jpg", image_id),
            });
        let image_url = image.as_ref().map(|img| img.url.clone());

        Ok(ServicePackageResponse {
            id: package.id,
            service_id: package.service_id,
            package_name: package.package_name,
            package_description: package.package_description,
            package_price: package.package_price.to_f64().unwrap_or(0.0),
            package_status: package.package_status,
            image,
            image_url,
            created_at: package.created_at,
            updated_at: package.updated_at,
        })
    }

    pub async fn update_package(
        db: &PgPool,
        package_id: i32,
        service_id: i32,
        store_id: OtherUuid,
        req: UpdatePackageRequest,
        image_id: Option<String>,
        config: &crate::config::Config,
    ) -> Result<ServicePackageResponse, AppError> {
        // Verify package exists and belongs to service and store
        let package_exists = sqlx::query!(
            r#"
            SELECT sp.id FROM service_packages sp
            JOIN services s ON sp.service_id = s.id
            WHERE sp.id = $1 AND sp.service_id = $2 AND s.store_id = $3
            "#,
            package_id,
            service_id,
            store_id
        )
        .fetch_optional(db)
        .await?;

        if package_exists.is_none() {
            return Err(AppError::NotFoundError("Package not found".to_string()));
        }

        // Validate package status if provided
        if let Some(ref status) = req.package_status {
            let status = status.trim();
            if status != "available" && status != "unavailable" {
                return Err(AppError::BadRequestError(
                    "Invalid package status. Must be 'available' or 'unavailable'".to_string(),
                ));
            }
        }

        let mut query_builder = QueryBuilder::new("UPDATE service_packages SET ");
        let mut has_updates = false;

        if let Some(package_name) = &req.package_name {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("package_name = ");
            query_builder.push_bind(package_name);
            has_updates = true;
        }

        if req.package_description.is_some() {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("package_description = ");
            query_builder.push_bind(&req.package_description);
            has_updates = true;
        }

        if let Some(package_price) = req.package_price {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("package_price = ");
            query_builder.push_bind(BigDecimal::from_f64(package_price).unwrap_or_default());
            has_updates = true;
        }

        if let Some(package_status) = &req.package_status {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("package_status = ");
            query_builder.push_bind(package_status);
            has_updates = true;
        }

        if image_id.is_some() {
            if has_updates {
                query_builder.push(", ");
            }
            query_builder.push("image_id = ");
            query_builder.push_bind(&image_id);
            has_updates = true;
        }

        if !has_updates {
            return Err(AppError::BadRequestError("No fields to update".to_string()));
        }

        query_builder.push(", updated_at = NOW() WHERE id = ");
        query_builder.push_bind(package_id);
        query_builder.push(" AND service_id = ");
        query_builder.push_bind(service_id);

        query_builder.build().execute(db).await?;

        // Fetch the updated package
        let package = sqlx::query!(
            r#"
            SELECT id, service_id, package_name, package_description, package_price, package_status, image_id, created_at, updated_at
            FROM service_packages
            WHERE id = $1
            "#,
            package_id
        )
        .fetch_one(db)
        .await?;

        // Convert to ServicePackageResponse with formatted image URL
        let cloudflare_service = CloudflareService::new(config.clone());
        let image = package
            .image_id
            .as_ref()
            .map(|image_id| ServiceImageDetails {
                id: image_id.clone(),
                url: cloudflare_service.get_image_url(image_id),
                filename: format!("package_image_{}.jpg", image_id),
            });
        let image_url = image.as_ref().map(|img| img.url.clone());

        Ok(ServicePackageResponse {
            id: package.id,
            service_id: package.service_id,
            package_name: package.package_name,
            package_description: package.package_description,
            package_price: package.package_price.to_f64().unwrap_or(0.0),
            package_status: package.package_status,
            image,
            image_url,
            created_at: package.created_at,
            updated_at: package.updated_at,
        })
    }

    pub async fn delete_package(
        db: &PgPool,
        package_id: i32,
        service_id: i32,
        store_id: OtherUuid,
    ) -> Result<PgQueryResult, AppError> {
        let result = sqlx::query!(
            r#"
            DELETE FROM service_packages sp
            USING services s
            WHERE sp.id = $1 AND sp.service_id = $2 AND s.id = sp.service_id AND s.store_id = $3
            "#,
            package_id,
            service_id,
            store_id
        )
        .execute(db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Package not found".to_string()));
        }

        Ok(result)
    }

    pub async fn get_service_packages(
        db: &PgPool,
        service_id: i32,
        config: &crate::config::Config,
    ) -> Result<Vec<ServicePackageResponse>, AppError> {
        let packages = sqlx::query!(
            r#"
            SELECT id, service_id, package_name, package_description, package_price, 
                   package_status, image_id, created_at, updated_at
            FROM service_packages
            WHERE service_id = $1
            ORDER BY id
            "#,
            service_id
        )
        .fetch_all(db)
        .await?;

        let cloudflare_service = CloudflareService::new(config.clone());
        let packages_response: Vec<ServicePackageResponse> = packages
            .into_iter()
            .map(|p| {
                let image = p.image_id.as_ref().map(|image_id| ServiceImageDetails {
                    id: image_id.clone(),
                    url: cloudflare_service.get_image_url(image_id),
                    filename: format!("package_image_{}.jpg", image_id),
                });

                let image_url = image.as_ref().map(|img| img.url.clone());

                ServicePackageResponse {
                    id: p.id,
                    service_id: p.service_id,
                    package_name: p.package_name,
                    package_description: p.package_description,
                    package_price: p.package_price.to_f64().unwrap_or(0.0),
                    package_status: p.package_status,
                    image,
                    image_url,
                    created_at: p.created_at,
                    updated_at: p.updated_at,
                }
            })
            .collect();

        Ok(packages_response)
    }
}

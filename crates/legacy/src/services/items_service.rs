use crate::config::Config;
use crate::errors::AppError;
use crate::models::item::GroupBrief;
use crate::models::items::{
    CategoryItems, ItemImage, ItemPackage, ItemProduct, ItemService, ItemsResponse, PaginationInfo,
};
use crate::models::product::{
    GroupBriefWithProducts, ProductBrief, ProductBriefInGroup, ProductGroupInfo,
};
use crate::models::service::ServiceGroupInfo;
use crate::services::cloudflare_service::CloudflareService;
use chrono::{DateTime, Utc};
use futures::try_join;
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};
use uuid::Uuid as OtherUuid;

// Internal structs for query results
#[derive(sqlx::FromRow)]
struct ProductRow {
    pub id: i32,
    pub store_id: OtherUuid,
    pub product_name: String,
    pub price: f64,
    pub category_id: i32,
    pub category_name: String,
    pub status: String,
    pub quantity: Option<i32>,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct ServiceRow {
    pub id: i32,
    pub store_id: OtherUuid,
    pub service_name: String,
    pub category_id: i32,
    pub category_name: String,
    pub description: Option<String>,
    pub pricing_type: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct ItemsService;

impl ItemsService {
    pub fn new() -> Self {
        Self
    }

    /// Get all items (products and services) for a store, grouped by category with pagination
    pub async fn get_store_items(
        db: &PgPool,
        store_id: OtherUuid,
        page: i64,
        limit: i64,
        config: &Config,
    ) -> Result<ItemsResponse, AppError> {
        // Fetch all products for the store
        let product_rows = sqlx::query_as!(
            ProductRow,
            r#"
            SELECT
                p.id, p.store_id as "store_id: OtherUuid", p.product_name, p.price as "price!",
                p.category_id, p.status, p.quantity, p.description, p.created_at, p.updated_at,
                COALESCE(uc.name, 'Uncategorized') as "category_name!"
            FROM products p
            LEFT JOIN user_categories uc ON p.category_id = uc.id
            WHERE p.store_id = $1
            ORDER BY p.created_at DESC
            "#,
            store_id
        )
        .fetch_all(db)
        .await?;

        // Fetch all services for the store
        let service_rows = sqlx::query_as!(
            ServiceRow,
            r#"
            SELECT
                s.id, s.store_id as "store_id: OtherUuid", s.service_name, s.category_id,
                s.description, s.pricing_type, s.status, s.created_at, s.updated_at,
                COALESCE(uc.name, 'Uncategorized') as "category_name!"
            FROM services s
            LEFT JOIN user_categories uc ON s.category_id = uc.id
            WHERE s.store_id = $1
            ORDER BY s.created_at DESC
            "#,
            store_id
        )
        .fetch_all(db)
        .await?;

        // Get total count
        let total_products: i64 = product_rows.len() as i64;
        let total_services: i64 = service_rows.len() as i64;
        let total_items = total_products + total_services;

        // Fetch images for products
        let product_ids: Vec<i32> = product_rows.iter().map(|p| p.id).collect();
        let product_images_map = Self::fetch_product_images(db, &product_ids, config).await?;

        // Fetch groups for products
        let product_groups_map = Self::fetch_product_groups(db, &product_ids, config).await?;

        // Fetch images and packages for services
        let service_ids: Vec<i32> = service_rows.iter().map(|s| s.id).collect();
        let service_images_map = Self::fetch_service_images(db, &service_ids, config).await?;
        let service_packages_map = Self::fetch_service_packages(db, &service_ids, config).await?;

        // Fetch groups for services
        let service_groups_map = Self::fetch_service_groups(db, &service_ids, config).await?;

        // Convert to item types and combine into a single list with timestamps for sorting
        let mut all_items: Vec<(DateTime<Utc>, String, ItemType)> = Vec::new();

        // Add products
        for row in product_rows {
            let images = product_images_map.get(&row.id).cloned().unwrap_or_default();
            let (complimentary_groups, extras_groups) = product_groups_map
                .get(&row.id)
                .cloned()
                .unwrap_or((Vec::new(), Vec::new()));
            let product = ItemProduct {
                id: row.id,
                store_id: row.store_id,
                product_name: row.product_name,
                price: row.price,
                category_id: row.category_id,
                category_name: row.category_name.clone(),
                status: row.status,
                quantity: row.quantity,
                description: row.description,
                images,
                complimentary_groups,
                extras_groups,
                created_at: row.created_at,
                updated_at: row.updated_at,
            };
            all_items.push((
                row.created_at,
                row.category_name,
                ItemType::Product(product),
            ));
        }

        // Add services
        for row in service_rows {
            let images = service_images_map.get(&row.id).cloned().unwrap_or_default();
            let packages = service_packages_map
                .get(&row.id)
                .cloned()
                .unwrap_or_default();
            let (complimentary_groups, extras_groups) = service_groups_map
                .get(&row.id)
                .cloned()
                .unwrap_or((Vec::new(), Vec::new()));
            let service = ItemService {
                id: row.id,
                store_id: row.store_id,
                service_name: row.service_name,
                category_id: row.category_id,
                category_name: row.category_name.clone(),
                description: row.description,
                pricing_type: row.pricing_type,
                status: row.status,
                images,
                packages,
                complimentary_groups,
                extras_groups,
                created_at: row.created_at,
                updated_at: row.updated_at,
            };
            all_items.push((
                row.created_at,
                row.category_name,
                ItemType::Service(service),
            ));
        }

        // Sort by created_at descending (most recent first)
        all_items.sort_by(|a, b| b.0.cmp(&a.0));

        // Apply pagination
        let offset = (page - 1) * limit;
        let paginated_items: Vec<(String, ItemType)> = all_items
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|(_, category, item)| (category, item))
            .collect();

        // Group by category
        let mut category_map: HashMap<String, CategoryItems> = HashMap::new();

        for (category_name, item) in paginated_items {
            let category_items = category_map
                .entry(category_name.clone())
                .or_insert_with(|| CategoryItems {
                    count: 0,
                    products: Vec::new(),
                    services: Vec::new(),
                });

            match item {
                ItemType::Product(product) => {
                    category_items.products.push(product);
                }
                ItemType::Service(service) => {
                    category_items.services.push(service);
                }
            }
        }

        // Calculate counts for each category (from all items, not just paginated)
        // We need to recount all items to get accurate counts
        let mut all_category_counts: HashMap<String, (i32, i32)> = HashMap::new();

        // Count all products by category
        for row in sqlx::query!(
            r#"
            SELECT
                p.id, COALESCE(uc.name, 'Uncategorized') as "category_name!"
            FROM products p
            LEFT JOIN user_categories uc ON p.category_id = uc.id
            WHERE p.store_id = $1
            "#,
            store_id
        )
        .fetch_all(db)
        .await?
        {
            let (prod_count, _) = all_category_counts
                .entry(row.category_name)
                .or_insert((0, 0));
            *prod_count += 1;
        }

        // Count all services by category
        for row in sqlx::query!(
            r#"
            SELECT
                s.id, COALESCE(uc.name, 'Uncategorized') as "category_name!"
            FROM services s
            LEFT JOIN user_categories uc ON s.category_id = uc.id
            WHERE s.store_id = $1
            "#,
            store_id
        )
        .fetch_all(db)
        .await?
        {
            let (_, serv_count) = all_category_counts
                .entry(row.category_name)
                .or_insert((0, 0));
            *serv_count += 1;
        }

        // Update counts in category_map and only include categories with items in paginated results
        let mut final_category_map: HashMap<String, CategoryItems> = HashMap::new();
        for (category_name, mut category_items) in category_map {
            if let Some((prod_count, serv_count)) = all_category_counts.get(&category_name) {
                category_items.count = prod_count + serv_count;
                final_category_map.insert(category_name, category_items);
            }
        }

        // Only include categories that have items in the paginated results
        // But use the total count from all items

        let pagination = PaginationInfo::new(page, limit, total_items);

        Ok(ItemsResponse {
            items: final_category_map,
            pagination,
        })
    }

    /// Fetch product images
    async fn fetch_product_images(
        db: &PgPool,
        product_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, Vec<ItemImage>>, AppError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let cloudflare_service = CloudflareService::new(config.clone());
        let mut images_map: HashMap<i32, Vec<ItemImage>> = HashMap::new();

        let rows = sqlx::query!(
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

        for row in rows {
            let image_url = cloudflare_service.get_image_url(&row.image_id);
            let image = ItemImage {
                id: row.image_id.clone(),
                url: image_url,
                filename: format!("product_image_{}.jpg", row.image_id),
            };
            images_map
                .entry(row.product_id)
                .or_insert_with(Vec::new)
                .push(image);
        }

        Ok(images_map)
    }

    /// Fetch service images
    async fn fetch_service_images(
        db: &PgPool,
        service_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, Vec<ItemImage>>, AppError> {
        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let cloudflare_service = CloudflareService::new(config.clone());
        let mut images_map: HashMap<i32, Vec<ItemImage>> = HashMap::new();

        let rows = sqlx::query!(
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

        for row in rows {
            let image_url = cloudflare_service.get_image_url(&row.image_id);
            let image = ItemImage {
                id: row.image_id.clone(),
                url: image_url,
                filename: format!("service_image_{}.jpg", row.image_id),
            };
            images_map
                .entry(row.service_id)
                .or_insert_with(Vec::new)
                .push(image);
        }

        Ok(images_map)
    }

    /// Fetch service packages
    async fn fetch_service_packages(
        db: &PgPool,
        service_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, Vec<ItemPackage>>, AppError> {
        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let cloudflare_service = CloudflareService::new(config.clone());
        let mut packages_map: HashMap<i32, Vec<ItemPackage>> = HashMap::new();

        let rows = sqlx::query!(
            r#"
            SELECT 
                sp.id, sp.service_id, sp.package_name, sp.package_description,
                sp.package_price::TEXT as price_str, sp.package_status, sp.image_id
            FROM service_packages sp
            WHERE sp.service_id = ANY($1)
            ORDER BY sp.service_id, sp.id
            "#,
            service_ids
        )
        .fetch_all(db)
        .await?;

        for row in rows {
            let price = row
                .price_str
                .ok_or_else(|| AppError::InternalServerError("Price is null".to_string()))?
                .parse::<f64>()
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to parse price: {}", e))
                })?;

            let package_image = if let Some(image_id) = row.image_id {
                let image_url = cloudflare_service.get_image_url(&image_id);
                Some(ItemImage {
                    id: image_id.clone(),
                    url: image_url,
                    filename: format!("package_image_{}.jpg", image_id),
                })
            } else {
                None
            };

            let package = ItemPackage {
                id: row.id,
                package_name: row.package_name,
                package_description: row.package_description,
                package_price: price,
                package_status: row.package_status,
                package_image,
            };

            packages_map
                .entry(row.service_id)
                .or_insert_with(Vec::new)
                .push(package);
        }

        Ok(packages_map)
    }

    /// Fetch product groups (complimentary and extras)
    async fn fetch_product_groups(
        db: &PgPool,
        product_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, (Vec<ProductGroupInfo>, Vec<GroupBriefWithProducts>)>, AppError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        // Fetch both complimentary and extras groups in parallel
        let (complimentary_rows, extras_rows) = try_join!(
            sqlx::query!(
                r#"
                SELECT pcg.product_id, pcg.group_id, pcg.min_selections, pcg.max_selections, g.name
                FROM product_complimentary_groups pcg
                JOIN groups g ON pcg.group_id = g.id
                WHERE pcg.product_id = ANY($1)
                "#,
                product_ids
            )
            .fetch_all(db),
            sqlx::query!(
                r#"
                SELECT peg.product_id, peg.group_id, g.name
                FROM product_extras_groups peg
                JOIN groups g ON peg.group_id = g.id
                WHERE peg.product_id = ANY($1)
                "#,
                product_ids
            )
            .fetch_all(db)
        )?;

        // Collect all unique group IDs from both types
        let all_group_ids: Vec<i32> = complimentary_rows
            .iter()
            .map(|r| r.group_id)
            .chain(extras_rows.iter().map(|r| r.group_id))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        // Fetch all products for all groups in one query
        let all_group_products = if !all_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.price::TEXT AS price_str, 
                       p.description, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &all_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all products in one query
        let all_product_ids: Vec<i32> = all_group_products.iter().map(|r| r.id).collect();
        let all_images_map =
            Self::fetch_product_images_for_groups(db, &all_product_ids, config).await?;

        // Build product briefs map by group_id (used by both complimentary and extras)
        let group_products_map: Result<HashMap<i32, Vec<ProductBriefInGroup>>, AppError> =
            all_group_products.into_iter().try_fold(
                HashMap::new(),
                |mut acc, row| -> Result<_, AppError> {
                    let price = row
                        .price_str
                        .ok_or_else(|| AppError::InternalServerError("Price is null".to_string()))?
                        .parse::<f64>()
                        .map_err(|e| {
                            AppError::InternalServerError(format!("Failed to parse price: {}", e))
                        })?;

                    let images = all_images_map
                        .get(&row.id)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|img| crate::models::product::ProductImageDetails {
                            id: img.id,
                            url: img.url,
                            filename: img.filename,
                        })
                        .collect();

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

                    acc.entry(row.group_id)
                        .or_insert_with(Vec::new)
                        .push(ProductBriefInGroup::from(product_brief));
                    Ok(acc)
                },
            );
        let group_products_map = group_products_map?;

        // Build complimentary groups map
        let complimentary_map: HashMap<i32, Vec<ProductGroupInfo>> = complimentary_rows
            .into_iter()
            .fold(HashMap::new(), |mut acc, row| {
                let products = group_products_map
                    .get(&row.group_id)
                    .cloned()
                    .unwrap_or_default();

                let group_info = ProductGroupInfo {
                    group: GroupBrief {
                        id: row.group_id,
                        name: row.name,
                    },
                    min_selections: row.min_selections,
                    max_selections: row.max_selections,
                    products,
                };

                acc.entry(row.product_id)
                    .or_insert_with(Vec::new)
                    .push(group_info);
                acc
            });

        // Build extras groups map
        let extras_map: HashMap<i32, Vec<GroupBriefWithProducts>> =
            extras_rows
                .into_iter()
                .fold(HashMap::new(), |mut acc, row| {
                    let products = group_products_map
                        .get(&row.group_id)
                        .cloned()
                        .unwrap_or_default();

                    let group_brief = GroupBriefWithProducts {
                        id: row.group_id,
                        name: row.name,
                        products,
                    };

                    acc.entry(row.product_id)
                        .or_insert_with(Vec::new)
                        .push(group_brief);
                    acc
                });

        // Build result in a single pass
        Ok(product_ids
            .iter()
            .map(|&product_id| {
                (
                    product_id,
                    (
                        complimentary_map
                            .get(&product_id)
                            .cloned()
                            .unwrap_or_default(),
                        extras_map.get(&product_id).cloned().unwrap_or_default(),
                    ),
                )
            })
            .collect())
    }

    /// Fetch service groups (complimentary and extras)
    async fn fetch_service_groups(
        db: &PgPool,
        service_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, (Vec<ServiceGroupInfo>, Vec<GroupBriefWithProducts>)>, AppError> {
        if service_ids.is_empty() {
            return Ok(HashMap::new());
        }

        // Fetch both complimentary and extras groups in parallel
        let (complimentary_rows, extras_rows) = try_join!(
            sqlx::query!(
                r#"
                SELECT scg.service_id, scg.group_id, scg.min_selections, scg.max_selections, g.name
                FROM service_complimentary_groups scg
                JOIN groups g ON scg.group_id = g.id
                WHERE scg.service_id = ANY($1)
                "#,
                service_ids
            )
            .fetch_all(db),
            sqlx::query!(
                r#"
                SELECT seg.service_id, seg.group_id, g.name
                FROM service_extras_groups seg
                JOIN groups g ON seg.group_id = g.id
                WHERE seg.service_id = ANY($1)
                "#,
                service_ids
            )
            .fetch_all(db)
        )?;

        // Collect all unique group IDs from both types
        let all_group_ids: Vec<i32> = complimentary_rows
            .iter()
            .map(|r| r.group_id)
            .chain(extras_rows.iter().map(|r| r.group_id))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        // Fetch all products for all groups in one query
        let all_group_products = if !all_group_ids.is_empty() {
            sqlx::query!(
                r#"
                SELECT gp.group_id, p.id, p.product_name, p.price::TEXT AS price_str, 
                       p.description, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = ANY($1)
                "#,
                &all_group_ids
            )
            .fetch_all(db)
            .await?
        } else {
            Vec::new()
        };

        // Fetch images for all products in one query
        let all_product_ids: Vec<i32> = all_group_products.iter().map(|r| r.id).collect();
        let all_images_map =
            Self::fetch_product_images_for_groups(db, &all_product_ids, config).await?;

        // Build product briefs map by group_id (used by both complimentary and extras)
        let group_products_map: Result<HashMap<i32, Vec<ProductBriefInGroup>>, AppError> =
            all_group_products.into_iter().try_fold(
                HashMap::new(),
                |mut acc, row| -> Result<_, AppError> {
                    let price = row
                        .price_str
                        .ok_or_else(|| AppError::InternalServerError("Price is null".to_string()))?
                        .parse::<f64>()
                        .map_err(|e| {
                            AppError::InternalServerError(format!("Failed to parse price: {}", e))
                        })?;

                    let images = all_images_map
                        .get(&row.id)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|img| crate::models::product::ProductImageDetails {
                            id: img.id,
                            url: img.url,
                            filename: img.filename,
                        })
                        .collect();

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

                    acc.entry(row.group_id)
                        .or_insert_with(Vec::new)
                        .push(ProductBriefInGroup::from(product_brief));
                    Ok(acc)
                },
            );
        let group_products_map = group_products_map?;

        // Build complimentary groups map
        let complimentary_map: HashMap<i32, Vec<ServiceGroupInfo>> = complimentary_rows
            .into_iter()
            .fold(HashMap::new(), |mut acc, row| {
                let products = group_products_map
                    .get(&row.group_id)
                    .cloned()
                    .unwrap_or_default();

                let group_info = ServiceGroupInfo {
                    group: GroupBrief {
                        id: row.group_id,
                        name: row.name,
                    },
                    min_selections: row.min_selections,
                    max_selections: row.max_selections,
                    products,
                };

                acc.entry(row.service_id)
                    .or_insert_with(Vec::new)
                    .push(group_info);
                acc
            });

        // Build extras groups map
        let extras_map: HashMap<i32, Vec<GroupBriefWithProducts>> =
            extras_rows
                .into_iter()
                .fold(HashMap::new(), |mut acc, row| {
                    let products = group_products_map
                        .get(&row.group_id)
                        .cloned()
                        .unwrap_or_default();

                    let group_brief = GroupBriefWithProducts {
                        id: row.group_id,
                        name: row.name,
                        products,
                    };

                    acc.entry(row.service_id)
                        .or_insert_with(Vec::new)
                        .push(group_brief);
                    acc
                });

        // Build result in a single pass
        Ok(service_ids
            .iter()
            .map(|&service_id| {
                (
                    service_id,
                    (
                        complimentary_map
                            .get(&service_id)
                            .cloned()
                            .unwrap_or_default(),
                        extras_map.get(&service_id).cloned().unwrap_or_default(),
                    ),
                )
            })
            .collect())
    }

    /// Fetch product images for groups (returns ItemImage format)
    async fn fetch_product_images_for_groups(
        db: &PgPool,
        product_ids: &[i32],
        config: &Config,
    ) -> Result<HashMap<i32, Vec<ItemImage>>, AppError> {
        if product_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let cloudflare_service = CloudflareService::new(config.clone());
        let mut images_map: HashMap<i32, Vec<ItemImage>> = HashMap::new();

        let rows = sqlx::query!(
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

        for row in rows {
            let image_url = cloudflare_service.get_image_url(&row.image_id);
            let image = ItemImage {
                id: row.image_id.clone(),
                url: image_url,
                filename: format!("product_image_{}.jpg", row.image_id),
            };
            images_map
                .entry(row.product_id)
                .or_insert_with(Vec::new)
                .push(image);
        }

        Ok(images_map)
    }
}

enum ItemType {
    Product(ItemProduct),
    Service(ItemService),
}

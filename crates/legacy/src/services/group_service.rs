use crate::errors::AppError;
use crate::models::item::group_brief::GroupBrief;
use crate::models::item::{
    CreateGroupRequest, Group, GroupResponse, GroupsListResponse, UpdateGroupRequest,
};
use crate::models::product::product_brief::ProductBrief;
use crate::models::product::ProductImageDetails;
use crate::models::service::{ServiceBrief, ServiceImageDetails};
use crate::services::cloudflare_service::CloudflareService;
use log::info;
use sqlx::{postgres::PgQueryResult, PgPool};
use std::collections::HashMap;

pub struct GroupService;

impl GroupService {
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

    pub async fn create_group(
        db: &PgPool,
        store_id: uuid::Uuid,
        req: CreateGroupRequest,
    ) -> Result<Group, AppError> {
        // Validate that at least one product or service is provided
        let has_products = req
            .product_ids
            .as_ref()
            .map(|ids| !ids.is_empty())
            .unwrap_or(false);
        let has_services = req
            .service_ids
            .as_ref()
            .map(|ids| !ids.is_empty())
            .unwrap_or(false);

        if !has_products && !has_services {
            return Err(AppError::ValidationError(
                "At least one product or service must be selected".to_string(),
            ));
        }

        // Validate that all product_ids exist
        if let Some(product_ids) = &req.product_ids {
            if !product_ids.is_empty() {
                let found_products =
                    sqlx::query!("SELECT id FROM products WHERE id = ANY($1)", product_ids)
                        .fetch_all(db)
                        .await?;

                let found_ids: Vec<i32> = found_products.into_iter().map(|row| row.id).collect();
                for product_id in product_ids {
                    if !found_ids.contains(product_id) {
                        return Err(AppError::NotFoundError(format!(
                            "Product with ID {} not found",
                            product_id
                        )));
                    }
                }
            }
        }

        // Validate that all service_ids exist
        if let Some(service_ids) = &req.service_ids {
            if !service_ids.is_empty() {
                let found_services =
                    sqlx::query!("SELECT id FROM services WHERE id = ANY($1)", service_ids)
                        .fetch_all(db)
                        .await?;

                let found_ids: Vec<i32> = found_services.into_iter().map(|row| row.id).collect();
                for service_id in service_ids {
                    if !found_ids.contains(service_id) {
                        return Err(AppError::NotFoundError(format!(
                            "Service with ID {} not found",
                            service_id
                        )));
                    }
                }
            }
        }

        let mut tx = db.begin().await?;

        let group = sqlx::query_as::<_, Group>(
            r#"
            INSERT INTO groups (name, description, store_id)
            VALUES ($1, $2, $3)
            RETURNING id, name, description, store_id, created_at, updated_at
            "#,
        )
        .bind(&req.name)
        .bind(req.description.as_deref())
        .bind(store_id)
        .fetch_one(&mut *tx)
        .await?;

        // Insert group-product associations
        if let Some(product_ids) = &req.product_ids {
            if !product_ids.is_empty() {
                let group_ids: Vec<i32> = vec![group.id; product_ids.len()];
                sqlx::query!(
                    r#"
                    INSERT INTO group_products (group_id, product_id)
                    SELECT * FROM UNNEST($1::int[], $2::int[])
                    "#,
                    &group_ids,
                    product_ids
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Insert group-service associations
        if let Some(service_ids) = &req.service_ids {
            if !service_ids.is_empty() {
                let group_ids: Vec<i32> = vec![group.id; service_ids.len()];
                sqlx::query!(
                    r#"
                    INSERT INTO group_services (group_id, service_id)
                    SELECT * FROM UNNEST($1::int[], $2::int[])
                    "#,
                    &group_ids,
                    service_ids
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Commit the transaction
        tx.commit().await?;

        info!("Group created: {}", group.id);
        Ok(group)
    }

    pub async fn update_group(
        db: &PgPool,
        group_id: i32,
        store_id: uuid::Uuid,
        req: UpdateGroupRequest,
    ) -> Result<Group, AppError> {
        // Validate that all product_ids exist if provided
        if let Some(ref product_ids) = req.product_ids {
            if !product_ids.is_empty() {
                let found_products =
                    sqlx::query!("SELECT id FROM products WHERE id = ANY($1)", product_ids)
                        .fetch_all(db)
                        .await?;

                let found_ids: Vec<i32> = found_products.into_iter().map(|row| row.id).collect();
                for product_id in product_ids {
                    if !found_ids.contains(product_id) {
                        return Err(AppError::NotFoundError(format!(
                            "Product with ID {} not found",
                            product_id
                        )));
                    }
                }
            }
        }

        // Validate that all service_ids exist if provided
        if let Some(ref service_ids) = req.service_ids {
            if !service_ids.is_empty() {
                let found_services =
                    sqlx::query!("SELECT id FROM services WHERE id = ANY($1)", service_ids)
                        .fetch_all(db)
                        .await?;

                let found_ids: Vec<i32> = found_services.into_iter().map(|row| row.id).collect();
                for service_id in service_ids {
                    if !found_ids.contains(service_id) {
                        return Err(AppError::NotFoundError(format!(
                            "Service with ID {} not found",
                            service_id
                        )));
                    }
                }
            }
        }

        let mut tx = db.begin().await?;

        let updated_group = sqlx::query_as::<_, Group>(
            r#"
            UPDATE groups
            SET 
                name = COALESCE($1, name),
                description = CASE WHEN $2::text IS NULL THEN description ELSE $2 END,
                updated_at = NOW()
            WHERE id = $3 AND store_id = $4
            RETURNING id, name, description, store_id, created_at, updated_at
            "#,
        )
        .bind(req.name.as_ref())
        .bind(req.description.as_deref())
        .bind(group_id)
        .bind(store_id)
        .fetch_one(&mut *tx)
        .await?;

        // If product_ids were provided, update products in the group
        if let Some(product_ids) = req.product_ids {
            // First delete all existing associations
            sqlx::query!("DELETE FROM group_products WHERE group_id = $1", group_id)
                .execute(&mut *tx)
                .await?;

            // Then create new associations
            if !product_ids.is_empty() {
                let group_ids: Vec<i32> = vec![group_id; product_ids.len()];
                sqlx::query!(
                    r#"
                    INSERT INTO group_products (group_id, product_id)
                    SELECT * FROM UNNEST($1::int[], $2::int[])
                    "#,
                    &group_ids,
                    &product_ids
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // If service_ids were provided, update services in the group
        if let Some(service_ids) = req.service_ids {
            // First delete all existing associations
            sqlx::query!("DELETE FROM group_services WHERE group_id = $1", group_id)
                .execute(&mut *tx)
                .await?;

            // Then create new associations
            if !service_ids.is_empty() {
                let group_ids: Vec<i32> = vec![group_id; service_ids.len()];
                sqlx::query!(
                    r#"
                    INSERT INTO group_services (group_id, service_id)
                    SELECT * FROM UNNEST($1::int[], $2::int[])
                    "#,
                    &group_ids,
                    &service_ids
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Commit the transaction
        tx.commit().await?;

        info!("Group updated: {}", group_id);
        Ok(updated_group)
    }

    pub async fn delete_group(
        db: &PgPool,
        group_id: i32,
        store_id: uuid::Uuid,
    ) -> Result<PgQueryResult, AppError> {
        let existing_group = sqlx::query_as::<_, Group>(
            "SELECT id, name, description, store_id, created_at, updated_at FROM groups WHERE id = $1 AND store_id = $2"
        )
        .bind(group_id)
        .bind(store_id)
        .fetch_optional(db)
        .await?;

        if existing_group.is_none() {
            return Err(AppError::NotFoundError("Group not found".to_string()));
        }

        let result = sqlx::query("DELETE FROM groups WHERE id = $1 AND store_id = $2")
            .bind(group_id)
            .bind(store_id)
            .execute(db)
            .await?;

        info!("Group deleted: {}", group_id);
        Ok(result)
    }

    pub async fn get_group(
        db: &PgPool,
        group_id: i32,
        store_id: uuid::Uuid,
    ) -> Result<GroupResponse, AppError> {
        let group = sqlx::query_as::<_, Group>(
            "SELECT id, name, description, store_id, created_at, updated_at FROM groups WHERE id = $1 AND store_id = $2"
        )
        .bind(group_id)
        .bind(store_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Group not found".to_string()))?;

        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config);

        // Fetch products
        let products = sqlx::query!(
            r#"
            SELECT p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
            FROM products p
            JOIN group_products gp ON p.id = gp.product_id
            LEFT JOIN user_categories c ON p.category_id = c.id
            WHERE gp.group_id = $1
            "#,
            group_id
        )
        .fetch_all(db)
        .await?;

        // Fetch images for all products
        let product_ids: Vec<i32> = products.iter().map(|p| p.id).collect();
        let product_images_map =
            Self::fetch_product_images(db, &product_ids, &cloudflare_service).await?;

        let products_brief = products
            .into_iter()
            .map(|product| {
                let price = product
                    .price_str
                    .expect("Price should not be NULL")
                    .parse::<f64>()
                    .map_err(|e| {
                        AppError::InternalServerError(format!("Failed to parse price: {}", e))
                    })?;

                let images = product_images_map
                    .get(&product.id)
                    .cloned()
                    .unwrap_or_default();

                Ok(ProductBrief {
                    id: product.id,
                    product_name: product.product_name,
                    images,
                    price,
                    category_name: product.category_name.unwrap(),
                    status: product.status,
                    description: product.description,
                })
            })
            .collect::<Result<Vec<ProductBrief>, AppError>>()?;

        // Fetch services
        let services = sqlx::query!(
            r#"
            SELECT s.id, s.service_name, s.pricing_type, COALESCE(c.name, 'Uncategorized') as category_name, s.status
            FROM services s
            JOIN group_services gs ON s.id = gs.service_id
            LEFT JOIN user_categories c ON s.category_id = c.id
            WHERE gs.group_id = $1
            "#,
            group_id
        )
        .fetch_all(db)
        .await?;

        // Fetch images for all services
        let service_ids: Vec<i32> = services.iter().map(|s| s.id).collect();
        let service_images_map =
            Self::fetch_service_images(db, &service_ids, &cloudflare_service).await?;

        let services_brief = services
            .into_iter()
            .map(|service| {
                let images = service_images_map
                    .get(&service.id)
                    .cloned()
                    .unwrap_or_default();

                Ok(ServiceBrief {
                    id: service.id,
                    service_name: service.service_name,
                    images,
                    pricing_type: service.pricing_type,
                    category_name: service.category_name.unwrap(),
                    status: service.status,
                })
            })
            .collect::<Result<Vec<ServiceBrief>, AppError>>()?;

        let group_response = GroupResponse {
            id: group.id,
            name: group.name,
            description: group.description,
            products: products_brief,
            services: services_brief,
            created_at: group.created_at,
            updated_at: group.updated_at,
        };

        Ok(group_response)
    }

    pub async fn list_groups(
        db: &PgPool,
        store_id: uuid::Uuid,
        page: i64,
        limit: i64,
    ) -> Result<GroupsListResponse, AppError> {
        let offset = (page - 1) * limit;

        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM groups WHERE store_id = $1")
            .bind(store_id)
            .fetch_one(db)
            .await?;

        // Get groups with pagination
        let groups = sqlx::query_as::<_, Group>(
            r#"
            SELECT id, name, description, store_id, created_at, updated_at FROM groups
            WHERE store_id = $3
            ORDER BY id
            LIMIT $1 OFFSET $2
            "#,
        )
        .bind(limit)
        .bind(offset)
        .bind(store_id)
        .fetch_all(db)
        .await?;

        // Get the Cloudflare service to generate image URL
        let config = crate::config::Config::from_env();
        let cloudflare_service = CloudflareService::new(config);

        // Convert groups to response format with product information
        let mut group_responses = Vec::new();
        for group in groups {
            let products = sqlx::query!(
                r#"
                SELECT p.id, p.product_name, p.description, p.price::TEXT AS price_str, COALESCE(c.name, 'Uncategorized') as category_name, p.status
                FROM products p
                JOIN group_products gp ON p.id = gp.product_id
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE gp.group_id = $1
                "#,
                group.id
            )
            .fetch_all(db)
            .await?;

            // Fetch images for all products in this group
            let product_ids: Vec<i32> = products.iter().map(|p| p.id).collect();
            let images_map =
                Self::fetch_product_images(db, &product_ids, &cloudflare_service).await?;

            let products_brief = products
                .into_iter()
                .map(|product| {
                    let price = product
                        .price_str
                        .expect("Price should not be NULL")
                        .parse::<f64>()
                        .map_err(|e| {
                            AppError::InternalServerError(format!("Failed to parse price: {}", e))
                        })?;

                    let images = images_map.get(&product.id).cloned().unwrap_or_default();

                    Ok(ProductBrief {
                        id: product.id,
                        product_name: product.product_name,
                        images,
                        price,
                        category_name: product.category_name.unwrap(),
                        status: product.status,
                        description: product.description,
                    })
                })
                .collect::<Result<Vec<ProductBrief>, AppError>>()?;

            // Fetch services for this group
            let services = sqlx::query!(
                r#"
                SELECT s.id, s.service_name, s.pricing_type, COALESCE(c.name, 'Uncategorized') as category_name, s.status
                FROM services s
                JOIN group_services gs ON s.id = gs.service_id
                LEFT JOIN user_categories c ON s.category_id = c.id
                WHERE gs.group_id = $1
                "#,
                group.id
            )
            .fetch_all(db)
            .await?;

            // Fetch images for all services in this group
            let service_ids: Vec<i32> = services.iter().map(|s| s.id).collect();
            let service_images_map =
                Self::fetch_service_images(db, &service_ids, &cloudflare_service).await?;

            let services_brief = services
                .into_iter()
                .map(|service| {
                    let images = service_images_map
                        .get(&service.id)
                        .cloned()
                        .unwrap_or_default();

                    Ok(ServiceBrief {
                        id: service.id,
                        service_name: service.service_name,
                        images,
                        pricing_type: service.pricing_type,
                        category_name: service.category_name.unwrap(),
                        status: service.status,
                    })
                })
                .collect::<Result<Vec<ServiceBrief>, AppError>>()?;

            group_responses.push(GroupResponse {
                id: group.id,
                name: group.name,
                description: group.description,
                products: products_brief,
                services: services_brief,
                created_at: group.created_at,
                updated_at: group.updated_at,
            });
        }

        let response = GroupsListResponse {
            groups: group_responses,
            total,
            page,
            limit,
        };

        Ok(response)
    }

    pub async fn get_all_groups_brief(
        db: &PgPool,
        store_id: uuid::Uuid,
    ) -> Result<Vec<GroupBrief>, AppError> {
        let groups = sqlx::query_as::<_, GroupBrief>(
            r#"
            SELECT id, name FROM groups
            WHERE store_id = $1
            ORDER BY name
            "#,
        )
        .bind(store_id)
        .fetch_all(db)
        .await?;

        Ok(groups)
    }
}

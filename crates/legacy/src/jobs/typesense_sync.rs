use crate::config::Config;
use crate::errors::AppError;
use crate::models::product::Product;
use crate::models::service::Service;
use crate::services::typesense_service::{TypesenseAdminProductDoc, TypesenseProductDoc};
use crate::services::{QdrantService, StoreService, TypesenseService};
use log::{error, info, warn};
use sqlx::PgPool;
use uuid::Uuid;
use bigdecimal::{BigDecimal, ToPrimitive};

pub async fn sync_all_products_to_typesense(
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
    qdrant_service: Option<&QdrantService>,
) -> Result<(), AppError> {
    info!("Starting product sync to Typesense");

    // Only get approved products that need syncing
    let products = sqlx::query_as!(
        Product,
        r#"
        SELECT id, store_id as "store_id: Uuid", product_name, price, category_id, status, quantity,
               description, created_at, updated_at, needs_typesense_sync, last_synced_at,
               approval_status, approval_reason, approved_by, approved_at
        FROM products 
        WHERE needs_typesense_sync = true
        "#
    )
    .fetch_all(db)
    .await?;

    // Also handle products that were previously approved but are now declined/unapproved
    // Remove them from Typesense
    let unapproved_products = sqlx::query!(
        r#"
        SELECT id
        FROM products 
        WHERE approval_status != 'approved' AND last_synced_at IS NOT NULL
        "#
    )
    .fetch_all(db)
    .await?;

    // Remove unapproved products from Typesense
    for unapproved in unapproved_products {
        let product_id = unapproved.id;
        if let Err(e) = typesense.delete_product(&product_id.to_string()).await {
            warn!(
                "Failed to remove unapproved product {} from Typesense: {}",
                product_id, e
            );
        } else {
            // Update last_synced_at to NULL to mark as removed
            let _ = sqlx::query!(
                "UPDATE products SET last_synced_at = NULL WHERE id = $1",
                product_id
            )
            .execute(db)
            .await;
        }
    }

    // Also handle unapproved services - remove them from Typesense
    let unapproved_services = sqlx::query!(
        r#"
        SELECT id
        FROM services 
        WHERE approval_status != 'approved' AND last_synced_at IS NOT NULL
        "#
    )
    .fetch_all(db)
    .await?;

    // Remove unapproved services from Typesense
    for unapproved in unapproved_services {
        let service_id = unapproved.id;
        if let Err(e) = typesense.delete_service(&service_id.to_string()).await {
            warn!(
                "Failed to remove unapproved service {} from Typesense: {}",
                service_id, e
            );
        } else {
            // Update last_synced_at to NULL to mark as removed
            let _ = sqlx::query!(
                "UPDATE services SET last_synced_at = NULL WHERE id = $1",
                service_id
            )
            .execute(db)
            .await;
        }
    }

    info!("Found {} products that need syncing", products.len());

    let mut synced_count = 0;
    let mut error_count = 0;

    for product in products {
        match sync_single_product(&product, db, typesense, store_service, qdrant_service).await {
            Ok(_) => {
                synced_count += 1;
                info!("Synced product {} to Typesense", product.id);
            }
            Err(e) => {
                error_count += 1;
                error!("Failed to sync product {}: {}", product.id, e);
                // Continue with other products instead of failing completely
            }
        }
    }

    info!(
        "Completed product sync to Typesense. Synced: {}, Errors: {}",
        synced_count, error_count
    );

    if error_count > 0 {
        warn!("Some products failed to sync. Check logs for details.");
    }

    Ok(())
}

pub async fn sync_single_product(
    product: &Product,
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
    qdrant_service: Option<&QdrantService>,
) -> Result<(), AppError> {
    let store = store_service.get_store_by_int_id(product.store_id).await?;

    // Fetch all product images (without clip_embedding from DB)
    let product_images = sqlx::query!(
        "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
        product.id
    )
    .fetch_all(db)
    .await?;

    // Get config for Cloudflare delivery URL
    let config = crate::config::Config::from_env();
    let delivery_url = &config.cloudflare.delivery_url;

    // Generate image URLs
    let image_urls: Vec<String> = product_images
        .iter()
        .map(|img| {
            format!(
                "{}/{}/public",
                delivery_url,
                img.image_id
            )
        })
        .collect();

    // Get embeddings from Qdrant for the first image (if Qdrant is available)
    let image_embedding =
        if let (Some(qdrant), Some(first_image)) = (qdrant_service, product_images.first()) {
            // Parse image_id as UUID for Qdrant lookup
            if let Ok(image_uuid) = Uuid::parse_str(&first_image.image_id) {
                match qdrant.get_embedding(image_uuid).await {
                    Ok(embedding) => embedding,
                    Err(e) => {
                        warn!(
                            "Failed to get embedding from Qdrant for image {}: {}",
                            first_image.image_id, e
                        );
                        None
                    }
                }
            } else {
                warn!("Invalid UUID format for image_id: {}", first_image.image_id);
                None
            }
        } else {
            if qdrant_service.is_none() && product_images.first().is_some() {
                warn!(
                    "Qdrant service not available, skipping embedding retrieval for product {}",
                    product.id
                );
            }
            None
        };

    // Fetch category name
    let category_name = sqlx::query_scalar!(
        "SELECT name FROM product_categories WHERE id = $1",
        product.category_id
    )
    .fetch_optional(db)
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?
    .unwrap_or_else(|| "Unknown".to_string());

    let doc = TypesenseProductDoc {
        id: product.id.to_string(),
        user_id: product.store_id.to_string(),
        product_name: product.product_name.clone(),
        description: product.description.clone().unwrap_or_default(),
        category_id: product.category_id.to_string(),
        category_name,
        price: product.price,
        store_id: product.store_id.to_string(),
        store_name: store.name,
        store_address: store.address,
        store_location: if let (Some(lat), Some(lng)) = (store.latitude, store.longitude) {
            Some([lat, lng]) // Note: [latitude, longitude] order is important
        } else {
            None
        },
        image_embedding,
        image_urls: Some(image_urls),
        created_at: product.created_at.timestamp(),
        view_count: 0,
        purchase_count: 0,
        sales_velocity: 0.0,
        discount_percentage: None,
        is_featured: false,
        feature_type: None,
    };

    // Index the product in Typesense
    typesense.index_product(&doc).await?;

    // Update sync status in database
    sqlx::query!(
        r#"
        UPDATE products 
        SET needs_typesense_sync = false,
            last_synced_at = NOW()
        WHERE id = $1
        "#,
        product.id
    )
    .execute(db)
    .await?;

    info!("Successfully synced product {} to Typesense", product.id);
    Ok(())
}

pub async fn sync_all_admin_products_to_typesense(
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
) -> Result<(), AppError> {
    info!("Starting admin products and services sync to Typesense");

    let config = Config::from_env();
    let delivery_url = &config.cloudflare.delivery_url;

    // Get all products (including approval fields for admin collection)
    let products = sqlx::query_as!(
        Product,
        r#"
        SELECT id, store_id as "store_id: Uuid", product_name, price, category_id, status, quantity,
               description, created_at, updated_at, needs_typesense_sync, last_synced_at,
               approval_status, approval_reason, approved_by, approved_at
        FROM products
        "#
    )
    .fetch_all(db)
    .await?;

    // Get all services - need to manually map since Service struct uses f64 not BigDecimal
    let services_data = sqlx::query!(
        r#"
        SELECT id, store_id as "store_id: Uuid", service_name, category_id, description, 
               pricing_type, status, base_price, min_price, max_price,
               created_at, updated_at, needs_typesense_sync, last_synced_at,
               approval_status, approval_reason, approved_by, approved_at
        FROM services
        "#
    )
    .fetch_all(db)
    .await?;

    let services: Vec<Service> = services_data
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

    info!(
        "Found {} products and {} services to sync to admin collection",
        products.len(),
        services.len()
    );

    let mut synced_count = 0;
    let mut error_count = 0;

    // Sync products
    for product in products {
        match sync_single_admin_product(&product, db, typesense, store_service, delivery_url).await
        {
            Ok(_) => {
                synced_count += 1;
                if synced_count % 100 == 0 {
                    info!("Synced {} items to admin collection", synced_count);
                }
            }
            Err(e) => {
                error_count += 1;
                error!("Failed to sync admin product {}: {}", product.id, e);
            }
        }
    }

    // Sync services
    for service in services {
        match sync_single_admin_service(&service, db, typesense, store_service, delivery_url).await
        {
            Ok(_) => {
                synced_count += 1;
                if synced_count % 100 == 0 {
                    info!("Synced {} items to admin collection", synced_count);
                }
            }
            Err(e) => {
                error_count += 1;
                error!("Failed to sync admin service {}: {}", service.id, e);
            }
        }
    }

    info!(
        "Completed admin products/services sync to Typesense. Synced: {}, Errors: {}",
        synced_count, error_count
    );

    if error_count > 0 {
        warn!("Some admin items failed to sync. Check logs for details.");
    }

    Ok(())
}

async fn sync_single_admin_product(
    product: &Product,
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
    delivery_url: &str,
) -> Result<(), AppError> {
    let store = store_service.get_store_by_int_id(product.store_id).await?;

    // Get product images
    let product_images = sqlx::query!(
        "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
        product.id
    )
    .fetch_all(db)
    .await?;

    let image_urls: Vec<String> = product_images
        .iter()
        .map(|img| format!("{}/{}/public", delivery_url, img.image_id))
        .collect();

    // Get store logo URL (already formatted in StoreDto)
    let store_logo_url = store.logo_image_url.clone();

    // Calculate units sold from user_product_interactions
    let units_sold = sqlx::query_scalar!(
        r#"
        SELECT COALESCE(SUM(interaction_count), 0)::int as "units_sold!"
        FROM user_product_interactions
        WHERE product_id = $1 AND interaction_type = 'purchase'
        "#,
        product.id
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);

    // Calculate revenue
    let revenue =
        calculate_product_revenue(db, product.id, product.store_id, product.price, units_sold)
            .await;

    // Get store categories
    let store_categories = sqlx::query!(
        r#"
        SELECT scm.name
        FROM store_category_assignments sca
        INNER JOIN store_category_mappings scm ON sca.category_id = scm.id
        WHERE sca.store_id = $1 AND sca.category_type = 'system'
        ORDER BY scm.name
        "#,
        product.store_id
    )
    .fetch_all(db)
    .await?;

    let store_category = if store_categories.is_empty() {
        "Uncategorized".to_string()
    } else {
        store_categories
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };

    // Map product status to admin format
    let store_status = if store.status == "suspended" {
        "suspended".to_string()
    } else if product.status == "available" || product.status == "active" {
        "available".to_string()
    } else if product.status == "out_of_stock" {
        "out_of_stock".to_string()
    } else {
        product.status.clone()
    };

    let store_type = store.store_type.as_str().to_string();

    let doc = TypesenseAdminProductDoc {
        id: format!("product-{}", product.id), // Prefix to ensure uniqueness
        item_type: "product".to_string(),
        item_name: product.product_name.clone(),
        store_name: store.name,
        price: product.price,
        max_price: None,
        units_sold,
        revenue,
        store_category,
        store_status,
        store_type,
        store_id: product.store_id.to_string(),
        item_status: product.status.clone(),
        store_logo_url,
        image_urls,
        pricing_type: None,
    };

    typesense.index_admin_product(&doc).await?;
    Ok(())
}

pub async fn sync_single_admin_service(
    service: &Service,
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
    delivery_url: &str,
) -> Result<(), AppError> {
    let store = store_service.get_store_by_int_id(service.store_id).await?;

    // Get service images
    let service_images = sqlx::query!(
        "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY image_order",
        service.id
    )
    .fetch_all(db)
    .await?;

    let image_urls: Vec<String> = service_images
        .iter()
        .map(|img| format!("{}/{}/public", delivery_url, img.image_id))
        .collect();

    // Get store logo URL (already formatted in StoreDto)
    let store_logo_url = store.logo_image_url.clone();

    // Services don't have units_sold, set to 0
    let units_sold = 0;

    // For services, revenue is 0 (can be enhanced later with booking/purchase tracking)
    let revenue = 0.0;

    // Get store categories
    let store_categories = sqlx::query!(
        r#"
        SELECT scm.name
        FROM store_category_assignments sca
        INNER JOIN store_category_mappings scm ON sca.category_id = scm.id
        WHERE sca.store_id = $1 AND sca.category_type = 'system'
        ORDER BY scm.name
        "#,
        service.store_id
    )
    .fetch_all(db)
    .await?;

    let store_category = if store_categories.is_empty() {
        "Uncategorized".to_string()
    } else {
        store_categories
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };

    // Map service status to admin format
    let store_status = if store.status == "suspended" {
        "suspended".to_string()
    } else if service.status == "Available" {
        "available".to_string()
    } else if service.status == "Unavailable" {
        "out_of_stock".to_string()
    } else {
        service.status.clone()
    };

    let store_type = store.store_type.as_str().to_string();

    let price = match service.pricing_type.as_str() {
        "range" => service.min_price.as_ref().and_then(|v| v.to_f64()).unwrap_or(0.0),
        _ => service.base_price.as_ref().and_then(|v| v.to_f64()).unwrap_or(0.0),
    };

    let max_price = service.max_price.as_ref().and_then(|v| v.to_string().parse().ok());

    let doc = TypesenseAdminProductDoc {
        id: format!("service-{}", service.id), // Prefix to ensure uniqueness
        item_type: "service".to_string(),
        item_name: service.service_name.clone(),
        store_name: store.name,
        price,
        max_price,
        units_sold,
        revenue,
        store_category,
        store_status,
        store_type,
        store_id: service.store_id.to_string(),
        item_status: service.status.clone(),
        store_logo_url,
        image_urls,
        pricing_type: Some(service.pricing_type.clone()),
    };

    typesense.index_admin_product(&doc).await?;
    Ok(())
}

// Helper function to calculate product revenue
async fn calculate_product_revenue(
    db: &PgPool,
    product_id: i32,
    store_id: Uuid,
    product_price: f64,
    units_sold: i32,
) -> f64 {
    // Try to calculate revenue from cart items that were purchased
    // This is a simplified approach - in a production system, you'd track this through order_items
    // For now, we'll use: revenue = price * units_sold (since we're counting purchase interactions)

    // If we had an order_items table, we'd do:
    // SELECT SUM(quantity * price) FROM order_items WHERE product_id = $1 AND status = 'completed'

    // For now, estimate from units_sold and product price
    product_price * (units_sold as f64)
}

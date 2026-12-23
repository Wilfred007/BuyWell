use crate::config::Config;
use crate::errors::AppError;
use crate::models::store::Store;
use crate::services::typesense_service::TypesenseStoreDoc;
use crate::services::{LabelService, StoreService, TypesenseService};
use log::{error, info, warn};
use sqlx::PgPool;
use uuid::Uuid;

pub async fn sync_all_stores_to_typesense(
    db: &PgPool,
    typesense: &TypesenseService,
    store_service: &StoreService,
    label_service: &LabelService,
) -> Result<usize, AppError> {
    info!("Starting store sync to Typesense");

    // Only get stores that need syncing and are not hidden
    let stores = sqlx::query_as!(
        Store,
        r#"
        SELECT 
            id, owner_id, name, description, logo_url, banner_url, contact_email,
            store_type as "store_type: _", settings, status, created_at, updated_at,
            logo_image_id, banner_image_id, location, address, latitude, longitude,
            master_store_id, store_hierarchy_type as "store_hierarchy_type: _",
            cloned_profile_fields, suspension_reason, last_synced_at, needs_typesense_sync, is_hidden
        FROM stores 
        WHERE status = 'active' AND needs_typesense_sync = true AND is_hidden = false
        "#
    )
    .fetch_all(db)
    .await?;

    info!("Found {} stores that need syncing", stores.len());

    // Also handle stores that are hidden but were previously synced - remove them from Typesense
    let hidden_stores = sqlx::query!(
        r#"
        SELECT id
        FROM stores 
        WHERE is_hidden = true AND last_synced_at IS NOT NULL
        "#
    )
    .fetch_all(db)
    .await?;

    info!(
        "Found {} hidden stores to remove from Typesense",
        hidden_stores.len()
    );

    // Remove hidden stores from Typesense
    for hidden_store in hidden_stores {
        let store_id = hidden_store.id;
        if let Err(e) = typesense.delete_store(&store_id.to_string()).await {
            warn!(
                "Failed to remove hidden store {} from Typesense: {}",
                store_id, e
            );
        } else {
            // Update last_synced_at to NULL to mark as removed
            let _ = sqlx::query!(
                "UPDATE stores SET last_synced_at = NULL WHERE id = $1",
                store_id
            )
            .execute(db)
            .await;
            info!("Removed hidden store {} from Typesense", store_id);
        }
    }

    let mut synced_count = 0;
    let mut error_count = 0;

    for store in stores {
        match sync_single_store(&store, db, typesense, label_service).await {
            Ok(_) => {
                synced_count += 1;
                info!("Synced store {} to Typesense", store.id);
            }
            Err(e) => {
                error_count += 1;
                error!("Failed to sync store {}: {}", store.id, e);
                // Continue with other stores instead of failing completely
            }
        }
    }

    info!(
        "Completed store sync to Typesense. Synced: {}, Errors: {}",
        synced_count, error_count
    );

    if error_count > 0 {
        warn!("Some stores failed to sync. Check logs for details.");
    }

    Ok(synced_count)
}

async fn sync_single_store(
    store: &Store,
    db: &PgPool,
    typesense: &TypesenseService,
    label_service: &LabelService,
) -> Result<(), AppError> {
    // If store is hidden, delete it from Typesense instead of syncing
    if store.is_hidden {
        if let Err(e) = typesense.delete_store(&store.id.to_string()).await {
            warn!(
                "Failed to remove hidden store {} from Typesense: {}",
                store.id, e
            );
            return Err(e);
        }
        // Update last_synced_at to NULL to mark as removed
        sqlx::query!(
            "UPDATE stores SET needs_typesense_sync = false, last_synced_at = NULL WHERE id = $1",
            store.id
        )
        .execute(db)
        .await?;
        info!("Removed hidden store {} from Typesense", store.id);
        return Ok(());
    }
    // Calculate average price of products in this store
    let average_price = calculate_store_average_price(db, store.id).await?;

    // Get total product count
    let total_products = get_store_product_count(db, store.id).await?;

    // Get store labels/keywords
    let store_keywords = label_service
        .get_store_labels_as_strings(store.id)
        .await
        .unwrap_or_else(|e| {
            warn!("Failed to get store labels for store {}: {}", store.id, e);
            vec![]
        });

    // Construct proper Cloudflare image URL from logo_image_id
    let config = Config::from_env();
    let store_image_url = store
        .logo_image_id
        .as_ref()
        .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

    let doc = TypesenseStoreDoc {
        id: store.id.to_string(),
        store_name: store.name.clone(),
        description: store.description.clone().unwrap_or_default(),
        store_location: if let (Some(lat), Some(lng)) = (store.latitude, store.longitude) {
            [lat, lng]
        } else {
            [0.0, 0.0] // Default location if not set
        },
        store_address: store.address.clone().unwrap_or_default(),
        store_rating: None, // Store model doesn't have rating field
        is_store_open: store.status == "active", // Use status to determine if store is open
        response_time_hours: None, // Store model doesn't have this field
        total_products,
        created_at: store.created_at.timestamp(),
        average_price,
        is_verified: false, // Store model doesn't have this field, default to false
        delivery_options: vec![], // Store model doesn't have this field
        store_image_url,
        contact_phone: store.contact_email.clone(), // Use contact_email as contact info
        business_hours: None,                       // Store model doesn't have this field
        store_keywords,
    };

    // Index the store in Typesense
    typesense.index_store(&doc).await?;

    // Update sync status in database
    sqlx::query!(
        r#"
        UPDATE stores 
        SET needs_typesense_sync = false,
            last_synced_at = NOW()
        WHERE id = $1
        "#,
        store.id
    )
    .execute(db)
    .await?;

    info!("Successfully synced store {} to Typesense", store.id);

    // Update sync status in database
    sqlx::query!(
        r#"
        UPDATE stores 
        SET needs_typesense_sync = false,
            last_synced_at = NOW()
        WHERE id = $1
        "#,
        store.id
    )
    .execute(db)
    .await?;

    Ok(())
}

async fn calculate_store_average_price(
    db: &PgPool,
    store_id: Uuid,
) -> Result<Option<f64>, AppError> {
    let result = sqlx::query_scalar!(
        r#"
        SELECT AVG(price) as average_price
        FROM products 
        WHERE store_id = $1 AND status = 'Available'
        "#,
        store_id
    )
    .fetch_one(db)
    .await?;

    Ok(result)
}

async fn get_store_product_count(db: &PgPool, store_id: Uuid) -> Result<i32, AppError> {
    let count = sqlx::query_scalar!(
        r#"
        SELECT COUNT(*) as product_count
        FROM products 
        WHERE store_id = $1 AND status = 'Available'
        "#,
        store_id
    )
    .fetch_one(db)
    .await?;

    Ok(count.unwrap_or(0) as i32)
}

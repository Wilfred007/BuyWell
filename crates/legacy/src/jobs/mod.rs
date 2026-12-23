pub mod image_processing_worker;
pub mod paystack_reconciliation;
pub mod store_sync;
pub mod timeout_recovery_worker;
pub mod typesense_sync;

use crate::config::Config;
use crate::errors::AppError;
use crate::services::{QdrantService, StoreService, TypesenseService};
use sqlx::PgPool;

pub async fn run_typesense_sync(db: &PgPool, config: &Config) -> Result<(), AppError> {
    let typesense_service = TypesenseService::new(config.clone());
    let store_service = StoreService::new(db.clone(), config.clone());

    // Try to initialize QdrantService, but continue without it if it fails
    let qdrant_service = match &config.qdrant.api_key {
        Some(api_key) => {
            match QdrantService::new_with_api_key(
                &config.qdrant.url,
                api_key,
                config.qdrant.collection_name.clone(),
            )
            .await
            {
                Ok(service) => Some(service),
                Err(e) => {
                    log::warn!("Failed to initialize Qdrant service with API key: {}. Continuing without vector search capabilities.", e);
                    None
                }
            }
        }
        None => {
            match QdrantService::new(&config.qdrant.url, config.qdrant.collection_name.clone())
                .await
            {
                Ok(service) => Some(service),
                Err(e) => {
                    log::warn!("Failed to initialize Qdrant service: {}. Continuing without vector search capabilities.", e);
                    None
                }
            }
        }
    };

    // Initialize Typesense collections if needed
    typesense_service.init().await?;

    // Sync all products
    typesense_sync::sync_all_products_to_typesense(
        db,
        &typesense_service,
        &store_service,
        qdrant_service.as_ref(),
    )
    .await?;

    Ok(())
}

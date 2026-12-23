use crate::{
    config::Config, errors::AppError, middleware::auth::AuthenticatedUser,
    models::response::ApiResponse, models::store::store::StoreCloneRequest,
    services::store_clone_service::StoreCloneService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::{error, info};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

/// Clone an existing store
pub async fn clone_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
    payload: web::Json<StoreCloneRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let master_store_id = path.into_inner();

    info!(
        "User {} attempting to clone store {}",
        user_id, master_store_id
    );

    // Initialize store clone service
    let store_clone_service =
        StoreCloneService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Clone the store
    match store_clone_service
        .clone_store(user_id, master_store_id, payload.into_inner())
        .await
    {
        Ok(clone_response) => {
            info!(
                "Store cloned successfully: clone_id={}",
                clone_response.clone_store.id
            );
            Ok(HttpResponse::Created().json(ApiResponse::success(
                clone_response,
                "Store cloned successfully",
            )))
        }
        Err(e) => {
            error!("Failed to clone store: {}", e);
            Err(e)
        }
    }
}

/// Get store hierarchy (master store with all its clones)
pub async fn get_store_hierarchy(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let master_store_id = path.into_inner();

    info!(
        "User {} requesting hierarchy for store {}",
        user_id, master_store_id
    );

    // Initialize store clone service
    let store_clone_service =
        StoreCloneService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get store hierarchy
    match store_clone_service
        .get_store_hierarchy(master_store_id)
        .await
    {
        Ok(hierarchy) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            hierarchy,
            "Store hierarchy retrieved successfully",
        ))),
        Err(e) => {
            error!("Failed to get store hierarchy: {}", e);
            Err(e)
        }
    }
}

/// Get all clone stores for the authenticated user
pub async fn get_user_clone_stores(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("User {} requesting their clone stores", user_id);

    // Initialize store clone service
    let store_clone_service =
        StoreCloneService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get user's clone stores
    match store_clone_service.get_user_clone_stores(user_id).await {
        Ok(clone_stores) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            clone_stores,
            "Clone stores retrieved successfully",
        ))),
        Err(e) => {
            error!("Failed to get user clone stores: {}", e);
            Err(e)
        }
    }
}

/// Get all master stores for the authenticated user (stores that can be cloned)
pub async fn get_user_master_stores(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("User {} requesting their master stores", user_id);

    // Initialize store clone service
    let store_clone_service =
        StoreCloneService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get user's master stores
    match store_clone_service.get_user_master_stores(user_id).await {
        Ok(master_stores) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            master_stores,
            "Master stores retrieved successfully",
        ))),
        Err(e) => {
            error!("Failed to get user master stores: {}", e);
            Err(e)
        }
    }
}

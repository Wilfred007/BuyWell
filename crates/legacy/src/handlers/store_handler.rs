use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::{AuthenticatedAdmin, AuthenticatedUser},
    models::response::ApiResponse,
    models::store::store::{
        Store, StoreCategoryRequest, StoreCategoryResponse, StoreCreationRequest,
    },
    models::store::store_details::StoreDetailsQuery,
    models::store::store_rating::{StoreRatingRequest, StoreReviewRequest},
    services::{
        cloudflare_service::{CloudflareService, ImageOwnerType, ImageType},
        StoreService,
    },
};
use actix_multipart::Multipart;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use bytes::{Bytes, BytesMut};
use futures_util::{StreamExt, TryStreamExt};
use log::{error, info, warn};
use redis::Client as RedisClient;
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct ImageUploadQuery {
    pub include_config: Option<bool>,
    pub expiry: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StoreCategoryQuery {
    pub sort_by_stores: Option<bool>, // If true, sort categories by store count (descending)
}

#[derive(Debug, Serialize)]
pub struct StoreImageResponse {
    pub store_id: Uuid,
    pub image_id: String,
    pub image_url: String,
    pub image_type: String,
}

#[derive(Debug, Deserialize)]
pub struct StoreImageRequest {
    pub image_id: String,
    pub store_id: Uuid,
}

pub async fn create_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreCreationRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("Store creation request received for user_id: {}", user_id);

    // Create store service
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Create store
    let store_dto = store_service
        .create_store(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        store_dto,
        "Store created successfully",
    )))
}

pub async fn get_user_stores(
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

    // Create store service
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get user's stores
    let stores = store_service.get_user_stores(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stores,
        "Stores retrieved successfully",
    )))
}

pub async fn get_store_by_id(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner().0;

    // Create store service
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get store
    let store = store_service.get_store_by_id(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(store, "Store retrieved successfully")))
}

pub async fn rate_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreRatingRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    store_service
        .rate_store(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Store rated successfully")))
}

pub async fn get_user_store_rating(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let store_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let rating = store_service
        .get_user_store_rating(user_id, store_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        rating,
        "User store rating retrieved successfully",
    )))
}

pub async fn update_store_rating(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreRatingRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    store_service
        .rate_store(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Store rating updated successfully",
    )))
}

pub async fn generate_logo_upload_url(
    _req: HttpRequest,
    config: web::Data<Config>,
    query: web::Query<ImageUploadQuery>,
) -> Result<HttpResponse, AppError> {
    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Check if client wants validation config included
    let include_config = query.include_config.unwrap_or(false);

    // Generate upload URL with optional config
    let upload_response = cloudflare_service
        .generate_upload_url_with_config(include_config)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        upload_response,
        "Logo upload URL generated successfully",
    )))
}

pub async fn generate_banner_upload_url(
    _req: HttpRequest,
    config: web::Data<Config>,
    query: web::Query<ImageUploadQuery>,
) -> Result<HttpResponse, AppError> {
    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Check if client wants validation config included
    let include_config = query.include_config.unwrap_or(false);

    // Generate upload URL with optional config
    let upload_response = cloudflare_service
        .generate_upload_url_with_config(include_config)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        upload_response,
        "Banner upload URL generated successfully",
    )))
}

pub async fn update_store_logo(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreImageRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create store service
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Verify user owns the store
    let store_id = payload.store_id;
    if !store_service.user_owns_store(user_id, store_id).await? {
        return Err(AppError::AuthorizationError(
            "You do not own this store".to_string(),
        ));
    }

    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Validate the image exists in Cloudflare
    let image_id = &payload.image_id;
    match cloudflare_service.get_image_details(image_id).await {
        Ok(_) => {
            info!("Verified logo image exists in Cloudflare: {}", image_id);
        }
        Err(e) => {
            error!("Unable to verify logo image in Cloudflare: {}", e);
            return Err(AppError::ValidationError(format!(
                "Invalid image ID: {}",
                image_id
            )));
        }
    }

    // Tag the image with store metadata
    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "store_id".to_string(),
        serde_json::Value::String(store_id.to_string()),
    );
    metadata.insert(
        "user_id".to_string(),
        serde_json::Value::String(user_id.to_string()),
    );
    metadata.insert(
        "image_type".to_string(),
        serde_json::Value::String("logo".to_string()),
    );

    // Update image metadata in Cloudflare
    let _ = cloudflare_service
        .update_image(image_id, Some(serde_json::Value::Object(metadata)))
        .await;

    // Get current store details from database
    let store_details = sqlx::query_as::<_, Store>(
        "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active'",
    )
    .bind(store_id)
    .fetch_optional(pool.get_ref())
    .await?
    .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

    // If store already has a logo, delete it from Cloudflare if it's different from the new one
    if let Some(old_image_id) = &store_details.logo_image_id {
        if old_image_id != image_id {
            match cloudflare_service.delete_image(old_image_id).await {
                Ok(_) => info!("Successfully deleted old store logo: {}", old_image_id),
                Err(e) => warn!("Failed to delete old store logo {}: {}", old_image_id, e),
            }
        }
    }

    store_service
        .update_store_logo(store_id, image_id.clone())
        .await?;

    // Construct response
    let image_url = cloudflare_service.get_image_url(image_id);
    let response = StoreImageResponse {
        store_id,
        image_id: image_id.clone(),
        image_url,
        image_type: "logo".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Store logo updated successfully",
    )))
}

pub async fn update_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    payload: web::Json<crate::models::store::store::StoreUpdateRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let updated_store = store_service
        .update_store(store_id, user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        updated_store,
        "Store updated successfully",
    )))
}

pub async fn toggle_store_visibility(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    payload: web::Json<crate::models::store::store::ToggleStoreVisibilityRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_id = path.into_inner().0;
    let is_hidden = payload.into_inner().is_hidden;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let updated_store = store_service
        .toggle_store_visibility(store_id, user_id, is_hidden)
        .await?;

    let message = if is_hidden {
        "Store hidden successfully"
    } else {
        "Store made visible successfully"
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(updated_store, message)))
}

pub async fn update_store_banner(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreImageRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create store service
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Verify user owns the store
    let store_id = payload.store_id;
    if !store_service.user_owns_store(user_id, store_id).await? {
        return Err(AppError::AuthorizationError(
            "You do not own this store".to_string(),
        ));
    }

    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Validate the image exists in Cloudflare
    let image_id = &payload.image_id;
    match cloudflare_service.get_image_details(image_id).await {
        Ok(_) => {
            info!("Verified banner image exists in Cloudflare: {}", image_id);
        }
        Err(e) => {
            error!("Unable to verify banner image in Cloudflare: {}", e);
            return Err(AppError::ValidationError(format!(
                "Invalid image ID: {}",
                image_id
            )));
        }
    }

    // Tag the image with store metadata
    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "store_id".to_string(),
        serde_json::Value::String(store_id.to_string()),
    );
    metadata.insert(
        "user_id".to_string(),
        serde_json::Value::String(user_id.to_string()),
    );
    metadata.insert(
        "image_type".to_string(),
        serde_json::Value::String("banner".to_string()),
    );

    // Update image metadata in Cloudflare
    let _ = cloudflare_service
        .update_image(image_id, Some(serde_json::Value::Object(metadata)))
        .await;

    // Get current store details from database
    let store_details = sqlx::query_as::<_, Store>(
        "SELECT id, owner_id, name, description, logo_url, banner_url, contact_email, store_type, settings, status, created_at, updated_at, logo_image_id, banner_image_id, location, address, latitude, longitude, master_store_id, store_hierarchy_type, cloned_profile_fields, suspension_reason, needs_typesense_sync, last_synced_at, is_hidden FROM stores WHERE id = $1 AND status = 'active'",
    )
    .bind(store_id)
    .fetch_optional(pool.get_ref())
    .await?
    .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

    // If store already has a banner, delete it from Cloudflare if it's different from the new one
    if let Some(old_image_id) = &store_details.banner_image_id {
        if old_image_id != image_id {
            match cloudflare_service.delete_image(old_image_id).await {
                Ok(_) => info!("Successfully deleted old store banner: {}", old_image_id),
                Err(e) => warn!("Failed to delete old store banner {}: {}", old_image_id, e),
            }
        }
    }

    store_service
        .update_store_banner(store_id, image_id.clone())
        .await?;

    // Construct response
    let image_url = cloudflare_service.get_image_url(image_id);
    let response = StoreImageResponse {
        store_id,
        image_id: image_id.clone(),
        image_url,
        image_type: "banner".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Store banner updated successfully",
    )))
}

pub async fn create_or_update_review(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreReviewRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let review = store_service
        .create_or_update_review(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        review,
        "Review submitted successfully",
    )))
}

pub async fn get_store_reviews(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    query: web::Query<serde_json::Value>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner().0;
    let page = query.get("page").and_then(|v| v.as_i64()).map(|v| v as i32);
    let limit = query
        .get("limit")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);

    // Optional filter: review_type = \"order\" or \"call\"
    let review_type = query
        .get("review_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let reviews = store_service
        .get_store_reviews(store_id, page, limit, review_type)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        reviews,
        "Store reviews retrieved successfully",
    )))
}

pub async fn get_user_review(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let store_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let review = store_service.get_user_review(user_id, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        review,
        "User review retrieved successfully",
    )))
}

pub async fn delete_review(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let store_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    store_service.delete_review(user_id, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Review deleted successfully",
    )))
}

// Store Category Handlers

/// Get all available store categories
pub async fn get_store_categories(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<StoreCategoryQuery>,
) -> Result<HttpResponse, AppError> {
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let categories = store_service
        .get_store_categories(query.sort_by_stores)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        categories,
        "Store categories retrieved successfully",
    )))
}

/// Create a new store category (admin only)
pub async fn create_store_category(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<StoreCategoryRequest>,
) -> Result<HttpResponse, AppError> {
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let category = store_service
        .create_store_category(payload.into_inner())
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        category,
        "Store category created successfully",
    )))
}

/// Upload a store category with image (Admin only)
/// Accepts multipart form with:
/// - category_data: JSON string containing category information (name, description)
/// - image: The image file to upload for the category
pub async fn upload_store_category_with_image(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    mut payload: Multipart,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;
    let _admin_id = authenticated_admin.admin_id;

    info!(
        "Upload store category with image request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let mut category_data: Option<StoreCategoryRequest> = None;
    let mut image_data: Option<(String, String, Bytes)> = None;

    // Parse multipart form
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "category_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading category data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            category_data = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid category data JSON: {}", e))
            })?);
        } else if field_name == "image" || field_name == "category_image" {
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("category_image_{}.jpg", uuid::Uuid::new_v4()));
            let content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());
            let mut image_bytes = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let data = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading image: {}", e))
                })?;
                image_bytes.extend_from_slice(&data);
                if image_bytes.len() > 10_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 10MB)".to_string(),
                    ));
                }
            }
            if !image_bytes.is_empty() {
                image_data = Some((filename, content_type, image_bytes.freeze()));
            }
        }
    }

    let mut category_request = category_data
        .ok_or_else(|| AppError::ValidationError("Missing category_data field".to_string()))?;

    // Upload image if provided
    if let Some((filename, content_type, image_bytes)) = image_data {
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());
        let upload_result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                image_bytes,
                &content_type,
                ImageOwnerType::Store,
                ImageType::Logo, // Using Logo as closest match for category icon
                None,
                3,
            )
            .await?;

        // Set the icon URL in the category request
        category_request.icon = Some(cloudflare_service.get_image_url(&upload_result.id));
    }

    // Create category with uploaded image
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let category = store_service
        .create_store_category(category_request)
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        category,
        "Store category uploaded successfully",
    )))
}

/// Assign categories to a store
pub async fn assign_store_categories(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    payload: web::Json<Vec<i32>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let store_id = path.into_inner().0;
    let category_ids = payload.into_inner();

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Verify user owns the store
    if !store_service.user_owns_store(user_id, store_id).await? {
        return Err(AppError::ForbiddenError(
            "You don't have permission to modify this store".to_string(),
        ));
    }

    store_service
        .assign_store_categories(store_id, category_ids)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Store categories assigned successfully",
    )))
}

/// Get store with its categories
pub async fn get_store_with_categories(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let store_with_categories = store_service.get_store_with_categories(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        store_with_categories,
        "Store with categories retrieved successfully",
    )))
}

/// Get stores by category
pub async fn get_stores_by_category(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(i32,)>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner().0;

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let stores = store_service.get_stores_by_category(category_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stores,
        "Stores retrieved successfully",
    )))
}

#[derive(Debug, Deserialize)]
pub struct VendorsByCategoryQuery {
    pub page: Option<i32>,
    pub limit: Option<i32>,
    pub review_limit: Option<i32>,
}

/// Get vendors (stores) by category with their services and reviews
pub async fn get_vendors_by_category(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    redis_client: web::Data<RedisClient>,
    path: web::Path<(i32,)>,
    query: web::Query<VendorsByCategoryQuery>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner().0;

    // Validate pagination parameters
    if let Some(page) = query.page {
        if page < 1 {
            return Err(AppError::ValidationError(
                "Page must be positive".to_string(),
            ));
        }
    }

    if let Some(limit) = query.limit {
        if limit < 1 || limit > 50 {
            return Err(AppError::ValidationError(
                "Limit must be between 1 and 50".to_string(),
            ));
        }
    }

    if let Some(review_limit) = query.review_limit {
        if review_limit < 1 || review_limit > 20 {
            return Err(AppError::ValidationError(
                "Review limit must be between 1 and 20".to_string(),
            ));
        }
    }

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let vendors = store_service
        .get_vendors_by_category(
            category_id,
            query.page,
            query.limit,
            query.review_limit,
            Some(redis_client.get_ref()),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        vendors,
        "Vendors retrieved successfully",
    )))
}

/// Get all stores grouped by categories with counts
pub async fn get_stores_by_categories(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let stores_by_categories = store_service.get_stores_by_categories().await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stores_by_categories,
        "Stores by categories retrieved successfully",
    )))
}

/// Remove a category from a store
pub async fn remove_store_category(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid, i32)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let (store_id, category_id) = path.into_inner();

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Verify user owns the store
    if !store_service.user_owns_store(user_id, store_id).await? {
        return Err(AppError::ForbiddenError(
            "You don't have permission to modify this store".to_string(),
        ));
    }

    store_service
        .remove_store_category(store_id, category_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Store category removed successfully",
    )))
}

pub async fn update_store_category(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<i32>,
    payload: web::Json<StoreCategoryRequest>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner();
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let category = store_service
        .update_store_category(category_id, payload.into_inner())
        .await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Store category updated successfully",
    )))
}

/// Get all store categories (Admin only)
pub async fn get_all_store_categories(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    info!("Get all store categories request received");

    // Get all categories without pagination or search
    let categories = sqlx::query_as::<_, (i32, String, Option<String>, Option<String>)>(
        "SELECT id, name, description, icon FROM store_category_mappings ORDER BY name ASC",
    )
    .fetch_all(pool.get_ref())
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    let category_responses: Vec<StoreCategoryResponse> = categories
        .into_iter()
        .map(|(id, name, description, icon)| StoreCategoryResponse {
            id,
            name,
            description,
            icon,
            is_active: true,
            store_count: None,
        })
        .collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category_responses,
        "Store categories retrieved successfully",
    )))
}

/// Get store category by ID (Admin only)
pub async fn get_store_category_by_id(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let category_id = path.into_inner();
    info!(
        "Get store category by ID request received for category_id: {}",
        category_id
    );

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let categories = store_service.get_store_categories(None).await?;

    let category = categories
        .into_iter()
        .find(|c| c.id == category_id)
        .ok_or_else(|| AppError::NotFoundError("Store category not found".to_string()))?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Store category retrieved successfully",
    )))
}

/// Update store category with image (Admin only)
/// Accepts multipart form with:
/// - category_data: JSON string containing category update information
/// - image: Optional image file to upload for the category
pub async fn update_store_category_with_image(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<i32>,
    mut payload: Multipart,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let category_id = path.into_inner();
    info!(
        "Update store category with image request received for category_id: {}",
        category_id
    );

    let mut category_data: Option<StoreCategoryRequest> = None;
    let mut image_data: Option<(String, String, Bytes)> = None;

    // Parse multipart form
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "category_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading category data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            category_data = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid category data JSON: {}", e))
            })?);
        } else if field_name == "image" || field_name == "category_image" {
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("category_image_{}.jpg", uuid::Uuid::new_v4()));
            let content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());
            let mut image_bytes = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let data = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading image: {}", e))
                })?;
                image_bytes.extend_from_slice(&data);
                if image_bytes.len() > 10_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 10MB)".to_string(),
                    ));
                }
            }
            if !image_bytes.is_empty() {
                image_data = Some((filename, content_type, image_bytes.freeze()));
            }
        }
    }

    let mut category_request = category_data
        .ok_or_else(|| AppError::ValidationError("Missing category_data field".to_string()))?;

    // Upload image if provided
    if let Some((filename, content_type, image_bytes)) = image_data {
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());
        let upload_result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                image_bytes,
                &content_type,
                ImageOwnerType::Store,
                ImageType::Logo,
                None,
                3,
            )
            .await?;

        // Set the icon URL in the category request
        category_request.icon = Some(cloudflare_service.get_image_url(&upload_result.id));
    }

    // Update category with uploaded image
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let category = store_service
        .update_store_category(category_id, category_request)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Store category updated successfully",
    )))
}

pub async fn delete_store_category(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner();
    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    store_service.delete_store_category(category_id).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Store category deleted successfully",
    )))
}

/// Get comprehensive store details including products grouped by categories and reviews
pub async fn get_store_details(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    query: web::Query<StoreDetailsQuery>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner().0;
    let query_params = query.into_inner();

    // Validate pagination parameters
    if let Some(page) = query_params.category_page {
        if page < 1 {
            return Err(AppError::ValidationError(
                "Category page must be positive".to_string(),
            ));
        }
    }

    if let Some(limit) = query_params.category_limit {
        if limit < 1 || limit > 50 {
            return Err(AppError::ValidationError(
                "Category limit must be between 1 and 50".to_string(),
            ));
        }
    }

    if let Some(products_per_category_limit) = query_params.products_per_category_limit {
        if products_per_category_limit < 1 || products_per_category_limit > 20 {
            return Err(AppError::ValidationError(
                "Products per category limit must be between 1 and 20".to_string(),
            ));
        }
    }

    if let Some(page) = query_params.products_per_category_page {
        if page < 1 {
            return Err(AppError::ValidationError(
                "Products per category page must be positive".to_string(),
            ));
        }
    }

    if let Some(page) = query_params.all_page {
        if page < 1 {
            return Err(AppError::ValidationError(
                "All products page must be positive".to_string(),
            ));
        }
    }

    if let Some(limit) = query_params.all_limit {
        if limit < 1 || limit > 50 {
            return Err(AppError::ValidationError(
                "All products limit must be between 1 and 50".to_string(),
            ));
        }
    }

    if let Some(page) = query_params.review_page {
        if page < 1 {
            return Err(AppError::ValidationError(
                "Review page must be positive".to_string(),
            ));
        }
    }

    if let Some(limit) = query_params.review_limit {
        if limit < 1 || limit > 50 {
            return Err(AppError::ValidationError(
                "Review limit must be between 1 and 50".to_string(),
            ));
        }
    }

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    let store_details = store_service
        .get_store_details(store_id, query_params)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        store_details,
        "Store details retrieved successfully",
    )))
}

/// Get paginated products for a category (discovery screen products tab)
pub async fn get_category_products(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(i32,)>,
    query: web::Query<crate::models::keyword::keyword::ProductsQuery>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner().0;
    info!("Get category products request for category_id: {}", category_id);

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = store_service
        .get_category_products(category_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Category products retrieved successfully",
    )))
}

/// Get paginated services for a category (discovery screen services tab)
pub async fn get_category_services(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(i32,)>,
    query: web::Query<crate::models::keyword::keyword::ServicesQuery>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner().0;
    info!("Get category services request for category_id: {}", category_id);

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = store_service
        .get_category_services(category_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Category services retrieved successfully",
    )))
}

/// Get paginated reviews for a category (discovery screen reviews tab)
pub async fn get_category_reviews(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(i32,)>,
    query: web::Query<crate::models::keyword::keyword::ReviewsQuery>,
) -> Result<HttpResponse, AppError> {
    let category_id = path.into_inner().0;
    info!("Get category reviews request for category_id: {}", category_id);

    let store_service = StoreService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = store_service
        .get_category_reviews(category_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Category reviews retrieved successfully",
    )))
}

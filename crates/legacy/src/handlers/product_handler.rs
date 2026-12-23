use crate::config::Config;
use crate::errors::AppError;
use crate::middleware::auth::{extract_store_id, AuthenticatedUser};
use crate::models::product::Product;
use crate::models::product::{
    AddCategoryRequest, CreateCategoryRequest, CreateProductRequest, ProductImageDetails,
    ProductWithImagesResponse, RemoveProductImagesRequest, UpdateCategoryRequest,
    UpdateProductRequest,
};
use crate::models::response::ApiResponse;
use crate::services::cloudflare_service::CloudflareService;
use crate::services::image_processing_service::ImageProcessingService;
use crate::services::{NotificationService, ProductLikeService, ProductService};
use actix_multipart::Multipart;
use actix_web::web::Bytes;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use bytes::BytesMut;
use futures::{StreamExt, TryStreamExt};
use log::info;
use serde_json::Value as JsonValue;
use sqlx::PgPool;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;
use validator::Validate;

#[derive(serde::Deserialize)]
pub struct CreateProductQueryParams {
    pub store_id: Option<Uuid>,
}

#[derive(serde::Deserialize)]
pub struct ProductQueryParams {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub category_id: Option<i32>,
    pub store_id: Option<Uuid>,
}

#[derive(serde::Deserialize)]
pub struct StoreIdQueryParams {
    pub store_id: Option<Uuid>,
}

pub async fn get_store_products(
    req: HttpRequest,
    query: web::Query<ProductQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>, // Add config parameter
) -> Result<HttpResponse, AppError> {
    // Use the helper function to resolve store ID
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(60);

    if page < 1 || limit < 1 || limit > 100 {
        return Err(AppError::BadRequestError(
            "Invalid pagination parameters".to_string(),
        ));
    }

    let products =
        ProductService::get_store_products(&db, store_id, page, limit, query.category_id).await?;

    let response = ApiResponse::success(products, "Products retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

// Add this helper function
async fn resolve_store_id(
    req: &HttpRequest,
    db: &PgPool,
    _config: &Config,
    query_store_id: Option<Uuid>,
) -> Result<Uuid, AppError> {
    match query_store_id {
        Some(store_id) => {
            // Validate that the user has access to this store
            let extensions = req.extensions();
            let authenticated_user = extensions
                .get::<crate::middleware::auth::AuthenticatedUser>()
                .ok_or_else(|| {
                    AppError::AuthenticationError("Authentication required.".to_string())
                })?;
            let user_id = authenticated_user.user_id;

            // Check if user has access to this store (direct ownership, team member, or master store access)
            let has_access = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    -- Direct ownership of the store
                    SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
                    UNION
                    -- Team member of the store
                    SELECT 1 FROM store_team_members stm 
                    WHERE stm.store_id = $1 AND stm.user_id = $2 AND stm.status = 'active'
                    UNION
                    -- For cloned stores: owner or team member of the master store
                    SELECT 1 FROM stores s
                    JOIN stores master ON s.master_store_id = master.id
                    WHERE s.id = $1 AND s.store_hierarchy_type = 'clone' AND master.owner_id = $2
                    UNION
                    SELECT 1 FROM stores s
                    JOIN store_team_members stm ON s.master_store_id = stm.store_id
                    WHERE s.id = $1 AND s.store_hierarchy_type = 'clone' 
                    AND stm.user_id = $2 AND stm.status = 'active'
                )
                "#,
            )
            .bind(store_id)
            .bind(user_id)
            .fetch_one(db)
            .await?;

            if !has_access {
                return Err(AppError::AuthorizationError(
                    "You do not have access to the specified store".to_string(),
                ));
            }

            Ok(store_id)
        }
        None => extract_store_id(req, db).await,
    }
}

pub async fn _create_product(
    req: HttpRequest,
    data: web::Json<CreateProductRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let store_id: Uuid = resolve_store_id(&req, &db, &config, None).await?;

    // Extract user ID from the request
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;
    let user_id = authenticated_user.user_id;

    let product_data = data.into_inner();
    product_data.validate()?;
    let product = ProductService::create_product(&db, store_id, user_id, product_data).await?;

    let response = ApiResponse::success(product, "Product created successfully");
    Ok(HttpResponse::Created().json(response))
}

pub async fn update_product(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    mut payload: Multipart,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    notification_service: web::Data<Arc<NotificationService>>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;
    let product_id = path.into_inner();

    // Extract user ID from the request
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;
    let user_id = authenticated_user.user_id;

    let mut update_req: Option<UpdateProductRequest> = None;
    let mut new_images: Vec<(String, String, Bytes)> = Vec::new();

    // Parse multipart form data
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "product_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading product data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            update_req = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid product data JSON: {}", e))
            })?);
            if let Some(ref req) = update_req {
                req.validate().map_err(|e| {
                    AppError::ValidationError(format!("Invalid product data: {}", e))
                })?;
            }
        } else if field_name == "images" || field_name.starts_with("image") {
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("product_image_{}.jpg", Uuid::new_v4()));
            let content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());
            let mut image_bytes = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let data = chunk
                    .map_err(|e| AppError::ValidationError(format!("Error reading file: {}", e)))?;
                image_bytes.extend_from_slice(&data);
                if image_bytes.len() > 10_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 10MB)".to_string(),
                    ));
                }
            }
            if !image_bytes.is_empty() {
                new_images.push((filename, content_type, image_bytes.freeze()));
            }
        }
    }

    let mut update_req = update_req
        .ok_or_else(|| AppError::ValidationError("Missing product_data field".to_string()))?;

    // Fetch current image IDs
    let current_images = sqlx::query_scalar::<_, String>(
        "SELECT image_id FROM product_images WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_all(&**db)
    .await?;

    // Filter images to remove (only those that exist)
    let images_to_remove: Vec<String> = match &update_req.remove_images {
        Some(images) => images
            .iter()
            .filter(|id| current_images.contains(id))
            .cloned()
            .collect(),
        None => Vec::new(),
    };

    // Upload new images to Cloudflare
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let batch_token = cloudflare_service.get_batch_token().await?;

    let upload_futures = new_images
        .into_iter()
        .map(|(filename, content_type, image_bytes)| {
            let cloudflare_service = cloudflare_service.clone();
            let batch_token = batch_token.clone();
            async move {
                let mut metadata = HashMap::new();
                metadata.insert(
                    "store_id".to_string(),
                    JsonValue::String(store_id.to_string()),
                );
                metadata.insert(
                    "product_id".to_string(),
                    JsonValue::String(product_id.to_string()),
                );
                metadata.insert(
                    "purpose".to_string(),
                    JsonValue::String("product".to_string()),
                );
                let upload_result = cloudflare_service
                    .upload_image_to_batch(
                        &batch_token,
                        &filename,
                        image_bytes,
                        &content_type,
                        Some(JsonValue::Object(
                            metadata
                                .into_iter()
                                .collect::<serde_json::Map<String, JsonValue>>(),
                        )),
                    )
                    .await?;
                Ok::<String, AppError>(upload_result.id)
            }
        });

    let new_image_ids = futures::stream::iter(upload_futures)
        .buffered(5) // Increased from 2 to 5 for better concurrency
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<String>, _>>()?;

    // Validate total images (max 5)
    let current_count = current_images.len() - images_to_remove.len();
    let new_count = current_count + new_image_ids.len();
    if new_count > 5 {
        return Err(AppError::ValidationError(
            "Maximum of 5 images allowed per product".to_string(),
        ));
    }

    // Add new image IDs to the request only if there are new images
    if !new_image_ids.is_empty() {
        update_req.add_images = Some(new_image_ids);
    }

    // Update product and images
    let updated_product = ProductService::update_product(
        &db,
        product_id,
        store_id,
        user_id,
        update_req.clone(),
        notification_service.get_ref().clone(),
        product_like_service.get_ref().clone(),
    )
    .await?;

    // Prepare response with updated images
    let product_response = ProductService::get_product_response(&db, updated_product).await?;
    let image_ids = sqlx::query_scalar::<_, String>(
        "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
    )
    .bind(product_id)
    .fetch_all(&**db)
    .await?;

    let images = image_ids
        .into_iter()
        .map(|id| {
            let url = cloudflare_service.get_image_url(&id);
            ProductImageDetails {
                id: id.clone(),
                url,
                filename: format!("product_image_{}.jpg", id),
            }
        })
        .collect::<Vec<_>>();

    let response = ProductWithImagesResponse {
        product: product_response,
        images,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Product updated successfully",
    )))
}

pub async fn delete_product(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;
    let product_id = path.into_inner();

    ProductService::delete_product(&db, product_id, store_id).await?;

    let response = ApiResponse::<()>::message_only("Product deleted successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_product(
    path: web::Path<i32>,
    db: web::Data<PgPool>,
    config: web::Data<Config>, // Add config to get CloudflareService
) -> Result<HttpResponse, AppError> {
    let product_id = path.into_inner();

    // Fetch the raw product entity first
    let product_entity = sqlx::query_as!(
        Product,
        "SELECT id, store_id as \"store_id: Uuid\", 
        product_name, price, category_id, status, quantity, description, 
        needs_typesense_sync, last_synced_at, created_at, updated_at,
        approval_status, approval_reason, approved_by, approved_at
        FROM products WHERE id = $1",
        product_id
    )
    .fetch_one(&**db)
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => {
            AppError::NotFoundError(format!("Product with ID {} not found", product_id))
        }
        _ => AppError::DatabaseError(e.to_string()),
    })?;

    // Use ProductService::get_product_response to get the detailed product response
    // This already includes complimentary/extras groups and the main product image URL
    let product_response = ProductService::get_product_response(&db, product_entity).await?;

    // Fetch all associated images for this product
    let image_ids = sqlx::query_scalar::<_, String>(
        "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
    )
    .bind(product_id)
    .fetch_all(&**db)
    .await?;

    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let images: Vec<ProductImageDetails> = image_ids
        .into_iter()
        .map(|id| {
            let url = cloudflare_service.get_image_url(&id);
            // Attempt to derive a filename, or use a default if not possible
            // This might need adjustment if you store original filenames elsewhere
            let filename = format!("product_image_{}.jpg", id);
            ProductImageDetails { id, url, filename }
        })
        .collect();

    let response_data = ProductWithImagesResponse {
        product: product_response,
        images,
    };

    let response = ApiResponse::success(response_data, "Product retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_categories(db: web::Data<PgPool>) -> Result<HttpResponse, AppError> {
    let categories = ProductService::get_categories(&db).await?;

    let response = ApiResponse::success(categories, "Categories retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

/// Create a product with direct image upload
///
/// This endpoint handles both product data and image upload in a single request.
/// It accepts a multipart form with:
/// - product_data: JSON string containing product information
/// - product_image: The image file to upload for the product
pub async fn create_product_with_images(
    req: HttpRequest,
    query: web::Query<CreateProductQueryParams>, // Add query parameters
    mut payload: Multipart,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Use the new helper function to resolve store ID
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;

    // Extract user ID from the request
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<crate::middleware::auth::AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;
    let user_id = authenticated_user.user_id;

    let mut product_data: Option<CreateProductRequest> = None;
    let mut image_files: Vec<(String, String, Bytes)> = Vec::new();

    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "product_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading product data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            product_data = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid product data JSON: {}", e))
            })?);
            if let Some(ref data) = product_data {
                data.validate().map_err(|e| {
                    AppError::ValidationError(format!("Invalid product data: {}", e))
                })?;
            }
        } else if field_name == "images" || field_name.starts_with("product_image") {
            if image_files.len() >= 5 {
                return Err(AppError::ValidationError(
                    "Maximum of 5 images allowed per product".to_string(),
                ));
            }
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("product_image_{}.jpg", uuid::Uuid::new_v4()));
            let content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());
            let mut image_bytes = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let data = chunk.map_err(|e| {
                    log::error!("Error reading image chunk: {}", e);
                    AppError::ValidationError(format!("Error reading file: {}", e))
                })?;
                image_bytes.extend_from_slice(&data);
                if image_bytes.len() > 10_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 10MB)".to_string(),
                    ));
                }
            }
            if !image_bytes.is_empty() {
                image_files.push((filename, content_type, image_bytes.freeze()));
            }
        }
    }

    let product_data = product_data
        .ok_or_else(|| AppError::ValidationError("Missing product_data field".to_string()))?;

    // Require at least one image
    if image_files.is_empty() {
        return Err(AppError::BadRequestError(
            "At least one product image is required".to_string(),
        ));
    }
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let product =
        ProductService::create_product(&db, store_id, user_id, product_data.clone()).await?;
    let batch_token = cloudflare_service.get_batch_token().await?;

    let upload_futures = image_files.into_iter().enumerate().map(
        |(index, (filename, content_type, image_bytes))| {
            let cloudflare_service = cloudflare_service.clone();
            let batch_token = batch_token.clone();
            let product_id = product.id;
            let store_id = store_id;
            async move {
                info!(
                    "Uploading product image {}: {} ({} bytes)",
                    index + 1,
                    filename,
                    image_bytes.len()
                );
                info!("Using batch token: {}", batch_token);
                let mut metadata = HashMap::new();
                metadata.insert(
                    "store_id".to_string(),
                    JsonValue::String(store_id.to_string()),
                );
                metadata.insert(
                    "product_id".to_string(),
                    JsonValue::String(product_id.to_string()),
                );
                metadata.insert(
                    "purpose".to_string(),
                    JsonValue::String("product".to_string()),
                );
                let upload_result = cloudflare_service
                    .upload_image_to_batch(
                        &batch_token,
                        &filename,
                        image_bytes,
                        &content_type,
                        Some(JsonValue::Object(metadata.into_iter().collect())),
                    )
                    .await?;
                let image_id = upload_result.id.clone();
                let image_url = cloudflare_service.get_image_url(&image_id);
                Ok::<(String, String, String, usize), AppError>((
                    image_id, image_url, filename, index,
                ))
            }
        },
    );

    let uploaded_images_data = futures::stream::iter(upload_futures)
        .buffered(5) // Increased from 2 to 5 for better concurrency
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;

    if !uploaded_images_data.is_empty() {
        let _image_processing_service =
            ImageProcessingService::new(Arc::new(db.get_ref().clone()), config.get_ref().clone())
                .await
                .map_err(|e| {
                    AppError::ExternalServiceError(format!(
                        "Failed to initialize image processing service: {}",
                        e
                    ))
                })?;

        // Insert images and queue for processing in a single transaction
        let mut tx = db
            .begin()
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to start transaction: {}", e)))?;

        for (index, (image_id, _image_url, _filename, display_order)) in
            uploaded_images_data.iter().enumerate()
        {
            // Insert product image and get the ID
            let product_image_id = sqlx::query_scalar!(
                "INSERT INTO product_images (product_id, image_id, display_order) VALUES ($1, $2, $3) RETURNING id",
                product.id,
                image_id,
                *display_order as i32
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                log::error!("Error inserting product image {}: {}", index, e);
                AppError::DatabaseError(format!("Failed to save product image: {}", e))
            })?;

            // Immediately queue for processing
            sqlx::query!(
                "INSERT INTO image_processing_queue (product_image_id, image_id) VALUES ($1, $2)",
                product_image_id,
                image_id
            )
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                log::error!("Error queueing image {} for processing: {}", image_id, e);
                AppError::DatabaseError(format!("Failed to queue image for processing: {}", e))
            })?;

            info!(
                "Queued image {} for processing (product_image_id: {})",
                image_id, product_image_id
            );
        }

        // Commit everything atomically
        tx.commit().await.map_err(|e| {
            log::error!("Failed to commit image transaction: {}", e);
            AppError::DatabaseError(format!("Failed to save images: {}", e))
        })?;
    }

    let uploaded_images: Vec<ProductImageDetails> = uploaded_images_data
        .into_iter()
        .map(
            |(image_id, image_url, filename, _index)| ProductImageDetails {
                id: image_id,
                url: image_url,
                filename,
            },
        )
        .collect();

    let product_response = ProductService::get_product_response(&db, product).await?;
    let response = ProductWithImagesResponse {
        product: product_response,
        images: uploaded_images,
    };

    Ok(HttpResponse::Created().json(ApiResponse::success(
        response,
        "Product created with images successfully",
    )))
}

pub async fn remove_product_images(
    req: HttpRequest,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    data: web::Json<RemoveProductImagesRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Validate the request data
    data.validate()
        .map_err(|e| AppError::ValidationError(format!("Validation failed: {}", e)))?;

    // Extract store ID from the authenticated user or query params
    let store_id = resolve_store_id(&req, &db, &config, query.store_id).await?;
    let product_id = path.into_inner();

    // Call the service to remove images
    let response =
        ProductService::remove_product_images(&db, product_id, store_id, data.into_inner()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Images removed successfully",
    )))
}

// Custom Product Category Handlers

/// Get available categories for a store (global + custom)
pub async fn get_store_available_categories(
    _req: HttpRequest,
    path: web::Path<(Uuid,)>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let _store_id = path.into_inner().0;

    let _product_service = ProductService::new();

    let categories = ProductService::get_categories(db.get_ref()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        categories,
        "Store available categories retrieved successfully",
    )))
}

/// Create a custom category for a store
pub async fn create_custom_category(
    req: HttpRequest,
    path: web::Path<(Uuid,)>,
    payload: web::Json<CreateCategoryRequest>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    use crate::middleware::auth::AuthenticatedUser;

    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    let _store_id = path.into_inner().0;
    let request = payload.into_inner();

    // Note: Categories are now global, so we don't need store-specific validation
    // This endpoint now creates global categories that all stores can use

    let _product_service = ProductService::new();

    let category = ProductService::create_category(db.get_ref(), request).await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        category,
        "Category created successfully",
    )))
}

/// Update a custom category
pub async fn update_custom_category(
    req: HttpRequest,
    path: web::Path<(Uuid, i32)>,
    payload: web::Json<UpdateCategoryRequest>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    use crate::middleware::auth::AuthenticatedUser;

    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    let (_store_id, category_id) = path.into_inner();

    // Note: Categories are now global, so we don't need store-specific validation
    // This endpoint now updates global categories that all stores can use

    let _product_service = ProductService::new();

    let category =
        ProductService::update_category(db.get_ref(), category_id, payload.into_inner()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Category updated successfully",
    )))
}

/// Delete a custom category
pub async fn delete_custom_category(
    req: HttpRequest,
    path: web::Path<(Uuid, i32)>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    use crate::middleware::auth::AuthenticatedUser;

    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    let (_store_id, category_id) = path.into_inner();

    // Note: Categories are now global, so we don't need store-specific validation
    // This endpoint now deletes global categories

    let _product_service = ProductService::new();

    ProductService::delete_category(db.get_ref(), category_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Custom category deleted successfully",
    )))
}

/// Get products by store category
pub async fn get_products_by_store_category(
    path: web::Path<(Uuid, i32)>,
    query: web::Query<ProductQueryParams>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let (store_id, category_id) = path.into_inner();
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(10);

    if page < 1 || limit < 1 || limit > 100 {
        return Err(AppError::BadRequestError(
            "Invalid pagination parameters".to_string(),
        ));
    }

    let _product_service = ProductService::new();

    let products = ProductService::get_products_by_store_category(
        db.get_ref(),
        store_id,
        category_id,
        page,
        limit,
    )
    .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        products,
        "Products retrieved successfully",
    )))
}

/// Create a new global category (for regular users)
pub async fn create_user_category(
    req: HttpRequest,
    payload: web::Json<AddCategoryRequest>,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract user ID from the request
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;
    let _user_id = authenticated_user.user_id;

    // Validate the request
    if payload.name.trim().is_empty() {
        return Err(AppError::BadRequestError(
            "Category name cannot be empty".to_string(),
        ));
    }

    // Create the category using the service
    let create_request = CreateCategoryRequest {
        name: payload.name.clone(),
        description: None,
        icon: None,
    };
    let category = ProductService::create_category(db.get_ref(), create_request).await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        category,
        "Category created successfully",
    )))
}

/// Get all categories created by the authenticated user
pub async fn get_user_categories(
    req: HttpRequest,
    db: web::Data<PgPool>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract user ID from the request
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Get categories created by this user
    let categories = ProductService::get_user_categories(db.get_ref(), user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        categories,
        "User categories retrieved successfully",
    )))
}

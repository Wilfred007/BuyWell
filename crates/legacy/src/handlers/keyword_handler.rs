use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedAdmin,
    models::keyword::{
        keyword::{
            BulkKeywordCreateRequest, KeywordCreateRequest, KeywordDetailQuery, KeywordSearchQuery,
            KeywordUpdateRequest,
        },
        keyword_product::KeywordProductAssignRequest,
        keyword_store::KeywordStoreAssignRequest,
    },
    models::response::ApiResponse,
    services::{
        cloudflare_service::{CloudflareService, ImageOwnerType, ImageType},
        KeywordManagementService,
    },
};
use actix_multipart::Multipart;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use bytes::{Bytes, BytesMut};
use futures_util::{StreamExt, TryStreamExt};
use log::info;
use serde::Deserialize;
use sqlx::{Pool, Postgres};
use uuid::Uuid;
use validator::Validate;

// PUBLIC ENDPOINTS

/// Get all keywords categorized by their category
pub async fn get_keywords(
    pool: web::Data<Pool<Postgres>>,
    query: web::Query<KeywordSearchQuery>,
) -> Result<HttpResponse, AppError> {
    info!("Get keywords request received with query: {:?}", query);
    info!("sort_by_stores parameter value: {:?}", query.sort_by_stores);

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());

    // Check if "all" parameter is provided
    let categorized_keywords = if query.all == Some(true) {
        // Return all keywords regardless of category filter
        keyword_service
            .get_keywords_by_category_filtered(
                None, // No category filter when all=true
                query.limit,
                query.offset,
                query.sort_by_stores,
            )
            .await?
    } else {
        // Filter by category_id if provided, otherwise return all grouped by category
        keyword_service
            .get_keywords_by_category_filtered(
                query.category_id,
                query.limit,
                query.offset,
                query.sort_by_stores,
            )
            .await?
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        categorized_keywords,
        "Keywords retrieved successfully",
    )))
}

/// Get keyword details by ID with optimized Typesense integration
pub async fn get_keyword_by_id(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
    query: web::Query<KeywordDetailQuery>,
) -> Result<HttpResponse, AppError> {
    let keyword_id = path.into_inner();
    info!(
        "Get keyword by ID request received for keyword_id: {}",
        keyword_id
    );

    // Initialize KeywordManagementService with Typesense for optimized performance
    let typesense_service =
        crate::services::typesense_service::TypesenseService::new(config.get_ref().clone());
    let keyword_service =
        KeywordManagementService::new_with_typesense(pool.get_ref().clone(), typesense_service);

    let query_params = query.into_inner();

    // Use optimized method only - no fallback to debug the issue
    let keyword_result = keyword_service
        .get_keyword_detail_optimized(keyword_id, query_params)
        .await?;

    match keyword_result {
        Some(keyword) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            keyword,
            "Keyword retrieved successfully",
        ))),
        None => Err(AppError::NotFoundError("Keyword not found".to_string())),
    }
}

/// Track keyword click for analytics
pub async fn track_keyword_click(
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let keyword_id = path.into_inner();
    info!("Track keyword click for keyword_id: {}", keyword_id);

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    keyword_service.track_keyword_click(keyword_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({"tracked": true}),
        "Keyword click tracked successfully",
    )))
}

// ADMIN ENDPOINTS

/// Create a new keyword (Admin only)
pub async fn create_keyword(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<KeywordCreateRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;
    let admin_id = authenticated_admin.admin_id;

    info!(
        "Create keyword request received from admin_id: {}",
        admin_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let keyword = keyword_service
        .create_keyword(payload.into_inner(), admin_id)
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        keyword,
        "Keyword created successfully",
    )))
}

/// Upload a keyword with image (Admin only)
/// Accepts multipart form with:
/// - keyword_data: JSON string containing keyword information (name, description, store_category_id, icon)
/// - image: The image file to upload for the keyword
pub async fn upload_keyword_with_image(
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
    let admin_id = authenticated_admin.admin_id;

    info!(
        "Upload keyword with image request received from admin_id: {}",
        admin_id
    );

    let mut keyword_data: Option<KeywordCreateRequest> = None;
    let mut image_data: Option<(String, String, Bytes)> = None;

    // Parse multipart form
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "keyword_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading keyword data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            keyword_data = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid keyword data JSON: {}", e))
            })?);
            if let Some(ref data) = keyword_data {
                data.validate().map_err(|e| {
                    AppError::ValidationError(format!("Invalid keyword data: {}", e))
                })?;
            }
        } else if field_name == "image" || field_name == "keyword_image" {
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("keyword_image_{}.jpg", uuid::Uuid::new_v4()));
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

    let mut keyword_request = keyword_data
        .ok_or_else(|| AppError::ValidationError("Missing keyword_data field".to_string()))?;

    // Upload image if provided
    if let Some((filename, content_type, image_bytes)) = image_data {
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());
        let upload_result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                image_bytes,
                &content_type,
                ImageOwnerType::Product, // Using Product as closest match
                ImageType::Product,
                None,
                3,
            )
            .await?;

        // Store the Cloudflare UUID in the icon field (not the URL)
        keyword_request.icon = Some(upload_result.id.clone());
        // Also store the full URL in image_url for backward compatibility
        keyword_request.image_url = Some(cloudflare_service.get_image_url(&upload_result.id));
    }

    // Create keyword with uploaded image
    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let keyword = keyword_service
        .create_keyword(keyword_request, admin_id)
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        keyword,
        "Keyword uploaded successfully",
    )))
}

/// Create multiple keywords in bulk (Admin only)
pub async fn create_keywords_bulk(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<BulkKeywordCreateRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;
    let admin_id = authenticated_admin.admin_id;

    info!(
        "Bulk create keywords request received from admin_id: {}",
        admin_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let mut created_keywords = Vec::new();
    let mut failed_keywords = Vec::new();

    for keyword_request in payload.keywords.iter() {
        match keyword_service
            .create_keyword(keyword_request.clone(), admin_id)
            .await
        {
            Ok(keyword) => created_keywords.push(keyword),
            Err(e) => failed_keywords.push(crate::models::keyword::keyword::BulkKeywordError {
                keyword_name: keyword_request.name.clone(),
                error: e.to_string(),
            }),
        }
    }

    let total_created = created_keywords.len() as i32;
    let total_failed = failed_keywords.len() as i32;

    let response = crate::models::keyword::keyword::BulkKeywordCreateResponse {
        created: created_keywords,
        failed: failed_keywords,
        total_created,
        total_failed,
    };

    Ok(HttpResponse::Created().json(ApiResponse::success(
        response,
        "Bulk keyword creation completed",
    )))
}

/// Update keyword (Admin only)
pub async fn update_keyword(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
    payload: web::Json<KeywordUpdateRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let keyword_id = path.into_inner();
    info!(
        "Update keyword request received for keyword_id: {}",
        keyword_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let keyword = keyword_service
        .update_keyword(keyword_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        keyword,
        "Keyword updated successfully",
    )))
}

/// Update keyword with image (Admin only)
/// Accepts multipart form with:
/// - keyword_data: JSON string containing keyword update information
/// - image: Optional image file to upload for the keyword
pub async fn update_keyword_with_image(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
    mut payload: Multipart,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let keyword_id = path.into_inner();
    info!(
        "Update keyword with image request received for keyword_id: {}",
        keyword_id
    );

    let mut keyword_data: Option<KeywordUpdateRequest> = None;
    let mut image_data: Option<(String, String, Bytes)> = None;

    // Parse multipart form
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;
        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "keyword_data" {
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading keyword data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }
            keyword_data = Some(serde_json::from_slice(&data).map_err(|e| {
                AppError::ValidationError(format!("Invalid keyword data JSON: {}", e))
            })?);
        } else if field_name == "image" || field_name == "keyword_image" {
            let filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("keyword_image_{}.jpg", uuid::Uuid::new_v4()));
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

    let mut keyword_request = keyword_data
        .ok_or_else(|| AppError::ValidationError("Missing keyword_data field".to_string()))?;

    // Upload image if provided
    if let Some((filename, content_type, image_bytes)) = image_data {
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());
        let upload_result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                image_bytes,
                &content_type,
                ImageOwnerType::Product,
                ImageType::Product,
                None,
                3,
            )
            .await?;

        // Store the Cloudflare UUID in the icon field (not the URL)
        keyword_request.icon = Some(upload_result.id.clone());
        // Also store the full URL in image_url for backward compatibility
        keyword_request.image_url = Some(cloudflare_service.get_image_url(&upload_result.id));
    }

    // Update keyword with uploaded image
    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let keyword = keyword_service
        .update_keyword(keyword_id, keyword_request)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        keyword,
        "Keyword updated successfully",
    )))
}

/// Delete keyword (Admin only)
pub async fn delete_keyword(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let keyword_id = path.into_inner();
    info!(
        "Delete keyword request received for keyword_id: {}",
        keyword_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    keyword_service.delete_keyword(keyword_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({"deleted": true}),
        "Keyword deleted successfully",
    )))
}

// ADMIN STORE-KEYWORD MANAGEMENT

/// Assign keyword to store (Admin only)
pub async fn assign_keyword_to_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<(Uuid, Uuid)>, // (store_id, keyword_id)
    payload: web::Json<KeywordStoreAssignRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;
    let admin_id = authenticated_admin.admin_id;

    let (store_id, keyword_id) = path.into_inner();
    info!(
        "Assign keyword {} to store {} request received from admin_id: {}",
        keyword_id, store_id, admin_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let assignment = keyword_service
        .assign_keyword_to_store(keyword_id, store_id, payload.into_inner(), admin_id)
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        assignment,
        "Keyword assigned to store successfully",
    )))
}

/// Remove keyword from store (Admin only)
pub async fn remove_keyword_from_store(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<(Uuid, Uuid)>, // (store_id, keyword_id)
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let (store_id, keyword_id) = path.into_inner();
    info!(
        "Remove keyword {} from store {} request received",
        keyword_id, store_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    keyword_service
        .remove_keyword_from_store(keyword_id, store_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({"removed": true}),
        "Keyword removed from store successfully",
    )))
}

/// Get store keywords (Admin only)
pub async fn get_store_keywords(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>, // store_id
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let store_id = path.into_inner();
    info!(
        "Get store keywords request received for store_id: {}",
        store_id
    );

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let store_keywords = keyword_service.get_store_keywords(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        store_keywords,
        "Store keywords retrieved successfully",
    )))
}

// ADMIN PRODUCT-KEYWORD MANAGEMENT

/// Assign keyword to product (Admin only)
pub async fn assign_keyword_to_product(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<(Uuid, Uuid)>, // (product_id, keyword_id)
    payload: web::Json<KeywordProductAssignRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;
    let admin_id = authenticated_admin.admin_id;

    let (product_id, keyword_id) = path.into_inner();
    info!(
        "Assign keyword {} to product {} request received from admin_id: {}",
        keyword_id, product_id, admin_id
    );

    // For now, return a placeholder response since product-keyword assignment
    // would need additional implementation in the service
    Ok(HttpResponse::Created().json(ApiResponse::success(
        serde_json::json!({
            "product_id": product_id,
            "keyword_id": keyword_id,
            "assigned_by": admin_id,
            "message": "Product-keyword assignment feature coming soon"
        }),
        "Keyword assignment to product acknowledged",
    )))
}

/// Remove keyword from product (Admin only)
pub async fn remove_keyword_from_product(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<(Uuid, Uuid)>, // (product_id, keyword_id)
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let (product_id, keyword_id) = path.into_inner();
    info!(
        "Remove keyword {} from product {} request received",
        keyword_id, product_id
    );

    // For now, return a placeholder response
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "product_id": product_id,
            "keyword_id": keyword_id,
            "message": "Product-keyword removal feature coming soon"
        }),
        "Keyword removal from product acknowledged",
    )))
}

/// Get product keywords (Admin only)
pub async fn get_product_keywords(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>, // product_id
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    let product_id = path.into_inner();
    info!(
        "Get product keywords request received for product_id: {}",
        product_id
    );

    // For now, return a placeholder response
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "product_id": product_id,
            "keywords": [],
            "total_keywords": 0,
            "message": "Product-keyword listing feature coming soon"
        }),
        "Product keywords request acknowledged",
    )))
}

/// Get all store categories with their keywords (Admin only)
pub async fn get_store_categories_with_keywords(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    info!("Get store categories with keywords request received");

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let result = keyword_service.get_store_categories_with_keywords().await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        result,
        "Store categories with keywords retrieved successfully",
    )))
}

/// Get all keywords (Admin only)
pub async fn get_all_keywords(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let _authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        AppError::AuthenticationError("Admin authentication required.".to_string())
    })?;

    info!("Get all keywords request received");

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());

    // Get all keywords without pagination or search
    let search_query = KeywordSearchQuery {
        q: None,
        category_id: None,
        all: None,
        limit: None, // No limit - get all
        offset: None,
        sort_by_stores: None,
    };

    let result = keyword_service.list_keywords(search_query).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        result.keywords,
        "Keywords retrieved successfully",
    )))
}

// TYPESENSE SEARCH ENDPOINTS

#[derive(Debug, Deserialize)]
pub struct KeywordGeoSearchQuery {
    pub keyword: String,
    pub latitude: Option<f64>, // Optional - if not provided, performs non-geo search
    pub longitude: Option<f64>, // Optional - if not provided, performs non-geo search
    pub radius_km: Option<f64>,
    pub limit: Option<usize>,
}

/// Search stores by keyword with optional geographic filtering
pub async fn search_stores_by_keyword_geo(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<KeywordGeoSearchQuery>,
) -> Result<HttpResponse, AppError> {
    info!("Keyword store search request: {:?}", query);

    let typesense_service =
        crate::services::typesense_service::TypesenseService::new(config.get_ref().clone());
    let keyword_service =
        KeywordManagementService::new_with_typesense(pool.get_ref().clone(), typesense_service);

    let radius_km = query.radius_km.unwrap_or(10.0); // Default 10km radius
    let limit = query.limit.unwrap_or(20); // Default 20 results

    // Check if geo coordinates are provided
    let results = if let (Some(lat), Some(lng)) = (query.latitude, query.longitude) {
        // Perform geo search
        keyword_service
            .search_stores_by_keyword_geo(&query.keyword, Some(lat), Some(lng), radius_km, limit)
            .await?
    } else {
        // Perform non-geo search (just by keyword)
        keyword_service
            .search_stores_by_keyword_geo(&query.keyword, None, None, radius_km, limit)
            .await?
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(results, "Stores found by keyword")))
}

/// Search products by keyword with optional geographic filtering
pub async fn search_products_by_keyword_geo(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<KeywordGeoSearchQuery>,
) -> Result<HttpResponse, AppError> {
    info!("Keyword product search request: {:?}", query);

    let typesense_service =
        crate::services::typesense_service::TypesenseService::new(config.get_ref().clone());
    let keyword_service =
        KeywordManagementService::new_with_typesense(pool.get_ref().clone(), typesense_service);

    let radius_km = query.radius_km.unwrap_or(10.0); // Default 10km radius
    let limit = query.limit.unwrap_or(50); // Default 50 results

    // Check if geo coordinates are provided
    let results = if let (Some(lat), Some(lng)) = (query.latitude, query.longitude) {
        // Perform geo search
        keyword_service
            .search_products_by_keyword_geo(&query.keyword, Some(lat), Some(lng), radius_km, limit)
            .await?
    } else {
        // Perform non-geo search (just by keyword)
        keyword_service
            .search_products_by_keyword_geo(&query.keyword, None, None, radius_km, limit)
            .await?
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(results, "Products found by keyword")))
}

#[derive(Debug, Deserialize)]
pub struct PopularKeywordsQuery {
    pub limit: Option<usize>,
}

/// Get popular keywords from TypeSense aggregation
pub async fn get_popular_keywords(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<PopularKeywordsQuery>,
) -> Result<HttpResponse, AppError> {
    info!("Popular keywords request: {:?}", query);

    let typesense_service =
        crate::services::typesense_service::TypesenseService::new(config.get_ref().clone());
    let keyword_service =
        KeywordManagementService::new_with_typesense(pool.get_ref().clone(), typesense_service);

    let limit = query.limit.unwrap_or(20); // Default 20 popular keywords

    let results = keyword_service
        .get_popular_keywords_from_search(limit)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        results,
        "Popular keywords retrieved successfully",
    )))
}

/// Get paginated products for a keyword (discovery screen products tab)
pub async fn get_keyword_products(
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
    query: web::Query<crate::models::keyword::keyword::ProductsQuery>,
) -> Result<HttpResponse, AppError> {
    let keyword_id = path.into_inner();
    info!("Get keyword products request for keyword_id: {}", keyword_id);

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let response = keyword_service
        .get_keyword_products(keyword_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Products retrieved successfully",
    )))
}

/// Suggest a new keyword (authenticated users)
pub async fn suggest_keyword(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<crate::models::keyword::keyword::SuggestKeywordRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;

    info!("Suggest keyword request received from user_id: {}", user_id);

    // Validate payload
    payload.validate().map_err(|e| {
        AppError::ValidationError(format!("Invalid keyword suggestion: {}", e))
    })?;

    // Verify category exists
    let category_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_categories WHERE id = $1)"
    )
    .bind(payload.category_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to verify category: {}", e)))?;

    if !category_exists {
        return Err(AppError::ValidationError("Category does not exist".to_string()));
    }

    // Convert suggested_vendors to JSONB if provided
    let suggested_vendors_json = payload.suggested_vendors.as_ref()
        .map(|vendors| serde_json::to_value(vendors))
        .transpose()
        .map_err(|e| AppError::InternalServerError(format!("Failed to serialize vendors: {}", e)))?;

    // Insert suggestion
    sqlx::query!(
        r#"
        INSERT INTO keyword_suggestions 
        (user_id, name, description, category_id, suggested_vendors, status)
        VALUES ($1, $2, $3, $4, $5, 'pending')
        "#,
        user_id,
        payload.name,
        payload.description,
        payload.category_id,
        suggested_vendors_json
    )
    .execute(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to save keyword suggestion: {}", e)))?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        serde_json::json!({"submitted": true}),
        "Thanks! We'll review your suggestion.",
    )))
}

/// Toggle keyword favourite (add/remove)
pub async fn toggle_keyword_favourite(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;
    let keyword_id = path.into_inner();

    info!("Toggle keyword favourite for user_id: {}, keyword_id: {}", user_id, keyword_id);

    // Check if keyword exists
    let keyword_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM keywords WHERE id = $1)"
    )
    .bind(keyword_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to verify keyword: {}", e)))?;

    if !keyword_exists {
        return Err(AppError::NotFoundError("Keyword not found".to_string()));
    }

    // Check if already favourited
    let is_favourited: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM keyword_favourites WHERE user_id = $1 AND keyword_id = $2)"
    )
    .bind(user_id)
    .bind(keyword_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to check favourite status: {}", e)))?;

    if is_favourited {
        // Remove from favourites
        sqlx::query!(
            "DELETE FROM keyword_favourites WHERE user_id = $1 AND keyword_id = $2",
            user_id,
            keyword_id
        )
        .execute(&**pool)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to remove favourite: {}", e)))?;

        Ok(HttpResponse::Ok().json(ApiResponse::success(
            crate::models::keyword::keyword::FavouriteToggleResponse {
                is_favourited: false,
                message: "Removed from favourites".to_string(),
            },
            "Removed from favourites",
        )))
    } else {
        // Add to favourites
        sqlx::query!(
            "INSERT INTO keyword_favourites (user_id, keyword_id) VALUES ($1, $2)",
            user_id,
            keyword_id
        )
        .execute(&**pool)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to add favourite: {}", e)))?;

        Ok(HttpResponse::Ok().json(ApiResponse::success(
            crate::models::keyword::keyword::FavouriteToggleResponse {
                is_favourited: true,
                message: "Added to favourites".to_string(),
            },
            "Added to favourites",
        )))
    }
}

/// Get keyword favourite status
pub async fn get_keyword_favourite_status(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;
    let keyword_id = path.into_inner();

    let is_favourited: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM keyword_favourites WHERE user_id = $1 AND keyword_id = $2)"
    )
    .bind(user_id)
    .bind(keyword_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to check favourite status: {}", e)))?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        crate::models::keyword::keyword::FavouriteStatusResponse { is_favourited },
        "Favourite status retrieved",
    )))
}

/// Toggle category favourite (add/remove)
pub async fn toggle_category_favourite(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;
    let category_id = path.into_inner();

    info!("Toggle category favourite for user_id: {}, category_id: {}", user_id, category_id);

    // Check if category exists
    let category_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM store_category_mappings WHERE id = $1)"
    )
    .bind(category_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to verify category: {}", e)))?;

    if !category_exists {
        return Err(AppError::NotFoundError("Category not found".to_string()));
    }

    // Check if already favourited
    let is_favourited: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM category_favourites WHERE user_id = $1 AND category_id = $2)"
    )
    .bind(user_id)
    .bind(category_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to check favourite status: {}", e)))?;

    if is_favourited {
        // Remove from favourites
        sqlx::query!(
            "DELETE FROM category_favourites WHERE user_id = $1 AND category_id = $2",
            user_id,
            category_id
        )
        .execute(&**pool)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to remove favourite: {}", e)))?;

        Ok(HttpResponse::Ok().json(ApiResponse::success(
            crate::models::keyword::keyword::FavouriteToggleResponse {
                is_favourited: false,
                message: "Removed from favourites".to_string(),
            },
            "Removed from favourites",
        )))
    } else {
        // Add to favourites
        sqlx::query!(
            "INSERT INTO category_favourites (user_id, category_id) VALUES ($1, $2)",
            user_id,
            category_id
        )
        .execute(&**pool)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to add favourite: {}", e)))?;

        Ok(HttpResponse::Ok().json(ApiResponse::success(
            crate::models::keyword::keyword::FavouriteToggleResponse {
                is_favourited: true,
                message: "Added to favourites".to_string(),
            },
            "Added to favourites",
        )))
    }
}

/// Get category favourite status
pub async fn get_category_favourite_status(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;
    let category_id = path.into_inner();

    let is_favourited: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM category_favourites WHERE user_id = $1 AND category_id = $2)"
    )
    .bind(user_id)
    .bind(category_id)
    .fetch_one(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to check favourite status: {}", e)))?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        crate::models::keyword::keyword::FavouriteStatusResponse { is_favourited },
        "Favourite status retrieved",
    )))
}

/// Get user's favourited keywords
pub async fn get_user_favourite_keywords(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;

    let keywords: Vec<(Uuid, String, Option<String>, Option<String>, i32, chrono::DateTime<chrono::Utc>, i64, i64)> = sqlx::query_as(
        r#"
        SELECT k.id, k.name, k.description, k.icon as image_url, k.store_category_id,
               kf.created_at as favourited_at,
               (
                   SELECT COUNT(DISTINCT ks.store_id)
                   FROM keyword_stores ks
                   JOIN stores s ON ks.store_id = s.id
                   LEFT JOIN store_hours_settings shs ON s.id = shs.store_id
                   LEFT JOIN store_schedule_slots sss ON shs.id = sss.store_hours_settings_id
                       AND sss.day_of_week = TO_CHAR(CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC'), 'Day')
                   WHERE ks.keyword_id = k.id
                       AND s.status = 'active'
                       AND s.is_hidden = false
                       AND (
                           -- No hours configured or hours disabled: default 8am-6pm
                           (shs.id IS NULL OR shs.hours_enabled = false)
                           AND EXTRACT(HOUR FROM CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC')) >= 8
                           AND EXTRACT(HOUR FROM CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC')) < 18
                           
                           OR
                           
                           -- Hours configured: check actual schedule
                           (shs.hours_enabled = true 
                            AND sss.id IS NOT NULL
                            AND (CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC'))::TIME 
                                BETWEEN sss.start_time AND sss.end_time)
                       )
               ) as store_count,
               (
                   SELECT COUNT(DISTINCT ks.store_id)
                   FROM keyword_stores ks
                   JOIN stores s ON ks.store_id = s.id
                   WHERE ks.keyword_id = k.id
                       AND s.status = 'active'
                       AND s.is_hidden = false
               ) as total_stores
        FROM keyword_favourites kf
        JOIN keywords k ON kf.keyword_id = k.id
        WHERE kf.user_id = $1
        ORDER BY kf.created_at DESC
        "#
    )
    .bind(user_id)
    .fetch_all(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to fetch favourite keywords: {}", e)))?;

    // Initialize Cloudflare service for image URL conversion
    use crate::config::Config;
    use crate::services::cloudflare_service::CloudflareService;
    let config = req.app_data::<web::Data<Config>>()
        .ok_or_else(|| AppError::InternalServerError("Missing app config".to_string()))?
        .get_ref().clone();
    let cloudflare_service = CloudflareService::new(config);

    let response: Vec<serde_json::Value> = keywords
        .into_iter()
        .map(|(id, name, description, image_url, store_category_id, favourited_at, store_count, total_stores)| {
            let image_url_full = image_url
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|id| cloudflare_service.get_image_url(id));
            
            serde_json::json!({
                "id": id,
                "name": name,
                "description": description,
                "image_url": image_url_full,
                "store_category_id": store_category_id,
                "favourited_at": favourited_at,
                "store_count": store_count,
                "total_stores": total_stores
            })
        })
        .collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Favourite keywords retrieved successfully",
    )))
}

/// Get user's favourited categories
pub async fn get_user_favourite_categories(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    req_http: HttpRequest,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req_http.extensions();
    let authenticated_user = extensions.get::<crate::middleware::auth::AuthenticatedUser>().ok_or_else(|| {
        AppError::AuthenticationError("Authentication required".to_string())
    })?;
    let user_id = authenticated_user.user_id;

    let categories: Vec<(i32, String, Option<String>, Option<String>, chrono::DateTime<chrono::Utc>, i64, i64)> = sqlx::query_as(
        r#"
        SELECT c.id, c.name, c.description, c.icon,
               cf.created_at as favourited_at,
               (
                   SELECT COUNT(DISTINCT sca.store_id)
                   FROM store_category_assignments sca
                   JOIN stores s ON sca.store_id = s.id
                   LEFT JOIN store_hours_settings shs ON s.id = shs.store_id
                   LEFT JOIN store_schedule_slots sss ON shs.id = sss.store_hours_settings_id
                       AND sss.day_of_week = TO_CHAR(CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC'), 'Day')
                   WHERE sca.category_id = c.id
                       AND sca.category_type = 'system'
                       AND s.status = 'active'
                       AND s.is_hidden = false
                       AND (
                           -- No hours configured or hours disabled: default 8am-6pm
                           (shs.id IS NULL OR shs.hours_enabled = false)
                           AND EXTRACT(HOUR FROM CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC')) >= 8
                           AND EXTRACT(HOUR FROM CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC')) < 18
                           
                           OR
                           
                           -- Hours configured: check actual schedule
                           (shs.hours_enabled = true 
                            AND sss.id IS NOT NULL
                            AND (CURRENT_TIMESTAMP AT TIME ZONE COALESCE(shs.timezone, 'UTC'))::TIME 
                                BETWEEN sss.start_time AND sss.end_time)
                       )
               ) as store_count,
               (
                   SELECT COUNT(DISTINCT sca.store_id)
                   FROM store_category_assignments sca
                   JOIN stores s ON sca.store_id = s.id
                   WHERE sca.category_id = c.id
                       AND sca.category_type = 'system'
                       AND s.status = 'active'
                       AND s.is_hidden = false
               ) as total_stores
        FROM category_favourites cf
        JOIN store_category_mappings c ON cf.category_id = c.id
        WHERE cf.user_id = $1
        ORDER BY cf.created_at DESC
        "#
    )
    .bind(user_id)
    .fetch_all(&**pool)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to fetch favourite categories: {}", e)))?;

    let response: Vec<serde_json::Value> = categories
        .into_iter()
        .map(|(id, name, description, icon, favourited_at, store_count, total_stores)| {
            // store_category_mappings.icon already stores full URLs, don't convert
            serde_json::json!({
                "id": id,
                "name": name,
                "description": description,
                "icon": icon,
                "favourited_at": favourited_at,
                "store_count": store_count,
                "total_stores": total_stores
            })
        })
        .collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Favourite categories retrieved successfully",
    )))
}

/// Get paginated services for a keyword (discovery screen services tab)
pub async fn get_keyword_services(
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
    query: web::Query<crate::models::keyword::keyword::ServicesQuery>,
) -> Result<HttpResponse, AppError> {
    let keyword_id = path.into_inner();
    info!("Get keyword services request for keyword_id: {}", keyword_id);

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let response = keyword_service
        .get_keyword_services(keyword_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Keyword services retrieved successfully",
    )))
}

/// Get paginated reviews for a keyword (discovery screen reviews tab)
pub async fn get_keyword_reviews(
    pool: web::Data<Pool<Postgres>>,
    path: web::Path<Uuid>,
    query: web::Query<crate::models::keyword::keyword::ReviewsQuery>,
) -> Result<HttpResponse, AppError> {
    let keyword_id = path.into_inner();
    info!("Get keyword reviews request for keyword_id: {}", keyword_id);

    let keyword_service = KeywordManagementService::new(pool.get_ref().clone());
    let response = keyword_service
        .get_keyword_reviews(keyword_id, query.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Keyword reviews retrieved successfully",
    )))
}

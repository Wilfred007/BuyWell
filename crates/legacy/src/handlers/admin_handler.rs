use crate::services::admin_service::AdminService as AdminSvc;
use crate::services::admin_service::{AdminUserResponse, AdminVendorResponse};
use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedAdmin,
    models::{
        product::{
            AddCategoryLabelRequest, AddCategoryRequest, CategoryLabelResponse, CategoryResponse,
            Product,
        },
        response::ApiResponse,
        service::Service,
    },
    services::{AdminService, ProductService},
};

use crate::utils::pagination::*;
use actix_web::{
    web::{self, Query},
    HttpMessage, HttpRequest, HttpResponse,
};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Pool, Postgres};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct UserStatistics {
    pub total_users: i64,
    pub buyers: i64,
    pub sellers: i64,
}
#[derive(Serialize, Deserialize)]
pub struct UpdateUserRequest {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub website: Option<String>,
    pub profile_image_id: Option<String>,
    pub date_of_birth: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SuspendRequest {
    pub reason: String,
}

#[derive(Serialize)]
pub struct PaginatedUsersResponse {
    pub users: Vec<AdminUserResponse>,
    pub total_count: i64,
}

#[derive(Serialize)]
pub struct PaginatedVendorsResponse {
    pub vendors: Vec<AdminVendorResponse>,
    pub total_count: i64,
}

#[derive(Deserialize)]
pub struct VendorQueryParams {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub search: Option<String>,
    pub status: Option<String>,
    pub store_type: Option<String>,
    pub verification: Option<String>,
}
#[derive(Deserialize)]
pub struct UserQueryParams {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub search: Option<String>,
    pub user_type: Option<String>,
    pub status: Option<String>,
    pub country: Option<String>,
}

#[derive(Deserialize)]
pub struct CallStatsQueryParams {
    pub time_range: Option<String>, // "4h", "8h", "12h", "24h", "48h", "all"
    pub include_time_series: Option<bool>,
}

pub async fn get_user_statistics(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Admin dashboard request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());

    let statistics = admin_service.get_user_statistics().await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        statistics,
        "User statistics retrieved successfully",
    )))
}

pub async fn get_monnify_disbursement_balance(
    req: HttpRequest,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Admin monnify disbursement balance request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let monnify_service = crate::services::MonnifyService::new(config.monnify.clone());

    let balance = monnify_service.get_disbursement_balance().await
        .map_err(|e| AppError::ExternalServiceError(format!("Monnify error: {}", e)))?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        balance,
        "Monnify disbursement balance retrieved successfully",
    )))
}

pub async fn add_category(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<AddCategoryRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Add category request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    if payload.name.trim().is_empty() {
        return Err(AppError::BadRequestError(
            "Category name cannot be empty".to_string(),
        ));
    }

    let create_request = crate::models::product::CreateCategoryRequest {
        name: payload.name.clone(),
        description: payload.description.clone(),
        icon: payload.icon.clone(),
    };

    let category = ProductService::create_category(pool.get_ref(), create_request).await?;

    // Generate icon URL if icon exists
    let config = crate::config::Config::from_env();
    let icon_url = category
        .icon
        .as_ref()
        .map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id));

    let response = ApiResponse::success(
        CategoryResponse {
            id: category.id,
            name: category.name,
            description: category.description,
            icon: category.icon,
            icon_url,
            is_active: category.is_active,
            created_at: category.created_at,
            updated_at: category.updated_at,
        },
        "Category added successfully",
    );

    Ok(HttpResponse::Created().json(response))
}

pub async fn add_category_label(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<AddCategoryLabelRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated admin
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Add category label request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    if payload.label.trim().is_empty() {
        return Err(AppError::BadRequestError(
            "Label cannot be empty".to_string(),
        ));
    }

    let label = ProductService::add_category_label(
        pool.get_ref(),
        payload.category_id,
        payload.label.clone(),
    )
    .await?;

    let response = ApiResponse::success(
        CategoryLabelResponse {
            id: label.id,
            category_id: label.category_id,
            label: label.label,
        },
        "Label added to category successfully",
    );

    Ok(HttpResponse::Created().json(response))
}

pub async fn get_categories_with_labels(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Get categories with labels request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let categories = ProductService::get_categories_with_labels(pool.get_ref()).await?;

    let response =
        ApiResponse::success(categories, "Categories with labels retrieved successfully");

    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_user_total_stats(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: Query<Value>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Admin users total stats request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let timeframe = query
        .get("timeframe")
        .and_then(|v| v.as_str())
        .unwrap_or("weekly");

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());

    let stats = admin_service.get_user_total_stats(timeframe).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stats,
        "User total statistics retrieved successfully",
    )))
}

pub async fn get_user_overview(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    // Auth check
    let extensions = req.extensions();
    let _admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let user_id = path.into_inner();
    let svc = AdminSvc::new(pool.get_ref().clone(), config.get_ref().clone());
    let overview = svc.get_user_overview(user_id).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        overview,
        "User overview retrieved successfully",
    )))
}

pub async fn get_vendor_overview(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let _admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let store_id = path.into_inner();
    let svc = AdminSvc::new(pool.get_ref().clone(), config.get_ref().clone());
    let overview = svc.get_vendor_overview(store_id).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        overview,
        "Vendor overview retrieved successfully",
    )))
}
pub async fn get_active_user_stats(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<serde_json::Value>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Active user stats request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let timeframe = query
        .get("timeframe")
        .and_then(|v| v.as_str())
        .unwrap_or("weekly");

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    let stats = admin_service.get_active_user_stats(timeframe).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stats,
        "Active user statistics retrieved successfully",
    )))
}

pub async fn get_admin_users(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<UserQueryParams>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Admin users request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let query_params = web::Query({
        let mut map = HashMap::new();
        if let Some(page) = query.page {
            map.insert("page".to_string(), page.to_string());
        }
        if let Some(limit) = query.limit {
            map.insert("limit".to_string(), limit.to_string());
        }
        map
    });
    let (page, limit) = extract_pagination(&query_params, DEFAULT_PAGE, DEFAULT_LIMIT);

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    let (users, total_count) = admin_service
        .get_admin_users(
            page,
            limit,
            query.search.clone(),
            query.user_type.clone(),
            query.status.clone(),
            query.country.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        PaginatedUsersResponse { users, total_count },
        "Users retrieved successfully",
    )))
}

pub async fn get_admin_vendors(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    query: Option<web::Query<VendorQueryParams>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Admin vendors request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let query_ref = query
        .map(|q| q.into_inner())
        .unwrap_or_else(|| VendorQueryParams {
            page: None,
            limit: None,
            search: None,
            status: None,
            store_type: None,
            verification: None,
        });

    let query_params = web::Query({
        let mut map = HashMap::new();
        if let Some(page) = query_ref.page {
            map.insert("page".to_string(), page.to_string());
        }
        if let Some(limit) = query_ref.limit {
            map.insert("limit".to_string(), limit.to_string());
        }
        map
    });
    let (page, limit) = extract_pagination(&query_params, DEFAULT_PAGE, DEFAULT_LIMIT);

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    let (vendors, total_count) = admin_service
        .get_admin_vendors(
            page,
            limit,
            query_ref.search.clone(),
            query_ref.status.clone(),
            query_ref.store_type.clone(),
            query_ref.verification.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        PaginatedVendorsResponse {
            vendors,
            total_count,
        },
        "Vendors retrieved successfully",
    )))
}

pub async fn delete_user(
    req: HttpRequest,
    user_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Delete user request received from admin_id: {} for user_id: {}",
        authenticated_admin.admin_id, user_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service.delete_user(*user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "User deleted successfully")))
}

pub async fn suspend_user(
    req: HttpRequest,
    user_id: web::Path<Uuid>,
    payload: web::Json<SuspendRequest>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Suspend user request received from admin_id: {} for user_id: {} with reason: {}",
        authenticated_admin.admin_id, user_id, payload.reason
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service
        .suspend_user(*user_id, &payload.reason)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "User suspended successfully")))
}

pub async fn reactivate_user(
    req: HttpRequest,
    user_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Reactivate user request received from admin_id: {} for user_id: {}",
        authenticated_admin.admin_id, user_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service.reactivate_user(*user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "User reactivated successfully")))
}

pub async fn verify_user(
    req: HttpRequest,
    user_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Verify user request received from admin_id: {} for user_id: {}",
        authenticated_admin.admin_id, user_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service
        .verify_user(*user_id, authenticated_admin.admin_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "User verified successfully")))
}

pub async fn unverify_user(
    req: HttpRequest,
    user_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Unverify user request received from admin_id: {} for user_id: {}",
        authenticated_admin.admin_id, user_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service
        .unverify_user(*user_id, authenticated_admin.admin_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "User unverified successfully")))
}

pub async fn delete_store(
    req: HttpRequest,
    store_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Delete store request received from admin_id: {} for store_id: {}",
        authenticated_admin.admin_id, store_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service.delete_store(*store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Store deleted successfully")))
}

pub async fn suspend_store(
    req: HttpRequest,
    store_id: web::Path<Uuid>,
    payload: web::Json<SuspendRequest>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Suspend store request received from admin_id: {} for store_id: {} with reason: {}",
        authenticated_admin.admin_id, store_id, payload.reason
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service
        .suspend_store(*store_id, &payload.reason)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Store suspended successfully")))
}

pub async fn reactivate_store(
    req: HttpRequest,
    store_id: web::Path<Uuid>,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Reactivate store request received from admin_id: {} for store_id: {}",
        authenticated_admin.admin_id, store_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());
    admin_service.reactivate_store(*store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Store reactivated successfully")))
}

#[derive(Deserialize)]
pub struct AdminProductSearchQuery {
    pub query: Option<String>,
    pub status: Option<String>,     // available, out_of_stock, suspended
    pub store_type: Option<String>, // Product, Service
    pub item_type: Option<String>,  // product, service - filter by item type
    pub page: Option<usize>,
    pub limit: Option<usize>,
    pub sort_by: Option<String>, // e.g., "revenue:desc", "units_sold:desc"
}

pub async fn search_admin_products(
    req: HttpRequest,
    config: web::Data<Config>,
    query: web::Query<AdminProductSearchQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Admin products search request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let typesense_service = crate::services::TypesenseService::new(config.get_ref().clone());

    let search_query = query.query.as_deref().unwrap_or("");
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(20).min(100); // Max 100 results per page
    let sort_by = query.sort_by.as_deref().unwrap_or("revenue:desc");

    // Build filters
    let mut filters = Vec::new();

    if let Some(status) = &query.status {
        if !status.is_empty() {
            filters.push(format!("store_status:={}", status));
        }
    }

    if let Some(store_type) = &query.store_type {
        if !store_type.is_empty() {
            filters.push(format!("store_type:={}", store_type));
        }
    }

    if let Some(item_type) = &query.item_type {
        if !item_type.is_empty() {
            filters.push(format!("item_type:={}", item_type.to_lowercase()));
        }
    }

    let results = typesense_service
        .search_admin_products(search_query, filters, sort_by, limit, page)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        results,
        "Admin products retrieved successfully",
    )))
}

pub async fn approve_product(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    product_id: web::Path<i32>,
    payload: web::Json<crate::models::product::ApproveProductRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Approve product request received from admin_id: {} for product_id: {}",
        authenticated_admin.admin_id, product_id
    );

    let typesense_service = crate::services::TypesenseService::new(config.get_ref().clone());
    let store_service =
        crate::services::StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Update product approval status
    sqlx::query!(
        r#"
        UPDATE products 
        SET approval_status = 'approved',
            approval_reason = $1,
            approved_by = $2,
            approved_at = NOW(),
            needs_typesense_sync = true
        WHERE id = $3
        RETURNING id, store_id
        "#,
        payload.reason,
        authenticated_admin.admin_id,
        *product_id
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Trigger immediate sync to Typesense
    let product = sqlx::query_as!(
        Product,
        r#"
        SELECT id, store_id as "store_id: Uuid", product_name, price, category_id, status, quantity,
               description, created_at, updated_at, needs_typesense_sync, last_synced_at,
               approval_status, approval_reason, approved_by, approved_at
        FROM products 
        WHERE id = $1
        "#,
        *product_id
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Sync to Typesense immediately
    match crate::jobs::typesense_sync::sync_single_product(
        &product,
        pool.get_ref(),
        &typesense_service,
        &store_service,
        None,
    )
    .await
    {
        Ok(_) => info!("Product {} synced to Typesense after approval", product_id),
        Err(e) => warn!("Failed to sync product {} to Typesense: {}", product_id, e),
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Product approved successfully")))
}

pub async fn decline_product(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    product_id: web::Path<i32>,
    payload: web::Json<crate::models::product::DeclineProductRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Decline product request received from admin_id: {} for product_id: {}",
        authenticated_admin.admin_id, product_id
    );

    let typesense_service = crate::services::TypesenseService::new(config.get_ref().clone());

    // Update product approval status
    let product = sqlx::query!(
        r#"
        UPDATE products 
        SET approval_status = 'declined',
            approval_reason = $1,
            approved_by = $2,
            approved_at = NOW()
        WHERE id = $3
        RETURNING id
        "#,
        payload.reason,
        authenticated_admin.admin_id,
        *product_id
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Remove from Typesense immediately
    if let Err(e) = typesense_service
        .delete_product(&product.id.to_string())
        .await
    {
        warn!(
            "Failed to remove declined product {} from Typesense: {}",
            product.id, e
        );
    }

    // Mark as not synced
    let _ = sqlx::query!(
        "UPDATE products SET last_synced_at = NULL WHERE id = $1",
        product.id
    )
    .execute(pool.get_ref())
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Product declined successfully")))
}

pub async fn approve_service(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    service_id: web::Path<i32>,
    payload: web::Json<crate::models::service::ApproveServiceRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Approve service request received from admin_id: {} for service_id: {}",
        authenticated_admin.admin_id, service_id
    );

    let typesense_service = crate::services::TypesenseService::new(config.get_ref().clone());
    let store_service =
        crate::services::StoreService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Update service approval status
    sqlx::query!(
        r#"
        UPDATE services 
        SET approval_status = 'approved',
            approval_reason = $1,
            approved_by = $2,
            approved_at = NOW(),
            needs_typesense_sync = true
        WHERE id = $3
        RETURNING id, store_id
        "#,
        payload.reason,
        authenticated_admin.admin_id,
        *service_id
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Get service for sync
    let service_data = sqlx::query!(
        r#"
        SELECT id, store_id as "store_id: Uuid", service_name, category_id, description, 
               pricing_type, status, base_price, min_price, max_price,
               created_at, updated_at, needs_typesense_sync, last_synced_at,
               approval_status, approval_reason, approved_by, approved_at
        FROM services 
        WHERE id = $1
        "#,
        *service_id
    )
    .fetch_one(pool.get_ref())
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

    let config_clone = config.get_ref().clone();
    let delivery_url = &config_clone.cloudflare.delivery_url;

    // Sync to Typesense immediately
    match crate::jobs::typesense_sync::sync_single_admin_service(
        &service,
        pool.get_ref(),
        &typesense_service,
        &store_service,
        delivery_url,
    )
    .await
    {
        Ok(_) => info!("Service {} synced to Typesense after approval", service_id),
        Err(e) => warn!("Failed to sync service {} to Typesense: {}", service_id, e),
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Service approved successfully")))
}

pub async fn decline_service(
    req: HttpRequest,
    pool: web::Data<sqlx::Pool<Postgres>>,
    config: web::Data<Config>,
    service_id: web::Path<i32>,
    payload: web::Json<crate::models::service::DeclineServiceRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions.get::<AuthenticatedAdmin>().ok_or_else(|| {
        log::error!("Admin authentication required");
        AppError::AuthenticationError("Authentication required".to_string())
    })?;

    info!(
        "Decline service request received from admin_id: {} for service_id: {}",
        authenticated_admin.admin_id, service_id
    );

    let typesense_service = crate::services::TypesenseService::new(config.get_ref().clone());

    // Update service approval status
    let service = sqlx::query!(
        r#"
        UPDATE services 
        SET approval_status = 'declined',
            approval_reason = $1,
            approved_by = $2,
            approved_at = NOW()
        WHERE id = $3
        RETURNING id
        "#,
        payload.reason,
        authenticated_admin.admin_id,
        *service_id
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Remove from Typesense immediately
    if let Err(e) = typesense_service
        .delete_service(&service.id.to_string())
        .await
    {
        warn!(
            "Failed to remove declined service {} from Typesense: {}",
            service.id, e
        );
    }

    // Mark as not synced
    let _ = sqlx::query!(
        "UPDATE services SET last_synced_at = NULL WHERE id = $1",
        service.id
    )
    .execute(pool.get_ref())
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Service declined successfully")))
}

pub async fn get_call_statistics(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<CallStatsQueryParams>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_admin = extensions
        .get::<AuthenticatedAdmin>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    info!(
        "Call statistics request received from admin_id: {}",
        authenticated_admin.admin_id
    );

    let admin_service = AdminService::new(pool.get_ref().clone(), config.get_ref().clone());

    let time_range_hours = match query.time_range.as_deref() {
        Some("4h") => Some(4),
        Some("8h") => Some(8),
        Some("12h") => Some(12),
        Some("24h") => Some(24),
        Some("48h") => Some(48),
        Some("all") | None => None,
        _ => {
            return Err(AppError::BadRequestError(
                "Invalid time_range. Must be one of: 4h, 8h, 12h, 24h, 48h, all".to_string(),
            ))
        }
    };

    if query.include_time_series.unwrap_or(false) {
        let time_range_hours = time_range_hours.unwrap_or(24);
        let stats = admin_service
            .get_call_statistics_by_time(time_range_hours, 60)
            .await?;
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            stats,
            "Call statistics retrieved successfully",
        )))
    } else {
        let stats = admin_service.get_call_statistics(time_range_hours).await?;
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            stats,
            "Call statistics retrieved successfully",
        )))
    }
}

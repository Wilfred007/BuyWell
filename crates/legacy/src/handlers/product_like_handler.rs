use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Result};
use std::sync::Arc;

use serde::Deserialize;

use crate::middleware::auth::AuthenticatedUser;
use crate::services::ProductLikeService;

use crate::errors::AppError;
use crate::models::response::ApiResponse;

#[derive(Deserialize)]
pub struct PaginationQuery {
    pub page: Option<i32>,
    pub per_page: Option<i32>,
}

#[derive(Deserialize)]
pub struct LikedProductsQuery {
    pub page: Option<i32>,
    pub per_page: Option<i32>,
}

#[derive(Deserialize)]
pub struct ProductLikeStatsQuery {
    pub product_ids: Option<String>, // Comma-separated integers
}

/// Toggle like status for a product
pub async fn toggle_product_like(
    req: HttpRequest,
    path: web::Path<i32>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let product_id = path.into_inner();

    let response = product_like_service
        .toggle_product_like(user.user_id, product_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Product like toggled successfully",
    )))
}

/// Get liked products for authenticated user
pub async fn get_liked_products(
    req: HttpRequest,
    query: web::Query<PaginationQuery>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let page = query.page.unwrap_or(1);
    let per_page = query.per_page.unwrap_or(20);

    let response = product_like_service
        .get_liked_products(user.user_id, page, per_page)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Liked products retrieved successfully",
    )))
}

/// Check if user likes a specific product (for authenticated user)
pub async fn check_product_like_status(
    req: HttpRequest,
    path: web::Path<i32>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let product_id = path.into_inner();

    let is_liked = product_like_service
        .is_product_liked(user.user_id, product_id)
        .await?;

    let response = serde_json::json!({
        "product_id": product_id,
        "is_liked": is_liked
    });

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Product like status retrieved successfully",
    )))
}

/// Get like statistics for a product (public endpoint)
pub async fn get_product_like_stats(
    path: web::Path<i32>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let product_id = path.into_inner();

    let stats = product_like_service
        .get_product_like_stats(product_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stats,
        "Product like statistics retrieved successfully",
    )))
}

/// Get like status for multiple products (for authenticated user)
pub async fn get_products_like_status(
    req: HttpRequest,
    query: web::Query<ProductLikeStatsQuery>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let product_ids_str = query.product_ids.as_ref().ok_or_else(|| {
        AppError::BadRequestError("product_ids parameter is required".to_string())
    })?;

    // Parse comma-separated integers
    let product_ids: Result<Vec<i32>, _> = product_ids_str
        .split(',')
        .map(|id| id.trim().parse::<i32>())
        .collect();

    let product_ids = product_ids
        .map_err(|_| AppError::BadRequestError("Invalid product_ids format".to_string()))?;

    if product_ids.len() > 50 {
        return Err(AppError::BadRequestError(
            "Maximum 50 product IDs allowed".to_string(),
        ));
    }

    let status = product_like_service
        .get_products_like_status(user.user_id, product_ids)
        .await?;

    let response: Vec<serde_json::Value> = status
        .into_iter()
        .map(|(product_id, is_liked)| {
            serde_json::json!({
                "product_id": product_id,
                "is_liked": is_liked
            })
        })
        .collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Products like status retrieved successfully",
    )))
}

/// Get users who liked a specific product (admin endpoint)
pub async fn get_product_likers(
    path: web::Path<i32>,
    query: web::Query<serde_json::Value>,
    product_like_service: web::Data<Arc<ProductLikeService>>,
) -> Result<HttpResponse, AppError> {
    let product_id = path.into_inner();
    let limit = query
        .get("limit")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);

    let likers = product_like_service
        .get_product_likers(product_id, limit)
        .await?;

    let response = serde_json::json!({
        "product_id": product_id,
        "likers": likers,
        "total_count": likers.len()
    });

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Product likers retrieved successfully",
    )))
}

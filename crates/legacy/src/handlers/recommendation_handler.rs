use crate::errors::AppError;
use crate::models::recommendation::RecommendationResponse;
use crate::models::response::ApiResponse;
use crate::services::RecommendationService;
use actix_web::{web, HttpResponse, Result};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct LocationQuery {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct PriceQuery {
    pub max_price: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub category: Option<String>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct LabelQuery {
    pub labels: String, // Comma-separated labels
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct BasicQuery {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub category: Option<String>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

pub async fn get_top_vendors_by_labels(
    query: web::Query<LabelQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let labels: Vec<String> = query
        .labels
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let stores = recommendation_service
        .get_top_vendors_by_labels(
            labels,
            query.latitude,
            query.longitude,
            query.max_distance_km.unwrap_or(10.0), // Default 10km radius
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: stores.clone(),
        total_count: stores.len() as i32,
        has_more: stores.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "top_vendors_by_labels".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Personalized recommendations retrieved successfully",
    )))
}

pub async fn get_vendors_near_you(
    query: web::Query<LocationQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    // Require latitude and longitude for location-based search
    let lat = query.latitude.ok_or_else(|| {
        AppError::BadRequestError("Latitude is required for location-based search".to_string())
    })?;
    let lng = query.longitude.ok_or_else(|| {
        AppError::BadRequestError("Longitude is required for location-based search".to_string())
    })?;

    let vendors = recommendation_service
        .get_vendors_near_you(
            lat,
            lng,
            query.max_distance_km.unwrap_or(10.0), // Default 10km radius
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "vendors_near_you".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors near you retrieved successfully",
    )))
}

pub async fn get_vendors_under_price(
    query: web::Query<PriceQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_vendors_under_price(
            query.max_price,
            query.latitude,
            query.longitude,
            query.max_distance_km.unwrap_or(10.0),
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "vendors_under_price".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors under price retrieved successfully",
    )))
}

pub async fn get_vendors_with_new_arrivals(
    query: web::Query<BasicQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_vendors_with_new_arrivals(
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "vendors_with_new_arrivals".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors with new arrivals retrieved successfully",
    )))
}

pub async fn get_trending_vendors(
    query: web::Query<BasicQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_trending_vendors(
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "trending_vendors".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Trending vendors retrieved successfully",
    )))
}

pub async fn get_vendors_with_flash_sales(
    query: web::Query<LocationQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_vendors_with_flash_sales(
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "vendors_with_flash_sales".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors with flash sales retrieved successfully",
    )))
}

pub async fn get_vendors_with_fast_selling(
    query: web::Query<BasicQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_vendors_with_fast_selling(
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "vendors_with_fast_selling".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors with fast selling products retrieved successfully",
    )))
}

pub async fn get_todays_spotlight(
    query: web::Query<LocationQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let stores = recommendation_service
        .get_todays_spotlight(
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: stores.clone(),
        total_count: stores.len() as i32,
        has_more: stores.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "todays_spotlight".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Today's spotlight retrieved successfully",
    )))
}

pub async fn get_personalized_vendor_recommendations(
    user_id: web::Path<Uuid>,
    query: web::Query<LocationQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_personalized_vendor_recommendations(
            *user_id,
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "personalized_vendor_recommendations".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Personalized vendor recommendations retrieved successfully",
    )))
}

pub async fn get_buy_again_vendors(
    user_id: web::Path<Uuid>,
    query: web::Query<LocationQuery>,
    recommendation_service: web::Data<Arc<RecommendationService>>,
) -> Result<HttpResponse, AppError> {
    let vendors = recommendation_service
        .get_buy_again_vendors(
            *user_id,
            query.latitude,
            query.longitude,
            query.limit.unwrap_or(20) as usize,
            query.offset.unwrap_or(0) as usize,
        )
        .await?;

    let response = RecommendationResponse {
        items: vendors.clone(),
        total_count: vendors.len() as i32,
        has_more: vendors.len() >= query.limit.unwrap_or(20) as usize,
        recommendation_type: "buy_again_vendors".to_string(),
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Vendors you've bought from before retrieved successfully",
    )))
}

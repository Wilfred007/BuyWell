use crate::errors::AppError;
use crate::models::response::ApiResponse;
use crate::services::VendorAnalyticsService;
use actix_web::{web, HttpResponse};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct AnalyticsQuery {
    pub period: Option<String>,
}

pub async fn get_summary(
    pool: web::Data<PgPool>,
    path: web::Path<Uuid>,
    query: web::Query<AnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner();
    let period = query.period.as_deref().unwrap_or("week");

    let service = VendorAnalyticsService::new(pool.get_ref().clone());
    let summary = service.get_summary(store_id, period).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(summary, "Analytics summary retrieved")))
}

pub async fn get_revenue_chart(
    pool: web::Data<PgPool>,
    path: web::Path<Uuid>,
    query: web::Query<AnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner();
    let period = query.period.as_deref().unwrap_or("week");

    let service = VendorAnalyticsService::new(pool.get_ref().clone());
    let chart = service.get_revenue_chart(store_id, period).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(chart, "Revenue chart data retrieved")))
}

pub async fn get_orders_chart(
    pool: web::Data<PgPool>,
    path: web::Path<Uuid>,
    query: web::Query<AnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner();
    let period = query.period.as_deref().unwrap_or("week");

    let service = VendorAnalyticsService::new(pool.get_ref().clone());
    let chart = service.get_orders_chart(store_id, period).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(chart, "Orders chart data retrieved")))
}

pub async fn get_calls_chart(
    pool: web::Data<PgPool>,
    path: web::Path<Uuid>,
    query: web::Query<AnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner();
    let period = query.period.as_deref().unwrap_or("week");

    let service = VendorAnalyticsService::new(pool.get_ref().clone());
    let chart = service.get_calls_chart(store_id, period).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(chart, "Calls chart data retrieved")))
}

pub async fn get_ratings_distribution(
    pool: web::Data<PgPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let store_id = path.into_inner();

    let service = VendorAnalyticsService::new(pool.get_ref().clone());
    let dist = service.get_ratings_distribution(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(dist, "Ratings distribution retrieved")))
}

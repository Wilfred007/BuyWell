use crate::errors::AppError;
use crate::middleware::auth::extract_store_id;
use crate::models::response::ApiResponse;
use crate::services::StoreService;
use actix_web::{web, HttpRequest, HttpResponse};
use sqlx::PgPool;
use uuid::Uuid;

pub async fn get_store_statistics(
    req: HttpRequest,
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    // Extract the store_id from the authenticated user
    let store_id: Uuid = extract_store_id(&req, &db).await?;

    // Initialize store service
    let store_service = StoreService::new(db.get_ref().clone(), crate::config::Config::from_env());

    // Get the statistics
    let statistics = store_service.get_store_statistics(store_id).await?;

    // Return the statistics
    let response = ApiResponse::success(statistics, "Store statistics retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

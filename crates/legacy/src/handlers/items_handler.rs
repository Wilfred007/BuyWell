use crate::config::Config;
use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::services::items_service::ItemsService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(serde::Deserialize)]
pub struct ItemsQueryParams {
    pub store_id: Uuid,
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

/// GET /v1/items
/// Get all items (products and services) for a store, grouped by category
pub async fn get_store_items(
    req: HttpRequest,
    query: web::Query<ItemsQueryParams>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Validate store access
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    // Verify user has access to this store
    let store_exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM stores s
            LEFT JOIN store_team_members stm ON s.id = stm.store_id
            WHERE s.id = $1 AND (s.owner_id = $2 OR stm.user_id = $2)
        )
        "#,
    )
    .bind(query.store_id)
    .bind(authenticated_user.user_id)
    .fetch_one(&**db)
    .await?;

    if !store_exists {
        return Err(AppError::NotFoundError(
            "Store not found or access denied".to_string(),
        ));
    }

    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(20);

    if page < 1 || limit < 1 || limit > 100 {
        return Err(AppError::BadRequestError(
            "Invalid pagination parameters. Page must be >= 1, limit must be between 1 and 100."
                .to_string(),
        ));
    }

    let items = ItemsService::get_store_items(&db, query.store_id, page, limit, &config).await?;

    let response = ApiResponse::success(items, "Items retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

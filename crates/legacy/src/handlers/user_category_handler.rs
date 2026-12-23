use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    models::{
        response::ApiResponse,
        user_category::{CreateUserCategoryRequest, UpdateUserCategoryRequest},
    },
    services::UserCategoryService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use sqlx::{Pool, Postgres};

/// Create a new personal category
pub async fn create_user_category(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<CreateUserCategoryRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("Creating personal category for user: {}", user_id);

    let service = UserCategoryService::new(pool.get_ref().clone());
    let category = service
        .create_user_category(user_id, payload.into_inner())
        .await?;

    info!(
        "Successfully created personal category with ID: {}",
        category.id
    );

    Ok(HttpResponse::Created().json(ApiResponse::success(
        category,
        "Personal category created successfully",
    )))
}

/// Get all personal categories for the authenticated user
pub async fn get_user_categories(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("Fetching personal categories for user: {}", user_id);

    let service = UserCategoryService::new(pool.get_ref().clone());
    let response = service.get_user_categories(user_id, None, None).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Personal categories retrieved successfully",
    )))
}

/// Get a specific personal category by ID
pub async fn get_user_category_by_id(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    _config: web::Data<Config>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let category_id = path.into_inner();
    info!(
        "Fetching personal category {} for user: {}",
        category_id, user_id
    );

    let service = UserCategoryService::new(pool.get_ref().clone());
    let category = service
        .get_user_category_by_id(user_id, category_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Personal category retrieved successfully",
    )))
}

/// Update a personal category
pub async fn update_user_category(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    _config: web::Data<Config>,
    path: web::Path<i32>,
    payload: web::Json<UpdateUserCategoryRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let category_id = path.into_inner();
    info!(
        "Updating personal category {} for user: {}",
        category_id, user_id
    );

    let service = UserCategoryService::new(pool.get_ref().clone());
    let category = service
        .update_user_category(user_id, category_id, payload.into_inner())
        .await?;

    info!(
        "Successfully updated personal category with ID: {}",
        category.id
    );
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        category,
        "Personal category updated successfully",
    )))
}

/// Delete a personal category
pub async fn delete_user_category(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    _config: web::Data<Config>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let category_id = path.into_inner();
    info!(
        "Deleting personal category {} for user: {}",
        category_id, user_id
    );

    let service = UserCategoryService::new(pool.get_ref().clone());
    service.delete_user_category(user_id, category_id).await?;

    info!(
        "Successfully deleted personal category with ID: {}",
        category_id
    );
    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Personal category deleted successfully",
    )))
}

/// Get all assignable categories (both system and user categories)
pub async fn get_assignable_categories(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    _config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("Fetching assignable categories for user: {}", user_id);

    let service = UserCategoryService::new(pool.get_ref().clone());
    let categories = service.get_assignable_categories(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        categories,
        "Assignable categories retrieved successfully",
    )))
}

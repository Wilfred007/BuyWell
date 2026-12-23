use crate::config::Config;
use crate::errors::AppError;
use crate::middleware::auth::extract_store_id;
use crate::models::item::{CreateGroupRequest, UpdateGroupRequest};
use crate::models::response::ApiResponse;
use crate::services::group_service::GroupService;
use crate::utils::pagination::{extract_pagination, DEFAULT_LIMIT, DEFAULT_PAGE};
use actix_web::{web, HttpRequest, HttpResponse, Responder};
use sqlx::PgPool;
use uuid::Uuid;
use validator::Validate;

#[derive(serde::Deserialize)]
pub struct StoreIdQueryParams {
    pub store_id: Option<Uuid>,
}

pub async fn create_group(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    query: web::Query<StoreIdQueryParams>,
    req: web::Json<CreateGroupRequest>,
    config: web::Data<Config>,
) -> Result<impl Responder, AppError> {
    req.validate()?;
    let store_id = match query.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let group = GroupService::create_group(&pool, store_id, req.into_inner()).await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(group, "Group created successfully")))
}

pub async fn update_group(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
    req: web::Json<UpdateGroupRequest>,
    _config: web::Data<Config>,
) -> Result<impl Responder, AppError> {
    req.validate()?;

    let group_id = path.into_inner();
    let store_id = match query.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let group = GroupService::update_group(&pool, group_id, store_id, req.into_inner()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(group, "Group updated successfully")))
}

pub async fn delete_group(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
) -> Result<impl Responder, AppError> {
    let group_id = path.into_inner();
    let store_id = match query.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let result = GroupService::delete_group(&pool, group_id, store_id).await?;

    if result.rows_affected() == 0 {
        return Err(AppError::NotFoundError("Group not found".to_string()));
    }

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::success((), "Group deleted successfully")))
}

pub async fn get_group(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    path: web::Path<i32>,
    query: web::Query<StoreIdQueryParams>,
) -> Result<impl Responder, AppError> {
    let group_id = path.into_inner();
    let store_id = match query.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let group = GroupService::get_group(&pool, group_id, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        group,
        "Group details retrieved successfully",
    )))
}

pub async fn list_groups(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    query: web::Query<std::collections::HashMap<String, String>>,
    store_q: web::Query<StoreIdQueryParams>,
) -> Result<impl Responder, AppError> {
    let (page, limit) = extract_pagination(&query, DEFAULT_PAGE, DEFAULT_LIMIT);
    let store_id = match store_q.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let groups = GroupService::list_groups(&pool, store_id, page, limit).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        groups,
        "Groups retrieved successfully",
    )))
}

pub async fn get_all_groups_brief(
    http_req: HttpRequest,
    pool: web::Data<PgPool>,
    store_q: web::Query<StoreIdQueryParams>,
) -> Result<impl Responder, AppError> {
    let store_id = match store_q.store_id {
        Some(id) => id,
        None => extract_store_id(&http_req, &pool).await?,
    };
    let groups = GroupService::get_all_groups_brief(&pool, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        groups,
        "Groups brief retrieved successfully",
    )))
}

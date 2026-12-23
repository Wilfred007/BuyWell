//! Admin store-taxonomy handlers: `/v1/admin/store-categories/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::commerce::{
    CreateStoreCategory, DeleteStoreCategory, ListAllStoreCategories, UpdateStoreCategory,
};
use kudicall_common::StoreCategoryId;

use crate::admin::store_category::dto::{
    to_create_store_category_command, to_update_store_category_command, CreateStoreCategoryRequest,
    DeleteStoreCategoryResponse, ListStoreCategoriesResponse, StoreCategoryCreated,
    StoreCategoryResponse, UpdateStoreCategoryRequest,
};
use crate::authz::{AdminAuthorized, ManageStoreCategories};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;

/// Create a new store-taxonomy category.
///
/// Requires `manage_store_categories` (Ops).
#[utoipa::path(
    post,
    path = "/v1/admin/store-categories",
    tag = tags::ADMIN_MODERATION,
    request_body = CreateStoreCategoryRequest,
    responses(
        (status = 201, description = "The saved category", body = StoreCategoryResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Admin lacks manage_store_categories", body = ApiError),
        (status = 422, description = "Invalid field value, or the name is already in use", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_store_category_handler(
    _admin: AdminAuthorized<ManageStoreCategories>,
    body: ValidatedJson<CreateStoreCategoryRequest>,
    uc: web::Data<Arc<CreateStoreCategory>>,
) -> Result<StoreCategoryCreated, ApiError> {
    let cmd = to_create_store_category_command(body.into_inner())?;
    let category = uc.execute(cmd).await?;
    Ok(StoreCategoryCreated(category.into()))
}

/// List every store-taxonomy category, active or not.
///
/// Requires `manage_store_categories` (Ops).
#[utoipa::path(
    get,
    path = "/v1/admin/store-categories",
    tag = tags::ADMIN_MODERATION,
    responses(
        (status = 200, description = "Every category", body = ListStoreCategoriesResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Admin lacks manage_store_categories", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_store_categories_handler(
    _admin: AdminAuthorized<ManageStoreCategories>,
    uc: web::Data<Arc<ListAllStoreCategories>>,
) -> Result<web::Json<ListStoreCategoriesResponse>, ApiError> {
    let categories = uc.execute().await?;
    Ok(web::Json(ListStoreCategoriesResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// Update a store-taxonomy category.
///
/// Requires `manage_store_categories` (Ops).
#[utoipa::path(
    patch,
    path = "/v1/admin/store-categories/{id}",
    tag = tags::ADMIN_MODERATION,
    params(("id" = String, Path, description = "The category's id")),
    request_body = UpdateStoreCategoryRequest,
    responses(
        (status = 200, description = "The updated category", body = StoreCategoryResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Admin lacks manage_store_categories", body = ApiError),
        (status = 404, description = "No such category", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_store_category_handler(
    _admin: AdminAuthorized<ManageStoreCategories>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateStoreCategoryRequest>,
    uc: web::Data<Arc<UpdateStoreCategory>>,
) -> Result<web::Json<StoreCategoryResponse>, ApiError> {
    let id = StoreCategoryId::from_uuid(path.into_inner());
    let cmd = to_update_store_category_command(body.into_inner(), id)?;
    let category = uc.execute(cmd).await?;
    Ok(web::Json(category.into()))
}

/// Delete a store-taxonomy category.
///
/// Requires `manage_store_categories` (Ops). Store assignments referencing
/// this category are removed with it.
#[utoipa::path(
    delete,
    path = "/v1/admin/store-categories/{id}",
    tag = tags::ADMIN_MODERATION,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "The category was deleted", body = DeleteStoreCategoryResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Admin lacks manage_store_categories", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_store_category_handler(
    _admin: AdminAuthorized<ManageStoreCategories>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeleteStoreCategory>>,
) -> Result<web::Json<DeleteStoreCategoryResponse>, ApiError> {
    let id = StoreCategoryId::from_uuid(path.into_inner());
    uc.execute(id).await?;
    Ok(web::Json(DeleteStoreCategoryResponse { deleted: true }))
}

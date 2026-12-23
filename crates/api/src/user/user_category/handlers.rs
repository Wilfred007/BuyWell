//! Personal-category handlers: `/v1/user-categories/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::commerce::user_category::{
    CreateUserCategory, DeleteUserCategory, GetUserCategory, ListAssignableCategories,
    ListUserCategories, UpdateUserCategory,
};
use kudicall_common::UserCategoryId;

use crate::authz::{Authorized, ManageUserCategories};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::user_category::dto::{
    to_create_user_category_command, to_update_user_category_command, CreateUserCategoryRequest,
    DeleteUserCategoryResponse, ListAssignableCategoriesResponse, ListUserCategoriesResponse,
    UpdateUserCategoryRequest, UserCategoryCreated, UserCategoryResponse,
};

/// Create a new private category.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/user-categories",
    tag = tags::PROFILE,
    request_body = CreateUserCategoryRequest,
    responses(
        (status = 201, description = "The saved category", body = UserCategoryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Invalid field value, or the name is already in use", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_user_category_handler(
    actor: Authorized<ManageUserCategories>,
    body: ValidatedJson<CreateUserCategoryRequest>,
    uc: web::Data<Arc<CreateUserCategory>>,
) -> Result<UserCategoryCreated, ApiError> {
    let cmd = to_create_user_category_command(body.into_inner(), actor.user_id())?;
    let category = uc.execute(cmd).await?;
    Ok(UserCategoryCreated(category.into()))
}

/// List the caller's own private categories.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/user-categories",
    tag = tags::PROFILE,
    responses(
        (status = 200, description = "The caller's own categories", body = ListUserCategoriesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_user_categories_handler(
    actor: Authorized<ManageUserCategories>,
    uc: web::Data<Arc<ListUserCategories>>,
) -> Result<web::Json<ListUserCategoriesResponse>, ApiError> {
    let categories = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListUserCategoriesResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// List every category the caller may assign: the shared platform taxonomy
/// plus the caller's own private categories.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/user-categories/assignable",
    tag = tags::PROFILE,
    responses(
        (status = 200, description = "Every assignable category", body = ListAssignableCategoriesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_assignable_categories_handler(
    actor: Authorized<ManageUserCategories>,
    uc: web::Data<Arc<ListAssignableCategories>>,
) -> Result<web::Json<ListAssignableCategoriesResponse>, ApiError> {
    let categories = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListAssignableCategoriesResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// Fetch one of the caller's own private categories.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/user-categories/{id}",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "The category", body = UserCategoryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such category", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_user_category_handler(
    actor: Authorized<ManageUserCategories>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetUserCategory>>,
) -> Result<web::Json<UserCategoryResponse>, ApiError> {
    let id = UserCategoryId::from_uuid(path.into_inner());
    let category = uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(category.into()))
}

/// Partially update one of the caller's own private categories.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/user-categories/{id}",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The category's id")),
    request_body = UpdateUserCategoryRequest,
    responses(
        (status = 200, description = "The updated category", body = UserCategoryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such category", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_user_category_handler(
    actor: Authorized<ManageUserCategories>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<UpdateUserCategoryRequest>,
    uc: web::Data<Arc<UpdateUserCategory>>,
) -> Result<web::Json<UserCategoryResponse>, ApiError> {
    let id = UserCategoryId::from_uuid(path.into_inner());
    let cmd = to_update_user_category_command(body.into_inner(), actor.user_id(), id)?;
    let category = uc.execute(cmd).await?;
    Ok(web::Json(category.into()))
}

/// Delete one of the caller's own private categories.
///
/// Requires `manage_user_categories`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/user-categories/{id}",
    tag = tags::PROFILE,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "The category was deleted", body = DeleteUserCategoryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such category", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_user_category_handler(
    actor: Authorized<ManageUserCategories>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeleteUserCategory>>,
) -> Result<web::Json<DeleteUserCategoryResponse>, ApiError> {
    let id = UserCategoryId::from_uuid(path.into_inner());
    uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(DeleteUserCategoryResponse { deleted: true }))
}

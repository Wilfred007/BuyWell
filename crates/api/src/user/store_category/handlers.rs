//! User-facing store-taxonomy handlers: browsing the shared category list,
//! a store's own tags, and store-owner assignment.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::commerce::{
    AssignStoreCategory, FavouriteCategory, FavouriteCategoryCommand, ListActiveStoreCategories,
    ListCategoriesForStore, ListFavouriteCategories, ListStoresForCategory, RemoveStoreCategory,
    SetStoreCategoryCommand, UnfavouriteCategory, UnfavouriteCategoryCommand,
};
use kudicall_common::StoreCategoryId;

use crate::authz::{Authorized, ManageStore};
use crate::error::ApiError;
use crate::extractor::auth::AuthenticatedUser;
use crate::openapi::tags;
use crate::user::catalog::dto::FavouriteStatusResponse;
use crate::user::commerce::dto::StoreResponse;
use crate::user::store_category::dto::{
    parse_store_category_path, StoreCategoryAssignmentAck, StoreCategoryListResponse,
    StoreCategoryStoresResponse,
};

/// List every active store-taxonomy category — the picker list for store
/// owners and browse screens.
#[utoipa::path(
    get,
    path = "/v1/store-categories",
    tag = tags::STORE,
    responses(
        (status = 200, description = "Every active category", body = StoreCategoryListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_active_store_categories_handler(
    _actor: AuthenticatedUser,
    uc: web::Data<Arc<ListActiveStoreCategories>>,
) -> Result<web::Json<StoreCategoryListResponse>, ApiError> {
    let categories = uc.execute().await?;
    Ok(web::Json(StoreCategoryListResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// List the categories a store is tagged with.
#[utoipa::path(
    get,
    path = "/v1/stores/{store_id}/categories",
    tag = tags::STORE,
    params(("store_id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "The store's categories", body = StoreCategoryListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_categories_for_store_handler(
    _actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListCategoriesForStore>>,
) -> Result<web::Json<StoreCategoryListResponse>, ApiError> {
    let store_id = kudicall_common::StoreId::from_uuid(path.into_inner());
    let categories = uc.execute(store_id).await?;
    Ok(web::Json(StoreCategoryListResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// List the active stores tagged with a category.
#[utoipa::path(
    get,
    path = "/v1/store-categories/{category_id}/stores",
    tag = tags::STORE,
    params(("category_id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "Active stores tagged with this category", body = StoreCategoryStoresResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_stores_for_category_handler(
    _actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ListStoresForCategory>>,
) -> Result<web::Json<StoreCategoryStoresResponse>, ApiError> {
    let category_id = StoreCategoryId::from_uuid(path.into_inner());
    let stores = uc.execute(category_id).await?;
    Ok(web::Json(StoreCategoryStoresResponse {
        stores: stores.into_iter().map(StoreResponse::from).collect(),
    }))
}

/// Tag one of the caller's stores with a category.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// specific store.
#[utoipa::path(
    post,
    path = "/v1/stores/{store_id}/categories/{category_id}",
    tag = tags::STORE,
    params(
        ("store_id" = String, Path, description = "The store's id"),
        ("category_id" = String, Path, description = "The category's id"),
    ),
    responses(
        (status = 200, description = "Tagged", body = StoreCategoryAssignmentAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not a manager of this store", body = ApiError),
        (status = 422, description = "Malformed id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn assign_store_category_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<AssignStoreCategory>>,
) -> Result<web::Json<StoreCategoryAssignmentAck>, ApiError> {
    let (store_id_raw, category_id_raw) = path.into_inner();
    let (store_id, category_id) = parse_store_category_path(&store_id_raw, &category_id_raw)?;
    uc.execute(SetStoreCategoryCommand {
        actor_user_id: actor.user_id(),
        store_id,
        category_id,
    })
    .await?;
    Ok(web::Json(StoreCategoryAssignmentAck { ok: true }))
}

/// Favourite a store-taxonomy category.
///
/// Idempotent — favouriting an already-favourited category succeeds without
/// changing anything.
#[utoipa::path(
    post,
    path = "/v1/store-categories/{id}/favourite",
    tag = tags::STORE,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "The category is now favourited", body = FavouriteStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such category, or it is not active", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn favourite_category_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<FavouriteCategory>>,
) -> Result<web::Json<FavouriteStatusResponse>, ApiError> {
    let category_id = StoreCategoryId::from_uuid(path.into_inner());
    uc.execute(FavouriteCategoryCommand {
        user_id: actor.user_id,
        category_id,
    })
    .await?;
    Ok(web::Json(FavouriteStatusResponse { favourited: true }))
}

/// Unfavourite a store-taxonomy category.
///
/// Idempotent — unfavouriting something not currently favourited succeeds
/// without error.
#[utoipa::path(
    delete,
    path = "/v1/store-categories/{id}/favourite",
    tag = tags::STORE,
    params(("id" = String, Path, description = "The category's id")),
    responses(
        (status = 200, description = "The category is no longer favourited", body = FavouriteStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unfavourite_category_handler(
    actor: AuthenticatedUser,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<UnfavouriteCategory>>,
) -> Result<web::Json<FavouriteStatusResponse>, ApiError> {
    let category_id = StoreCategoryId::from_uuid(path.into_inner());
    uc.execute(UnfavouriteCategoryCommand {
        user_id: actor.user_id,
        category_id,
    })
    .await?;
    Ok(web::Json(FavouriteStatusResponse { favourited: false }))
}

/// List the caller's own favourited store-taxonomy categories.
#[utoipa::path(
    get,
    path = "/v1/store-categories/favourites",
    tag = tags::STORE,
    responses(
        (status = 200, description = "The caller's favourited categories", body = StoreCategoryListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_favourite_categories_handler(
    actor: AuthenticatedUser,
    uc: web::Data<Arc<ListFavouriteCategories>>,
) -> Result<web::Json<StoreCategoryListResponse>, ApiError> {
    let categories = uc.execute(actor.user_id).await?;
    Ok(web::Json(StoreCategoryListResponse {
        categories: categories.into_iter().map(Into::into).collect(),
    }))
}

/// Remove one of the caller's stores' category tags.
///
/// Requires `manage_store` and the caller to be an `Owner`/`Manager` of this
/// specific store.
#[utoipa::path(
    delete,
    path = "/v1/stores/{store_id}/categories/{category_id}",
    tag = tags::STORE,
    params(
        ("store_id" = String, Path, description = "The store's id"),
        ("category_id" = String, Path, description = "The category's id"),
    ),
    responses(
        (status = 200, description = "Untagged", body = StoreCategoryAssignmentAck),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Not a manager of this store", body = ApiError),
        (status = 422, description = "Malformed id", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_store_category_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(String, String)>,
    uc: web::Data<Arc<RemoveStoreCategory>>,
) -> Result<web::Json<StoreCategoryAssignmentAck>, ApiError> {
    let (store_id_raw, category_id_raw) = path.into_inner();
    let (store_id, category_id) = parse_store_category_path(&store_id_raw, &category_id_raw)?;
    uc.execute(SetStoreCategoryCommand {
        actor_user_id: actor.user_id(),
        store_id,
        category_id,
    })
    .await?;
    Ok(web::Json(StoreCategoryAssignmentAck { ok: true }))
}

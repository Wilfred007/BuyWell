//! Catalog keyword handlers: `/v1/keywords/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::catalog::{
    FavouriteKeyword, FavouriteKeywordCommand, ListFavouriteKeywords, ListKeywords,
    UnfavouriteKeyword, UnfavouriteKeywordCommand,
};
use kudicall_common::KeywordId;

use crate::authz::{Authorized, UseCatalog};
use crate::error::ApiError;
use crate::openapi::tags;
use crate::user::catalog::dto::{FavouriteStatusResponse, ListKeywordsResponse};

/// List every active catalog keyword.
///
/// Requires `use_catalog`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/keywords",
    tag = tags::CATALOG,
    responses(
        (status = 200, description = "Active keywords", body = ListKeywordsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_keywords_handler(
    _actor: Authorized<UseCatalog>,
    uc: web::Data<Arc<ListKeywords>>,
) -> Result<web::Json<ListKeywordsResponse>, ApiError> {
    let keywords = uc.execute().await?;
    Ok(web::Json(ListKeywordsResponse {
        keywords: keywords.into_iter().map(Into::into).collect(),
    }))
}

/// Favourite a keyword.
///
/// Idempotent — favouriting an already-favourited keyword succeeds without
/// changing anything. Requires `use_catalog`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/keywords/{id}/favourite",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The keyword's id")),
    responses(
        (status = 200, description = "The keyword is now favourited", body = FavouriteStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such keyword, or it is not active", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn favourite_keyword_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<FavouriteKeyword>>,
) -> Result<web::Json<FavouriteStatusResponse>, ApiError> {
    let keyword_id = KeywordId::from_uuid(path.into_inner());
    uc.execute(FavouriteKeywordCommand {
        user_id: actor.user_id(),
        keyword_id,
    })
    .await?;
    Ok(web::Json(FavouriteStatusResponse { favourited: true }))
}

/// Unfavourite a keyword.
///
/// Idempotent — unfavouriting something not currently favourited succeeds
/// without error. Requires `use_catalog`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/keywords/{id}/favourite",
    tag = tags::CATALOG,
    params(("id" = String, Path, description = "The keyword's id")),
    responses(
        (status = 200, description = "The keyword is no longer favourited", body = FavouriteStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unfavourite_keyword_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<UnfavouriteKeyword>>,
) -> Result<web::Json<FavouriteStatusResponse>, ApiError> {
    let keyword_id = KeywordId::from_uuid(path.into_inner());
    uc.execute(UnfavouriteKeywordCommand {
        user_id: actor.user_id(),
        keyword_id,
    })
    .await?;
    Ok(web::Json(FavouriteStatusResponse { favourited: false }))
}

/// List the caller's own favourited keywords.
///
/// Requires `use_catalog`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/keywords/favourites",
    tag = tags::CATALOG,
    responses(
        (status = 200, description = "The caller's favourited keywords", body = ListKeywordsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_favourite_keywords_handler(
    actor: Authorized<UseCatalog>,
    uc: web::Data<Arc<ListFavouriteKeywords>>,
) -> Result<web::Json<ListKeywordsResponse>, ApiError> {
    let keywords = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListKeywordsResponse {
        keywords: keywords.into_iter().map(Into::into).collect(),
    }))
}

//! The favourites handlers. All require a bearer access token, act only on the
//! caller's own favourites, and take the owner exclusively from the token.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::favourites::add_favourite::{AddFavourite, AddFavouriteCommand};
use kudicall_app::favourites::list_favourites::{ListFavourites, ListFavouritesCommand};
use kudicall_app::favourites::remove_favourite::{RemoveFavourite, RemoveFavouriteCommand};
use kudicall_common::{Clock, SystemClock};

use crate::error::ApiError;
use crate::extractor::{AuthenticatedUser, Idempotent, ValidatedQuery};
use crate::image_url::ImageUrls;
use crate::openapi::tags;
use crate::user::favourites::cursor::FavouriteCursorSigner;
use crate::user::favourites::dto::{
    parse_subject_type, FavouriteAddedResponse, FavouriteRemovedResponse, FavouriteSaved,
    FavouritesListResponse, FavouritesQuery,
};

/// List the caller's favourites.
///
/// Newest first, cursor-paginated, with display fields resolved so the list
/// needs no follow-up requests. A subject that is suspended, deleted, blocked or
/// no longer visible is left out without deleting the favourite. A cursor only
/// works for the account and filters it was issued for, and for 24 hours.
#[utoipa::path(
    get,
    path = "/v1/favourites",
    tag = tags::FAVOURITES,
    params(FavouritesQuery),
    responses(
        (status = 200, description = "One page of the caller's favourites", body = FavouritesListResponse),
        (status = 400, description = "The cursor is malformed, expired, or for a different account or filters; or subject_type is not user or store", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "limit out of range, or unknown category", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_favourites_handler(
    actor: AuthenticatedUser,
    query: ValidatedQuery<FavouritesQuery>,
    uc: web::Data<Arc<ListFavourites>>,
    images: web::Data<ImageUrls>,
    signer: web::Data<FavouriteCursorSigner>,
) -> Result<web::Json<FavouritesListResponse>, ApiError> {
    let query = query.into_inner();
    let filter = query.filter()?;
    let now = SystemClock.now();
    let after = query
        .cursor
        .as_deref()
        .map(|raw| signer.decode(raw, actor.user_id, &filter, now))
        .transpose()?;
    let page = uc
        .execute(ListFavouritesCommand {
            actor_user_id: actor.user_id,
            filter,
            after,
            limit: query.limit.map(i64::from),
        })
        .await?;
    Ok(web::Json(FavouritesListResponse::from_page(
        page,
        &images,
        &signer,
        actor.user_id,
        &filter,
        now,
    )))
}

/// Favourite a user or store.
///
/// Creates the favourite or refreshes it so it moves to the top of the list.
/// The server derives the categories; the client cannot claim one. Repeating the
/// same request, with the same or a new `Idempotency-Key`, leaves one favourite.
/// Favouriting is a bookmark only and grants no call, chat or order access.
#[utoipa::path(
    put,
    path = "/v1/favourites/{subject_type}/{subject_id}",
    tag = tags::FAVOURITES,
    params(
        ("subject_type" = String, Path, description = "`user` or `store`"),
        ("subject_id" = String, Path, description = "The user's or store's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    responses(
        (status = 201, description = "Favourited for the first time", body = FavouriteAddedResponse),
        (status = 200, description = "Already favourited; refreshed and moved to the top", body = FavouriteAddedResponse),
        (status = 400, description = "subject_type is not user or store, or the Idempotency-Key is missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not favourite this subject", body = ApiError),
        (status = 404, description = "No such user or store, or it is unavailable to the caller", body = ApiError),
        (status = 409, description = "The Idempotency-Key was already used for a different request", body = ApiError),
        (status = 422, description = "You cannot favourite yourself", body = ApiError),
        (status = 429, description = "Too many changes in the last minute", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_favourite_handler(
    actor: AuthenticatedUser,
    idem: Idempotent,
    path: web::Path<(String, uuid::Uuid)>,
    uc: web::Data<Arc<AddFavourite>>,
    images: web::Data<ImageUrls>,
) -> Result<FavouriteSaved, ApiError> {
    let (raw_type, subject_id) = path.into_inner();
    let outcome = uc
        .execute(AddFavouriteCommand {
            actor_user_id: actor.user_id,
            subject_type: parse_subject_type(&raw_type)?,
            subject_id,
            idempotency_key: idem.key,
        })
        .await?;
    Ok(FavouriteSaved::new(outcome, &images))
}

/// Remove a favourite.
///
/// Deletes the caller's one favourite of the subject, which removes it from All
/// and every category. Idempotent: removing one that does not exist succeeds, so
/// a retry after a timeout is safe.
#[utoipa::path(
    delete,
    path = "/v1/favourites/{subject_type}/{subject_id}",
    tag = tags::FAVOURITES,
    params(
        ("subject_type" = String, Path, description = "`user` or `store`"),
        ("subject_id" = String, Path, description = "The user's or store's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    responses(
        (status = 200, description = "The subject is no longer favourited", body = FavouriteRemovedResponse),
        (status = 400, description = "subject_type is not user or store, or the Idempotency-Key is missing or not a UUID", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 409, description = "The Idempotency-Key was already used for a different request", body = ApiError),
        (status = 429, description = "Too many changes in the last minute", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn remove_favourite_handler(
    actor: AuthenticatedUser,
    idem: Idempotent,
    path: web::Path<(String, uuid::Uuid)>,
    uc: web::Data<Arc<RemoveFavourite>>,
) -> Result<web::Json<FavouriteRemovedResponse>, ApiError> {
    let (raw_type, subject_id) = path.into_inner();
    uc.execute(RemoveFavouriteCommand {
        actor_user_id: actor.user_id,
        subject_type: parse_subject_type(&raw_type)?,
        subject_id,
        idempotency_key: idem.key,
    })
    .await?;
    Ok(web::Json(FavouriteRemovedResponse { favourited: false }))
}

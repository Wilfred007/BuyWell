//! Media handlers: `/v1/media/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::media::{
    ConfirmMedia, ConfirmMediaCommand, CreateMedia, DeleteMedia, DeleteMediaCommand, GetMedia,
    GetMediaQuery,
};
use kudicall_common::MediaId;

use crate::authz::{Authorized, ManageOwnMedia};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::media::dto::{
    to_create_media_command, CreateMediaRequest, CreateMediaResponse, DeleteMediaResponse,
    MediaCreated, MediaResponse,
};

/// Issue an upload ticket for a new media object.
///
/// The caller uploads directly to `upload_url` (Cloudflare Images or a
/// presigned R2 `PUT`), then calls `POST /v1/media/{id}/confirm`. The server
/// never buffers upload bytes for either provider. Requires
/// `manage_own_media`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/media",
    tag = tags::MEDIA,
    request_body = CreateMediaRequest,
    responses(
        (status = 201, description = "Upload ticket issued", body = CreateMediaResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Unsupported content type for this kind", body = ApiError),
        (status = 502, description = "Media provider unavailable; safe to retry", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_media_handler(
    actor: Authorized<ManageOwnMedia>,
    body: ValidatedJson<CreateMediaRequest>,
    uc: web::Data<Arc<CreateMedia>>,
) -> Result<MediaCreated, ApiError> {
    let cmd = to_create_media_command(body.into_inner(), actor.user_id());
    let receipt = uc.execute(cmd).await?;
    Ok(MediaCreated(receipt.into()))
}

/// Confirm a direct upload succeeded.
///
/// Verifies the object exists at the provider and flips the media object to
/// `ready`. Requires `manage_own_media`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/media/{id}/confirm",
    tag = tags::MEDIA,
    params(("id" = String, Path, description = "The media object's id")),
    responses(
        (status = 200, description = "The confirmed media object (also returned when already confirmed)", body = MediaResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such media object", body = ApiError),
        (status = 409, description = "The upload has not arrived at the provider yet; retry shortly", body = ApiError),
        (status = 502, description = "Media provider unavailable; safe to retry", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn confirm_media_handler(
    actor: Authorized<ManageOwnMedia>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<ConfirmMedia>>,
) -> Result<web::Json<MediaResponse>, ApiError> {
    let media_id = MediaId::from_uuid(path.into_inner());
    let media = uc
        .execute(ConfirmMediaCommand {
            owner_id: actor.user_id(),
            media_id,
        })
        .await?;
    Ok(web::Json(media.into()))
}

/// Read one of the caller's own media objects.
///
/// Requires `manage_own_media`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/media/{id}",
    tag = tags::MEDIA,
    params(("id" = String, Path, description = "The media object's id")),
    responses(
        (status = 200, description = "The media object", body = MediaResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such media object", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_media_handler(
    actor: Authorized<ManageOwnMedia>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetMedia>>,
) -> Result<web::Json<MediaResponse>, ApiError> {
    let media_id = MediaId::from_uuid(path.into_inner());
    let media = uc
        .execute(GetMediaQuery {
            owner_id: actor.user_id(),
            media_id,
        })
        .await?;
    Ok(web::Json(media.into()))
}

/// Delete one of the caller's own media objects.
///
/// Deletes at the provider, then the repository. Requires
/// `manage_own_media`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/media/{id}",
    tag = tags::MEDIA,
    params(("id" = String, Path, description = "The media object's id")),
    responses(
        (status = 200, description = "The media object was deleted", body = DeleteMediaResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such media object", body = ApiError),
        (status = 502, description = "Media provider unavailable; safe to retry", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn delete_media_handler(
    actor: Authorized<ManageOwnMedia>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DeleteMedia>>,
) -> Result<web::Json<DeleteMediaResponse>, ApiError> {
    let media_id = MediaId::from_uuid(path.into_inner());
    uc.execute(DeleteMediaCommand {
        owner_id: actor.user_id(),
        media_id,
    })
    .await?;
    Ok(web::Json(DeleteMediaResponse { deleted: true }))
}

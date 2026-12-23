//! The privacy handlers: blocking users and the presence-sharing setting.
//! All are gated on `Authorized<ManageOwnPrivacy>` and act only on the
//! caller's own data. For now blocking only affects presence visibility.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::privacy::block_user::BlockUser;
use kudicall_app::privacy::get_presence_settings::GetPresenceSettings;
use kudicall_app::privacy::list_blocks::ListBlocks;
use kudicall_app::privacy::unblock_user::UnblockUser;
use kudicall_app::privacy::update_presence_settings::UpdatePresenceSettings;
use kudicall_common::UserId;

use crate::authz::{Authorized, ManageOwnPrivacy};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::privacy::dto::{
    BlockListResponse, BlockResponse, PrivacySettingsResponse, UpdatePrivacySettingsRequest,
};

/// Block a user.
///
/// Idempotent: blocking someone already blocked succeeds and keeps the
/// original `blocked_at`. Currently a block only hides each user's last seen
/// and online status from the other; it does not stop messages or calls.
#[utoipa::path(
    put,
    path = "/v1/user/blocks/{user_id}",
    tag = tags::PRIVACY,
    params(("user_id" = String, Path, description = "The user to block")),
    responses(
        (status = 200, description = "The user is now blocked", body = BlockResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such user", body = ApiError),
        (status = 422, description = "You cannot block yourself", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn block_user_handler(
    actor: Authorized<ManageOwnPrivacy>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<BlockUser>>,
) -> Result<web::Json<BlockResponse>, ApiError> {
    let blocked = UserId::from_uuid(path.into_inner());
    let block = uc.execute(actor.user_id(), blocked).await?;
    Ok(web::Json(BlockResponse::blocked(block)))
}

/// Unblock a user.
///
/// Idempotent: unblocking someone who is not blocked succeeds. Only the
/// caller's own block is removed.
#[utoipa::path(
    delete,
    path = "/v1/user/blocks/{user_id}",
    tag = tags::PRIVACY,
    params(("user_id" = String, Path, description = "The user to unblock")),
    responses(
        (status = 200, description = "The user is not blocked", body = BlockResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unblock_user_handler(
    actor: Authorized<ManageOwnPrivacy>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<UnblockUser>>,
) -> Result<web::Json<BlockResponse>, ApiError> {
    let blocked = UserId::from_uuid(path.into_inner());
    uc.execute(actor.user_id(), blocked).await?;
    Ok(web::Json(BlockResponse::unblocked(blocked)))
}

/// The users the caller has blocked.
///
/// Newest first. Shows only blocks the caller created, never who has blocked
/// the caller.
#[utoipa::path(
    get,
    path = "/v1/user/blocks",
    tag = tags::PRIVACY,
    responses(
        (status = 200, description = "The caller's blocks", body = BlockListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_blocks_handler(
    actor: Authorized<ManageOwnPrivacy>,
    uc: web::Data<Arc<ListBlocks>>,
) -> Result<web::Json<BlockListResponse>, ApiError> {
    let blocks = uc.execute(actor.user_id()).await?;
    Ok(web::Json(BlockListResponse {
        blocks: blocks.into_iter().map(Into::into).collect(),
    }))
}

/// The caller's presence-sharing setting.
///
/// `true` until the caller changes it.
#[utoipa::path(
    get,
    path = "/v1/user/privacy",
    tag = tags::PRIVACY,
    responses(
        (status = 200, description = "The caller's setting", body = PrivacySettingsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_privacy_handler(
    actor: Authorized<ManageOwnPrivacy>,
    uc: web::Data<Arc<GetPresenceSettings>>,
) -> Result<web::Json<PrivacySettingsResponse>, ApiError> {
    let settings = uc.execute(actor.user_id()).await?;
    Ok(web::Json(settings.into()))
}

/// Set the caller's presence-sharing setting.
///
/// The setting is mutual: turning it off hides the caller's last seen and
/// online status from everyone and stops them seeing anyone else's. Setting
/// the same value again succeeds.
#[utoipa::path(
    put,
    path = "/v1/user/privacy",
    tag = tags::PRIVACY,
    request_body = UpdatePrivacySettingsRequest,
    responses(
        (status = 200, description = "The updated setting", body = PrivacySettingsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 400, description = "The body is not valid JSON or is missing show_last_seen_and_online", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_privacy_handler(
    actor: Authorized<ManageOwnPrivacy>,
    body: ValidatedJson<UpdatePrivacySettingsRequest>,
    uc: web::Data<Arc<UpdatePresenceSettings>>,
) -> Result<web::Json<PrivacySettingsResponse>, ApiError> {
    let settings = uc
        .execute(actor.user_id(), body.into_inner().show_last_seen_and_online)
        .await?;
    Ok(web::Json(settings.into()))
}

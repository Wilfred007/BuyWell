//! The user profile handlers: `GET`/`PATCH /v1/user/profile`. Both thin, both
//! gated on `Authorized<ViewOwnProfile>` — viewing and editing act on the
//! same caller's own data, so there is no case where a role should be able to
//! do one but not the other, unlike the admin slice's `ViewAdminProfile`/
//! `ManageAdmins` split (which separates "see your own admin record" from
//! "manage other admins" — a different-target distinction that doesn't exist
//! here).

use std::sync::Arc;

use actix_web::web;

use kudicall_app::identity::get_profile::GetProfile;
use kudicall_app::identity::update_profile::UpdateProfile;

use crate::authz::{Authorized, ViewOwnProfile};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::image_url::ImageUrls;
use crate::openapi::tags;
use crate::user::profile::dto::{to_update_profile_command, ProfileResponse, UpdateProfileRequest};

/// The caller's own profile.
///
/// Returns the caller's profile fields as currently stored — all `null` for
/// a user who has never set anything. Requires the `view_own_profile`
/// permission, held by every role.
#[utoipa::path(
    get,
    path = "/v1/user/profile",
    tag = tags::PROFILE,
    responses(
        (status = 200, description = "The caller's profile", body = ProfileResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn profile_handler(
    actor: Authorized<ViewOwnProfile>,
    uc: web::Data<Arc<GetProfile>>,
    images: web::Data<ImageUrls>,
) -> Result<web::Json<ProfileResponse>, ApiError> {
    let user = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ProfileResponse::from_user(user, &images)))
}

/// Update the caller's own profile.
///
/// Applies a partial update — omitted fields are left unchanged. Requires the
/// `view_own_profile` permission, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/user/profile",
    tag = tags::PROFILE,
    request_body = UpdateProfileRequest,
    responses(
        (status = 200, description = "The updated profile", body = ProfileResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "One or more fields are invalid", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_profile_handler(
    actor: Authorized<ViewOwnProfile>,
    body: ValidatedJson<UpdateProfileRequest>,
    uc: web::Data<Arc<UpdateProfile>>,
    images: web::Data<ImageUrls>,
) -> Result<web::Json<ProfileResponse>, ApiError> {
    let cmd = to_update_profile_command(body.into_inner(), actor.user_id())?;
    let user = uc.execute(cmd).await?;
    Ok(web::Json(ProfileResponse::from_user(user, &images)))
}

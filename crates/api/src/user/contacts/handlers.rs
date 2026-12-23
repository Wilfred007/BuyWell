//! Phone-contact discovery handlers: `/v1/contacts/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::contacts::check_contact::CheckContact;
use kudicall_app::contacts::get_contact_settings::GetContactSettings;
use kudicall_app::contacts::sync_contacts::SyncContacts;
use kudicall_app::contacts::update_contact_settings::UpdateContactSettings;

use crate::authz::{Authorized, UseContacts};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::image_url::ImageUrls;
use crate::openapi::tags;
use crate::user::contacts::dto::{
    to_sync_response, to_update_settings_command, to_uploaded_contacts, CheckContactRequest,
    CheckContactResponse, ContactSettingsResponse, MatchedContactResponse, SyncContactsRequest,
    SyncContactsResponse, UpdateContactSettingsRequest,
};

/// Sync phone contacts.
///
/// Uploads a batch of device phone numbers and returns which belong to
/// discoverable registered users. Invalid numbers in the batch are skipped,
/// not rejected. Requires `use_contacts`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/contacts/sync",
    tag = tags::CONTACTS,
    request_body = SyncContactsRequest,
    responses(
        (status = 200, description = "Matched contacts", body = SyncContactsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "More than 1000 contacts in one request", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn sync_contacts_handler(
    _actor: Authorized<UseContacts>,
    body: ValidatedJson<SyncContactsRequest>,
    uc: web::Data<Arc<SyncContacts>>,
    images: web::Data<ImageUrls>,
) -> Result<web::Json<SyncContactsResponse>, ApiError> {
    let req = body.into_inner();
    let total_uploaded = req.contacts.len();
    let matches = uc.execute(to_uploaded_contacts(req)).await?;
    Ok(web::Json(to_sync_response(
        matches,
        total_uploaded,
        &images,
    )))
}

/// Check one phone number.
///
/// Returns whether it belongs to a discoverable registered user. Requires
/// `use_contacts`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/contacts/check",
    tag = tags::CONTACTS,
    request_body = CheckContactRequest,
    responses(
        (status = 200, description = "Whether the number is registered", body = CheckContactResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn check_contact_handler(
    _actor: Authorized<UseContacts>,
    body: ValidatedJson<CheckContactRequest>,
    uc: web::Data<Arc<CheckContact>>,
    images: web::Data<ImageUrls>,
) -> Result<web::Json<CheckContactResponse>, ApiError> {
    let user = uc.execute(&body.into_inner().phone_number).await?;
    Ok(web::Json(CheckContactResponse {
        is_registered: user.is_some(),
        user: user.map(|c| MatchedContactResponse::from_checked(c, &images)),
    }))
}

/// The caller's contact-discovery settings.
///
/// Requires `use_contacts`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/contacts/settings",
    tag = tags::CONTACTS,
    responses(
        (status = 200, description = "The caller's settings", body = ContactSettingsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 500, description = "No discovery profile exists yet for this account", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_contact_settings_handler(
    actor: Authorized<UseContacts>,
    uc: web::Data<Arc<GetContactSettings>>,
) -> Result<web::Json<ContactSettingsResponse>, ApiError> {
    let profile = uc.execute(actor.user_id()).await?;
    Ok(web::Json(profile.into()))
}

/// Update the caller's contact-discovery settings.
///
/// Requires `use_contacts`, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/contacts/settings",
    tag = tags::CONTACTS,
    request_body = UpdateContactSettingsRequest,
    responses(
        (status = 200, description = "The updated settings", body = ContactSettingsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 500, description = "No discovery profile exists yet for this account", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_contact_settings_handler(
    actor: Authorized<UseContacts>,
    body: ValidatedJson<UpdateContactSettingsRequest>,
    uc: web::Data<Arc<UpdateContactSettings>>,
) -> Result<web::Json<ContactSettingsResponse>, ApiError> {
    let cmd = to_update_settings_command(body.into_inner(), actor.user_id());
    let profile = uc.execute(cmd).await?;
    Ok(web::Json(profile.into()))
}

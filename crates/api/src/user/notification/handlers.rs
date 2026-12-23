//! Notification handlers: `/v1/notifications/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::notification::get_notification_preferences::GetNotificationPreferences;
use kudicall_app::notification::list_device_tokens::ListDeviceTokens;
use kudicall_app::notification::list_notifications::ListNotifications;
use kudicall_app::notification::mark_notification_read::MarkNotificationRead;
use kudicall_app::notification::register_device_token::RegisterDeviceToken;
use kudicall_app::notification::unregister_device_by_identifier::UnregisterDeviceByIdentifier;
use kudicall_app::notification::unregister_device_token::UnregisterDeviceToken;
use kudicall_app::notification::update_notification_preferences::UpdateNotificationPreferences;
use kudicall_common::{DeviceTokenId, NotificationId};

use crate::authz::{Authorized, ManageNotificationSettings};
use crate::error::ApiError;
use crate::extractor::{ValidatedJson, ValidatedQuery};
use crate::openapi::tags;
use crate::user::notification::dto::{
    parse_token_kind, to_feed_query, to_register_device_token_command,
    to_update_preferences_command, DeviceTokenResponse, ListDeviceTokensResponse,
    ListNotificationsQuery, ListNotificationsResponse, NotificationPreferencesResponse,
    NotificationResponse, RegisterDeviceTokenRequest, UnregisterDeviceQuery,
    UnregisterDeviceTokenResponse, UpdateNotificationPreferencesRequest,
};

/// Register (or update) a device's push token.
///
/// Re-registering the same `device_identifier` and `kind` updates the existing
/// entry in place. A `voip` token (iOS PushKit) is stored beside the device's
/// regular token and never replaces it. Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/notifications/devices",
    tag = tags::NOTIFICATIONS,
    request_body = RegisterDeviceTokenRequest,
    responses(
        (status = 200, description = "The registered device token", body = DeviceTokenResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Invalid platform, kind, token, or device_identifier, or a voip token on a non-ios platform", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn register_device_token_handler(
    actor: Authorized<ManageNotificationSettings>,
    body: ValidatedJson<RegisterDeviceTokenRequest>,
    uc: web::Data<Arc<RegisterDeviceToken>>,
) -> Result<web::Json<DeviceTokenResponse>, ApiError> {
    let cmd = to_register_device_token_command(body.into_inner(), actor.user_id())?;
    let token = uc.execute(cmd).await?;
    Ok(web::Json(token.into()))
}

/// List the caller's registered device tokens.
///
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/notifications/devices",
    tag = tags::NOTIFICATIONS,
    responses(
        (status = 200, description = "The caller's registered devices", body = ListDeviceTokensResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_device_tokens_handler(
    actor: Authorized<ManageNotificationSettings>,
    uc: web::Data<Arc<ListDeviceTokens>>,
) -> Result<web::Json<ListDeviceTokensResponse>, ApiError> {
    let tokens = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListDeviceTokensResponse {
        devices: tokens.into_iter().map(Into::into).collect(),
    }))
}

/// Unregister one of the caller's own device tokens.
///
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/notifications/devices/{id}",
    tag = tags::NOTIFICATIONS,
    params(("id" = String, Path, description = "The device token's id")),
    responses(
        (status = 200, description = "The device token was unregistered", body = UnregisterDeviceTokenResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such device token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unregister_device_token_handler(
    actor: Authorized<ManageNotificationSettings>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<UnregisterDeviceToken>>,
) -> Result<web::Json<UnregisterDeviceTokenResponse>, ApiError> {
    let id = DeviceTokenId::from_uuid(path.into_inner());
    uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(UnregisterDeviceTokenResponse {
        unregistered: true,
    }))
}

/// Unregister the caller's tokens for one device, by device identifier.
///
/// For logout and account switch, when the client has the `device_identifier`
/// but not the server-side token id (a token registered by an older build has
/// no id the client kept). Removes the regular and the VoIP token unless
/// `kind` narrows it. Only the caller's own tokens are ever matched.
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    delete,
    path = "/v1/notifications/devices",
    tag = tags::NOTIFICATIONS,
    params(
        ("device_identifier" = String, Query, description = "The device_identifier the token was registered under"),
        ("kind" = Option<String>, Query, description = "Remove only this kind: regular or voip. Omit to remove both"),
    ),
    responses(
        (status = 200, description = "The device's token(s) were unregistered", body = UnregisterDeviceTokenResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "The caller has no matching token for that device", body = ApiError),
        (status = 422, description = "Invalid device_identifier or kind", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unregister_device_by_identifier_handler(
    actor: Authorized<ManageNotificationSettings>,
    query: ValidatedQuery<UnregisterDeviceQuery>,
    uc: web::Data<Arc<UnregisterDeviceByIdentifier>>,
) -> Result<web::Json<UnregisterDeviceTokenResponse>, ApiError> {
    let query = query.into_inner();
    let kind = parse_token_kind(query.kind.as_deref())?;
    uc.execute(actor.user_id(), &query.device_identifier, kind)
        .await?;
    Ok(web::Json(UnregisterDeviceTokenResponse {
        unregistered: true,
    }))
}

/// The caller's notification preferences.
///
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    get,
    path = "/v1/notifications/preferences",
    tag = tags::NOTIFICATIONS,
    responses(
        (status = 200, description = "The caller's notification preferences", body = NotificationPreferencesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_preferences_handler(
    actor: Authorized<ManageNotificationSettings>,
    uc: web::Data<Arc<GetNotificationPreferences>>,
) -> Result<web::Json<NotificationPreferencesResponse>, ApiError> {
    let prefs = uc.execute(actor.user_id()).await?;
    Ok(web::Json(prefs.into()))
}

/// Partially update the caller's notification preferences.
///
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/notifications/preferences",
    tag = tags::NOTIFICATIONS,
    request_body = UpdateNotificationPreferencesRequest,
    responses(
        (status = 200, description = "The updated notification preferences", body = NotificationPreferencesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_preferences_handler(
    actor: Authorized<ManageNotificationSettings>,
    body: ValidatedJson<UpdateNotificationPreferencesRequest>,
    uc: web::Data<Arc<UpdateNotificationPreferences>>,
) -> Result<web::Json<NotificationPreferencesResponse>, ApiError> {
    let cmd = to_update_preferences_command(body.into_inner(), actor.user_id());
    let prefs = uc.execute(cmd).await?;
    Ok(web::Json(prefs.into()))
}

/// One page of the caller's own in-app notification feed, newest first.
///
/// Requires `manage_notification_settings`, held by every role — reused
/// rather than a new permission, since ownership (not role) is what actually
/// gates this endpoint.
#[utoipa::path(
    get,
    path = "/v1/notifications",
    tag = tags::NOTIFICATIONS,
    params(
        ("page" = u32, Query, description = "One-based page number, default 1"),
        ("per_page" = u32, Query, description = "Rows per page, 1-100, default 50"),
        ("is_read" = Option<bool>, Query, description = "Restrict to read/unread notifications"),
    ),
    responses(
        (status = 200, description = "One page of the caller's notifications", body = ListNotificationsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "page or per_page out of range", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_notifications_handler(
    actor: Authorized<ManageNotificationSettings>,
    query: ValidatedQuery<ListNotificationsQuery>,
    uc: web::Data<Arc<ListNotifications>>,
) -> Result<web::Json<ListNotificationsResponse>, ApiError> {
    let (filter, page) = to_feed_query(query.into_inner())?;
    let feed_page = uc.execute(actor.user_id(), filter, page).await?;
    Ok(web::Json(feed_page.into()))
}

/// Mark one of the caller's own notifications read. Idempotent.
///
/// Requires `manage_notification_settings`, held by every role.
#[utoipa::path(
    patch,
    path = "/v1/notifications/{id}/read",
    tag = tags::NOTIFICATIONS,
    params(("id" = String, Path, description = "The notification's id")),
    responses(
        (status = 200, description = "The notification, now marked read", body = NotificationResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such notification", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn mark_notification_read_handler(
    actor: Authorized<ManageNotificationSettings>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<MarkNotificationRead>>,
) -> Result<web::Json<NotificationResponse>, ApiError> {
    let id = NotificationId::from_uuid(path.into_inner());
    let notification = uc.execute(actor.user_id(), id).await?;
    Ok(web::Json(notification.into()))
}

//! DTOs for the notification endpoints (`/v1/notifications/*`).

use kudicall_app::notification::register_device_token::RegisterDeviceTokenCommand;
use kudicall_app::notification::update_notification_preferences::UpdateNotificationPreferencesCommand;
use kudicall_common::UserId;
use kudicall_domain::notification::{DeviceToken, NotificationPreferences, Platform, TokenKind};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

/// Register (or update) a device's push token.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RegisterDeviceTokenRequest {
    /// One of `ios`, `android`, `web`.
    #[schema(example = "android")]
    pub platform: String,
    /// The provider (FCM/APNs) registration token.
    #[validate(length(min = 1, max = 4096))]
    #[schema(example = "fA1b2C3d4E5...")]
    pub token: String,
    /// Client-generated identifier for this physical device — re-registering
    /// the same value updates the existing entry rather than duplicating it.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "iphone-15-pro-abc123")]
    pub device_identifier: String,
    /// `regular` (the default) for an FCM, APNs or web-push token, or `voip`
    /// for an iOS PushKit token. A device can hold one of each under the same
    /// `device_identifier`; registering one never replaces the other. `voip`
    /// is only valid with `platform: "ios"`.
    #[schema(example = "regular")]
    pub kind: Option<String>,
}

/// A registered device token. The raw push token is never echoed back.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceTokenResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "android")]
    pub platform: String,
    /// `regular` or `voip`.
    #[schema(example = "regular")]
    pub kind: String,
    #[schema(example = "iphone-15-pro-abc123")]
    pub device_identifier: String,
}

impl From<DeviceToken> for DeviceTokenResponse {
    fn from(t: DeviceToken) -> Self {
        Self {
            id: t.id.to_string(),
            platform: t.platform.as_str().to_string(),
            kind: t.kind.as_str().to_string(),
            device_identifier: t.device_identifier.as_str().to_string(),
        }
    }
}

/// The caller's registered device tokens.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListDeviceTokensResponse {
    pub devices: Vec<DeviceTokenResponse>,
}

/// Which of a device's tokens to remove, addressed by the client's own device
/// identifier instead of the server-side token id.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UnregisterDeviceQuery {
    /// The `device_identifier` the token was registered under.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "iphone-15-pro-abc123")]
    pub device_identifier: String,
    /// Remove only this kind (`regular` or `voip`). Omit to remove every token
    /// registered for the device.
    #[schema(example = "voip")]
    pub kind: Option<String>,
}

/// Acknowledges a device token was unregistered.
#[derive(Debug, Serialize, ToSchema)]
pub struct UnregisterDeviceTokenResponse {
    pub unregistered: bool,
}

/// The caller's notification preferences.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationPreferencesResponse {
    pub order_status_updates: bool,
    pub promotional_offers: bool,
    pub product_alerts: bool,
    pub post_activities: bool,
    pub chat_messages: bool,
    pub wallet_transactions: bool,
}

impl From<NotificationPreferences> for NotificationPreferencesResponse {
    fn from(p: NotificationPreferences) -> Self {
        Self {
            order_status_updates: p.order_status_updates,
            promotional_offers: p.promotional_offers,
            product_alerts: p.product_alerts,
            post_activities: p.post_activities,
            chat_messages: p.chat_messages,
            wallet_transactions: p.wallet_transactions,
        }
    }
}

/// A partial update to the caller's notification preferences. Omitted
/// fields are left unchanged.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateNotificationPreferencesRequest {
    pub order_status_updates: Option<bool>,
    pub promotional_offers: Option<bool>,
    pub product_alerts: Option<bool>,
    pub post_activities: Option<bool>,
    pub chat_messages: Option<bool>,
    pub wallet_transactions: Option<bool>,
}

const fn default_feed_page() -> u32 {
    1
}

const fn default_feed_per_page() -> u32 {
    50
}

/// Query parameters for `GET /v1/notifications`.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ListNotificationsQuery {
    /// One-based page number. Defaults to 1.
    #[serde(default = "default_feed_page")]
    #[schema(example = 1)]
    pub page: u32,
    /// Maximum rows returned, from 1 through 100. Defaults to 50.
    #[serde(default = "default_feed_per_page")]
    #[schema(example = 50)]
    pub per_page: u32,
    /// Restrict to read (`true`) or unread (`false`) notifications. Omit for
    /// both.
    pub is_read: Option<bool>,
}

/// One in-app notification.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "CHAT_MESSAGE")]
    pub category: String,
    #[schema(example = "New message")]
    pub title: String,
    #[schema(example = "You have a new message from Ada.")]
    pub message: String,
    pub metadata: std::collections::BTreeMap<String, String>,
    pub is_read: bool,
    /// RFC 3339, present only if read.
    #[schema(example = "2026-09-04T10:15:00Z")]
    pub read_at: Option<String>,
    /// RFC 3339.
    #[schema(example = "2026-09-04T09:00:00Z")]
    pub created_at: String,
}

impl From<kudicall_domain::notification::Notification> for NotificationResponse {
    fn from(n: kudicall_domain::notification::Notification) -> Self {
        let is_read = n.is_read();
        Self {
            id: n.id.to_string(),
            category: n.category.as_str().to_string(),
            title: n.title,
            message: n.message,
            is_read,
            read_at: n.read_at.map(|t| t.to_rfc3339()),
            created_at: n.created_at.to_rfc3339(),
            metadata: n.metadata,
        }
    }
}

/// One page of the caller's notification feed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListNotificationsResponse {
    pub items: Vec<NotificationResponse>,
    pub page: u32,
    pub per_page: u32,
    pub total: u64,
    pub unread_total: u64,
}

impl From<kudicall_domain::notification::FeedPage<kudicall_domain::notification::Notification>>
    for ListNotificationsResponse
{
    fn from(
        page: kudicall_domain::notification::FeedPage<kudicall_domain::notification::Notification>,
    ) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            per_page: page.per_page,
            total: page.total,
            unread_total: page.unread_total,
        }
    }
}

/// Converts the list-notifications query DTO into domain filter/page types.
pub fn to_feed_query(
    query: ListNotificationsQuery,
) -> Result<
    (
        kudicall_domain::notification::FeedFilter,
        kudicall_domain::notification::FeedPageRequest,
    ),
    ApiError,
> {
    let page: kudicall_domain::notification::FeedPageRequest =
        kudicall_domain::notification::FeedPageRequest::new(query.page, query.per_page).map_err(
            |error| -> ApiError { kudicall_app::error::UseCaseError::Domain(error).into() },
        )?;
    Ok((
        kudicall_domain::notification::FeedFilter {
            is_read: query.is_read,
        },
        page,
    ))
}

/// Parses an optional client-supplied token kind, turning unknown text into a
/// field-level 422 on `kind`.
pub fn parse_token_kind(raw: Option<&str>) -> Result<Option<TokenKind>, ApiError> {
    raw.map(|value| {
        TokenKind::parse(value).ok_or_else(|| {
            ApiError::validation(vec![FieldError {
                field: "kind".to_string(),
                message: "must be one of regular, voip".to_string(),
            }])
        })
    })
    .transpose()
}

/// Converts the register-device DTO into the use-case command, given the
/// caller's own id.
pub fn to_register_device_token_command(
    req: RegisterDeviceTokenRequest,
    user_id: UserId,
) -> Result<RegisterDeviceTokenCommand, ApiError> {
    let platform = Platform::parse(&req.platform).ok_or_else(|| {
        ApiError::validation(vec![FieldError {
            field: "platform".to_string(),
            message: "must be one of ios, android, web".to_string(),
        }])
    })?;
    let kind = parse_token_kind(req.kind.as_deref())?.unwrap_or(TokenKind::Regular);
    if kind == TokenKind::Voip && platform != Platform::Ios {
        return Err(ApiError::validation(vec![FieldError {
            field: "kind".to_string(),
            message: "voip tokens are only valid for the ios platform".to_string(),
        }]));
    }
    Ok(RegisterDeviceTokenCommand {
        user_id,
        platform,
        kind,
        token: req.token,
        device_identifier: req.device_identifier,
    })
}

/// Converts the preferences-update DTO into the use-case command, given the
/// caller's own id.
pub fn to_update_preferences_command(
    req: UpdateNotificationPreferencesRequest,
    user_id: UserId,
) -> UpdateNotificationPreferencesCommand {
    UpdateNotificationPreferencesCommand {
        user_id,
        order_status_updates: req.order_status_updates,
        promotional_offers: req.promotional_offers,
        product_alerts: req.product_alerts,
        post_activities: req.post_activities,
        chat_messages: req.chat_messages,
        wallet_transactions: req.wallet_transactions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    #[test]
    fn to_register_device_token_command_rejects_an_unknown_platform() {
        let req = RegisterDeviceTokenRequest {
            platform: "blackberry".to_string(),
            token: "a-token".to_string(),
            device_identifier: "device-a".to_string(),
            kind: None,
        };
        let err = to_register_device_token_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_register_device_token_command_succeeds_with_a_known_platform() {
        let req = RegisterDeviceTokenRequest {
            platform: "ios".to_string(),
            token: "a-token".to_string(),
            device_identifier: "device-a".to_string(),
            kind: None,
        };
        let user_id = UserId::generate();
        let cmd = to_register_device_token_command(req, user_id).unwrap();
        assert_eq!(cmd.user_id, user_id);
        assert_eq!(cmd.platform, Platform::Ios);
        assert_eq!(cmd.kind, TokenKind::Regular, "kind defaults to regular");
    }

    fn register_request(platform: &str, kind: Option<&str>) -> RegisterDeviceTokenRequest {
        RegisterDeviceTokenRequest {
            platform: platform.to_string(),
            token: "a-token".to_string(),
            device_identifier: "device-a".to_string(),
            kind: kind.map(str::to_string),
        }
    }

    #[test]
    fn a_voip_kind_is_accepted_on_ios() {
        let cmd = to_register_device_token_command(
            register_request("ios", Some("voip")),
            UserId::generate(),
        )
        .unwrap();
        assert_eq!(cmd.kind, TokenKind::Voip);
    }

    #[test]
    fn a_voip_kind_is_rejected_on_every_other_platform() {
        for platform in ["android", "web"] {
            let err = to_register_device_token_command(
                register_request(platform, Some("voip")),
                UserId::generate(),
            )
            .unwrap_err();
            assert_eq!(
                err.status_code(),
                actix_web::http::StatusCode::UNPROCESSABLE_ENTITY,
                "voip on {platform}"
            );
        }
    }

    #[test]
    fn an_unknown_kind_is_a_422() {
        let err = to_register_device_token_command(
            register_request("ios", Some("pushkit")),
            UserId::generate(),
        )
        .unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
        assert!(parse_token_kind(Some("pushkit")).is_err());
        assert_eq!(parse_token_kind(None).unwrap(), None);
        assert_eq!(
            parse_token_kind(Some("regular")).unwrap(),
            Some(TokenKind::Regular)
        );
    }

    #[test]
    fn to_update_preferences_command_carries_the_partial_fields() {
        let req = UpdateNotificationPreferencesRequest {
            order_status_updates: None,
            promotional_offers: None,
            product_alerts: None,
            post_activities: None,
            chat_messages: None,
            wallet_transactions: Some(false),
        };
        let user_id = UserId::generate();
        let cmd = to_update_preferences_command(req, user_id);
        assert_eq!(cmd.user_id, user_id);
        assert_eq!(cmd.wallet_transactions, Some(false));
        assert_eq!(cmd.chat_messages, None);
    }
}

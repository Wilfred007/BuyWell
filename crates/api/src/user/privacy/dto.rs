//! Request and response bodies for the privacy endpoints.

use kudicall_common::UserId;
use kudicall_domain::privacy::{PresenceSettings, UserBlock};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// The result of blocking or unblocking a user.
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockResponse {
    /// The user the request was about.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    /// `true` after a block, `false` after an unblock.
    #[schema(example = true)]
    pub blocked: bool,
    /// When the block was first created, or null after an unblock. A repeated
    /// block keeps the original time.
    #[schema(example = "2026-10-02T09:00:00+00:00")]
    pub blocked_at: Option<String>,
}

impl BlockResponse {
    /// The response for a block that now exists.
    pub fn blocked(block: UserBlock) -> Self {
        Self {
            user_id: block.blocked_id.to_string(),
            blocked: true,
            blocked_at: Some(block.created_at.to_rfc3339()),
        }
    }

    /// The response for a block that no longer exists.
    pub fn unblocked(user_id: UserId) -> Self {
        Self {
            user_id: user_id.to_string(),
            blocked: false,
            blocked_at: None,
        }
    }
}

/// One user the caller has blocked.
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockEntry {
    /// The blocked user.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    /// When the caller blocked them.
    #[schema(example = "2026-10-02T09:00:00+00:00")]
    pub blocked_at: String,
}

impl From<UserBlock> for BlockEntry {
    fn from(block: UserBlock) -> Self {
        Self {
            user_id: block.blocked_id.to_string(),
            blocked_at: block.created_at.to_rfc3339(),
        }
    }
}

/// The users the caller has blocked, newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct BlockListResponse {
    /// Only blocks the caller created. Blocks other users hold against the
    /// caller are never shown.
    pub blocks: Vec<BlockEntry>,
}

/// The caller's presence-sharing setting.
#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacySettingsResponse {
    /// `true` when the caller shares their last seen and online status and may
    /// see other people's. Turning it off hides the caller's activity from
    /// everyone and stops them seeing anyone else's.
    #[schema(example = true)]
    pub show_last_seen_and_online: bool,
}

impl From<PresenceSettings> for PrivacySettingsResponse {
    fn from(settings: PresenceSettings) -> Self {
        Self {
            show_last_seen_and_online: settings.share_presence,
        }
    }
}

/// Replaces the caller's presence-sharing setting.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdatePrivacySettingsRequest {
    /// The new value. Required: this is a full replace, not a partial update.
    #[schema(example = false)]
    pub show_last_seen_and_online: bool,
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::*;

    fn block() -> UserBlock {
        UserBlock::new(
            UserId::generate(),
            UserId::generate(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_block_response_names_the_blocked_user_and_the_time() {
        let b = block();
        let json = serde_json::to_value(BlockResponse::blocked(b)).unwrap();
        assert_eq!(json["user_id"], b.blocked_id.to_string());
        assert_eq!(json["blocked"], true);
        assert_eq!(json["blocked_at"], b.created_at.to_rfc3339());
    }

    #[test]
    fn an_unblock_response_has_a_null_time() {
        let user = UserId::generate();
        let json = serde_json::to_value(BlockResponse::unblocked(user)).unwrap();
        assert_eq!(json["user_id"], user.to_string());
        assert_eq!(json["blocked"], false);
        assert!(json["blocked_at"].is_null());
    }

    #[test]
    fn the_settings_response_uses_the_client_facing_field_name() {
        let json = serde_json::to_value(PrivacySettingsResponse::from(
            PresenceSettings::default_for(UserId::generate()),
        ))
        .unwrap();
        assert_eq!(json["show_last_seen_and_online"], true);
        assert!(json.get("share_presence").is_none());
    }

    #[test]
    fn the_update_request_requires_its_field() {
        assert!(serde_json::from_str::<UpdatePrivacySettingsRequest>("{}").is_err());
        let ok: UpdatePrivacySettingsRequest =
            serde_json::from_str(r#"{"show_last_seen_and_online": false}"#).unwrap();
        assert!(!ok.show_last_seen_and_online);
    }
}

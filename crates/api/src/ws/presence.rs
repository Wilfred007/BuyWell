//! The `check_online_status` WebSocket command: a viewer asks whether another
//! user is online and when they were last seen. The viewer is always the
//! socket's verified user, never anything in the frame.
//!
//! Two shapes are accepted: the bare form the mobile client already sends,
//! `{"check_online_status": {"user_id": "…"}}`, and the same command as a
//! `custom` frame with `event_type: "check_online_status"`.

use std::sync::Arc;

use kudicall_app::error::UseCaseError;
use kudicall_app::presence::check_online_status::CheckOnlineStatus;
use kudicall_common::UserId;
use kudicall_domain::DomainError;
use serde::Deserialize;

use crate::ws::message::{UserOnlineStatusData, WsOutgoingMessage};

/// Longest accepted `client_message_id`. It is echoed back, so it is bounded.
const MAX_CLIENT_MESSAGE_ID_LEN: usize = 128;

/// The command name in a `custom` frame.
pub(crate) const CHECK_ONLINE_STATUS: &str = "check_online_status";

#[derive(Debug, Deserialize)]
struct LookupBody {
    user_id: UserId,
}

/// A parsed lookup request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// A well-formed lookup of this user.
    Target(UserId),
    /// The command was recognised but its body is not usable.
    Invalid,
}

/// Recognise the bare `{"check_online_status": {...}}` frame. `None` means the
/// frame is not this command at all, so the caller parses it as a normal
/// message.
pub(crate) fn parse_bare(text: &[u8]) -> Option<Lookup> {
    // Cheap pre-check so ordinary frames are not parsed twice.
    if !text
        .windows(CHECK_ONLINE_STATUS.len())
        .any(|w| w == CHECK_ONLINE_STATUS.as_bytes())
    {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(text).ok()?;
    let body = value.as_object()?.get(CHECK_ONLINE_STATUS)?;
    Some(parse_body(body.clone()))
}

/// Parse the body of a lookup, from either shape.
pub(crate) fn parse_body(body: serde_json::Value) -> Lookup {
    match serde_json::from_value::<LookupBody>(body) {
        Ok(parsed) => Lookup::Target(parsed.user_id),
        Err(_) => Lookup::Invalid,
    }
}

/// Answer one lookup with the single frame to send back.
///
/// `event_type` and `client_message_id` are the correlation fields of a
/// `custom` frame; the bare shape has neither.
pub(crate) async fn handle_lookup(
    viewer: UserId,
    lookup: Lookup,
    event_type: Option<&str>,
    client_message_id: Option<String>,
    check: Option<&Arc<CheckOnlineStatus>>,
) -> WsOutgoingMessage {
    let refuse = |code: &str, message: &str| WsOutgoingMessage::CommandError {
        code: code.to_string(),
        message: message.to_string(),
        client_message_id: client_message_id
            .clone()
            .filter(|id| id.len() <= MAX_CLIENT_MESSAGE_ID_LEN),
        event_type: event_type.map(str::to_string),
    };
    let Lookup::Target(target) = lookup else {
        return refuse("request.validation", "user_id must be a valid user id.");
    };
    let Some(check) = check else {
        return refuse("internal_error", "Presence is unavailable on this server.");
    };
    match check.execute(viewer, target).await {
        Ok(snapshot) => WsOutgoingMessage::UserOnlineStatus {
            data: UserOnlineStatusData::from(&snapshot),
        },
        // One answer for "no conversation", with no hint whether the target exists.
        Err(UseCaseError::Domain(DomainError::PresenceNotPermitted)) => refuse(
            "presence.not_permitted",
            "You cannot see this user's status.",
        ),
        Err(error) => {
            tracing::warn!(%viewer, %error, "presence lookup failed");
            refuse("internal_error", "The status could not be looked up.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bare_frame_the_client_sends_is_recognised() {
        let id = UserId::generate();
        let frame = format!(r#"{{"check_online_status":{{"user_id":"{id}"}}}}"#);
        assert_eq!(parse_bare(frame.as_bytes()), Some(Lookup::Target(id)));
    }

    #[test]
    fn a_bare_frame_with_a_bad_body_is_invalid_not_ignored() {
        for frame in [
            r#"{"check_online_status":{"user_id":"nope"}}"#,
            r#"{"check_online_status":{}}"#,
            r#"{"check_online_status":null}"#,
            r#"{"check_online_status":"x"}"#,
        ] {
            assert_eq!(
                parse_bare(frame.as_bytes()),
                Some(Lookup::Invalid),
                "{frame}"
            );
        }
    }

    #[test]
    fn other_frames_are_left_for_the_normal_parser() {
        for frame in [
            r#"{"type":"heartbeat"}"#,
            r#"{"type":"custom","event_type":"message_delivered","payload":{}}"#,
            "not json",
            // mentions the name but is not the command
            r#"{"type":"custom","event_type":"x","payload":{"check_online_status":1}}"#,
            r#"["check_online_status"]"#,
        ] {
            assert_eq!(parse_bare(frame.as_bytes()), None, "{frame}");
        }
    }

    #[test]
    fn a_custom_body_parses_the_same_way() {
        let id = UserId::generate();
        assert_eq!(
            parse_body(serde_json::json!({ "user_id": id })),
            Lookup::Target(id)
        );
        assert_eq!(
            parse_body(serde_json::json!({ "user_id": 5 })),
            Lookup::Invalid
        );
    }
}

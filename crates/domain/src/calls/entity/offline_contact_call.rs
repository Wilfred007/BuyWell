//! The [`OfflineContactCall`] lifecycle tracked for PSTN calls to non-users.

use crate::identity::PhoneNumber;
use chrono::{DateTime, Utc};
use kudicall_common::{CallId, UserId};

/// Persisted lifecycle of an outbound call to an offline contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineContactCallStatus {
    /// PSTN dial-out started but the contact has not answered.
    Ringing,
    /// LiveKit reported that the SIP leg joined.
    Accepted,
    /// The attempt reached its single terminal outcome.
    Ended,
}

impl OfflineContactCallStatus {
    /// Stable persisted value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ringing => "ringing",
            Self::Accepted => "accepted",
            Self::Ended => "ended",
        }
    }
    /// Parse a stable persisted value.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ringing" => Some(Self::Ringing),
            "accepted" => Some(Self::Accepted),
            "ended" => Some(Self::Ended),
            _ => None,
        }
    }
}

/// One outbound PSTN attempt to a phone number not registered on KudiCall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineContactCall {
    /// Attempt identifier.
    pub id: CallId,
    /// Authenticated app user placing the call.
    pub caller_id: UserId,
    /// Validated E.164 target number.
    pub target_phone: PhoneNumber,
    /// LiveKit room and client-facing channel identifier.
    pub room_name: String,
    /// Current lifecycle state.
    pub status: OfflineContactCallStatus,
    /// When the SIP leg answered.
    pub accepted_at: Option<DateTime<Utc>>,
    /// When the attempt reached its terminal outcome.
    pub ended_at: Option<DateTime<Utc>>,
    /// Stable terminal reason.
    pub end_reason: Option<String>,
    /// Creation time.
    pub created_at: DateTime<Utc>,
}

impl OfflineContactCall {
    /// Build a newly-ringing outbound attempt.
    pub fn new(
        id: CallId,
        caller_id: UserId,
        target_phone: PhoneNumber,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            caller_id,
            target_phone,
            room_name: id.to_string(),
            status: OfflineContactCallStatus::Ringing,
            accepted_at: None,
            ended_at: None,
            end_reason: None,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_attempt_is_ringing_and_uses_its_id_as_the_room() {
        let id = CallId::generate();
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let call = OfflineContactCall::new(
            id,
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            now,
        );
        assert_eq!(call.room_name, id.to_string());
        assert_eq!(call.status, OfflineContactCallStatus::Ringing);
        assert_eq!(call.created_at, now);
        assert!(call.accepted_at.is_none());
        assert!(call.ended_at.is_none());
    }

    #[test]
    fn persisted_status_parser_rejects_unknown_values() {
        assert_eq!(
            OfflineContactCallStatus::parse("accepted"),
            Some(OfflineContactCallStatus::Accepted)
        );
        assert_eq!(OfflineContactCallStatus::parse("connected"), None);
    }
}

//! [`PresenceSnapshot`]: what one viewer is allowed to know about one user's
//! activity.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

/// Whether a viewer may see the real activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceVisibility {
    /// The viewer may see the real online state and last seen.
    Visible,
    /// The viewer is in a valid relationship with the user but may not see
    /// their activity (sharing is off, or a block). Deliberately distinct from
    /// offline, so the client does not show a hidden user as offline.
    Hidden,
}

impl PresenceVisibility {
    /// The wire form: `visible` or `hidden`.
    pub fn as_str(self) -> &'static str {
        match self {
            PresenceVisibility::Visible => "visible",
            PresenceVisibility::Hidden => "hidden",
        }
    }
}

/// One user's presence as seen by one viewer.
///
/// Built only through [`visible`](Self::visible) and [`hidden`](Self::hidden),
/// so a hidden snapshot can never carry the real online state or a last-seen
/// time. That invariant is what stops a privacy setting leaking through a
/// careless field copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceSnapshot {
    user_id: UserId,
    visibility: PresenceVisibility,
    is_online: Option<bool>,
    last_seen_at: Option<DateTime<Utc>>,
}

impl PresenceSnapshot {
    /// A snapshot the viewer may see in full. `last_seen_at` is `None` when the
    /// user has no recorded activity.
    pub fn visible(user_id: UserId, is_online: bool, last_seen_at: Option<DateTime<Utc>>) -> Self {
        Self {
            user_id,
            visibility: PresenceVisibility::Visible,
            is_online: Some(is_online),
            last_seen_at,
        }
    }

    /// A snapshot for a viewer who may not see the user's activity: no online
    /// state and no last seen.
    pub fn hidden(user_id: UserId) -> Self {
        Self {
            user_id,
            visibility: PresenceVisibility::Hidden,
            is_online: None,
            last_seen_at: None,
        }
    }

    /// The user the snapshot is about.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// Whether the viewer may see the real activity.
    pub fn visibility(&self) -> PresenceVisibility {
        self.visibility
    }

    /// `Some` only when visible.
    pub fn is_online(&self) -> Option<bool> {
        self.is_online
    }

    /// `Some` only when visible and the user has a recorded activity.
    pub fn last_seen_at(&self) -> Option<DateTime<Utc>> {
        self.last_seen_at
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn a_hidden_snapshot_carries_no_activity() {
        let s = PresenceSnapshot::hidden(UserId::generate());
        assert_eq!(s.visibility(), PresenceVisibility::Hidden);
        assert_eq!(s.is_online(), None);
        assert_eq!(s.last_seen_at(), None);
    }

    #[test]
    fn a_visible_snapshot_keeps_the_online_state_and_last_seen() {
        let at = Utc.timestamp_opt(1_800_000_000, 0).unwrap();
        let online = PresenceSnapshot::visible(UserId::generate(), true, Some(at));
        assert_eq!(online.is_online(), Some(true));
        assert_eq!(online.last_seen_at(), Some(at));
        let never = PresenceSnapshot::visible(UserId::generate(), false, None);
        assert_eq!(never.is_online(), Some(false));
        assert_eq!(never.last_seen_at(), None);
    }

    #[test]
    fn visibility_has_a_stable_wire_form() {
        assert_eq!(PresenceVisibility::Visible.as_str(), "visible");
        assert_eq!(PresenceVisibility::Hidden.as_str(), "hidden");
    }
}

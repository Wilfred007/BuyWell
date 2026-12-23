//! The [`PresenceSettings`] entity: whether a user shares their last seen and
//! online status.

use kudicall_common::UserId;

/// A user's presence-sharing choice. The setting is mutual: turning it off
/// hides the user's own activity from everyone and also stops them from
/// seeing anyone else's. Every user has one, defaulting to sharing; no row
/// need exist until they change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceSettings {
    /// The user the setting belongs to.
    pub user_id: UserId,
    /// `true` when the user shares and may see last seen and online status.
    pub share_presence: bool,
}

impl PresenceSettings {
    /// The setting a user has before they ever change it: sharing is on.
    pub fn default_for(user_id: UserId) -> Self {
        Self {
            user_id,
            share_presence: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_who_never_chose_shares_presence() {
        let user = UserId::generate();
        let settings = PresenceSettings::default_for(user);
        assert_eq!(settings.user_id, user);
        assert!(settings.share_presence);
    }
}

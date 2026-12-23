//! The [`ContactDiscoveryProfile`] entity: one row per user, controlling
//! phone-based contact discovery.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use crate::contacts::value_object::PhoneHash;

/// A user's contact-discovery state: their phone hash (for others' contact
/// syncs to match against), whether they're discoverable, and sync
/// bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactDiscoveryProfile {
    /// The user this profile belongs to.
    pub user_id: UserId,
    /// SHA-256 hash of the user's verified phone number.
    pub phone_hash: PhoneHash,
    /// Whether other users' contact syncs may match this user. Defaults to
    /// `true` — opt-out, matching legacy's default.
    pub discoverable_by_phone: bool,
    /// Whether this user has ever run a contact sync themselves.
    pub contact_sync_enabled: bool,
    /// When this user last ran a contact sync, if ever.
    pub last_synced_at: Option<DateTime<Utc>>,
}

impl ContactDiscoveryProfile {
    /// A freshly registered profile: discoverable by default, sync not yet
    /// enabled, never synced. Built by [`PhoneHashRegistrar`](
    /// crate::contacts::PhoneHashRegistrar) when a phone first verifies.
    pub fn new(user_id: UserId, phone_hash: PhoneHash) -> Self {
        Self {
            user_id,
            phone_hash,
            discoverable_by_phone: true,
            contact_sync_enabled: false,
            last_synced_at: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_profile_is_discoverable_and_unsynced() {
        let phone = crate::identity::PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let p = ContactDiscoveryProfile::new(UserId::generate(), hash);
        assert!(p.discoverable_by_phone);
        assert!(!p.contact_sync_enabled);
        assert_eq!(p.last_synced_at, None);
    }
}

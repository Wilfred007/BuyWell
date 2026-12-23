//! The [`ContactDiscoveryRepository`] port: phone-hash matching and settings.

use kudicall_common::UserId;

use crate::contacts::entity::ContactDiscoveryProfile;
use crate::contacts::value_object::PhoneHash;
use crate::error::DomainError;

/// A user matched by a contact-discovery lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedUser {
    /// The matched user's id.
    pub user_id: UserId,
    /// Their profile first name, if set.
    pub first_name: Option<String>,
    /// Their profile last name, if set.
    pub last_name: Option<String>,
    /// Their profile image id, if set. An id, not a URL, like the profile
    /// endpoint: the domain has no image-delivery base to build one from.
    pub profile_image_id: Option<String>,
    /// Which uploaded hash this row matched — lets the caller map back to
    /// the original uploaded contact.
    pub matched_hash: PhoneHash,
}

/// Reads and writes contact-discovery profiles, and performs the matching
/// lookup. Non-transactional — mirrors `UserRepository`'s split from
/// `IdentityUnitOfWork` (a profile read/write and a batch match need no
/// explicit multi-statement transaction control).
#[async_trait::async_trait]
pub trait ContactDiscoveryRepository: Send + Sync {
    /// Find a user's own discovery profile, or `None` if it doesn't exist
    /// yet (should be rare — see `PhoneHashRegistrar`).
    async fn find_by_user(
        &self,
        user_id: UserId,
    ) -> Result<Option<ContactDiscoveryProfile>, DomainError>;

    /// Persist a profile's mutable settings (`discoverable_by_phone`,
    /// `contact_sync_enabled`). The `phone_hash` itself is never rewritten
    /// through this method — only `PhoneHashRegistrar::register` sets it.
    async fn upsert_settings(&self, profile: &ContactDiscoveryProfile) -> Result<(), DomainError>;

    /// Given a batch of hashes, return the **discoverable** registered users
    /// among them (implementations must filter on `discoverable_by_phone =
    /// true` themselves — this is the one place that guarantees both
    /// `SyncContacts` and `CheckContact` honour it identically). Empty input
    /// returns an empty result without a query.
    async fn find_discoverable_by_hashes(
        &self,
        hashes: &[PhoneHash],
    ) -> Result<Vec<MatchedUser>, DomainError>;
}

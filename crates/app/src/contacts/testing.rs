//! In-memory fakes implementing the contacts ports, for use-case unit tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{CircleId, UserId};
use kudicall_domain::contacts::{
    CircleMembership, ContactCircle, ContactCircleRepository, ContactDiscoveryProfile,
    ContactDiscoveryRepository, MatchedUser, PhoneHash,
};
use kudicall_domain::error::DomainError;

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored discovery profiles.
    pub discovery_profiles: Vec<ContactDiscoveryProfile>,
    /// Stored circles.
    pub circles: Vec<ContactCircle>,
    /// Stored circle memberships.
    pub memberships: Vec<CircleMembership>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`ContactDiscoveryRepository`].
pub struct FakeContactDiscoveryRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl ContactDiscoveryRepository for FakeContactDiscoveryRepository {
    async fn find_by_user(
        &self,
        user_id: UserId,
    ) -> Result<Option<ContactDiscoveryProfile>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .discovery_profiles
            .iter()
            .find(|p| p.user_id == user_id)
            .cloned())
    }

    async fn upsert_settings(&self, profile: &ContactDiscoveryProfile) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(slot) = store
            .discovery_profiles
            .iter_mut()
            .find(|p| p.user_id == profile.user_id)
        {
            slot.discoverable_by_phone = profile.discoverable_by_phone;
            slot.contact_sync_enabled = profile.contact_sync_enabled;
        } else {
            store.discovery_profiles.push(profile.clone());
        }
        Ok(())
    }

    async fn find_discoverable_by_hashes(
        &self,
        hashes: &[PhoneHash],
    ) -> Result<Vec<MatchedUser>, DomainError> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .discovery_profiles
            .iter()
            .filter(|p| p.discoverable_by_phone && hashes.contains(&p.phone_hash))
            .map(|p| MatchedUser {
                user_id: p.user_id,
                first_name: None,
                last_name: None,
                profile_image_id: None,
                matched_hash: p.phone_hash.clone(),
            })
            .collect())
    }
}

/// In-memory [`ContactCircleRepository`].
pub struct FakeContactCircleRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl ContactCircleRepository for FakeContactCircleRepository {
    async fn create(
        &self,
        circle: &ContactCircle,
        creator_membership: &CircleMembership,
    ) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.circles.push(circle.clone());
        store.memberships.push(creator_membership.clone());
        Ok(())
    }

    async fn find_by_id(&self, id: CircleId) -> Result<Option<ContactCircle>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.circles.iter().find(|c| c.id == id).cloned())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<ContactCircle>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let circle_ids: Vec<CircleId> = store
            .memberships
            .iter()
            .filter(|m| m.member_id == user_id)
            .map(|m| m.circle_id)
            .collect();
        Ok(store
            .circles
            .iter()
            .filter(|c| circle_ids.contains(&c.id))
            .cloned()
            .collect())
    }

    async fn find_membership(
        &self,
        circle_id: CircleId,
        user_id: UserId,
    ) -> Result<Option<CircleMembership>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .memberships
            .iter()
            .find(|m| m.circle_id == circle_id && m.member_id == user_id)
            .cloned())
    }

    async fn list_members(
        &self,
        circle_id: CircleId,
    ) -> Result<Vec<CircleMembership>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .memberships
            .iter()
            .filter(|m| m.circle_id == circle_id)
            .cloned()
            .collect())
    }

    async fn member_count(&self, circle_id: CircleId) -> Result<i64, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .memberships
            .iter()
            .filter(|m| m.circle_id == circle_id)
            .count() as i64)
    }

    async fn add_member(&self, membership: &CircleMembership) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .memberships
            .push(membership.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn ContactDiscoveryRepository = &FakeContactDiscoveryRepository { store };
    }

    #[test]
    fn circle_fake_is_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _repo: &dyn ContactCircleRepository = &FakeContactCircleRepository { store };
    }
}

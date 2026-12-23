//! The [`Store`] entity: a seller's storefront.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId};

use crate::commerce::value_object::{StoreHours, StoreStatus, StoreType};

/// A seller's storefront. A single user may own more than one store (legacy
/// places no `UNIQUE(owner_id)` constraint on this, and this slice does not
/// add one either — see spec §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    /// This store's identifier.
    pub id: StoreId,
    /// The user who created this store. Not the sole access-control source
    /// of truth — [`crate::commerce::entity::StoreTeamMember`] is — but the
    /// creator always receives the store's first `Owner` membership.
    pub owner_user_id: UserId,
    /// The root store this store was cloned from. `None` identifies a master
    /// store; clones always point directly to a master, never another clone.
    pub master_store_id: Option<StoreId>,
    /// The store's display name.
    pub name: String,
    /// An optional longer description.
    pub description: Option<String>,
    /// Whether this store sells goods or services.
    pub store_type: StoreType,
    /// The store's weekly open/close schedule.
    pub hours: StoreHours,
    /// Whether the store may currently sell.
    pub status: StoreStatus,
    /// When the store was created.
    pub created_at: DateTime<Utc>,
    /// When the store was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Store {
    /// Build a new store. `now` comes from the caller's injected `Clock`
    /// (never `Utc::now()` directly in `domain`/`app`).
    pub fn new(
        id: StoreId,
        owner_user_id: UserId,
        name: String,
        description: Option<String>,
        store_type: StoreType,
        hours: StoreHours,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            owner_user_id,
            master_store_id: None,
            name,
            description,
            store_type,
            hours,
            status: StoreStatus::Active,
            created_at: now,
            updated_at: now,
        }
    }

    /// Build a clone with a fresh store identity and profile inherited from
    /// `master`. Financial and catalog relationships are deliberately absent
    /// from `Store`, so this operation cannot copy orders, escrow, accounts,
    /// products, or services.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::DomainError::StoreIsNotMaster`] when `master`
    /// is itself a clone. Store hierarchies are exactly one level deep.
    pub fn clone_from(
        master: &Self,
        id: StoreId,
        owner_user_id: UserId,
        name: Option<String>,
        description: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<Self, crate::error::DomainError> {
        if !master.is_master() {
            return Err(crate::error::DomainError::StoreIsNotMaster);
        }

        Ok(Self {
            id,
            owner_user_id,
            master_store_id: Some(master.id),
            name: name.unwrap_or_else(|| format!("{} - Branch", master.name)),
            description: description.or_else(|| master.description.clone()),
            store_type: master.store_type,
            hours: master.hours.clone(),
            status: StoreStatus::Active,
            created_at: now,
            updated_at: now,
        })
    }

    /// Whether this store is a hierarchy root that may be cloned.
    pub fn is_master(&self) -> bool {
        self.master_store_id.is_none()
    }

    /// Whether this store is a clone with its own independent identity.
    pub fn is_clone(&self) -> bool {
        self.master_store_id.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::value_object::DayHours;
    use chrono::{TimeZone, Weekday};

    fn closed_week() -> StoreHours {
        StoreHours::new(
            [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    #[test]
    fn new_builds_an_active_store() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = StoreId::generate();
        let owner = UserId::generate();
        let store = Store::new(
            id,
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            now,
        );
        assert_eq!(store.id, id);
        assert_eq!(store.owner_user_id, owner);
        assert!(store.is_master());
        assert_eq!(store.name, "Ada's Fabrics");
        assert_eq!(store.store_type, StoreType::Product);
        assert_eq!(store.status, StoreStatus::Active);
        assert_eq!(store.created_at, now);
        assert_eq!(store.updated_at, now);
    }

    #[test]
    fn clone_has_a_fresh_identity_and_inherits_profile() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let master = Store::new(
            StoreId::generate(),
            UserId::generate(),
            "Ada's Fabrics".to_string(),
            Some("Fine textiles".to_string()),
            StoreType::Product,
            closed_week(),
            now,
        );
        let clone_id = StoreId::generate();
        let clone =
            Store::clone_from(&master, clone_id, master.owner_user_id, None, None, now).unwrap();

        assert_eq!(clone.id, clone_id);
        assert_eq!(clone.master_store_id, Some(master.id));
        assert_eq!(clone.name, "Ada's Fabrics - Branch");
        assert_eq!(clone.description, master.description);
        assert_eq!(clone.store_type, master.store_type);
        assert_eq!(clone.hours, master.hours);
        assert!(clone.is_clone());
    }

    #[test]
    fn clone_cannot_be_used_as_a_master() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let master = Store::new(
            StoreId::generate(),
            UserId::generate(),
            "Master".to_string(),
            None,
            StoreType::Service,
            closed_week(),
            now,
        );
        let clone = Store::clone_from(
            &master,
            StoreId::generate(),
            master.owner_user_id,
            None,
            None,
            now,
        )
        .unwrap();

        let error = Store::clone_from(
            &clone,
            StoreId::generate(),
            clone.owner_user_id,
            None,
            None,
            now,
        )
        .unwrap_err();
        assert_eq!(error, crate::error::DomainError::StoreIsNotMaster);
    }
}

//! The [`StoreTeamMember`] entity: one user's membership on one store's team.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId};

use crate::commerce::value_object::TeamRole;

/// One user's role within one store's team. Natural composite key
/// `(store_id, user_id)` — no synthetic id, mirrors `CircleMembership`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreTeamMember {
    /// The store this membership belongs to.
    pub store_id: StoreId,
    /// The member.
    pub user_id: UserId,
    /// Their role in this store's team.
    pub role: TeamRole,
    /// When they joined the team.
    pub created_at: DateTime<Utc>,
}

impl StoreTeamMember {
    /// Build a membership record. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(store_id: StoreId, user_id: UserId, role: TeamRole, now: DateTime<Utc>) -> Self {
        Self {
            store_id,
            user_id,
            role,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let store_id = StoreId::generate();
        let user_id = UserId::generate();
        let member = StoreTeamMember::new(store_id, user_id, TeamRole::Owner, now);
        assert_eq!(member.store_id, store_id);
        assert_eq!(member.user_id, user_id);
        assert_eq!(member.role, TeamRole::Owner);
        assert_eq!(member.created_at, now);
    }
}

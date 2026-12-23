//! The [`CircleMembership`] entity and [`CircleRole`].

use chrono::{DateTime, Utc};
use kudicall_common::{CircleId, UserId};

/// A member's standing within one contact circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CircleRole {
    /// Full control: add members, (later) remove members, rename the circle.
    Admin,
    /// May add members. Cannot do admin-only actions not yet built in this
    /// slice (there are none yet — the distinction exists for the future).
    Moderator,
    /// May not add members.
    #[default]
    Member,
}

impl CircleRole {
    /// The stable text form persisted in the `role` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            CircleRole::Admin => "admin",
            CircleRole::Moderator => "moderator",
            CircleRole::Member => "member",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "admin" => Some(CircleRole::Admin),
            "moderator" => Some(CircleRole::Moderator),
            "member" => Some(CircleRole::Member),
            _ => None,
        }
    }

    /// Whether this role may add new members — `Admin` and `Moderator` only.
    pub fn can_add_members(&self) -> bool {
        matches!(self, CircleRole::Admin | CircleRole::Moderator)
    }
}

/// One user's membership in one contact circle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleMembership {
    /// The circle this membership belongs to.
    pub circle_id: CircleId,
    /// The member.
    pub member_id: UserId,
    /// Their role in this circle.
    pub role: CircleRole,
    /// Who added them (the creator, for the founding membership).
    pub added_by: UserId,
    /// When they joined.
    pub joined_at: DateTime<Utc>,
}

impl CircleMembership {
    /// Build a membership record. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(
        circle_id: CircleId,
        member_id: UserId,
        role: CircleRole,
        added_by: UserId,
        joined_at: DateTime<Utc>,
    ) -> Self {
        Self {
            circle_id,
            member_id,
            role,
            added_by,
            joined_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn role_round_trips_through_text() {
        for r in [CircleRole::Admin, CircleRole::Moderator, CircleRole::Member] {
            assert_eq!(CircleRole::parse(r.as_str()), Some(r));
        }
        assert_eq!(CircleRole::parse("???"), None);
        assert_eq!(CircleRole::default(), CircleRole::Member);
    }

    #[test]
    fn only_admin_and_moderator_can_add_members() {
        assert!(CircleRole::Admin.can_add_members());
        assert!(CircleRole::Moderator.can_add_members());
        assert!(!CircleRole::Member.can_add_members());
    }

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let circle_id = CircleId::generate();
        let member_id = UserId::generate();
        let added_by = UserId::generate();
        let m = CircleMembership::new(circle_id, member_id, CircleRole::Admin, added_by, now);
        assert_eq!(m.circle_id, circle_id);
        assert_eq!(m.member_id, member_id);
        assert_eq!(m.role, CircleRole::Admin);
        assert_eq!(m.added_by, added_by);
        assert_eq!(m.joined_at, now);
    }
}

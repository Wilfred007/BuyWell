//! The [`ContactCircle`] entity and its [`CircleType`]. Product-facing name
//! is "group"; see the module-level note in `crates/domain/src/contacts/
//! mod.rs` for why the domain type is named `Circle`.

use chrono::{DateTime, Utc};
use kudicall_common::{CircleId, UserId};

use crate::contacts::value_object::CircleName;

/// A contact circle's classification. Purely descriptive in this slice — no
/// `Business` circle carries a store link (that's commerce/vendor-domain
/// territory, not built yet; see spec §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CircleType {
    /// A personal/friends circle. The default.
    #[default]
    Personal,
    /// A business-context circle. No `store_id` link in this slice.
    Business,
    /// A community circle.
    Community,
    /// A family circle.
    Family,
}

impl CircleType {
    /// The stable text form persisted in the `circle_type` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            CircleType::Personal => "personal",
            CircleType::Business => "business",
            CircleType::Community => "community",
            CircleType::Family => "family",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "personal" => Some(CircleType::Personal),
            "business" => Some(CircleType::Business),
            "community" => Some(CircleType::Community),
            "family" => Some(CircleType::Family),
            _ => None,
        }
    }
}

/// A named cluster of contacts. Membership and role are modelled by the
/// sibling [`CircleMembership`](super::circle_membership::CircleMembership)
/// entity, not embedded here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactCircle {
    /// Unique identifier.
    pub id: CircleId,
    /// The user who created this circle.
    pub creator_id: UserId,
    /// Display name.
    pub name: CircleName,
    /// Optional free-text description.
    pub description: Option<String>,
    /// Classification.
    pub circle_type: CircleType,
    /// Whether the circle is private (not discoverable/joinable by search).
    pub is_private: bool,
    /// Maximum number of members this circle may hold.
    pub max_members: i32,
    /// When the circle was created.
    pub created_at: DateTime<Utc>,
    /// When the circle was last updated.
    pub updated_at: DateTime<Utc>,
}

impl ContactCircle {
    /// Default member cap when the caller doesn't supply one, matching
    /// legacy's own default.
    pub const DEFAULT_MAX_MEMBERS: i32 = 1000;

    /// Build a freshly created circle, owned by `creator_id`. `now` comes
    /// from the caller's injected `Clock`.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        id: CircleId,
        creator_id: UserId,
        name: CircleName,
        description: Option<String>,
        circle_type: CircleType,
        is_private: bool,
        max_members: Option<i32>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            creator_id,
            name,
            description,
            circle_type,
            is_private,
            max_members: max_members.unwrap_or(Self::DEFAULT_MAX_MEMBERS),
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn create_uses_default_capacity_when_unset() {
        let c = ContactCircle::create(
            CircleId::generate(),
            UserId::generate(),
            CircleName::parse("Family").unwrap(),
            None,
            CircleType::Family,
            true,
            None,
            t0(),
        );
        assert_eq!(c.max_members, ContactCircle::DEFAULT_MAX_MEMBERS);
    }

    #[test]
    fn create_uses_supplied_capacity() {
        let c = ContactCircle::create(
            CircleId::generate(),
            UserId::generate(),
            CircleName::parse("Small group").unwrap(),
            None,
            CircleType::Personal,
            true,
            Some(5),
            t0(),
        );
        assert_eq!(c.max_members, 5);
    }

    #[test]
    fn circle_type_round_trips_through_text() {
        for t in [
            CircleType::Personal,
            CircleType::Business,
            CircleType::Community,
            CircleType::Family,
        ] {
            assert_eq!(CircleType::parse(t.as_str()), Some(t));
        }
        assert_eq!(CircleType::parse("???"), None);
        assert_eq!(CircleType::default(), CircleType::Personal);
    }
}

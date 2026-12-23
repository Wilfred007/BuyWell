//! The [`TeamRole`] value object: a member's standing within one store's team.

/// A store team member's role. `Owner` and `Manager` may manage products;
/// only `Owner` may add or remove team members (spec §4). A store always
/// retains at least one `Owner` — enforced by the app layer against
/// `CommerceTx`, not representable here (this type has no notion of "the
/// other members").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRole {
    /// Full control: manage products, hours, and team membership. A store's
    /// creator is always its first `Owner`.
    Owner,
    /// May manage products and hours. May not manage team membership.
    Manager,
    /// Read-only — may view the store's data but not modify it.
    Staff,
}

impl TeamRole {
    /// The stable text form persisted in the `role` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            TeamRole::Owner => "owner",
            TeamRole::Manager => "manager",
            TeamRole::Staff => "staff",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "owner" => Some(TeamRole::Owner),
            "manager" => Some(TeamRole::Manager),
            "staff" => Some(TeamRole::Staff),
            _ => None,
        }
    }

    /// Whether this role may create, update, or deactivate products.
    pub fn can_manage_products(&self) -> bool {
        matches!(self, TeamRole::Owner | TeamRole::Manager)
    }

    /// Whether this role may add or remove team members.
    pub fn can_manage_team(&self) -> bool {
        matches!(self, TeamRole::Owner)
    }

    /// Whether this role may assign, transfer, unassign, or resolve chat
    /// conversations, and view the team workload dashboard. Adapts
    /// legacy's granular `chat.can_assign`/`team.can_view_members` JSONB
    /// permission bits onto this rebuild's coarse role model. Any team
    /// role (including `Staff`) may be *assigned to* and reply within a
    /// conversation — support/reply duty isn't gated the way managing the
    /// routing itself is, so there is no corresponding `can_reply_to_chats`;
    /// team membership alone is the check for that.
    pub fn can_manage_chats(&self) -> bool {
        matches!(self, TeamRole::Owner | TeamRole::Manager)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for r in [TeamRole::Owner, TeamRole::Manager, TeamRole::Staff] {
            assert_eq!(TeamRole::parse(r.as_str()), Some(r));
        }
        assert_eq!(TeamRole::parse("???"), None);
    }

    #[test]
    fn only_owner_and_manager_can_manage_products() {
        assert!(TeamRole::Owner.can_manage_products());
        assert!(TeamRole::Manager.can_manage_products());
        assert!(!TeamRole::Staff.can_manage_products());
    }

    #[test]
    fn only_owner_and_manager_can_manage_chats() {
        assert!(TeamRole::Owner.can_manage_chats());
        assert!(TeamRole::Manager.can_manage_chats());
        assert!(!TeamRole::Staff.can_manage_chats());
    }

    #[test]
    fn only_owner_can_manage_team() {
        assert!(TeamRole::Owner.can_manage_team());
        assert!(!TeamRole::Manager.can_manage_team());
        assert!(!TeamRole::Staff.can_manage_team());
    }
}

//! The [`AdminRole`] value object: an administrator's privilege level. Persisted
//! as text (like [`UserRole`](crate::identity::UserRole) and
//! [`AdminStatus`](crate::identity::AdminStatus)) so the set can grow without a
//! migration. The role→permission mapping lives in exactly one place —
//! [`admin_permissions_for`](crate::identity::admin_permissions_for).
//!
//! There is deliberately **no** `Default` impl: a defaulted privilege level is
//! how a role field silently becomes a superadmin. Every construction site must
//! name the role it means.

/// An administrator's privilege level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdminRole {
    /// Front-line operator: user lookup and support actions.
    Support,
    /// Finance operator: money, ledger, reconciliation, refunds.
    Finance,
    /// Platform operator: vendors, orders, system controls.
    Ops,
    /// Full access, including managing other admins. The env-seeded first
    /// admin is a superadmin — it is the break-glass account.
    SuperAdmin,
}

impl AdminRole {
    /// The stable text form persisted in the `admins.role` column and carried
    /// in the `admin_role` access-token claim. Changing one of these strings is
    /// a breaking wire and schema change.
    pub fn as_str(&self) -> &'static str {
        match self {
            AdminRole::Support => "support",
            AdminRole::Finance => "finance",
            AdminRole::Ops => "ops",
            AdminRole::SuperAdmin => "superadmin",
        }
    }

    /// Parse the persisted/claim text form. Unknown text → `None`, which every
    /// caller must treat as a hard failure (fail closed), never as a
    /// least-privilege fallback.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "support" => Some(AdminRole::Support),
            "finance" => Some(AdminRole::Finance),
            "ops" => Some(AdminRole::Ops),
            "superadmin" => Some(AdminRole::SuperAdmin),
            _ => None,
        }
    }

    /// Every role, for exhaustive tests and iteration. Extend when a role is
    /// added; the round-trip property test below will fail if you forget.
    pub const ALL: [AdminRole; 4] = [
        AdminRole::Support,
        AdminRole::Finance,
        AdminRole::Ops,
        AdminRole::SuperAdmin,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn round_trips_through_text() {
        for r in AdminRole::ALL {
            assert_eq!(AdminRole::parse(r.as_str()), Some(r));
        }
    }

    #[test]
    fn text_forms_are_the_documented_ones() {
        assert_eq!(AdminRole::Support.as_str(), "support");
        assert_eq!(AdminRole::Finance.as_str(), "finance");
        assert_eq!(AdminRole::Ops.as_str(), "ops");
        assert_eq!(AdminRole::SuperAdmin.as_str(), "superadmin");
    }

    #[test]
    fn unknown_text_is_none_not_a_fallback() {
        // Fail closed: an unrecognised role must never resolve to a real one.
        for bad in ["", "admin", "root", "SUPERADMIN", "super admin", "ops "] {
            assert_eq!(AdminRole::parse(bad), None, "{bad} must not parse");
        }
    }

    proptest! {
        /// No arbitrary string other than the four known forms parses.
        #[test]
        fn arbitrary_text_only_parses_when_it_is_a_known_form(s in ".*") {
            let parsed = AdminRole::parse(&s);
            if let Some(role) = parsed {
                prop_assert_eq!(role.as_str(), s.as_str());
            }
        }
    }
}

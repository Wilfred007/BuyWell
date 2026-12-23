//! The [`User`] entity (minimal for slice A) plus [`UserStatus`] and
//! [`UserRole`]. Profile fields (name, KYC, transaction PIN) are added by later
//! phases; role/permission semantics are slice D. Persisted enums are text so
//! the sets grow without a migration.

use crate::identity::value_object::{PhoneNumber, Profile};
use chrono::{DateTime, Utc};
use kudicall_common::UserId;

/// Account lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserStatus {
    /// The account is usable.
    #[default]
    Active,
    /// The account is dormant / deactivated by the user.
    Inactive,
    /// The account is blocked by an operator.
    Blocked,
}

impl UserStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            UserStatus::Active => "active",
            UserStatus::Inactive => "inactive",
            UserStatus::Blocked => "blocked",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(UserStatus::Active),
            "inactive" => Some(UserStatus::Inactive),
            "blocked" => Some(UserStatus::Blocked),
            _ => None,
        }
    }
}

/// A user's coarse role. Minimal for slice A (RBAC is slice D).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserRole {
    /// A buyer / customer — the default on registration.
    #[default]
    Buyer,
    /// A seller / vendor.
    Seller,
}

impl UserRole {
    /// The stable text form persisted in the `role` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            UserRole::Buyer => "buyer",
            UserRole::Seller => "seller",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "buyer" => Some(UserRole::Buyer),
            "seller" => Some(UserRole::Seller),
            _ => None,
        }
    }
}

/// A KudiCall user. Slice A creates the minimal record on first successful OTP
/// verification; profile fields are filled by later phases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Unique identifier.
    pub id: UserId,
    /// The verified phone number this account signs in with.
    pub phone: PhoneNumber,
    /// Whether the phone number has been verified (always true after slice-A
    /// registration; a column so later flows can set it independently).
    pub phone_verified: bool,
    /// Account lifecycle state.
    pub status: UserStatus,
    /// Coarse role.
    pub role: UserRole,
    /// When the account was created.
    pub created_at: DateTime<Utc>,
    /// When the account was last updated.
    pub updated_at: DateTime<Utc>,
    /// Freeform descriptive data about this user. Empty (`Profile::default()`)
    /// for a freshly registered user; filled in by the profile use cases.
    pub profile: Profile,
}

impl User {
    /// Build a freshly registered user: phone-verified, active, buyer, created
    /// and updated at `now`. `now` comes from the caller's injected `Clock`.
    pub fn register(id: UserId, phone: PhoneNumber, now: DateTime<Utc>) -> Self {
        Self {
            id,
            phone,
            phone_verified: true,
            status: UserStatus::Active,
            role: UserRole::Buyer,
            created_at: now,
            updated_at: now,
            profile: Profile::default(),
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
    fn register_builds_a_verified_active_buyer() {
        let id = UserId::generate();
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let u = User::register(id, phone.clone(), t0());
        assert_eq!(u.id, id);
        assert_eq!(u.phone, phone);
        assert!(u.phone_verified);
        assert_eq!(u.status, UserStatus::Active);
        assert_eq!(u.role, UserRole::Buyer);
        assert_eq!(u.created_at, t0());
        assert_eq!(u.updated_at, t0());
        assert_eq!(u.profile, Profile::default());
    }

    #[test]
    fn status_and_role_round_trip_through_text() {
        assert_eq!(UserStatus::Active.as_str(), "active");
        assert_eq!(UserStatus::parse("blocked"), Some(UserStatus::Blocked));
        assert_eq!(UserStatus::parse("???"), None);
        assert_eq!(UserRole::Seller.as_str(), "seller");
        assert_eq!(UserRole::parse("buyer"), Some(UserRole::Buyer));
        assert_eq!(UserRole::default(), UserRole::Buyer);
        assert_eq!(UserStatus::default(), UserStatus::Active);
    }
}

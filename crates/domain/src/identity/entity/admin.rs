//! The [`Admin`] entity and [`AdminStatus`]. An admin authenticates with email,
//! password, and a second-factor OTP (see the admin-auth spec). Lockout state
//! (failed attempts, locked-until) is pure logic here; the password hashing and
//! OTP delivery are infra ports. Persisted enums are text so the set can grow
//! without a migration.

use crate::identity::value_object::{AdminRole, Email, PasswordHash};
use chrono::{DateTime, Duration, Utc};
use kudicall_common::AdminId;

/// Admin account lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdminStatus {
    /// The admin may sign in.
    #[default]
    Active,
    /// The admin is deactivated and may not sign in.
    Inactive,
}

impl AdminStatus {
    /// The stable text form persisted in the `status` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            AdminStatus::Active => "active",
            AdminStatus::Inactive => "inactive",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(AdminStatus::Active),
            "inactive" => Some(AdminStatus::Inactive),
            _ => None,
        }
    }
}

/// An administrator account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admin {
    /// Unique identifier.
    pub id: AdminId,
    /// The email this admin signs in with (also the OTP delivery address).
    pub email: Email,
    /// The Argon2id digest of the admin's password.
    pub password_hash: PasswordHash,
    /// The admin's privilege level. Determines the permission set
    /// [`admin_permissions_for`](crate::identity::admin_permissions_for)
    /// computes for every request this admin makes.
    pub role: AdminRole,
    /// Account lifecycle state.
    pub status: AdminStatus,
    /// Consecutive failed password attempts since the last success.
    pub failed_attempts: i32,
    /// Instant until which the account is locked, if it is.
    pub locked_until: Option<DateTime<Utc>>,
    /// When the account was created.
    pub created_at: DateTime<Utc>,
    /// When the account was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Admin {
    /// Build a freshly created, active admin with no failed attempts.
    ///
    /// `role` is an explicit parameter rather than a default: a defaulted
    /// privilege level is how an account silently becomes a superadmin.
    pub fn register(
        id: AdminId,
        email: Email,
        password_hash: PasswordHash,
        role: AdminRole,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            email,
            password_hash,
            role,
            status: AdminStatus::Active,
            failed_attempts: 0,
            locked_until: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Whether the account is currently locked at `now`.
    pub fn is_locked(&self, now: DateTime<Utc>) -> bool {
        self.locked_until.is_some_and(|until| until > now)
    }

    /// Record a failed password attempt. Once `failed_attempts` reaches
    /// `threshold`, lock the account until `now + cooldown` and reset the
    /// counter. `updated_at` advances to `now`.
    pub fn register_failed_attempt(
        &mut self,
        now: DateTime<Utc>,
        threshold: i32,
        cooldown: Duration,
    ) {
        self.failed_attempts += 1;
        if self.failed_attempts >= threshold {
            self.locked_until = Some(now + cooldown);
            self.failed_attempts = 0;
        }
        self.updated_at = now;
    }

    /// Clear the failed-attempt counter and any lock — called after a
    /// successful password verification.
    pub fn reset_lockout(&mut self) {
        self.failed_attempts = 0;
        self.locked_until = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::value_object::PasswordHash;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn admin() -> Admin {
        Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("$argon2id$v=19$abc".to_string()),
            AdminRole::SuperAdmin,
            t0(),
        )
    }

    #[test]
    fn register_builds_an_active_unlocked_admin() {
        let a = admin();
        assert_eq!(a.status, AdminStatus::Active);
        assert_eq!(a.failed_attempts, 0);
        assert!(a.locked_until.is_none());
        assert!(!a.is_locked(t0()));
    }

    #[test]
    fn locks_after_threshold_and_resets_counter() {
        let mut a = admin();
        let cooldown = Duration::minutes(15);
        a.register_failed_attempt(t0(), 3, cooldown); // 1
        a.register_failed_attempt(t0(), 3, cooldown); // 2
        assert!(!a.is_locked(t0()));
        assert_eq!(a.failed_attempts, 2);
        a.register_failed_attempt(t0(), 3, cooldown); // 3 -> lock
        assert_eq!(a.failed_attempts, 0);
        assert!(a.is_locked(t0()));
        assert!(!a.is_locked(t0() + cooldown + Duration::seconds(1)));
    }

    #[test]
    fn reset_lockout_clears_state() {
        let mut a = admin();
        a.register_failed_attempt(t0(), 3, Duration::minutes(15));
        a.reset_lockout();
        assert_eq!(a.failed_attempts, 0);
        assert!(a.locked_until.is_none());
    }

    #[test]
    fn register_stores_the_role_it_is_given() {
        for role in AdminRole::ALL {
            let a = Admin::register(
                AdminId::generate(),
                Email::parse("admin@kudicall.com").unwrap(),
                PasswordHash::new("$argon2id$v=19$abc".to_string()),
                role,
                t0(),
            );
            assert_eq!(a.role, role);
        }
    }

    #[test]
    fn status_round_trips_through_text() {
        assert_eq!(AdminStatus::Active.as_str(), "active");
        assert_eq!(AdminStatus::parse("inactive"), Some(AdminStatus::Inactive));
        assert_eq!(AdminStatus::parse("???"), None);
        assert_eq!(AdminStatus::default(), AdminStatus::Active);
    }
}

//! The [`VerifiedAdminAccess`] value object: the trusted admin principal an
//! [`AdminAccessTokenVerifier`](crate::identity::AdminAccessTokenVerifier)
//! returns after an admin bearer token's signature, expiry, `role == "admin"`
//! claim, and `admin_role` claim check out. The admin twin of
//! [`VerifiedAccess`](crate::identity::VerifiedAccess) — kept separate so the
//! working user auth path is untouched (parallel admin stack). Carries only the
//! admin id and role the token asserts, never a DB row.

use crate::identity::value_object::AdminRole;
use kudicall_common::AdminId;

/// The authenticated admin principal decoded from a valid admin access token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAdminAccess {
    /// The subject — the authenticated admin's id.
    pub admin_id: AdminId,
    /// The admin's role, as asserted by the token's `admin_role` claim. A token
    /// whose claim is absent or unrecognised must be **rejected** by the
    /// verifier, never downgraded to a least-privilege default.
    pub role: AdminRole,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_the_admin_id_and_role() {
        let id = AdminId::generate();
        let v = VerifiedAdminAccess {
            admin_id: id,
            role: AdminRole::SuperAdmin,
        };
        assert_eq!(v.admin_id, id);
        assert_eq!(v.role, AdminRole::SuperAdmin);
    }
}

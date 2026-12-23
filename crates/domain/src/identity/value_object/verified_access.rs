//! The [`VerifiedAccess`] value object: the trusted principal a
//! [`AccessTokenVerifier`](crate::identity::AccessTokenVerifier) returns after a
//! bearer token's signature and expiry check out. Carries only what the token
//! asserts — the user id and coarse role — never a DB row.

use crate::identity::UserRole;
use kudicall_common::UserId;

/// The authenticated principal decoded from a valid access token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAccess {
    /// The subject — the authenticated user's id.
    pub user_id: UserId,
    /// The user's coarse role, as asserted by the token.
    pub role: UserRole,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_the_principal() {
        let id = UserId::generate();
        let v = VerifiedAccess {
            user_id: id,
            role: UserRole::Seller,
        };
        assert_eq!(v.user_id, id);
        assert_eq!(v.role, UserRole::Seller);
    }
}

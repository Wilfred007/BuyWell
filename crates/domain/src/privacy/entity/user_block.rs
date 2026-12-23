//! The [`UserBlock`] entity: one user blocking another.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use crate::error::DomainError;

/// `blocker_id` has blocked `blocked_id`. Directional: it says nothing about
/// whether the blocked user has also blocked the blocker. A user can never
/// block themselves, because presence would then hide a user from themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserBlock {
    /// The user who blocked.
    pub blocker_id: UserId,
    /// The user who was blocked.
    pub blocked_id: UserId,
    /// When the block was first created.
    pub created_at: DateTime<Utc>,
}

impl UserBlock {
    /// Builds a block.
    ///
    /// # Errors
    ///
    /// [`DomainError::CannotBlockSelf`] if both ids are the same user.
    pub fn new(
        blocker_id: UserId,
        blocked_id: UserId,
        created_at: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if blocker_id == blocked_id {
            return Err(DomainError::CannotBlockSelf);
        }
        Ok(Self {
            blocker_id,
            blocked_id,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp")
    }

    #[test]
    fn two_different_users_make_a_block() {
        let (a, b) = (UserId::generate(), UserId::generate());
        let block = UserBlock::new(a, b, at()).unwrap();
        assert_eq!((block.blocker_id, block.blocked_id), (a, b));
        assert_eq!(block.created_at, at());
    }

    #[test]
    fn a_user_cannot_block_themselves() {
        let a = UserId::generate();
        assert_eq!(
            UserBlock::new(a, a, at()),
            Err(DomainError::CannotBlockSelf)
        );
    }
}

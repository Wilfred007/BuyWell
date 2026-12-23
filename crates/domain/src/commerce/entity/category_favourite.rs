//! The [`CategoryFavourite`] entity.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreCategoryId, UserId};

/// One user's favourited store-taxonomy category. Natural composite key
/// (`category_id` + `user_id`) — no synthetic id, mirroring
/// [`KeywordFavourite`](crate::catalog::entity::KeywordFavourite).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryFavourite {
    /// The favourited category.
    pub category_id: StoreCategoryId,
    /// The user who favourited it.
    pub user_id: UserId,
    /// When it was favourited.
    pub created_at: DateTime<Utc>,
}

impl CategoryFavourite {
    /// Build a fresh favourite. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(category_id: StoreCategoryId, user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            category_id,
            user_id,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_sets_every_field() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let category_id = StoreCategoryId::generate();
        let user_id = UserId::generate();
        let f = CategoryFavourite::new(category_id, user_id, now);
        assert_eq!(f.category_id, category_id);
        assert_eq!(f.user_id, user_id);
        assert_eq!(f.created_at, now);
    }
}

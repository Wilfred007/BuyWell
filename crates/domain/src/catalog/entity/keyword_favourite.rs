//! The [`KeywordFavourite`] entity.

use chrono::{DateTime, Utc};
use kudicall_common::{KeywordId, UserId};

/// One user's favourited keyword. Natural composite key (`keyword_id` +
/// `user_id`) — no synthetic id, mirroring
/// [`CircleMembership`](crate::contacts::entity::CircleMembership).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeywordFavourite {
    /// The favourited keyword.
    pub keyword_id: KeywordId,
    /// The user who favourited it.
    pub user_id: UserId,
    /// When it was favourited.
    pub created_at: DateTime<Utc>,
}

impl KeywordFavourite {
    /// Build a fresh favourite. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(keyword_id: KeywordId, user_id: UserId, now: DateTime<Utc>) -> Self {
        Self {
            keyword_id,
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
        let keyword_id = KeywordId::generate();
        let user_id = UserId::generate();
        let f = KeywordFavourite::new(keyword_id, user_id, now);
        assert_eq!(f.keyword_id, keyword_id);
        assert_eq!(f.user_id, user_id);
        assert_eq!(f.created_at, now);
    }
}

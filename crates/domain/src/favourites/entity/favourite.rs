//! Favourite value types: what can be favourited, how it is categorised, and
//! the read model the list returns.

use chrono::{DateTime, Utc};
use kudicall_common::{FavouriteId, IdempotencyKey, UserId};
use uuid::Uuid;

/// What kind of thing a favourite points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubjectType {
    /// Another account.
    User,
    /// A store.
    Store,
}

impl SubjectType {
    /// The persisted and wire form: `user` or `store`.
    pub fn as_str(self) -> &'static str {
        match self {
            SubjectType::User => "user",
            SubjectType::Store => "store",
        }
    }

    /// Parse the persisted or wire form. Unknown text is `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "user" => Some(SubjectType::User),
            "store" => Some(SubjectType::Store),
            _ => None,
        }
    }
}

/// A server-derived tab a favourite appears under. Never client-supplied as
/// authority: a favourite has a category only while the caller is entitled to
/// it, so an access change moves or hides the row without a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FavouriteCategory {
    /// An active, unblocked user.
    Contacts,
    /// A user with an order or chat with a store the caller owns or manages.
    Customers,
    /// An active store.
    Kudibook,
}

impl FavouriteCategory {
    /// The wire form: `contacts`, `customers` or `kudibook`.
    pub fn as_str(self) -> &'static str {
        match self {
            FavouriteCategory::Contacts => "contacts",
            FavouriteCategory::Customers => "customers",
            FavouriteCategory::Kudibook => "kudibook",
        }
    }

    /// Parse the wire form. Unknown text is `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "contacts" => Some(FavouriteCategory::Contacts),
            "customers" => Some(FavouriteCategory::Customers),
            "kudibook" => Some(FavouriteCategory::Kudibook),
            _ => None,
        }
    }
}

/// A request to favourite a subject.
#[derive(Debug, Clone)]
pub struct NewFavourite {
    /// Id to use if the favourite is created; ignored on refresh.
    pub id: FavouriteId,
    /// The authenticated caller. Never taken from the request body.
    pub owner: UserId,
    /// What the subject is.
    pub subject_type: SubjectType,
    /// The subject's id (a user id or a store id).
    pub subject_id: Uuid,
    /// The caller's `Idempotency-Key`.
    pub idempotency_key: IdempotencyKey,
    /// The time of the request, from the injected clock.
    pub now: DateTime<Utc>,
}

/// A request to remove a favourite.
#[derive(Debug, Clone)]
pub struct FavouriteRemoval {
    /// The authenticated caller.
    pub owner: UserId,
    /// What the subject is.
    pub subject_type: SubjectType,
    /// The subject's id.
    pub subject_id: Uuid,
    /// The caller's `Idempotency-Key`.
    pub idempotency_key: IdempotencyKey,
    /// The time of the request, from the injected clock.
    pub now: DateTime<Utc>,
}

/// A favourite resolved with display data and derived categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavouriteView {
    /// The favourite's own id.
    pub favourite_id: FavouriteId,
    /// What the subject is.
    pub subject_type: SubjectType,
    /// The subject's id.
    pub subject_id: Uuid,
    /// Display name, or `None` if the subject has none.
    pub name: Option<String>,
    /// Stored image reference for the subject, or `None`. The api layer turns
    /// it into a URL.
    pub image_ref: Option<String>,
    /// The categories the caller is currently entitled to, never empty.
    pub categories: Vec<FavouriteCategory>,
    /// When the favourite was first created.
    pub created_at: DateTime<Utc>,
    /// When it was last created or refreshed; the list sort key.
    pub updated_at: DateTime<Utc>,
}

/// The keyset position of a list page: the last row returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FavouriteCursor {
    /// `updated_at` of the last row.
    pub updated_at: DateTime<Utc>,
    /// `favourite_id` of the last row; breaks `updated_at` ties.
    pub id: FavouriteId,
}

/// Optional narrowing for the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FavouriteFilter {
    /// Keep only favourites in this category.
    pub category: Option<FavouriteCategory>,
    /// Keep only favourites of this subject type.
    pub subject_type: Option<SubjectType>,
}

/// The result of `add`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOutcome {
    /// The saved favourite with derived categories.
    pub view: FavouriteView,
    /// `true` if this call created it, `false` if it already existed.
    pub created: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_type_round_trips() {
        for t in [SubjectType::User, SubjectType::Store] {
            assert_eq!(SubjectType::parse(t.as_str()), Some(t));
        }
        assert_eq!(SubjectType::parse("product"), None);
        assert_eq!(SubjectType::parse("User"), None);
    }

    #[test]
    fn category_round_trips() {
        for c in [
            FavouriteCategory::Contacts,
            FavouriteCategory::Customers,
            FavouriteCategory::Kudibook,
        ] {
            assert_eq!(FavouriteCategory::parse(c.as_str()), Some(c));
        }
        assert_eq!(FavouriteCategory::parse("all"), None);
    }
}

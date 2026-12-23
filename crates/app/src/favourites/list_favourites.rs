//! [`ListFavourites`]: page through the caller's bookmarks.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::favourites::{
    FavouriteCursor, FavouriteFilter, FavouriteRepository, FavouriteView,
};

use crate::error::UseCaseError;

/// Page size when the caller gives none.
pub const DEFAULT_PAGE_SIZE: i64 = 25;
/// Largest page the caller may ask for.
pub const MAX_PAGE_SIZE: i64 = 50;

/// Input for listing favourites.
#[derive(Debug)]
pub struct ListFavouritesCommand {
    /// The authenticated caller; only their favourites are read.
    pub actor_user_id: UserId,
    /// Optional category and subject-type narrowing.
    pub filter: FavouriteFilter,
    /// Position returned by the previous page, if any.
    pub after: Option<FavouriteCursor>,
    /// Requested page size; clamped to `1..=MAX_PAGE_SIZE`.
    pub limit: Option<i64>,
}

/// One page of favourites.
#[derive(Debug)]
pub struct FavouritesPage {
    /// The rows, newest first.
    pub items: Vec<FavouriteView>,
    /// The position to resume from, or `None` on the last page.
    pub next: Option<FavouriteCursor>,
}

/// Lists the caller's favourites.
pub struct ListFavourites {
    favourites: Arc<dyn FavouriteRepository>,
}

impl ListFavourites {
    /// Builds the use case over its port.
    pub fn new(favourites: Arc<dyn FavouriteRepository>) -> Self {
        Self { favourites }
    }

    /// One keyset page, newest first.
    ///
    /// # Transaction boundary
    ///
    /// A single read; no transaction.
    ///
    /// # Errors
    ///
    /// Only storage failures; an empty list is a normal result.
    pub async fn execute(
        &self,
        cmd: ListFavouritesCommand,
    ) -> Result<FavouritesPage, UseCaseError> {
        let limit = cmd
            .limit
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, MAX_PAGE_SIZE);
        // One extra row tells us whether another page exists.
        let mut items = self
            .favourites
            .list(
                cmd.actor_user_id,
                &cmd.filter,
                cmd.after.as_ref(),
                limit + 1,
            )
            .await?;
        let has_more = items.len() as i64 > limit;
        items.truncate(limit as usize);
        let next = if has_more {
            items.last().map(|last| FavouriteCursor {
                updated_at: last.updated_at,
                id: last.favourite_id,
            })
        } else {
            None
        };
        Ok(FavouritesPage { items, next })
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use kudicall_common::{Clock, FavouriteId, TestClock};
    use kudicall_domain::favourites::{FavouriteCategory, SubjectType};
    use uuid::Uuid;

    use super::*;
    use crate::favourites::testing::{new_store, FakeFavouriteRepository, Row, SharedStore};

    fn seed(store: &SharedStore, owner: UserId, n: i64, cats: Vec<FavouriteCategory>) {
        let clock = TestClock::new(chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap());
        let mut s = store.lock().unwrap();
        for i in 0..n {
            let subject = Uuid::new_v4();
            s.eligible
                .insert((SubjectType::User, subject), cats.clone());
            s.rows.push(Row {
                id: FavouriteId::generate(),
                owner,
                subject_type: SubjectType::User,
                subject_id: subject,
                created_at: clock.now(),
                updated_at: clock.now() + Duration::seconds(i),
            });
        }
    }

    fn uc(store: &SharedStore) -> ListFavourites {
        ListFavourites::new(Arc::new(FakeFavouriteRepository {
            store: store.clone(),
        }))
    }

    fn cmd(
        owner: UserId,
        after: Option<FavouriteCursor>,
        limit: Option<i64>,
    ) -> ListFavouritesCommand {
        ListFavouritesCommand {
            actor_user_id: owner,
            filter: FavouriteFilter::default(),
            after,
            limit,
        }
    }

    #[tokio::test]
    async fn pages_newest_first_without_gaps_or_repeats() {
        let store = new_store();
        let owner = UserId::generate();
        seed(&store, owner, 5, vec![FavouriteCategory::Contacts]);
        let uc = uc(&store);

        let p1 = uc.execute(cmd(owner, None, Some(2))).await.unwrap();
        assert_eq!(p1.items.len(), 2);
        let p2 = uc.execute(cmd(owner, p1.next, Some(2))).await.unwrap();
        let p3 = uc.execute(cmd(owner, p2.next, Some(2))).await.unwrap();
        assert_eq!(p3.items.len(), 1);
        assert!(p3.next.is_none());

        let all: Vec<_> = [p1.items, p2.items, p3.items].concat();
        assert!(all.windows(2).all(|w| w[0].updated_at > w[1].updated_at));
        let mut ids: Vec<_> = all.iter().map(|v| v.favourite_id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 5);
    }

    #[tokio::test]
    async fn an_exact_page_has_no_next_cursor() {
        let store = new_store();
        let owner = UserId::generate();
        seed(&store, owner, 2, vec![FavouriteCategory::Contacts]);
        let page = uc(&store).execute(cmd(owner, None, Some(2))).await.unwrap();
        assert_eq!(page.items.len(), 2);
        assert!(page.next.is_none());
    }

    #[tokio::test]
    async fn limit_is_clamped_and_defaults() {
        let store = new_store();
        let owner = UserId::generate();
        seed(&store, owner, 60, vec![FavouriteCategory::Contacts]);
        let uc = uc(&store);
        assert_eq!(
            uc.execute(cmd(owner, None, None))
                .await
                .unwrap()
                .items
                .len(),
            25
        );
        assert_eq!(
            uc.execute(cmd(owner, None, Some(500)))
                .await
                .unwrap()
                .items
                .len(),
            50
        );
        assert_eq!(
            uc.execute(cmd(owner, None, Some(0)))
                .await
                .unwrap()
                .items
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn only_the_callers_favourites_and_filter_apply() {
        let store = new_store();
        let (me, other) = (UserId::generate(), UserId::generate());
        seed(
            &store,
            me,
            2,
            vec![FavouriteCategory::Contacts, FavouriteCategory::Customers],
        );
        seed(&store, me, 1, vec![FavouriteCategory::Contacts]);
        seed(&store, other, 3, vec![FavouriteCategory::Contacts]);
        let uc = uc(&store);

        assert_eq!(
            uc.execute(cmd(me, None, None)).await.unwrap().items.len(),
            3
        );
        let mut c = cmd(me, None, None);
        c.filter.category = Some(FavouriteCategory::Customers);
        assert_eq!(uc.execute(c).await.unwrap().items.len(), 2);
    }

    #[tokio::test]
    async fn an_ineligible_subject_is_hidden_but_its_row_is_kept() {
        let store = new_store();
        let owner = UserId::generate();
        seed(&store, owner, 2, vec![FavouriteCategory::Contacts]);
        let hidden = store.lock().unwrap().rows[0].subject_id;
        store
            .lock()
            .unwrap()
            .eligible
            .remove(&(SubjectType::User, hidden));

        let page = uc(&store).execute(cmd(owner, None, None)).await.unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(store.lock().unwrap().rows.len(), 2);
    }
}

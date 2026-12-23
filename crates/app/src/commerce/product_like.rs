//! Product likes: toggling and read projections.

use std::collections::HashSet;
use std::sync::Arc;

use kudicall_common::{ProductId, UserId};
use kudicall_domain::commerce::{
    LikedProduct, LikedProductCursor, ProductLikeRepository, ProductRepository,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for toggling a like.
#[derive(Debug)]
pub struct ToggleProductLikeCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Product being liked or unliked.
    pub product_id: ProductId,
}

/// Whether the toggle resulted in a like or removed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleProductLikeReceipt {
    /// `true` if the product is now liked by the caller, `false` if the
    /// like was just removed.
    pub liked: bool,
}

/// Toggles the caller's like on an active product.
pub struct ToggleProductLike {
    products: Arc<dyn ProductRepository>,
    likes: Arc<dyn ProductLikeRepository>,
}

impl ToggleProductLike {
    /// Build the use case over its ports.
    pub fn new(
        products: Arc<dyn ProductRepository>,
        likes: Arc<dyn ProductLikeRepository>,
    ) -> Self {
        Self { products, likes }
    }

    /// Flip the caller's like on `cmd.product_id`.
    pub async fn execute(
        &self,
        cmd: ToggleProductLikeCommand,
    ) -> Result<ToggleProductLikeReceipt, UseCaseError> {
        let product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if !product.is_active {
            return Err(DomainError::ProductInactive.into());
        }
        let already_liked = self
            .likes
            .is_liked(cmd.product_id, cmd.actor_user_id)
            .await?;
        if already_liked {
            self.likes.unlike(cmd.product_id, cmd.actor_user_id).await?;
            Ok(ToggleProductLikeReceipt { liked: false })
        } else {
            self.likes.like(cmd.product_id, cmd.actor_user_id).await?;
            Ok(ToggleProductLikeReceipt { liked: true })
        }
    }
}

/// Input for setting a like to an explicit state.
#[derive(Debug)]
pub struct SetProductLikeCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// Product whose like is being set.
    pub product_id: ProductId,
    /// The state to end up in.
    pub liked: bool,
}

/// Puts the caller's like on a product into an explicit state.
///
/// Unlike [`ToggleProductLike`], repeating the call cannot change the
/// outcome, so a client that timed out can retry blindly. Liking requires an
/// active product; unliking never does, so a like on a since-delisted product
/// can still be removed.
pub struct SetProductLike {
    products: Arc<dyn ProductRepository>,
    likes: Arc<dyn ProductLikeRepository>,
}

impl SetProductLike {
    /// Build the use case over its ports.
    pub fn new(
        products: Arc<dyn ProductRepository>,
        likes: Arc<dyn ProductLikeRepository>,
    ) -> Self {
        Self { products, likes }
    }

    /// Set the caller's like on `cmd.product_id` to `cmd.liked`.
    ///
    /// # Errors
    /// [`DomainError::ProductNotFound`] / [`DomainError::ProductInactive`]
    /// when liking a missing or inactive product.
    pub async fn execute(
        &self,
        cmd: SetProductLikeCommand,
    ) -> Result<ToggleProductLikeReceipt, UseCaseError> {
        if cmd.liked {
            let product = self
                .products
                .find_by_id(cmd.product_id)
                .await?
                .ok_or(DomainError::ProductNotFound)?;
            if !product.is_active {
                return Err(DomainError::ProductInactive.into());
            }
            self.likes.like(cmd.product_id, cmd.actor_user_id).await?;
        } else {
            self.likes.unlike(cmd.product_id, cmd.actor_user_id).await?;
        }
        Ok(ToggleProductLikeReceipt { liked: cmd.liked })
    }
}

/// Rows per liked-products page when the caller doesn't say.
pub const DEFAULT_LIKED_PAGE_SIZE: u32 = 20;
/// The most rows a caller may ask for in one liked-products page.
pub const MAX_LIKED_PAGE_SIZE: u32 = 50;

/// Input for one page of the caller's liked products.
#[derive(Debug)]
pub struct ListLikedProductsCommand {
    /// Whose likes to list.
    pub user_id: UserId,
    /// Continue after this row; `None` for the first page.
    pub after: Option<LikedProductCursor>,
    /// Rows wanted; clamped to the allowed range, defaulted when `None`.
    pub limit: Option<u32>,
}

/// One page of liked products and where the next one starts.
#[derive(Debug, Clone, PartialEq)]
pub struct LikedProductsPage {
    /// The rows, most recently liked first.
    pub products: Vec<LikedProduct>,
    /// Pass as `after` to get the next page. `None` on the last page.
    pub next_cursor: Option<LikedProductCursor>,
}

/// Lists the products a user currently likes, one keyset page at a time.
pub struct ListLikedProducts {
    likes: Arc<dyn ProductLikeRepository>,
}

impl ListLikedProducts {
    /// Build the query use case.
    pub fn new(likes: Arc<dyn ProductLikeRepository>) -> Self {
        Self { likes }
    }

    /// One page of the products `cmd.user_id` likes, ordered `liked_at DESC,
    /// product_id DESC`.
    ///
    /// Fetches one row more than the page holds: if the extra row exists
    /// there is a next page, without a count query, and the cursor is the last
    /// row that is kept.
    pub async fn execute(
        &self,
        cmd: ListLikedProductsCommand,
    ) -> Result<LikedProductsPage, UseCaseError> {
        let size = cmd
            .limit
            .unwrap_or(DEFAULT_LIKED_PAGE_SIZE)
            .clamp(1, MAX_LIKED_PAGE_SIZE);
        let mut rows = self
            .likes
            .list_liked_products_page(cmd.user_id, cmd.after, size + 1)
            .await?;
        let has_next = rows.len() > size as usize;
        rows.truncate(size as usize);
        let next_cursor = if has_next {
            rows.last().map(LikedProduct::cursor)
        } else {
            None
        };
        Ok(LikedProductsPage {
            products: rows,
            next_cursor,
        })
    }
}

/// Lists the users who currently like a product.
pub struct ListProductLikers {
    likes: Arc<dyn ProductLikeRepository>,
}

impl ListProductLikers {
    /// Build the query use case.
    pub fn new(likes: Arc<dyn ProductLikeRepository>) -> Self {
        Self { likes }
    }

    /// Return the ids of users who like `product_id`.
    pub async fn execute(&self, product_id: ProductId) -> Result<Vec<UserId>, UseCaseError> {
        Ok(self.likes.list_likers(product_id).await?)
    }
}

/// A product's like count, and whether one particular caller likes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductLikeStats {
    /// How many users like the product.
    pub count: i64,
    /// Whether the querying caller likes it.
    pub liked_by_caller: bool,
}

/// Fetches one product's like count and the caller's own like state.
pub struct GetProductLikeStats {
    likes: Arc<dyn ProductLikeRepository>,
}

impl GetProductLikeStats {
    /// Build the query use case.
    pub fn new(likes: Arc<dyn ProductLikeRepository>) -> Self {
        Self { likes }
    }

    /// Return `product_id`'s stats from `caller_id`'s perspective.
    pub async fn execute(
        &self,
        product_id: ProductId,
        caller_id: UserId,
    ) -> Result<ProductLikeStats, UseCaseError> {
        let count = self.likes.like_count(product_id).await?;
        let liked_by_caller = self.likes.is_liked(product_id, caller_id).await?;
        Ok(ProductLikeStats {
            count,
            liked_by_caller,
        })
    }
}

/// Fetches, for one caller, which of a batch of products they like — a
/// single query for a whole product grid rather than one per product.
pub struct GetProductsLikeStatus {
    likes: Arc<dyn ProductLikeRepository>,
}

impl GetProductsLikeStatus {
    /// Build the query use case.
    pub fn new(likes: Arc<dyn ProductLikeRepository>) -> Self {
        Self { likes }
    }

    /// Return the subset of `product_ids` that `user_id` likes.
    pub async fn execute(
        &self,
        product_ids: &[ProductId],
        user_id: UserId,
    ) -> Result<HashSet<ProductId>, UseCaseError> {
        Ok(self.likes.list_liked_among(product_ids, user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryProductLikeRepository, InMemoryProductRepository};
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, StoreId};
    use kudicall_domain::commerce::{Price, Product};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, ProductId) {
        let store_id = StoreId::generate();
        let product_id = ProductId::generate();
        let db = Arc::new(Mutex::new(Db::default()));
        db.lock().unwrap().products.push(Product::new(
            product_id,
            store_id,
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::from(2500), Currency::Ngn).unwrap())
                .unwrap(),
            now(),
        ));
        (db, product_id)
    }

    #[tokio::test]
    async fn toggling_twice_returns_to_unliked() {
        let (db, product_id) = setup();
        let user = UserId::generate();
        let toggle = ToggleProductLike::new(
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryProductLikeRepository { db: db.clone() }),
        );
        let first = toggle
            .execute(ToggleProductLikeCommand {
                actor_user_id: user,
                product_id,
            })
            .await
            .unwrap();
        assert!(first.liked);
        let second = toggle
            .execute(ToggleProductLikeCommand {
                actor_user_id: user,
                product_id,
            })
            .await
            .unwrap();
        assert!(!second.liked);
    }

    #[tokio::test]
    async fn stats_reflect_count_and_caller_state() {
        let (db, product_id) = setup();
        let liker = UserId::generate();
        let onlooker = UserId::generate();
        ToggleProductLike::new(
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryProductLikeRepository { db: db.clone() }),
        )
        .execute(ToggleProductLikeCommand {
            actor_user_id: liker,
            product_id,
        })
        .await
        .unwrap();

        let stats =
            GetProductLikeStats::new(Arc::new(InMemoryProductLikeRepository { db: db.clone() }))
                .execute(product_id, liker)
                .await
                .unwrap();
        assert_eq!(stats.count, 1);
        assert!(stats.liked_by_caller);

        let onlooker_stats =
            GetProductLikeStats::new(Arc::new(InMemoryProductLikeRepository { db }))
                .execute(product_id, onlooker)
                .await
                .unwrap();
        assert_eq!(onlooker_stats.count, 1);
        assert!(!onlooker_stats.liked_by_caller);
    }

    #[tokio::test]
    async fn liking_an_inactive_product_is_rejected() {
        let (db, product_id) = setup();
        db.lock().unwrap().products[0].is_active = false;
        let toggle = ToggleProductLike::new(
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryProductLikeRepository { db }),
        );
        let err = toggle
            .execute(ToggleProductLikeCommand {
                actor_user_id: UserId::generate(),
                product_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductInactive)
        ));
    }

    /// Seeds `n` likes for `user`, each a second apart, oldest first; returns
    /// the product ids in the order they were liked.
    fn seed_likes(db: &Arc<Mutex<Db>>, user: UserId, n: usize) -> Vec<ProductId> {
        let mut guard = db.lock().unwrap();
        let store_id = StoreId::generate();
        let mut ids = Vec::new();
        for i in 0..n {
            let id = ProductId::generate();
            guard.products.push(Product::new(
                id,
                store_id,
                format!("p{i}"),
                None,
                Price::new(Money::new(rust_decimal::Decimal::from(100), Currency::Ngn).unwrap())
                    .unwrap(),
                now(),
            ));
            guard
                .product_likes
                .push(kudicall_domain::commerce::ProductLike::new(
                    id,
                    user,
                    now() + chrono::Duration::seconds(i as i64),
                ));
            ids.push(id);
        }
        ids
    }

    async fn page(
        db: &Arc<Mutex<Db>>,
        user: UserId,
        after: Option<LikedProductCursor>,
        limit: u32,
    ) -> LikedProductsPage {
        ListLikedProducts::new(Arc::new(InMemoryProductLikeRepository { db: db.clone() }))
            .execute(ListLikedProductsCommand {
                user_id: user,
                after,
                limit: Some(limit),
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn liked_pages_walk_the_list_newest_first_without_gaps_or_repeats() {
        let db = Arc::new(Mutex::new(Db::default()));
        let user = UserId::generate();
        let mut liked = seed_likes(&db, user, 5);
        liked.reverse(); // newest first

        let first = page(&db, user, None, 2).await;
        assert_eq!(
            first
                .products
                .iter()
                .map(|p| p.product.id)
                .collect::<Vec<_>>(),
            liked[0..2]
        );
        let second = page(&db, user, first.next_cursor, 2).await;
        assert_eq!(
            second
                .products
                .iter()
                .map(|p| p.product.id)
                .collect::<Vec<_>>(),
            liked[2..4]
        );
        let last = page(&db, user, second.next_cursor, 2).await;
        assert_eq!(
            last.products
                .iter()
                .map(|p| p.product.id)
                .collect::<Vec<_>>(),
            liked[4..5]
        );
        assert!(last.next_cursor.is_none());
    }

    #[tokio::test]
    async fn an_exactly_full_last_page_has_no_next_cursor() {
        let db = Arc::new(Mutex::new(Db::default()));
        let user = UserId::generate();
        seed_likes(&db, user, 4);
        let first = page(&db, user, None, 2).await;
        let second = page(&db, user, first.next_cursor, 2).await;
        assert_eq!(second.products.len(), 2);
        assert!(second.next_cursor.is_none());
    }

    #[tokio::test]
    async fn liked_page_size_is_clamped_and_defaulted() {
        let db = Arc::new(Mutex::new(Db::default()));
        let user = UserId::generate();
        seed_likes(&db, user, 60);
        assert_eq!(page(&db, user, None, 10_000).await.products.len(), 50);
        assert_eq!(page(&db, user, None, 0).await.products.len(), 1);
        let default =
            ListLikedProducts::new(Arc::new(InMemoryProductLikeRepository { db: db.clone() }))
                .execute(ListLikedProductsCommand {
                    user_id: user,
                    after: None,
                    limit: None,
                })
                .await
                .unwrap();
        assert_eq!(default.products.len(), 20);
    }

    #[tokio::test]
    async fn liked_pages_are_scoped_to_the_caller() {
        let db = Arc::new(Mutex::new(Db::default()));
        seed_likes(&db, UserId::generate(), 3);
        assert!(page(&db, UserId::generate(), None, 10)
            .await
            .products
            .is_empty());
    }

    #[tokio::test]
    async fn set_like_is_idempotent_in_both_directions() {
        let (db, product_id) = setup();
        let user = UserId::generate();
        let uc = SetProductLike::new(
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryProductLikeRepository { db: db.clone() }),
        );
        for _ in 0..3 {
            let r = uc
                .execute(SetProductLikeCommand {
                    actor_user_id: user,
                    product_id,
                    liked: true,
                })
                .await
                .unwrap();
            assert!(r.liked);
        }
        assert_eq!(db.lock().unwrap().product_likes.len(), 1);
        for _ in 0..3 {
            let r = uc
                .execute(SetProductLikeCommand {
                    actor_user_id: user,
                    product_id,
                    liked: false,
                })
                .await
                .unwrap();
            assert!(!r.liked);
        }
        assert!(db.lock().unwrap().product_likes.is_empty());
    }

    #[tokio::test]
    async fn a_like_on_a_delisted_product_can_still_be_removed() {
        let (db, product_id) = setup();
        let user = UserId::generate();
        let uc = SetProductLike::new(
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(InMemoryProductLikeRepository { db: db.clone() }),
        );
        uc.execute(SetProductLikeCommand {
            actor_user_id: user,
            product_id,
            liked: true,
        })
        .await
        .unwrap();
        db.lock().unwrap().products[0].is_active = false;

        let relike = uc
            .execute(SetProductLikeCommand {
                actor_user_id: user,
                product_id,
                liked: true,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            relike,
            UseCaseError::Domain(DomainError::ProductInactive)
        ));
        let unlike = uc
            .execute(SetProductLikeCommand {
                actor_user_id: user,
                product_id,
                liked: false,
            })
            .await
            .unwrap();
        assert!(!unlike.liked);
        assert!(db.lock().unwrap().product_likes.is_empty());
    }
}

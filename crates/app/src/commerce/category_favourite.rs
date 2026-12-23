//! Favouriting a store-taxonomy category: favourite, unfavourite, and list
//! the caller's own favourites.

use std::sync::Arc;

use kudicall_common::{StoreCategoryId, UserId};
use kudicall_domain::commerce::{
    CategoryFavouriteRepository, StoreCategory, StoreCategoryRepository,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Favourite `category_id` on behalf of `user_id`.
#[derive(Debug)]
pub struct FavouriteCategoryCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// The category to favourite.
    pub category_id: StoreCategoryId,
}

/// Favourites a store-taxonomy category for the caller. Idempotent —
/// favouriting an already-favourited category succeeds without changing
/// anything.
pub struct FavouriteCategory {
    categories: Arc<dyn StoreCategoryRepository>,
    favourites: Arc<dyn CategoryFavouriteRepository>,
}

impl FavouriteCategory {
    /// Build the use case over the given repositories.
    pub fn new(
        categories: Arc<dyn StoreCategoryRepository>,
        favourites: Arc<dyn CategoryFavouriteRepository>,
    ) -> Self {
        Self {
            categories,
            favourites,
        }
    }

    /// Verify `cmd.category_id` exists and is active, then favourite it.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::StoreCategoryNotFound`]`)`
    ///   if the category doesn't exist or isn't currently active.
    pub async fn execute(&self, cmd: FavouriteCategoryCommand) -> Result<(), UseCaseError> {
        let category = self
            .categories
            .find_by_id(cmd.category_id)
            .await?
            .ok_or(DomainError::StoreCategoryNotFound)?;
        if !category.is_active {
            return Err(DomainError::StoreCategoryNotFound.into());
        }

        self.favourites.add(cmd.user_id, cmd.category_id).await?;
        Ok(())
    }
}

/// Unfavourite `category_id` on behalf of `user_id`.
#[derive(Debug)]
pub struct UnfavouriteCategoryCommand {
    /// The acting user's id — always the authenticated caller's own id.
    pub user_id: UserId,
    /// The category to unfavourite.
    pub category_id: StoreCategoryId,
}

/// Unfavourites a category for the caller. No existence check on
/// `category_id` — `remove` is idempotent by design: a favourite is a
/// boolean relationship-edge, and unfavouriting something never (or no
/// longer) favourited already reflects the caller's desired end state.
pub struct UnfavouriteCategory {
    favourites: Arc<dyn CategoryFavouriteRepository>,
}

impl UnfavouriteCategory {
    /// Build the use case over the given repository.
    pub fn new(favourites: Arc<dyn CategoryFavouriteRepository>) -> Self {
        Self { favourites }
    }

    /// Unfavourite `cmd.category_id` for `cmd.user_id`. Always succeeds.
    pub async fn execute(&self, cmd: UnfavouriteCategoryCommand) -> Result<(), UseCaseError> {
        self.favourites.remove(cmd.user_id, cmd.category_id).await?;
        Ok(())
    }
}

/// Lists the caller's own favourited categories.
pub struct ListFavouriteCategories {
    repo: Arc<dyn CategoryFavouriteRepository>,
}

impl ListFavouriteCategories {
    /// Build the query use case.
    pub fn new(repo: Arc<dyn CategoryFavouriteRepository>) -> Self {
        Self { repo }
    }

    /// Every category `user_id` has favourited.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<StoreCategory>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::DateTime;

    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryCategoryFavouriteRepository, InMemoryStoreCategoryRepository, SharedDb,
    };

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn build(
        categories: Vec<StoreCategory>,
    ) -> (
        SharedDb,
        Arc<dyn StoreCategoryRepository>,
        Arc<dyn CategoryFavouriteRepository>,
    ) {
        let db: SharedDb = Arc::new(Mutex::new(Db {
            store_categories: categories,
            ..Default::default()
        }));
        let category_repo: Arc<dyn StoreCategoryRepository> =
            Arc::new(InMemoryStoreCategoryRepository { db: db.clone() });
        let favourite_repo: Arc<dyn CategoryFavouriteRepository> =
            Arc::new(InMemoryCategoryFavouriteRepository { db: db.clone() });
        (db, category_repo, favourite_repo)
    }

    #[tokio::test]
    async fn favourites_an_active_category() {
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Restaurant".to_string(),
            None,
            None,
            t0(),
        );
        let (db, categories, favourites) = build(vec![category.clone()]);
        let user_id = UserId::generate();

        let uc = FavouriteCategory::new(categories, favourites);
        uc.execute(FavouriteCategoryCommand {
            user_id,
            category_id: category.id,
        })
        .await
        .unwrap();

        assert_eq!(
            db.lock().unwrap().category_favourites,
            vec![(user_id, category.id)]
        );
    }

    #[tokio::test]
    async fn unknown_category_id_is_not_found() {
        let (_db, categories, favourites) = build(Vec::new());
        let uc = FavouriteCategory::new(categories, favourites);
        let err = uc
            .execute(FavouriteCategoryCommand {
                user_id: UserId::generate(),
                category_id: StoreCategoryId::generate(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreCategoryNotFound)
        ));
    }

    #[tokio::test]
    async fn inactive_category_is_not_found() {
        let mut category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Retired".to_string(),
            None,
            None,
            t0(),
        );
        category.is_active = false;
        let (_db, categories, favourites) = build(vec![category.clone()]);
        let uc = FavouriteCategory::new(categories, favourites);
        let err = uc
            .execute(FavouriteCategoryCommand {
                user_id: UserId::generate(),
                category_id: category.id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreCategoryNotFound)
        ));
    }

    #[tokio::test]
    async fn favouriting_twice_is_not_an_error_and_does_not_duplicate() {
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Restaurant".to_string(),
            None,
            None,
            t0(),
        );
        let (db, categories, favourites) = build(vec![category.clone()]);
        let user_id = UserId::generate();
        let uc = FavouriteCategory::new(categories, favourites);
        let cmd = || FavouriteCategoryCommand {
            user_id,
            category_id: category.id,
        };

        uc.execute(cmd()).await.unwrap();
        uc.execute(cmd()).await.unwrap();

        assert_eq!(db.lock().unwrap().category_favourites.len(), 1);
    }

    #[tokio::test]
    async fn removes_an_existing_favourite() {
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Restaurant".to_string(),
            None,
            None,
            t0(),
        );
        let user_id = UserId::generate();
        let (db, _categories, favourites) = build(vec![category.clone()]);
        db.lock()
            .unwrap()
            .category_favourites
            .push((user_id, category.id));

        let uc = UnfavouriteCategory::new(favourites);
        uc.execute(UnfavouriteCategoryCommand {
            user_id,
            category_id: category.id,
        })
        .await
        .unwrap();

        assert!(db.lock().unwrap().category_favourites.is_empty());
    }

    #[tokio::test]
    async fn unfavouriting_an_unknown_category_is_not_an_error() {
        let (_db, _categories, favourites) = build(Vec::new());
        let uc = UnfavouriteCategory::new(favourites);
        uc.execute(UnfavouriteCategoryCommand {
            user_id: UserId::generate(),
            category_id: StoreCategoryId::generate(),
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn list_is_scoped_to_the_requesting_user() {
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Restaurant".to_string(),
            None,
            None,
            t0(),
        );
        let user_a = UserId::generate();
        let user_b = UserId::generate();
        let (db, _categories, favourites) = build(vec![category.clone()]);
        db.lock()
            .unwrap()
            .category_favourites
            .push((user_a, category.id));

        let uc = ListFavouriteCategories::new(favourites);
        assert_eq!(uc.execute(user_a).await.unwrap().len(), 1);
        assert_eq!(uc.execute(user_b).await.unwrap().len(), 0);
    }
}

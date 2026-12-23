//! User-owned private category management: create, list, get, update,
//! delete, and the merged assignable-categories read model.

use std::sync::Arc;

use kudicall_common::{Clock, MediaId, UserCategoryId, UserId};
use kudicall_domain::commerce::{
    CatalogCategory, ServiceRepository, UserCategory, UserCategoryRepository,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for creating a category.
#[derive(Debug)]
pub struct CreateUserCategoryCommand {
    /// Authenticated caller, who will own the category.
    pub user_id: UserId,
    /// Display name, unique within the caller's own categories.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Optional icon, a confirmed media id owned by the caller.
    pub icon_media_id: Option<MediaId>,
}

/// Creates a private category for the caller.
pub struct CreateUserCategory {
    repo: Arc<dyn UserCategoryRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateUserCategory {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn UserCategoryRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// Persist `cmd` as a new category and return it.
    ///
    /// # Errors
    /// - A duplicate `(user_id, name)` surfaces as
    ///   [`UseCaseError::Domain`]`(`[`DomainError::Storage`]`)` — the DB's
    ///   unique constraint is the authoritative guard, matching
    ///   `product_groups`'s existing convention for a per-owner-unique name.
    pub async fn execute(
        &self,
        cmd: CreateUserCategoryCommand,
    ) -> Result<UserCategory, UseCaseError> {
        let now = self.clock.now();
        let category = UserCategory::new(
            UserCategoryId::generate(),
            cmd.user_id,
            cmd.name,
            cmd.description,
            cmd.icon_media_id,
            now,
        );
        Ok(self.repo.create(&category).await?)
    }
}

/// Lists the caller's own private categories.
pub struct ListUserCategories {
    repo: Arc<dyn UserCategoryRepository>,
}

impl ListUserCategories {
    /// Build the query use case.
    pub fn new(repo: Arc<dyn UserCategoryRepository>) -> Self {
        Self { repo }
    }

    /// Return every category belonging to `user_id`.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<UserCategory>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
    }
}

/// Fetches one of the caller's own private categories.
pub struct GetUserCategory {
    repo: Arc<dyn UserCategoryRepository>,
}

impl GetUserCategory {
    /// Build the query use case.
    pub fn new(repo: Arc<dyn UserCategoryRepository>) -> Self {
        Self { repo }
    }

    /// Fetch category `id` scoped to `user_id`.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::UserCategoryNotFound`]`)`
    ///   if `id` doesn't exist or doesn't belong to `user_id`.
    pub async fn execute(
        &self,
        user_id: UserId,
        id: UserCategoryId,
    ) -> Result<UserCategory, UseCaseError> {
        self.repo
            .find_by_id(user_id, id)
            .await?
            .ok_or_else(|| DomainError::UserCategoryNotFound.into())
    }
}

/// A partial update to one of the caller's categories. `None` on any field
/// means "leave it unchanged"; `Some(v)` means "set it to `v`" (`Some(None)`
/// on `description`/`icon_media_id` clears the field).
#[derive(Debug)]
pub struct UpdateUserCategoryCommand {
    /// Authenticated caller.
    pub user_id: UserId,
    /// Which category to update.
    pub id: UserCategoryId,
    /// Replacement name.
    pub name: Option<String>,
    /// Replacement description; `Some(None)` clears it.
    pub description: Option<Option<String>>,
    /// Replacement icon; `Some(None)` clears it.
    pub icon_media_id: Option<Option<MediaId>>,
}

/// Merges a partial update onto one of the caller's own categories and
/// persists it.
pub struct UpdateUserCategory {
    repo: Arc<dyn UserCategoryRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateUserCategory {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn UserCategoryRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// Apply `cmd` to the caller's category and return the updated category.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::UserCategoryNotFound`]`)`
    ///   if `cmd.id` doesn't exist or doesn't belong to `cmd.user_id`.
    pub async fn execute(
        &self,
        cmd: UpdateUserCategoryCommand,
    ) -> Result<UserCategory, UseCaseError> {
        let mut category = self
            .repo
            .find_by_id(cmd.user_id, cmd.id)
            .await?
            .ok_or(DomainError::UserCategoryNotFound)?;

        if let Some(name) = cmd.name {
            category.name = name;
        }
        if let Some(description) = cmd.description {
            category.description = description;
        }
        if let Some(icon_media_id) = cmd.icon_media_id {
            category.icon_media_id = icon_media_id;
        }
        category.updated_at = self.clock.now();

        self.repo.save(&category).await?;
        Ok(category)
    }
}

/// Deletes one of the caller's own private categories.
pub struct DeleteUserCategory {
    repo: Arc<dyn UserCategoryRepository>,
}

impl DeleteUserCategory {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn UserCategoryRepository>) -> Self {
        Self { repo }
    }

    /// Delete category `id` belonging to `user_id`.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::UserCategoryNotFound`]`)`
    ///   if `id` doesn't exist or doesn't belong to `user_id`.
    pub async fn execute(&self, user_id: UserId, id: UserCategoryId) -> Result<(), UseCaseError> {
        Ok(self.repo.delete(user_id, id).await?)
    }
}

/// One category a user may assign, discriminating where it comes from. The
/// new stack keeps this distinction explicit end to end — legacy's
/// `get_assignable_categories` DTO left it implicit (a `category_type` field
/// only appeared on one side), which this deliberately does not repeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignableCategory {
    /// A shared, platform-managed category (D13).
    System(CatalogCategory),
    /// One of the caller's own private categories.
    Personal(UserCategory),
}

/// Lists every category the caller may assign: the shared platform taxonomy
/// plus the caller's own private categories.
pub struct ListAssignableCategories {
    services: Arc<dyn ServiceRepository>,
    user_categories: Arc<dyn UserCategoryRepository>,
}

impl ListAssignableCategories {
    /// Build the query use case over the shared-taxonomy read (via
    /// [`ServiceRepository::list_categories`], the existing read for D13's
    /// `catalog_categories` — not a new port) and the caller's own
    /// categories.
    pub fn new(
        services: Arc<dyn ServiceRepository>,
        user_categories: Arc<dyn UserCategoryRepository>,
    ) -> Self {
        Self {
            services,
            user_categories,
        }
    }

    /// Return the shared taxonomy (name order) followed by the caller's own
    /// categories (creation order).
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<AssignableCategory>, UseCaseError> {
        let system = self.services.list_categories().await?;
        let personal = self.user_categories.list_for_user(user_id).await?;
        Ok(system
            .into_iter()
            .map(AssignableCategory::System)
            .chain(personal.into_iter().map(AssignableCategory::Personal))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;

    use super::*;
    use crate::commerce::testing::{Db, InMemoryServiceRepository, InMemoryUserCategoryRepository};

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn repo() -> (Arc<dyn UserCategoryRepository>, Arc<Mutex<Db>>) {
        let db = Arc::new(Mutex::new(Db::default()));
        let repo: Arc<dyn UserCategoryRepository> =
            Arc::new(InMemoryUserCategoryRepository { db: db.clone() });
        (repo, db)
    }

    fn command(user_id: UserId) -> CreateUserCategoryCommand {
        CreateUserCategoryCommand {
            user_id,
            name: "Suppliers".to_string(),
            description: None,
            icon_media_id: None,
        }
    }

    #[tokio::test]
    async fn creates_and_returns_a_category_with_a_fresh_id() {
        let (repo, _db) = repo();
        let uc = CreateUserCategory::new(repo, Arc::new(TestClock::new(now())));
        let user_id = UserId::generate();

        let created = uc.execute(command(user_id)).await.unwrap();

        assert_eq!(created.user_id, user_id);
        assert_eq!(created.name, "Suppliers");
        assert_eq!(created.created_at, now());
    }

    #[tokio::test]
    async fn returns_only_the_calling_users_categories() {
        let (repo, _db) = repo();
        let create = CreateUserCategory::new(repo.clone(), Arc::new(TestClock::new(now())));
        let user_a = UserId::generate();
        let user_b = UserId::generate();
        create.execute(command(user_a)).await.unwrap();
        create.execute(command(user_b)).await.unwrap();

        let list = ListUserCategories::new(repo).execute(user_a).await.unwrap();

        assert_eq!(list.len(), 1);
        assert_eq!(list[0].user_id, user_a);
    }

    #[tokio::test]
    async fn getting_another_users_category_returns_not_found() {
        let (repo, _db) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let create = CreateUserCategory::new(repo.clone(), Arc::new(TestClock::new(now())));
        let existing = create.execute(command(owner)).await.unwrap();

        let err = GetUserCategory::new(repo)
            .execute(attacker, existing.id)
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::UserCategoryNotFound)
        ));
    }

    #[tokio::test]
    async fn partial_update_leaves_untouched_fields_exactly_as_they_were() {
        let (repo, _db) = repo();
        let user_id = UserId::generate();
        let create = CreateUserCategory::new(repo.clone(), Arc::new(TestClock::new(now())));
        let existing = create
            .execute(CreateUserCategoryCommand {
                user_id,
                name: "Suppliers".to_string(),
                description: Some("Original".to_string()),
                icon_media_id: None,
            })
            .await
            .unwrap();

        let uc = UpdateUserCategory::new(repo, Arc::new(TestClock::new(now())));
        let updated = uc
            .execute(UpdateUserCategoryCommand {
                user_id,
                id: existing.id,
                name: None,
                description: Some(Some("Updated".to_string())),
                icon_media_id: None,
            })
            .await
            .unwrap();

        assert_eq!(updated.name, "Suppliers");
        assert_eq!(updated.description.as_deref(), Some("Updated"));
    }

    #[tokio::test]
    async fn updating_another_users_category_returns_not_found() {
        let (repo, _db) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let create = CreateUserCategory::new(repo.clone(), Arc::new(TestClock::new(now())));
        let existing = create.execute(command(owner)).await.unwrap();

        let uc = UpdateUserCategory::new(repo, Arc::new(TestClock::new(now())));
        let err = uc
            .execute(UpdateUserCategoryCommand {
                user_id: attacker,
                id: existing.id,
                name: Some("Hijacked".to_string()),
                description: None,
                icon_media_id: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::UserCategoryNotFound)
        ));
    }

    #[tokio::test]
    async fn deleting_another_users_category_returns_not_found_not_silent_success() {
        let (repo, _db) = repo();
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let create = CreateUserCategory::new(repo.clone(), Arc::new(TestClock::new(now())));
        let existing = create.execute(command(owner)).await.unwrap();

        let err = DeleteUserCategory::new(repo.clone())
            .execute(attacker, existing.id)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::UserCategoryNotFound)
        ));

        let remaining = ListUserCategories::new(repo).execute(owner).await.unwrap();
        assert_eq!(remaining.len(), 1);
    }

    #[tokio::test]
    async fn assignable_categories_include_the_shared_taxonomy_and_the_callers_own() {
        let db = Arc::new(Mutex::new(Db::default()));
        let category = CatalogCategory {
            id: kudicall_common::CatalogCategoryId::generate(),
            name: "Electronics".to_string(),
            description: None,
            icon_media_id: None,
            is_active: true,
        };
        db.lock().unwrap().categories.push(category.clone());

        let services: Arc<dyn ServiceRepository> =
            Arc::new(InMemoryServiceRepository { db: db.clone() });
        let user_categories: Arc<dyn UserCategoryRepository> =
            Arc::new(InMemoryUserCategoryRepository { db: db.clone() });

        let user_id = UserId::generate();
        CreateUserCategory::new(user_categories.clone(), Arc::new(TestClock::new(now())))
            .execute(command(user_id))
            .await
            .unwrap();

        let list = ListAssignableCategories::new(services, user_categories)
            .execute(user_id)
            .await
            .unwrap();

        assert!(list
            .iter()
            .any(|c| matches!(c, AssignableCategory::System(c) if c.id == category.id)));
        assert!(list
            .iter()
            .any(|c| matches!(c, AssignableCategory::Personal(c) if c.user_id == user_id)));
    }
}

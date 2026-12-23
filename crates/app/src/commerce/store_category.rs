//! Store-taxonomy management: admin CRUD over the shared category list, plus
//! store-owner assignment and public discovery reads.

use std::sync::Arc;

use kudicall_common::{Clock, MediaId, StoreCategoryId, StoreId, UserId};
use kudicall_domain::commerce::{
    Store, StoreCategory, StoreCategoryRepository, StoreRepository, StoreStatus,
    StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

/// Input for creating a category. Admin-only — authorization happens at the
/// api layer (`AdminAuthorized<ManageStoreCategories>`), not here.
#[derive(Debug)]
pub struct CreateStoreCategoryCommand {
    /// Display name, globally unique.
    pub name: String,
    /// Optional explanatory text.
    pub description: Option<String>,
    /// Optional icon, a confirmed media id.
    pub icon_media_id: Option<MediaId>,
}

/// Creates a new store-taxonomy category.
pub struct CreateStoreCategory {
    categories: Arc<dyn StoreCategoryRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateStoreCategory {
    /// Build the use case over the given repository and clock.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { categories, clock }
    }

    /// Persist `cmd` as a new category and return it.
    pub async fn execute(
        &self,
        cmd: CreateStoreCategoryCommand,
    ) -> Result<StoreCategory, UseCaseError> {
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            cmd.name,
            cmd.description,
            cmd.icon_media_id,
            self.clock.now(),
        );
        Ok(self.categories.create(&category).await?)
    }
}

/// Input for updating a category. `None` on any field means "leave it
/// unchanged".
#[derive(Debug)]
pub struct UpdateStoreCategoryCommand {
    /// Which category to update.
    pub id: StoreCategoryId,
    /// Replacement name.
    pub name: Option<String>,
    /// Replacement description; `Some(None)` clears it.
    pub description: Option<Option<String>>,
    /// Replacement icon; `Some(None)` clears it.
    pub icon_media_id: Option<Option<MediaId>>,
    /// Replacement active flag.
    pub is_active: Option<bool>,
}

/// Updates a category. Admin-only.
pub struct UpdateStoreCategory {
    categories: Arc<dyn StoreCategoryRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateStoreCategory {
    /// Build the use case over the given repository and clock.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { categories, clock }
    }

    /// Apply `cmd` and return the updated category.
    ///
    /// # Errors
    /// - [`UseCaseError::Domain`]`(`[`DomainError::StoreCategoryNotFound`]`)`
    ///   if `cmd.id` doesn't exist.
    pub async fn execute(
        &self,
        cmd: UpdateStoreCategoryCommand,
    ) -> Result<StoreCategory, UseCaseError> {
        let mut category = self
            .categories
            .find_by_id(cmd.id)
            .await?
            .ok_or(DomainError::StoreCategoryNotFound)?;

        if let Some(name) = cmd.name {
            category.name = name;
        }
        if let Some(description) = cmd.description {
            category.description = description;
        }
        if let Some(icon_media_id) = cmd.icon_media_id {
            category.icon_media_id = icon_media_id;
        }
        if let Some(is_active) = cmd.is_active {
            category.is_active = is_active;
        }
        category.updated_at = self.clock.now();

        self.categories.save(&category).await?;
        Ok(category)
    }
}

/// Deletes a category. Admin-only. Assignments referencing it are dropped by
/// the DB's `ON DELETE CASCADE`.
pub struct DeleteStoreCategory {
    categories: Arc<dyn StoreCategoryRepository>,
}

impl DeleteStoreCategory {
    /// Build the use case over the given repository.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>) -> Self {
        Self { categories }
    }

    /// Delete category `id`.
    pub async fn execute(&self, id: StoreCategoryId) -> Result<(), UseCaseError> {
        Ok(self.categories.delete(id).await?)
    }
}

/// Lists every category, active or not — the admin management view.
pub struct ListAllStoreCategories {
    categories: Arc<dyn StoreCategoryRepository>,
}

impl ListAllStoreCategories {
    /// Build the query use case.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>) -> Self {
        Self { categories }
    }

    /// Return every category.
    pub async fn execute(&self) -> Result<Vec<StoreCategory>, UseCaseError> {
        Ok(self.categories.list_all().await?)
    }
}

/// Lists active categories — the picker list store owners and browse screens
/// see.
pub struct ListActiveStoreCategories {
    categories: Arc<dyn StoreCategoryRepository>,
}

impl ListActiveStoreCategories {
    /// Build the query use case.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>) -> Self {
        Self { categories }
    }

    /// Return every active category.
    pub async fn execute(&self) -> Result<Vec<StoreCategory>, UseCaseError> {
        Ok(self.categories.list_active().await?)
    }
}

/// Input for assigning or unassigning a store's category tag.
#[derive(Debug)]
pub struct SetStoreCategoryCommand {
    /// Authenticated caller, who must manage the store.
    pub actor_user_id: UserId,
    /// Store being tagged.
    pub store_id: StoreId,
    /// Category being assigned or removed.
    pub category_id: StoreCategoryId,
}

/// Tags a store with a category. Requires managing the store.
pub struct AssignStoreCategory {
    members: Arc<dyn StoreTeamMemberRepository>,
    categories: Arc<dyn StoreCategoryRepository>,
}

impl AssignStoreCategory {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        categories: Arc<dyn StoreCategoryRepository>,
    ) -> Self {
        Self {
            members,
            categories,
        }
    }

    /// Authorize and assign.
    pub async fn execute(&self, cmd: SetStoreCategoryCommand) -> Result<(), UseCaseError> {
        require_manager(&self.members, cmd.store_id, cmd.actor_user_id).await?;
        self.categories
            .assign(cmd.store_id, cmd.category_id)
            .await?;
        Ok(())
    }
}

/// Removes a store's category tag. Requires managing the store.
pub struct RemoveStoreCategory {
    members: Arc<dyn StoreTeamMemberRepository>,
    categories: Arc<dyn StoreCategoryRepository>,
}

impl RemoveStoreCategory {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        categories: Arc<dyn StoreCategoryRepository>,
    ) -> Self {
        Self {
            members,
            categories,
        }
    }

    /// Authorize and remove.
    pub async fn execute(&self, cmd: SetStoreCategoryCommand) -> Result<(), UseCaseError> {
        require_manager(&self.members, cmd.store_id, cmd.actor_user_id).await?;
        self.categories
            .unassign(cmd.store_id, cmd.category_id)
            .await?;
        Ok(())
    }
}

/// Lists the categories a store is tagged with. Public.
pub struct ListCategoriesForStore {
    categories: Arc<dyn StoreCategoryRepository>,
}

impl ListCategoriesForStore {
    /// Build the query use case.
    pub fn new(categories: Arc<dyn StoreCategoryRepository>) -> Self {
        Self { categories }
    }

    /// Return `store_id`'s categories.
    pub async fn execute(&self, store_id: StoreId) -> Result<Vec<StoreCategory>, UseCaseError> {
        Ok(self.categories.list_for_store(store_id).await?)
    }
}

/// Lists the active stores tagged with a category. Public discovery read —
/// filtered to [`StoreStatus::Active`], the same baseline visibility every
/// other new-stack browse endpoint applies. Does not replicate legacy's
/// separate KYC/vendor-agreement eligibility layer — that is call-routing
/// infrastructure with its own unscheduled port, out of scope here.
pub struct ListStoresForCategory {
    categories: Arc<dyn StoreCategoryRepository>,
    stores: Arc<dyn StoreRepository>,
}

impl ListStoresForCategory {
    /// Build the query use case over its ports.
    pub fn new(
        categories: Arc<dyn StoreCategoryRepository>,
        stores: Arc<dyn StoreRepository>,
    ) -> Self {
        Self { categories, stores }
    }

    /// Return the active stores tagged with `category_id`.
    pub async fn execute(&self, category_id: StoreCategoryId) -> Result<Vec<Store>, UseCaseError> {
        let ids = self
            .categories
            .list_stores_for_category(category_id)
            .await?;
        let mut stores = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(store) = self.stores.find_by_id(id).await? {
                if store.status == StoreStatus::Active {
                    stores.push(store);
                }
            }
        }
        Ok(stores)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryStoreCategoryRepository, InMemoryStoreRepository,
        InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::TestClock;
    use kudicall_domain::commerce::{DayHours, StoreHours, StoreTeamMember, TeamRole};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn closed_week() -> StoreHours {
        StoreHours::new(
            [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    fn categories(db: Arc<Mutex<Db>>) -> Arc<dyn StoreCategoryRepository> {
        Arc::new(InMemoryStoreCategoryRepository { db })
    }

    fn members(db: Arc<Mutex<Db>>) -> Arc<dyn StoreTeamMemberRepository> {
        Arc::new(InMemoryStoreTeamMemberRepository { db })
    }

    fn stores(db: Arc<Mutex<Db>>) -> Arc<dyn StoreRepository> {
        Arc::new(InMemoryStoreRepository { db })
    }

    #[tokio::test]
    async fn creates_and_returns_a_category_with_a_fresh_id() {
        let db = Arc::new(Mutex::new(Db::default()));
        let uc = CreateStoreCategory::new(categories(db), Arc::new(TestClock::new(now())));
        let created = uc
            .execute(CreateStoreCategoryCommand {
                name: "Restaurant".to_string(),
                description: None,
                icon_media_id: None,
            })
            .await
            .unwrap();
        assert_eq!(created.name, "Restaurant");
        assert!(created.is_active);
    }

    #[tokio::test]
    async fn updating_an_unknown_category_returns_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let uc = UpdateStoreCategory::new(categories(db), Arc::new(TestClock::new(now())));
        let err = uc
            .execute(UpdateStoreCategoryCommand {
                id: StoreCategoryId::generate(),
                name: None,
                description: None,
                icon_media_id: None,
                is_active: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreCategoryNotFound)
        ));
    }

    #[tokio::test]
    async fn a_non_manager_cannot_assign_a_category() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let store_id = StoreId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            owner,
            TeamRole::Owner,
            now(),
        ));
        let category =
            CreateStoreCategory::new(categories(db.clone()), Arc::new(TestClock::new(now())))
                .execute(CreateStoreCategoryCommand {
                    name: "Restaurant".to_string(),
                    description: None,
                    icon_media_id: None,
                })
                .await
                .unwrap();

        let uc = AssignStoreCategory::new(members(db.clone()), categories(db));
        let err = uc
            .execute(SetStoreCategoryCommand {
                actor_user_id: attacker,
                store_id,
                category_id: category.id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn owner_assigns_and_lists_a_category_for_their_store() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            owner,
            TeamRole::Owner,
            now(),
        ));
        let category =
            CreateStoreCategory::new(categories(db.clone()), Arc::new(TestClock::new(now())))
                .execute(CreateStoreCategoryCommand {
                    name: "Restaurant".to_string(),
                    description: None,
                    icon_media_id: None,
                })
                .await
                .unwrap();

        AssignStoreCategory::new(members(db.clone()), categories(db.clone()))
            .execute(SetStoreCategoryCommand {
                actor_user_id: owner,
                store_id,
                category_id: category.id,
            })
            .await
            .unwrap();

        let list = ListCategoriesForStore::new(categories(db))
            .execute(store_id)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, category.id);
    }

    #[tokio::test]
    async fn list_stores_for_category_excludes_a_suspended_store() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        db.lock()
            .unwrap()
            .stores
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner,
                "Suspended Diner".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Product,
                closed_week(),
                now(),
            ));
        {
            let mut db = db.lock().unwrap();
            let store = db.stores.iter_mut().find(|s| s.id == store_id).unwrap();
            store.status = StoreStatus::Suspended;
        }
        let category =
            CreateStoreCategory::new(categories(db.clone()), Arc::new(TestClock::new(now())))
                .execute(CreateStoreCategoryCommand {
                    name: "Restaurant".to_string(),
                    description: None,
                    icon_media_id: None,
                })
                .await
                .unwrap();
        categories(db.clone())
            .assign(store_id, category.id)
            .await
            .unwrap();

        let list = ListStoresForCategory::new(categories(db.clone()), stores(db))
            .execute(category.id)
            .await
            .unwrap();
        assert!(list.is_empty());
    }
}

//! Store-clone creation and hierarchy queries.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::commerce::{
    CommerceUnitOfWork, Store, StoreRepository, StoreStatus, StoreTeamMember, TeamRole,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// A canonical store-profile field explicitly overridden during cloning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneProfileField {
    /// The clone's display name.
    Name,
    /// The clone's description.
    Description,
}

/// Input for cloning a root store.
#[derive(Debug)]
pub struct CloneStoreCommand {
    /// The authenticated seller creating the clone.
    pub actor_user_id: UserId,
    /// The root store to clone.
    pub master_store_id: StoreId,
    /// Optional clone-specific display name.
    pub name: Option<String>,
    /// Optional clone-specific description.
    pub description: Option<String>,
}

/// The new clone, its root, and the profile fields explicitly overridden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneStoreResult {
    /// The newly created, independently identified store.
    pub clone_store: Store,
    /// The root store whose canonical profile was inherited.
    pub master_store: Store,
    /// Fields supplied by the caller instead of inherited/defaulted.
    pub overridden_fields: Vec<CloneProfileField>,
}

/// Creates a clone and its fresh owner membership atomically.
pub struct CloneStore {
    uow: Arc<dyn CommerceUnitOfWork>,
    clock: Arc<dyn Clock>,
}

impl CloneStore {
    /// Build the use case over the commerce transaction boundary and clock.
    pub fn new(uow: Arc<dyn CommerceUnitOfWork>, clock: Arc<dyn Clock>) -> Self {
        Self { uow, clock }
    }

    /// Create a store clone.
    ///
    /// # Transaction boundary
    ///
    /// The transaction locks and validates the current master row, then
    /// inserts only the clone's `stores`/`store_hours` rows and a fresh local
    /// `Owner` membership. No product, order, escrow, wallet, or ledger port is
    /// available to this use case, so financial relationships cannot be copied.
    ///
    /// # Errors
    ///
    /// - [`DomainError::StoreNotFound`] if the target store does not exist.
    /// - [`DomainError::NotAuthorizedForStore`] if the caller does not own it.
    /// - [`DomainError::StoreInactive`] if the master is suspended.
    /// - [`DomainError::StoreIsNotMaster`] if the target is itself a clone.
    pub async fn execute(&self, cmd: CloneStoreCommand) -> Result<CloneStoreResult, UseCaseError> {
        let mut tx = self.uow.begin().await?;
        let master_store = tx
            .find_store_for_update(cmd.master_store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;

        if master_store.owner_user_id != cmd.actor_user_id {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        if master_store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }

        let mut overridden_fields = Vec::with_capacity(2);
        if cmd.name.is_some() {
            overridden_fields.push(CloneProfileField::Name);
        }
        if cmd.description.is_some() {
            overridden_fields.push(CloneProfileField::Description);
        }

        let now = self.clock.now();
        let clone_store = Store::clone_from(
            &master_store,
            StoreId::generate(),
            cmd.actor_user_id,
            cmd.name,
            cmd.description,
            now,
        )?;
        let owner = StoreTeamMember::new(clone_store.id, cmd.actor_user_id, TeamRole::Owner, now);

        tx.create_store(&clone_store).await?;
        tx.add_team_member(&owner).await?;
        tx.commit().await?;

        Ok(CloneStoreResult {
            clone_store,
            master_store,
            overridden_fields,
        })
    }
}

/// Lists the authenticated owner's active clone stores.
pub struct ListMyCloneStores {
    stores: Arc<dyn StoreRepository>,
}

impl ListMyCloneStores {
    /// Build the query over the store repository.
    pub fn new(stores: Arc<dyn StoreRepository>) -> Self {
        Self { stores }
    }

    /// Return active clones owned by `owner_user_id`.
    pub async fn execute(&self, owner_user_id: UserId) -> Result<Vec<Store>, UseCaseError> {
        Ok(self.stores.list_clones_by_owner(owner_user_id).await?)
    }
}

/// Lists the authenticated owner's active root stores.
pub struct ListMyMasterStores {
    stores: Arc<dyn StoreRepository>,
}

impl ListMyMasterStores {
    /// Build the query over the store repository.
    pub fn new(stores: Arc<dyn StoreRepository>) -> Self {
        Self { stores }
    }

    /// Return active masters owned by `owner_user_id`.
    pub async fn execute(&self, owner_user_id: UserId) -> Result<Vec<Store>, UseCaseError> {
        Ok(self.stores.list_masters_by_owner(owner_user_id).await?)
    }
}

/// A root store and its active direct clones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreHierarchy {
    /// The owned root store.
    pub master_store: Store,
    /// Active stores cloned directly from the root.
    pub clone_stores: Vec<Store>,
}

/// Returns an owner-scoped store hierarchy.
pub struct GetStoreHierarchy {
    stores: Arc<dyn StoreRepository>,
}

impl GetStoreHierarchy {
    /// Build the query over the store repository.
    pub fn new(stores: Arc<dyn StoreRepository>) -> Self {
        Self { stores }
    }

    /// Return `master_store_id` and its active clones for its owner.
    ///
    /// # Errors
    ///
    /// Returns the same ownership/status/hierarchy errors as [`CloneStore`].
    pub async fn execute(
        &self,
        actor_user_id: UserId,
        master_store_id: StoreId,
    ) -> Result<StoreHierarchy, UseCaseError> {
        let master_store = self
            .stores
            .find_by_id(master_store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        if master_store.owner_user_id != actor_user_id {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        if master_store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }
        if !master_store.is_master() {
            return Err(DomainError::StoreIsNotMaster.into());
        }

        let clone_stores = self.stores.list_clones_by_master(master_store_id).await?;
        Ok(StoreHierarchy {
            master_store,
            clone_stores,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryCommerceUnitOfWork, InMemoryStoreRepository};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{Currency, LedgerAccountId, LedgerTransactionId, Money, OrderId};
    use kudicall_domain::commerce::{DayHours, Order, StoreHours, StoreType};
    use kudicall_domain::wallet::entity::LedgerAccount;
    use rust_decimal::Decimal;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn hours() -> StoreHours {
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

    fn master(owner: UserId) -> Store {
        Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            Some("Fine textiles".to_string()),
            StoreType::Product,
            hours(),
            now(),
        )
    }

    fn clone_uc(db: Arc<Mutex<Db>>) -> CloneStore {
        CloneStore::new(
            Arc::new(InMemoryCommerceUnitOfWork { db }),
            Arc::new(kudicall_common::TestClock::new(now())),
        )
    }

    #[tokio::test]
    async fn creates_fresh_store_and_owner_rows_only() {
        let owner = UserId::generate();
        let master = master(owner);
        let buyer = UserId::generate();
        let existing_order = Order::new(
            OrderId::generate(),
            buyer,
            master.id,
            Vec::new(),
            Money::new(Decimal::ZERO, Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            now(),
        );
        let wallet = LedgerAccount::user_wallet(LedgerAccountId::generate(), owner, Currency::Ngn);
        let wallet_id = wallet.id();
        let mut seeded = Db {
            stores: vec![master.clone()],
            orders: vec![existing_order.clone()],
            ..Default::default()
        };
        seeded.with_account(
            wallet,
            Money::new(Decimal::new(10_000, 0), Currency::Ngn).unwrap(),
        );
        let db = Arc::new(Mutex::new(seeded));

        let result = clone_uc(db.clone())
            .execute(CloneStoreCommand {
                actor_user_id: owner,
                master_store_id: master.id,
                name: None,
                description: None,
            })
            .await
            .unwrap();

        let stored = db.lock().unwrap();
        assert_ne!(result.clone_store.id, master.id);
        assert_eq!(result.clone_store.master_store_id, Some(master.id));
        assert_eq!(stored.stores.len(), 2);
        assert_eq!(stored.team_members.len(), 1);
        assert_eq!(stored.team_members[0].store_id, result.clone_store.id);
        assert_eq!(stored.orders, vec![existing_order]);
        assert!(stored
            .orders
            .iter()
            .all(|order| order.store_id != result.clone_store.id));
        assert_eq!(stored.accounts.len(), 1);
        assert!(stored.accounts.contains_key(&wallet_id));
        assert!(stored.transactions.is_empty());
    }

    #[tokio::test]
    async fn rejects_a_non_owner_without_writing() {
        let owner = UserId::generate();
        let master = master(owner);
        let db = Arc::new(Mutex::new(Db {
            stores: vec![master.clone()],
            ..Default::default()
        }));

        let error = clone_uc(db.clone())
            .execute(CloneStoreCommand {
                actor_user_id: UserId::generate(),
                master_store_id: master.id,
                name: None,
                description: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
        assert_eq!(db.lock().unwrap().stores.len(), 1);
    }

    #[tokio::test]
    async fn rejects_a_suspended_master_and_a_clone_master() {
        let owner = UserId::generate();
        let mut suspended = master(owner);
        suspended.status = StoreStatus::Suspended;
        let db = Arc::new(Mutex::new(Db {
            stores: vec![suspended.clone()],
            ..Default::default()
        }));
        let error = clone_uc(db)
            .execute(CloneStoreCommand {
                actor_user_id: owner,
                master_store_id: suspended.id,
                name: None,
                description: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::StoreInactive)
        ));

        let root = master(owner);
        let clone =
            Store::clone_from(&root, StoreId::generate(), owner, None, None, now()).unwrap();
        let db = Arc::new(Mutex::new(Db {
            stores: vec![root, clone.clone()],
            ..Default::default()
        }));
        let error = clone_uc(db)
            .execute(CloneStoreCommand {
                actor_user_id: owner,
                master_store_id: clone.id,
                name: None,
                description: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::StoreIsNotMaster)
        ));
    }

    #[tokio::test]
    async fn list_and_hierarchy_queries_are_owner_scoped() {
        let owner = UserId::generate();
        let root = master(owner);
        let clone = Store::clone_from(
            &root,
            StoreId::generate(),
            owner,
            Some("Lekki Branch".to_string()),
            None,
            now(),
        )
        .unwrap();
        let db = Arc::new(Mutex::new(Db {
            stores: vec![root.clone(), clone.clone()],
            ..Default::default()
        }));
        let repo: Arc<dyn StoreRepository> = Arc::new(InMemoryStoreRepository { db });

        assert_eq!(
            ListMyMasterStores::new(repo.clone())
                .execute(owner)
                .await
                .unwrap(),
            vec![root.clone()]
        );
        assert_eq!(
            ListMyCloneStores::new(repo.clone())
                .execute(owner)
                .await
                .unwrap(),
            vec![clone.clone()]
        );
        let hierarchy = GetStoreHierarchy::new(repo.clone())
            .execute(owner, root.id)
            .await
            .unwrap();
        assert_eq!(hierarchy.master_store, root);
        assert_eq!(hierarchy.clone_stores, vec![clone]);

        let error = GetStoreHierarchy::new(repo)
            .execute(UserId::generate(), hierarchy.master_store.id)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

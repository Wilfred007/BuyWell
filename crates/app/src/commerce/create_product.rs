//! [`CreateProduct`]: list a new product in a store.

use std::sync::Arc;

use kudicall_common::{Clock, Money, ProductId, StoreId, UserId};
use kudicall_domain::commerce::{
    Price, Product, ProductRepository, StoreRepository, StoreStatus, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::ActivityActionType;

use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// Input for creating a product.
#[derive(Debug)]
pub struct CreateProductCommand {
    /// The caller — must be an `Owner`/`Manager` of the store.
    pub actor_user_id: UserId,
    /// The store the product belongs to.
    pub store_id: StoreId,
    /// The product's display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The listing price. Validated positive by [`Price::new`].
    pub price: Money,
}

/// Creates a product. Requires the caller to be an `Owner`/`Manager` of an
/// `Active` store.
pub struct CreateProduct {
    stores: Arc<dyn StoreRepository>,
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    clock: Arc<dyn Clock>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl CreateProduct {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        stores: Arc<dyn StoreRepository>,
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            stores,
            members,
            products,
            clock,
            activity: None,
        }
    }

    /// Also record an `ItemListed` activity event for the actor.
    /// Additive and optional so existing callers/tests are unaffected
    /// until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// # Errors
    /// - [`DomainError::StoreNotFound`] if `cmd.store_id` doesn't exist.
    /// - [`DomainError::StoreInactive`] if the store is `Suspended`.
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not an
    ///   `Owner`/`Manager` of the store.
    /// - [`DomainError::NonPositivePrice`] if `cmd.price` is zero or negative.
    pub async fn execute(&self, cmd: CreateProductCommand) -> Result<Product, UseCaseError> {
        let store = self
            .stores
            .find_by_id(cmd.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        if store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }
        let membership = self.members.find(cmd.store_id, cmd.actor_user_id).await?;
        let allowed = membership
            .map(|m| m.role.can_manage_products())
            .unwrap_or(false);
        if !allowed {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let price = Price::new(cmd.price)?;
        let product = Product::new(
            ProductId::generate(),
            cmd.store_id,
            cmd.name,
            cmd.description,
            price,
            self.clock.now(),
        );
        self.products.save(&product).await?;

        if let Some(activity) = &self.activity {
            activity
                .record(cmd.actor_user_id, ActivityActionType::ItemListed)
                .await;
        }

        Ok(product)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductRepository, InMemoryStoreRepository, InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{Currency, TestClock};
    use kudicall_domain::commerce::{
        DayHours, Store, StoreHours, StoreTeamMember, StoreType, TeamRole,
    };
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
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

    fn seed_active_store(db: &Arc<Mutex<Db>>, owner: UserId) -> StoreId {
        let store = Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            t0(),
        );
        let id = store.id;
        let mut d = db.lock().unwrap();
        d.stores.push(store);
        d.team_members
            .push(StoreTeamMember::new(id, owner, TeamRole::Owner, t0()));
        id
    }

    fn uc(db: Arc<Mutex<Db>>) -> CreateProduct {
        CreateProduct::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn owner_can_create_a_product() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_active_store(&db, owner);
        let product = uc(db)
            .execute(CreateProductCommand {
                actor_user_id: owner,
                store_id,
                name: "Ankara fabric, 6 yards".to_string(),
                description: None,
                price: Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap();
        assert_eq!(product.store_id, store_id);
        assert!(product.is_active);
    }

    #[tokio::test]
    async fn a_non_member_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_active_store(&db, owner);
        let err = uc(db)
            .execute(CreateProductCommand {
                actor_user_id: UserId::generate(),
                store_id,
                name: "X".to_string(),
                description: None,
                price: Money::new(dec!(1.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn a_zero_price_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_active_store(&db, owner);
        let err = uc(db)
            .execute(CreateProductCommand {
                actor_user_id: owner,
                store_id,
                name: "Free thing".to_string(),
                description: None,
                price: Money::new(dec!(0.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NonPositivePrice)
        ));
    }

    #[tokio::test]
    async fn a_suspended_store_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let store_id = seed_active_store(&db, owner);
        db.lock().unwrap().stores[0].status = StoreStatus::Suspended;
        let err = uc(db)
            .execute(CreateProductCommand {
                actor_user_id: owner,
                store_id,
                name: "X".to_string(),
                description: None,
                price: Money::new(dec!(1.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreInactive)
        ));
    }

    #[tokio::test]
    async fn an_unknown_store_is_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let err = uc(db)
            .execute(CreateProductCommand {
                actor_user_id: UserId::generate(),
                store_id: StoreId::generate(),
                name: "X".to_string(),
                description: None,
                price: Money::new(dec!(1.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreNotFound)
        ));
    }
}

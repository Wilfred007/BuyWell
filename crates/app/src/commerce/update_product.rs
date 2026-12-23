//! [`UpdateProduct`]: change an existing product's name, description, or price.

use std::sync::Arc;

use kudicall_common::{Clock, Money, ProductId, UserId};
use kudicall_domain::commerce::{
    Price, Product, ProductRepository, StoreRepository, StoreStatus, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for updating a product. `None` on an optional field means "leave
/// unchanged" — `description` is `Option<Option<String>>` so that clearing an
/// existing description (`Some(None)`) is distinguishable from not touching
/// it (`None`).
#[derive(Debug)]
pub struct UpdateProductCommand {
    /// The caller — must be an `Owner`/`Manager` of the product's store.
    pub actor_user_id: UserId,
    /// The product to update.
    pub product_id: ProductId,
    /// New name, if changing.
    pub name: Option<String>,
    /// New description, if changing (`Some(None)` clears it).
    pub description: Option<Option<String>>,
    /// New price, if changing. Validated positive by [`Price::new`].
    pub price: Option<Money>,
}

/// Updates a product. Requires the caller to be an `Owner`/`Manager` of an
/// `Active` store, and the product to currently be `is_active`.
pub struct UpdateProduct {
    stores: Arc<dyn StoreRepository>,
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateProduct {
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
        }
    }

    /// # Errors
    /// - [`DomainError::ProductNotFound`] if `cmd.product_id` doesn't exist.
    /// - [`DomainError::ProductInactive`] if the product is deactivated.
    /// - [`DomainError::StoreInactive`] if the store is `Suspended`.
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not an
    ///   `Owner`/`Manager` of the store.
    /// - [`DomainError::NonPositivePrice`] if a supplied `cmd.price` is zero
    ///   or negative.
    pub async fn execute(&self, cmd: UpdateProductCommand) -> Result<Product, UseCaseError> {
        let mut product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if !product.is_active {
            return Err(DomainError::ProductInactive.into());
        }
        let store = self
            .stores
            .find_by_id(product.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        if store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }
        let membership = self
            .members
            .find(product.store_id, cmd.actor_user_id)
            .await?;
        let allowed = membership
            .map(|m| m.role.can_manage_products())
            .unwrap_or(false);
        if !allowed {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        if let Some(name) = cmd.name {
            product.name = name;
        }
        if let Some(description) = cmd.description {
            product.description = description;
        }
        if let Some(price) = cmd.price {
            product.price = Price::new(price)?;
        }
        product.updated_at = self.clock.now();

        self.products.save(&product).await?;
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
    use kudicall_common::{Currency, StoreId, TestClock};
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

    fn seed(db: &Arc<Mutex<Db>>, owner: UserId, price: Money) -> ProductId {
        let store = Store::new(
            StoreId::generate(),
            owner,
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            t0(),
        );
        let store_id = store.id;
        let product = Product::new(
            ProductId::generate(),
            store_id,
            "Ankara fabric".to_string(),
            None,
            Price::new(price).unwrap(),
            t0(),
        );
        let product_id = product.id;
        let mut d = db.lock().unwrap();
        d.stores.push(store);
        d.team_members
            .push(StoreTeamMember::new(store_id, owner, TeamRole::Owner, t0()));
        d.products.push(product);
        product_id
    }

    fn uc(db: Arc<Mutex<Db>>) -> UpdateProduct {
        UpdateProduct::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn owner_can_update_the_price() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let product_id = seed(
            &db,
            owner,
            Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
        );
        let updated = uc(db)
            .execute(UpdateProductCommand {
                actor_user_id: owner,
                product_id,
                name: None,
                description: None,
                price: Some(Money::new(dec!(3000.00), Currency::Ngn).unwrap()),
            })
            .await
            .unwrap();
        assert_eq!(updated.price.money().amount(), dec!(3000.00));
    }

    #[tokio::test]
    async fn an_inactive_product_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let product_id = seed(
            &db,
            owner,
            Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
        );
        db.lock().unwrap().products[0].is_active = false;
        let err = uc(db)
            .execute(UpdateProductCommand {
                actor_user_id: owner,
                product_id,
                name: None,
                description: None,
                price: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductInactive)
        ));
    }
}

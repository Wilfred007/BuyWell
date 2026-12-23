//! [`DeactivateProduct`]: soft-delist a product.

use std::sync::Arc;

use kudicall_common::{Clock, ProductId, UserId};
use kudicall_domain::commerce::{Product, ProductRepository, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Input for deactivating a product.
#[derive(Debug)]
pub struct DeactivateProductCommand {
    /// The caller — must be an `Owner`/`Manager` of the product's store.
    pub actor_user_id: UserId,
    /// The product to deactivate.
    pub product_id: ProductId,
}

/// Deactivates a product (`is_active = false`). Does **not** require the
/// store to be `Active` — delisting must still work on a `Suspended` store
/// (see `artifacts/plans/2026-08-16-commerce-store-product-b-app.md`'s Task 4
/// design note).
pub struct DeactivateProduct {
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
    clock: Arc<dyn Clock>,
}

impl DeactivateProduct {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            products,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::ProductNotFound`] if `cmd.product_id` doesn't exist.
    /// - [`DomainError::NotAuthorizedForStore`] if the caller is not an
    ///   `Owner`/`Manager` of the product's store.
    pub async fn execute(&self, cmd: DeactivateProductCommand) -> Result<Product, UseCaseError> {
        let mut product = self
            .products
            .find_by_id(cmd.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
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

        product.is_active = false;
        product.updated_at = self.clock.now();
        self.products.save(&product).await?;
        Ok(product)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductRepository, InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, StoreTeamMember, TeamRole};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seed(db: &Arc<Mutex<Db>>, owner: UserId) -> (StoreId, ProductId) {
        let store_id = StoreId::generate();
        let price = Price::new(Money::new(dec!(2500.00), Currency::Ngn).unwrap()).unwrap();
        let product = Product::new(
            ProductId::generate(),
            store_id,
            "Ankara fabric".to_string(),
            None,
            price,
            t0(),
        );
        let product_id = product.id;
        let mut d = db.lock().unwrap();
        d.team_members
            .push(StoreTeamMember::new(store_id, owner, TeamRole::Owner, t0()));
        d.products.push(product);
        (store_id, product_id)
    }

    fn uc(db: Arc<Mutex<Db>>) -> DeactivateProduct {
        DeactivateProduct::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db: db.clone() }),
            Arc::new(TestClock::new(t0())),
        )
    }

    #[tokio::test]
    async fn owner_can_deactivate() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let (_store_id, product_id) = seed(&db, owner);
        let product = uc(db)
            .execute(DeactivateProductCommand {
                actor_user_id: owner,
                product_id,
            })
            .await
            .unwrap();
        assert!(!product.is_active);
    }

    #[tokio::test]
    async fn a_non_member_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let owner = UserId::generate();
        let (_store_id, product_id) = seed(&db, owner);
        let err = uc(db)
            .execute(DeactivateProductCommand {
                actor_user_id: UserId::generate(),
                product_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn an_unknown_product_is_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let err = uc(db)
            .execute(DeactivateProductCommand {
                actor_user_id: UserId::generate(),
                product_id: ProductId::generate(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ProductNotFound)
        ));
    }
}

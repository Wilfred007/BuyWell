//! [`ListStoreProducts`]: list a store's products, visibility-scoped.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{Product, ProductRepository, StoreTeamMemberRepository};

use crate::error::UseCaseError;

/// Input for listing a store's products.
#[derive(Debug)]
pub struct ListStoreProductsCommand {
    /// The caller.
    pub requester_user_id: UserId,
    /// The store to list.
    pub store_id: StoreId,
}

/// Lists a store's products. A team member of the store (any role) sees
/// every product, active or not; anyone else sees only `is_active` ones —
/// a seller needs to find and reactivate their own delisted product, a
/// stranger does not (spec §4).
pub struct ListStoreProducts {
    members: Arc<dyn StoreTeamMemberRepository>,
    products: Arc<dyn ProductRepository>,
}

impl ListStoreProducts {
    /// Build the use case over the given repositories.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        products: Arc<dyn ProductRepository>,
    ) -> Self {
        Self { members, products }
    }

    /// Never errors on an unknown store — an empty product list and a store
    /// with no products look the same from here; `GetStore` is what 404s on
    /// a missing store.
    pub async fn execute(
        &self,
        cmd: ListStoreProductsCommand,
    ) -> Result<Vec<Product>, UseCaseError> {
        let products = self.products.list_by_store(cmd.store_id).await?;
        let is_member = self
            .members
            .find(cmd.store_id, cmd.requester_user_id)
            .await?
            .is_some();
        if is_member {
            Ok(products)
        } else {
            Ok(products.into_iter().filter(|p| p.is_active).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductRepository, InMemoryStoreTeamMemberRepository,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, ProductId};
    use kudicall_domain::commerce::{Price, StoreTeamMember, TeamRole};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seed(db: &Arc<Mutex<Db>>, store_id: StoreId, owner: UserId) {
        let price = Price::new(Money::new(dec!(1.00), Currency::Ngn).unwrap()).unwrap();
        let mut active = Product::new(
            ProductId::generate(),
            store_id,
            "Active".to_string(),
            None,
            price,
            t0(),
        );
        active.is_active = true;
        let mut inactive = Product::new(
            ProductId::generate(),
            store_id,
            "Inactive".to_string(),
            None,
            price,
            t0(),
        );
        inactive.is_active = false;
        let mut d = db.lock().unwrap();
        d.products.push(active);
        d.products.push(inactive);
        d.team_members
            .push(StoreTeamMember::new(store_id, owner, TeamRole::Owner, t0()));
    }

    fn uc(db: Arc<Mutex<Db>>) -> ListStoreProducts {
        ListStoreProducts::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db }),
        )
    }

    #[tokio::test]
    async fn a_member_sees_every_product() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        seed(&db, store_id, owner);
        let products = uc(db)
            .execute(ListStoreProductsCommand {
                requester_user_id: owner,
                store_id,
            })
            .await
            .unwrap();
        assert_eq!(products.len(), 2);
    }

    #[tokio::test]
    async fn a_stranger_sees_only_active_products() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store_id = StoreId::generate();
        let owner = UserId::generate();
        seed(&db, store_id, owner);
        let products = uc(db)
            .execute(ListStoreProductsCommand {
                requester_user_id: UserId::generate(),
                store_id,
            })
            .await
            .unwrap();
        assert_eq!(products.len(), 1);
        assert!(products[0].is_active);
    }
}

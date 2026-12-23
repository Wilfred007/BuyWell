//! [`ListStoreOrders`]: a seller's order queue for one store.

use std::sync::Arc;

use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{OrderCursor, OrderRepository, StoreTeamMemberRepository};
use kudicall_domain::error::DomainError;

use crate::commerce::order_page::{into_page, page_size, OrderSummaryPage};
use crate::error::UseCaseError;

/// Input for listing a store's orders.
#[derive(Debug)]
pub struct ListStoreOrdersCommand {
    /// The acting user — must hold some team role on the store (any role;
    /// even `Staff` may view the order queue, unlike managing products).
    pub actor: UserId,
    /// The store whose orders are being listed.
    pub store_id: StoreId,
    /// Only orders placed by this buyer.
    pub buyer: Option<UserId>,
    /// Continue after this row; `None` for the first page.
    pub after: Option<OrderCursor>,
    /// Rows wanted; clamped to the allowed range, defaulted when `None`.
    pub limit: Option<u32>,
}

/// Lists every order placed against a store. Resource-scoped: the actor must
/// be a member of the store, any role.
pub struct ListStoreOrders {
    orders: Arc<dyn OrderRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
}

impl ListStoreOrders {
    /// Build the use case.
    pub fn new(
        orders: Arc<dyn OrderRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
    ) -> Self {
        Self {
            orders,
            team_members,
        }
    }

    /// One page of `cmd.store_id`'s orders, newest first.
    ///
    /// # Errors
    /// [`DomainError::NotAuthorizedForStore`] if the actor is not a member
    /// of the store.
    pub async fn execute(
        &self,
        cmd: ListStoreOrdersCommand,
    ) -> Result<OrderSummaryPage, UseCaseError> {
        let membership = self.team_members.find(cmd.store_id, cmd.actor).await?;
        if membership.is_none() {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        let size = page_size(cmd.limit);
        let rows = self
            .orders
            .list_summaries_for_store(cmd.store_id, cmd.buyer, cmd.after, size + 1)
            .await?;
        Ok(into_page(rows, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryOrderRepository, InMemoryStoreTeamMemberRepository,
    };
    use chrono::TimeZone;
    use kudicall_common::{Currency, LedgerTransactionId, Money, OrderId, UserId};
    use kudicall_domain::commerce::{Order, StoreTeamMember};
    use rust_decimal::dec;
    use std::sync::{Arc, Mutex};

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn order(store: StoreId) -> Order {
        Order::new(
            OrderId::generate(),
            UserId::generate(),
            store,
            vec![],
            Money::new(dec!(0.00), Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            now(),
        )
    }

    fn uc(db: Arc<Mutex<Db>>) -> ListStoreOrders {
        ListStoreOrders::new(
            Arc::new(InMemoryOrderRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db }),
        )
    }

    #[tokio::test]
    async fn a_member_sees_the_stores_orders() {
        let db = Arc::new(Mutex::new(Db::default()));
        let (store, actor) = (StoreId::generate(), UserId::generate());
        {
            let mut db = db.lock().unwrap();
            db.orders.push(order(store));
            db.team_members.push(StoreTeamMember {
                store_id: store,
                user_id: actor,
                role: kudicall_domain::commerce::TeamRole::Staff,
                created_at: now(),
            });
        }

        let orders = uc(db)
            .execute(ListStoreOrdersCommand {
                actor,
                store_id: store,
                buyer: None,
                after: None,
                limit: None,
            })
            .await
            .unwrap();
        assert_eq!(orders.orders.len(), 1);
    }

    #[tokio::test]
    async fn a_non_member_is_refused() {
        let db = Arc::new(Mutex::new(Db::default()));
        let store = StoreId::generate();
        db.lock().unwrap().orders.push(order(store));

        let err = uc(db)
            .execute(ListStoreOrdersCommand {
                actor: UserId::generate(),
                store_id: store,
                buyer: None,
                after: None,
                limit: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

//! [`ListMyOrders`]: the buyer's own order history, one page at a time.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::commerce::{OrderCursor, OrderRepository};

use crate::commerce::order_page::{into_page, page_size, OrderSummaryPage};
use crate::error::UseCaseError;

/// Input for one page of a buyer's orders.
#[derive(Debug, Clone)]
pub struct ListMyOrdersCommand {
    /// The acting buyer. Only their own orders are ever returned.
    pub buyer: UserId,
    /// Only orders placed with stores this user owns.
    pub store_owner: Option<UserId>,
    /// Continue after this row; `None` for the first page.
    pub after: Option<OrderCursor>,
    /// Rows wanted; clamped to the allowed range, defaulted when `None`.
    pub limit: Option<u32>,
}

/// Lists the caller's own orders, newest first.
pub struct ListMyOrders {
    orders: Arc<dyn OrderRepository>,
}

impl ListMyOrders {
    /// Build the use case.
    pub fn new(orders: Arc<dyn OrderRepository>) -> Self {
        Self { orders }
    }

    /// One page of `cmd.buyer`'s orders. The store-owner filter is applied
    /// before paging, so every page but the last is full.
    pub async fn execute(
        &self,
        cmd: ListMyOrdersCommand,
    ) -> Result<OrderSummaryPage, UseCaseError> {
        let size = page_size(cmd.limit);
        let rows = self
            .orders
            .list_summaries_for_buyer(cmd.buyer, cmd.store_owner, cmd.after, size + 1)
            .await?;
        Ok(into_page(rows, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryOrderRepository};
    use chrono::{Duration, TimeZone};
    use kudicall_common::{Currency, LedgerTransactionId, Money, OrderId, StoreId};
    use kudicall_domain::commerce::Order;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn order_at(buyer: UserId, store: StoreId, minutes: i64) -> Order {
        Order::new(
            OrderId::generate(),
            buyer,
            store,
            vec![],
            Money::new(dec!(0.00), Currency::Ngn).unwrap(),
            LedgerTransactionId::generate(),
            chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap() + Duration::minutes(minutes),
        )
    }

    fn uc(db: Arc<Mutex<Db>>) -> ListMyOrders {
        ListMyOrders::new(Arc::new(InMemoryOrderRepository { db }))
    }

    fn cmd(buyer: UserId, limit: Option<u32>, after: Option<OrderCursor>) -> ListMyOrdersCommand {
        ListMyOrdersCommand {
            buyer,
            store_owner: None,
            after,
            limit,
        }
    }

    #[tokio::test]
    async fn pages_are_newest_first_and_the_cursor_continues_without_overlap() {
        let db = Arc::new(Mutex::new(Db::default()));
        let (buyer, store) = (UserId::generate(), StoreId::generate());
        db.lock()
            .unwrap()
            .orders
            .extend((0..5).map(|m| order_at(buyer, store, m)));

        let uc = uc(db);
        let first = uc.execute(cmd(buyer, Some(2), None)).await.unwrap();
        assert_eq!(first.orders.len(), 2);
        assert!(first.next_cursor.is_some());

        let second = uc
            .execute(cmd(buyer, Some(2), first.next_cursor))
            .await
            .unwrap();
        let third = uc
            .execute(cmd(buyer, Some(2), second.next_cursor))
            .await
            .unwrap();
        assert_eq!(second.orders.len(), 2);
        assert_eq!(third.orders.len(), 1);
        assert!(third.next_cursor.is_none(), "the last page has no cursor");

        let times: Vec<_> = [first, second, third]
            .into_iter()
            .flat_map(|p| p.orders)
            .map(|o| o.created_at)
            .collect();
        assert!(
            times.windows(2).all(|w| w[0] > w[1]),
            "strictly newest first"
        );
        assert_eq!(times.len(), 5);
    }

    #[tokio::test]
    async fn an_exactly_full_last_page_has_no_next_cursor() {
        let db = Arc::new(Mutex::new(Db::default()));
        let (buyer, store) = (UserId::generate(), StoreId::generate());
        db.lock()
            .unwrap()
            .orders
            .extend((0..4).map(|m| order_at(buyer, store, m)));

        let page = uc(db).execute(cmd(buyer, Some(4), None)).await.unwrap();
        assert_eq!(page.orders.len(), 4);
        assert!(page.next_cursor.is_none());
    }

    #[tokio::test]
    async fn only_the_callers_own_orders_are_returned() {
        let db = Arc::new(Mutex::new(Db::default()));
        let (me, other, store) = (UserId::generate(), UserId::generate(), StoreId::generate());
        {
            let mut db = db.lock().unwrap();
            db.orders.push(order_at(me, store, 0));
            db.orders.push(order_at(other, store, 1));
        }
        let page = uc(db).execute(cmd(me, None, None)).await.unwrap();
        assert_eq!(page.orders.len(), 1);
        assert_eq!(page.orders[0].buyer.id, me);
    }
}

//! The [`OrderRepository`] port: read-only order lookups.
//!
//! Order *writes* (create, status transitions) go through
//! [`crate::commerce::port::OrderTx`], not this trait — every write to an
//! order is paired with a ledger movement in the same transaction (spec §3).

use kudicall_common::{OrderId, StoreId, UserId};

use crate::commerce::entity::{
    Order, OrderCursor, OrderDetailContext, OrderStatusEntry, OrderSummary,
};
use crate::error::DomainError;

/// Read-only order lookups.
#[async_trait::async_trait]
pub trait OrderRepository: Send + Sync {
    /// Find an order by id.
    async fn find_by_id(&self, id: OrderId) -> Result<Option<Order>, DomainError>;

    /// One page of the buyer's own orders, newest first.
    ///
    /// `store_owner` limits it to orders placed with stores that user owns.
    /// `after` continues from a previous page's last row. The filter is applied
    /// before paging, so a page is never short because rows were filtered out
    /// of it. Returns at most `limit` rows.
    async fn list_summaries_for_buyer(
        &self,
        buyer: UserId,
        store_owner: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError>;

    /// One page of a store's orders, newest first.
    ///
    /// `buyer` limits it to orders that user placed. `after` and `limit`
    /// behave as in [`Self::list_summaries_for_buyer`].
    async fn list_summaries_for_store(
        &self,
        store: StoreId,
        buyer: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError>;

    /// The transitions the order went through, oldest first. Empty only for
    /// an id that does not exist.
    async fn status_history(&self, order: OrderId) -> Result<Vec<OrderStatusEntry>, DomainError>;

    /// The store name, buyer and item images the detail screen shows for an
    /// order. `None` only for an id that does not exist.
    async fn detail_context(
        &self,
        order: OrderId,
    ) -> Result<Option<OrderDetailContext>, DomainError>;
}

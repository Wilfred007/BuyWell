//! Read models for orders: [`OrderSummary`], the compact row a list screen
//! needs, [`OrderCursor`], the keyset position between two pages, and
//! [`OrderDetailContext`], what an order's detail screen needs beyond the
//! order itself.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use kudicall_common::{Money, OrderId, OrderItemId, StoreId, UserId};

use crate::commerce::value_object::OrderStatus;

/// Who placed an order, as much of them as a store's order queue shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderBuyer {
    /// The buyer's user id.
    pub id: UserId,
    /// Their profile first name, if set.
    pub first_name: Option<String>,
    /// Their profile last name, if set.
    pub last_name: Option<String>,
    /// Their profile image id, if set. An id, not a URL, like every other
    /// profile response.
    pub profile_image_id: Option<String>,
}

/// One row of an order list: enough to render the row and open the order,
/// deliberately nothing that needs a second query per row (no delivery
/// details, no line items, no history).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderSummary {
    /// The order.
    pub id: OrderId,
    /// The store it was placed with.
    pub store_id: StoreId,
    /// The store's current name.
    pub store_name: String,
    /// The buyer.
    pub buyer: OrderBuyer,
    /// The order's current status.
    pub status: OrderStatus,
    /// When the order last changed status (its `updated_at`).
    pub status_updated_at: DateTime<Utc>,
    /// Sum of every line's `unit_price * quantity`: what the buyer was
    /// charged for this order.
    pub total: Money,
    /// Units across all lines (a line of quantity 3 counts 3).
    pub items_count: u32,
    /// The first image of the first item's product, if the product has one.
    /// The current product image, not a snapshot from placement.
    pub primary_item_image_url: Option<String>,
    /// When the order was placed.
    pub created_at: DateTime<Utc>,
}

/// A position in an order list, newest first. Lists sort by
/// `(created_at DESC, id DESC)`; the cursor is the last row of the previous
/// page, and the next page is everything strictly after it in that order.
/// Both fields are needed: two orders can share a `created_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderCursor {
    /// The last row's `created_at`.
    pub created_at: DateTime<Utc>,
    /// The last row's id, breaking ties on `created_at`.
    pub id: OrderId,
}

impl OrderSummary {
    /// The cursor that continues the list after this row.
    pub fn cursor(&self) -> OrderCursor {
        OrderCursor {
            created_at: self.created_at,
            id: self.id,
        }
    }
}

/// What the detail screen shows that the [`crate::commerce::Order`] entity
/// does not carry: names and images that live on other tables and change
/// after placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderDetailContext {
    /// The store's current name.
    pub store_name: String,
    /// The buyer.
    pub buyer: OrderBuyer,
    /// The current first image of each line's product, keyed by line id. A
    /// line whose product has no image is absent.
    pub item_image_urls: HashMap<OrderItemId, String>,
}

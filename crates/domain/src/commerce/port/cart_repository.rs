//! The [`CartRepository`] port: load and persist a buyer's cart.

use kudicall_common::UserId;

use crate::commerce::entity::Cart;
use crate::error::DomainError;

/// Load and persist carts. One cart per buyer — `save` is an upsert keyed by
/// `buyer_user_id`, not a separate create/update pair.
///
/// Checkout does **not** clear the cart through this port — it must happen in
/// the same transaction as the order/ledger writes, so `OrderTx` carries its
/// own `clear_cart` method for that one case. This port is for the ordinary
/// (non-transactional) cart-editing use cases: add/set-quantity/remove.
#[async_trait::async_trait]
pub trait CartRepository: Send + Sync {
    /// Find the buyer's cart, if one exists yet.
    async fn find_by_buyer(&self, buyer: UserId) -> Result<Option<Cart>, DomainError>;

    /// Insert or update the cart.
    async fn save(&self, cart: &Cart) -> Result<(), DomainError>;
}

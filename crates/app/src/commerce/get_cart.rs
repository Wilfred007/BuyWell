//! [`GetCart`]: read the buyer's cart, joined with live product data.

use std::sync::Arc;

use kudicall_common::{Money, ProductId, UserId};
use kudicall_domain::commerce::{CartRepository, Price, ProductRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// One cart line, joined with the product's *current* name/price — a cart
/// has no snapshot (spec §2), so this is always freshly read, unlike an
/// `OrderItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartLine {
    /// The selected product.
    pub product_id: ProductId,
    /// The product's current name.
    pub product_name: String,
    /// The product's current price.
    pub unit_price: Price,
    /// How many.
    pub quantity: u32,
    /// `unit_price * quantity`.
    pub line_total: Money,
}

/// A buyer's cart, resolved for display.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CartView {
    /// Each selected product, joined with live pricing.
    pub lines: Vec<CartLine>,
    /// Sum of every line's total. Advisory — the real total is computed
    /// again, per-store, at checkout.
    pub total: Option<Money>,
}

/// Reads the buyer's cart, resolving each item against the live product
/// catalog. Items whose product has since been deleted or deactivated are
/// silently omitted — the same "an unresolved id isn't this read's problem"
/// reasoning `Cart::items_by_store` documents; the client's next mutation
/// naturally cleans the line up.
pub struct GetCart {
    carts: Arc<dyn CartRepository>,
    products: Arc<dyn ProductRepository>,
}

impl GetCart {
    /// Build the use case.
    pub fn new(carts: Arc<dyn CartRepository>, products: Arc<dyn ProductRepository>) -> Self {
        Self { carts, products }
    }

    /// Read `buyer_user_id`'s cart.
    pub async fn execute(&self, buyer_user_id: UserId) -> Result<CartView, UseCaseError> {
        let Some(cart) = self.carts.find_by_buyer(buyer_user_id).await? else {
            return Ok(CartView::default());
        };

        let mut lines = Vec::with_capacity(cart.items.len());
        for item in &cart.items {
            let Some(product) = self.products.find_by_id(item.product_id).await? else {
                continue;
            };
            if !product.is_active {
                continue;
            }
            let line_total = product
                .price
                .money()
                .multiply_by_quantity(item.quantity)
                .map_err(DomainError::from)?;
            lines.push(CartLine {
                product_id: item.product_id,
                product_name: product.name,
                unit_price: product.price,
                quantity: item.quantity,
                line_total,
            });
        }

        let total =
            lines
                .iter()
                .try_fold(None::<Money>, |acc, line| -> Result<_, UseCaseError> {
                    Ok(Some(match acc {
                        None => line.line_total,
                        Some(running) => (running + line.line_total).map_err(DomainError::from)?,
                    }))
                })?;

        Ok(CartView { lines, total })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryCartRepository, InMemoryProductRepository};
    use chrono::TimeZone;
    use kudicall_common::{CartId, Currency, StoreId};
    use kudicall_domain::commerce::{Cart, Product};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn uc(db: Arc<Mutex<Db>>) -> GetCart {
        GetCart::new(
            Arc::new(InMemoryCartRepository { db: db.clone() }),
            Arc::new(InMemoryProductRepository { db }),
        )
    }

    fn product(db: &Arc<Mutex<Db>>, price: rust_decimal::Decimal, active: bool) -> ProductId {
        let mut p = Product::new(
            ProductId::generate(),
            StoreId::generate(),
            "Widget".to_string(),
            None,
            Price::new(Money::new(price, Currency::Ngn).unwrap()).unwrap(),
            now(),
        );
        p.is_active = active;
        let id = p.id;
        db.lock().unwrap().products.push(p);
        id
    }

    #[tokio::test]
    async fn resolves_live_price_and_totals() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let p1 = product(&db, dec!(100.00), true);
        let p2 = product(&db, dec!(50.00), true);
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(p1, 2).unwrap();
        cart.add_item(p2, 1).unwrap();
        db.lock().unwrap().carts.push(cart);

        let view = uc(db).execute(buyer).await.unwrap();
        assert_eq!(view.lines.len(), 2);
        assert_eq!(
            view.total.unwrap(),
            Money::new(dec!(250.00), Currency::Ngn).unwrap()
        );
    }

    #[tokio::test]
    async fn omits_a_deactivated_products_line() {
        let db = Arc::new(Mutex::new(Db::default()));
        let buyer = UserId::generate();
        let p1 = product(&db, dec!(100.00), false);
        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(p1, 1).unwrap();
        db.lock().unwrap().carts.push(cart);

        let view = uc(db).execute(buyer).await.unwrap();
        assert!(view.lines.is_empty());
        assert!(view.total.is_none());
    }

    #[tokio::test]
    async fn a_buyer_with_no_cart_gets_an_empty_view() {
        let db = Arc::new(Mutex::new(Db::default()));
        let view = uc(db).execute(UserId::generate()).await.unwrap();
        assert!(view.lines.is_empty());
    }
}

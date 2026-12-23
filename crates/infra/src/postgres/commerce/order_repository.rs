//! `PgOrderRepository`: the Postgres adapter for read-only order lookups.
//! Touches money columns (`fee_amount`, `unit_price`) — the macro form is
//! required, not preferred.

use async_trait::async_trait;
use kudicall_common::{
    Currency, LedgerTransactionId, Money, OrderId, OrderItemId, ProductId, StoreId, UserId,
};
use kudicall_domain::commerce::{
    Order, OrderBuyer, OrderCursor, OrderDetailContext, OrderItem, OrderRepository, OrderStatus,
    OrderStatusEntry, OrderSummary, Price,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`OrderRepository`].
pub struct PgOrderRepository {
    pool: PgPool,
}

impl PgOrderRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Each argument is one destructured `query!` row column; a struct wrapper
// would just be a second copy of the row shape sqlx already generates (same
// reasoning `product_repository.rs`'s own `row_to_product` documents).
#[allow(clippy::too_many_arguments)]
async fn row_to_order(
    pool: &PgPool,
    id: uuid::Uuid,
    buyer_user_id: uuid::Uuid,
    store_id: uuid::Uuid,
    status: String,
    fee_amount: rust_decimal::Decimal,
    ledger_transaction_id: uuid::Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> Result<Order, DomainError> {
    let items = sqlx::query!(
        r#"
        SELECT id, order_id, product_id, product_name, unit_price, quantity
        FROM order_items
        WHERE order_id = $1
        ORDER BY id
        "#,
        id,
    )
    .fetch_all(pool)
    .await
    .map_err(map_sqlx)?
    .into_iter()
    .map(|row| {
        Ok(OrderItem {
            id: OrderItemId::from_uuid(row.id),
            order_id: OrderId::from_uuid(row.order_id),
            product_id: ProductId::from_uuid(row.product_id),
            product_name: row.product_name,
            unit_price: Price::new(Money::new(row.unit_price, Currency::Ngn)?)?,
            quantity: u32::try_from(row.quantity).map_err(|_| {
                DomainError::Storage("negative stored order item quantity".to_string())
            })?,
        })
    })
    .collect::<Result<Vec<_>, DomainError>>()?;

    Ok(Order {
        id: OrderId::from_uuid(id),
        buyer_user_id: UserId::from_uuid(buyer_user_id),
        store_id: StoreId::from_uuid(store_id),
        status: OrderStatus::parse(&status).ok_or_else(|| {
            DomainError::Storage(format!("unknown stored order status: {status}"))
        })?,
        items,
        fee: Money::new(fee_amount, Currency::Ngn)?,
        ledger_transaction_id: LedgerTransactionId::from_uuid(ledger_transaction_id),
        created_at,
        updated_at,
    })
}

/// The columns of one list row, as both list queries select them. A named
/// struct instead of a long argument list, since the two `query!` macros each
/// generate their own anonymous row type.
struct SummaryParts {
    id: uuid::Uuid,
    store_id: uuid::Uuid,
    store_name: String,
    buyer_user_id: uuid::Uuid,
    first_name: Option<String>,
    last_name: Option<String>,
    profile_image_id: Option<String>,
    status: String,
    updated_at: chrono::DateTime<chrono::Utc>,
    created_at: chrono::DateTime<chrono::Utc>,
    total: rust_decimal::Decimal,
    items_count: i64,
    primary_item_image_url: Option<String>,
}

fn summary_from_parts(parts: SummaryParts) -> Result<OrderSummary, DomainError> {
    Ok(OrderSummary {
        id: OrderId::from_uuid(parts.id),
        store_id: StoreId::from_uuid(parts.store_id),
        store_name: parts.store_name,
        buyer: OrderBuyer {
            id: UserId::from_uuid(parts.buyer_user_id),
            first_name: parts.first_name,
            last_name: parts.last_name,
            profile_image_id: parts.profile_image_id,
        },
        status: OrderStatus::parse(&parts.status).ok_or_else(|| {
            DomainError::Storage(format!("unknown stored order status: {}", parts.status))
        })?,
        status_updated_at: parts.updated_at,
        total: Money::new(parts.total, Currency::Ngn)?,
        items_count: u32::try_from(parts.items_count)
            .map_err(|_| DomainError::Storage("order item count out of range".to_string()))?,
        primary_item_image_url: parts.primary_item_image_url,
        created_at: parts.created_at,
    })
}

#[async_trait]
impl OrderRepository for PgOrderRepository {
    async fn find_by_id(&self, id: OrderId) -> Result<Option<Order>, DomainError> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT id, buyer_user_id, store_id, status, fee_amount, ledger_transaction_id,
                   created_at, updated_at
            FROM orders
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        row_to_order(
            &self.pool,
            row.id,
            row.buyer_user_id,
            row.store_id,
            row.status,
            row.fee_amount,
            row.ledger_transaction_id,
            row.created_at,
            row.updated_at,
        )
        .await
        .map(Some)
    }

    async fn list_summaries_for_buyer(
        &self,
        buyer: UserId,
        store_owner: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError> {
        // Keyset paging on (created_at DESC, id DESC): the row-value
        // comparison is exactly the list's own sort order, so no row is
        // skipped or repeated when two orders share a created_at.
        let rows = sqlx::query!(
            r#"
            SELECT o.id, o.store_id, s.name AS store_name,
                   o.buyer_user_id, u.first_name, u.last_name, u.profile_image_id,
                   o.status, o.updated_at, o.created_at,
                   COALESCE((SELECT SUM(oi.unit_price * oi.quantity)
                             FROM order_items oi WHERE oi.order_id = o.id), 0) AS "total!",
                   COALESCE((SELECT SUM(oi.quantity)
                             FROM order_items oi WHERE oi.order_id = o.id), 0)::bigint AS "items_count!",
                   (SELECT pi.url
                      FROM order_items oi
                      JOIN product_images pi ON pi.product_id = oi.product_id
                     WHERE oi.order_id = o.id
                     ORDER BY oi.id, pi.position
                     LIMIT 1) AS primary_item_image_url
            FROM orders o
            JOIN stores s ON s.id = o.store_id
            JOIN users u ON u.id = o.buyer_user_id
            WHERE o.buyer_user_id = $1
              AND ($2::uuid IS NULL OR s.owner_user_id = $2)
              AND ($3::timestamptz IS NULL OR (o.created_at, o.id) < ($3, $4::uuid))
            ORDER BY o.created_at DESC, o.id DESC
            LIMIT $5
            "#,
            buyer.as_uuid(),
            store_owner.map(|u| u.as_uuid()),
            after.map(|c| c.created_at),
            after.map(|c| c.id.as_uuid()),
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                summary_from_parts(SummaryParts {
                    id: row.id,
                    store_id: row.store_id,
                    store_name: row.store_name,
                    buyer_user_id: row.buyer_user_id,
                    first_name: row.first_name,
                    last_name: row.last_name,
                    profile_image_id: row.profile_image_id,
                    status: row.status,
                    updated_at: row.updated_at,
                    created_at: row.created_at,
                    total: row.total,
                    items_count: row.items_count,
                    primary_item_image_url: row.primary_item_image_url,
                })
            })
            .collect()
    }

    async fn list_summaries_for_store(
        &self,
        store: StoreId,
        buyer: Option<UserId>,
        after: Option<OrderCursor>,
        limit: u32,
    ) -> Result<Vec<OrderSummary>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT o.id, o.store_id, s.name AS store_name,
                   o.buyer_user_id, u.first_name, u.last_name, u.profile_image_id,
                   o.status, o.updated_at, o.created_at,
                   COALESCE((SELECT SUM(oi.unit_price * oi.quantity)
                             FROM order_items oi WHERE oi.order_id = o.id), 0) AS "total!",
                   COALESCE((SELECT SUM(oi.quantity)
                             FROM order_items oi WHERE oi.order_id = o.id), 0)::bigint AS "items_count!",
                   (SELECT pi.url
                      FROM order_items oi
                      JOIN product_images pi ON pi.product_id = oi.product_id
                     WHERE oi.order_id = o.id
                     ORDER BY oi.id, pi.position
                     LIMIT 1) AS primary_item_image_url
            FROM orders o
            JOIN stores s ON s.id = o.store_id
            JOIN users u ON u.id = o.buyer_user_id
            WHERE o.store_id = $1
              AND ($2::uuid IS NULL OR o.buyer_user_id = $2)
              AND ($3::timestamptz IS NULL OR (o.created_at, o.id) < ($3, $4::uuid))
            ORDER BY o.created_at DESC, o.id DESC
            LIMIT $5
            "#,
            store.as_uuid(),
            buyer.map(|u| u.as_uuid()),
            after.map(|c| c.created_at),
            after.map(|c| c.id.as_uuid()),
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                summary_from_parts(SummaryParts {
                    id: row.id,
                    store_id: row.store_id,
                    store_name: row.store_name,
                    buyer_user_id: row.buyer_user_id,
                    first_name: row.first_name,
                    last_name: row.last_name,
                    profile_image_id: row.profile_image_id,
                    status: row.status,
                    updated_at: row.updated_at,
                    created_at: row.created_at,
                    total: row.total,
                    items_count: row.items_count,
                    primary_item_image_url: row.primary_item_image_url,
                })
            })
            .collect()
    }

    async fn status_history(&self, order: OrderId) -> Result<Vec<OrderStatusEntry>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT status, occurred_at
            FROM order_status_history
            WHERE order_id = $1
            ORDER BY occurred_at, id
            "#,
            order.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let status = OrderStatus::parse(&row.status).ok_or_else(|| {
                    DomainError::Storage(format!("unknown stored order status: {}", row.status))
                })?;
                Ok(OrderStatusEntry {
                    status,
                    occurred_at: row.occurred_at,
                })
            })
            .collect()
    }

    async fn detail_context(
        &self,
        order: OrderId,
    ) -> Result<Option<OrderDetailContext>, DomainError> {
        let Some(head) = sqlx::query!(
            r#"
            SELECT s.name AS store_name,
                   o.buyer_user_id, u.first_name, u.last_name, u.profile_image_id
            FROM orders o
            JOIN stores s ON s.id = o.store_id
            JOIN users u ON u.id = o.buyer_user_id
            WHERE o.id = $1
            "#,
            order.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        let images = sqlx::query!(
            r#"
            SELECT oi.id,
                   (SELECT pi.url FROM product_images pi
                     WHERE pi.product_id = oi.product_id
                     ORDER BY pi.position
                     LIMIT 1) AS image_url
            FROM order_items oi
            WHERE oi.order_id = $1
            "#,
            order.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(Some(OrderDetailContext {
            store_name: head.store_name,
            buyer: OrderBuyer {
                id: UserId::from_uuid(head.buyer_user_id),
                first_name: head.first_name,
                last_name: head.last_name,
                profile_image_id: head.profile_image_id,
            },
            item_image_urls: images
                .into_iter()
                .filter_map(|row| Some((OrderItemId::from_uuid(row.id), row.image_url?)))
                .collect(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::wallet::PgWalletRepository;
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use kudicall_domain::wallet::port::WalletRepository;
    use rust_decimal::dec;

    /// Postgres's fixed, migration-seeded escrow account id (see
    /// `20260809000008_seed_platform_ledger_accounts.sql`).
    const ESCROW_ACCOUNT_ID: &str = "00000000-0000-4000-8000-000000000001";

    async fn seed_user(pool: &PgPool) -> UserId {
        let id = UserId::generate();
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            format!("+234{:010}", id.as_uuid().as_u128() % 1_000_000_000),
        )
        .execute(pool)
        .await
        .unwrap();
        id
    }

    /// A user with a wallet ledger account, for `orders.buyer_user_id` and a
    /// real leg of the seeded purchase transaction below.
    async fn seed_wallet(pool: &PgPool, user: UserId) -> uuid::Uuid {
        let account = LedgerAccount::user_wallet(
            kudicall_common::LedgerAccountId::generate(),
            user,
            Currency::Ngn,
        );
        let wallet = Wallet::open(kudicall_common::WalletId::generate(), user, &account).unwrap();
        PgWalletRepository::new(pool.clone())
            .create(&wallet, &account)
            .await
            .unwrap();
        account.id().as_uuid()
    }

    async fn seed_store(pool: &PgPool, owner: UserId) -> StoreId {
        let store_id = StoreId::generate();
        sqlx::query!(
            r#"
            INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
            VALUES ($1, $2, 'store', 'product', 'active', now(), now())
            "#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    /// A minimal but real, balanced `Purchase` transaction (buyer wallet
    /// debit, escrow credit), so `orders.ledger_transaction_id`'s foreign key
    /// has a row to point at. The transaction row and both entries must
    /// commit together -- the `ledger_transactions_have_entries` deferred
    /// constraint trigger fires at COMMIT of whichever transaction inserted
    /// the row, so three separate auto-committed `pool.execute` calls (as
    /// opposed to one explicit `pool.begin()`) would have it fire before the
    /// entries exist.
    async fn seed_ledger_transaction(pool: &PgPool, wallet_account: uuid::Uuid) -> uuid::Uuid {
        let escrow: uuid::Uuid = ESCROW_ACCOUNT_ID.parse().unwrap();
        let tx_id = uuid::Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();

        sqlx::query!(
            r#"
            INSERT INTO ledger_transactions
                (id, kind, status, currency, initiated_via, description, created_at, posted_at)
            VALUES ($1, 'purchase'::ledger_tx_kind, 'posted'::ledger_tx_status, 'NGN',
                    'api'::initiated_via, 'test fixture', now(), now())
            "#,
            tx_id,
        )
        .execute(&mut *tx)
        .await
        .unwrap();

        for (account, direction, amount) in [
            (wallet_account, "debit", dec!(1000.00)),
            (escrow, "credit", dec!(1000.00)),
        ] {
            sqlx::query(
                "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount, created_at) \
                 VALUES ($1, $2, $3, $4::entry_direction, $5, now())",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(tx_id)
            .bind(account)
            .bind(direction)
            .bind(amount)
            .execute(&mut *tx)
            .await
            .unwrap();
        }

        tx.commit().await.unwrap();
        tx_id
    }

    async fn seed_product(pool: &PgPool, store: StoreId) -> uuid::Uuid {
        let product_id = uuid::Uuid::new_v4();
        sqlx::query!(
            r#"
            INSERT INTO products (id, store_id, name, price_amount, is_active, created_at, updated_at)
            VALUES ($1, $2, 'Widget', 500.00, true, now(), now())
            "#,
            product_id,
            store.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        product_id
    }

    async fn seed_order(
        pool: &PgPool,
        buyer: UserId,
        store: StoreId,
        ledger_transaction_id: uuid::Uuid,
    ) -> OrderId {
        let order_id = OrderId::generate();
        sqlx::query!(
            r#"
            INSERT INTO orders
                (id, buyer_user_id, store_id, status, fee_amount, ledger_transaction_id,
                 created_at, updated_at)
            VALUES ($1, $2, $3, 'placed', 50.0000, $4, now(), now())
            "#,
            order_id.as_uuid(),
            buyer.as_uuid(),
            store.as_uuid(),
            ledger_transaction_id,
        )
        .execute(pool)
        .await
        .unwrap();

        let product_id = seed_product(pool, store).await;
        sqlx::query!(
            r#"
            INSERT INTO order_items (id, order_id, product_id, product_name, unit_price, quantity)
            VALUES ($1, $2, $3, 'Widget', 500.00, 2)
            "#,
            uuid::Uuid::new_v4(),
            order_id.as_uuid(),
            product_id,
        )
        .execute(pool)
        .await
        .unwrap();

        order_id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_order_is_none(pool: PgPool) {
        let repo = PgOrderRepository::new(pool);
        assert!(repo
            .find_by_id(OrderId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn finds_an_order_with_its_items(pool: PgPool) {
        let buyer = seed_user(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let wallet_account = seed_wallet(&pool, buyer).await;
        let tx_id = seed_ledger_transaction(&pool, wallet_account).await;
        let order_id = seed_order(&pool, buyer, store, tx_id).await;

        let repo = PgOrderRepository::new(pool);
        let found = repo.find_by_id(order_id).await.unwrap().unwrap();
        assert_eq!(found.buyer_user_id, buyer);
        assert_eq!(found.store_id, store);
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].quantity, 2);
        assert_eq!(found.status, kudicall_domain::commerce::OrderStatus::Placed);
    }

    async fn backdate(pool: &PgPool, order: OrderId, created_at: &str) {
        sqlx::query(&format!(
            "UPDATE orders SET created_at = '{created_at}'::timestamptz WHERE id = $1"
        ))
        .bind(order.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }

    /// A buyer with a wallet and one funded purchase, for orders to hang off.
    async fn buyer_with_purchase(pool: &PgPool) -> (UserId, uuid::Uuid) {
        let buyer = seed_user(pool).await;
        let wallet = seed_wallet(pool, buyer).await;
        (buyer, wallet)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn buyer_summaries_are_scoped_to_the_buyer_and_carry_the_row_shape(pool: PgPool) {
        let (buyer, wallet) = buyer_with_purchase(&pool).await;
        let (stranger, stranger_wallet) = buyer_with_purchase(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let mine = seed_order(
            &pool,
            buyer,
            store,
            seed_ledger_transaction(&pool, wallet).await,
        )
        .await;
        seed_order(
            &pool,
            stranger,
            store,
            seed_ledger_transaction(&pool, stranger_wallet).await,
        )
        .await;

        let repo = PgOrderRepository::new(pool);
        let rows = repo
            .list_summaries_for_buyer(buyer, None, None, 10)
            .await
            .unwrap();

        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, mine);
        assert_eq!(row.store_id, store);
        assert_eq!(row.store_name, "store");
        assert_eq!(row.buyer.id, buyer);
        assert_eq!(row.status, OrderStatus::Placed);
        // seed_order: one line of 2 x 500.00
        assert_eq!(
            row.total,
            Money::new(dec!(1000.0000), Currency::Ngn).unwrap()
        );
        assert_eq!(row.items_count, 2);
        assert_eq!(row.primary_item_image_url, None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn paging_walks_newest_first_without_skips_or_repeats_across_a_created_at_tie(
        pool: PgPool,
    ) {
        let (buyer, wallet) = buyer_with_purchase(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let mut ids = Vec::new();
        for _ in 0..5 {
            let tx = seed_ledger_transaction(&pool, wallet).await;
            ids.push(seed_order(&pool, buyer, store, tx).await);
        }
        // Oldest, then three sharing one instant, then the newest.
        backdate(&pool, ids[0], "2026-09-01T10:00:00Z").await;
        for id in &ids[1..4] {
            backdate(&pool, *id, "2026-09-02T10:00:00Z").await;
        }
        backdate(&pool, ids[4], "2026-09-03T10:00:00Z").await;

        let repo = PgOrderRepository::new(pool);
        let mut seen = Vec::new();
        let mut after = None;
        loop {
            let page = repo
                .list_summaries_for_buyer(buyer, None, after, 2)
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            assert!(page.len() <= 2);
            after = page.last().map(|row| row.cursor());
            seen.extend(page.into_iter().map(|row| row.id));
        }

        assert_eq!(seen.len(), 5, "every order exactly once: {seen:?}");
        let unique: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!(unique.len(), 5);
        assert_eq!(seen[0], ids[4], "newest first");
        assert_eq!(seen[4], ids[0], "oldest last");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_store_owner_filter_is_applied_before_paging(pool: PgPool) {
        let (buyer, wallet) = buyer_with_purchase(&pool).await;
        let owner_a = seed_user(&pool).await;
        let owner_b = seed_user(&pool).await;
        let store_a = seed_store(&pool, owner_a).await;
        let store_b = seed_store(&pool, owner_b).await;
        let older_at_a = seed_order(
            &pool,
            buyer,
            store_a,
            seed_ledger_transaction(&pool, wallet).await,
        )
        .await;
        let newer_at_b = seed_order(
            &pool,
            buyer,
            store_b,
            seed_ledger_transaction(&pool, wallet).await,
        )
        .await;
        backdate(&pool, older_at_a, "2026-09-01T10:00:00Z").await;
        backdate(&pool, newer_at_b, "2026-09-02T10:00:00Z").await;

        let repo = PgOrderRepository::new(pool);
        // limit 1 with the newest order belonging to the other owner: a filter
        // applied after paging would return an empty page here.
        let page = repo
            .list_summaries_for_buyer(buyer, Some(owner_a), None, 1)
            .await
            .unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].id, older_at_a);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn store_summaries_are_scoped_to_the_store_and_filter_by_buyer(pool: PgPool) {
        let (buyer_one, wallet_one) = buyer_with_purchase(&pool).await;
        let (buyer_two, wallet_two) = buyer_with_purchase(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let other_store = seed_store(&pool, seller).await;
        let one = seed_order(
            &pool,
            buyer_one,
            store,
            seed_ledger_transaction(&pool, wallet_one).await,
        )
        .await;
        seed_order(
            &pool,
            buyer_two,
            store,
            seed_ledger_transaction(&pool, wallet_two).await,
        )
        .await;
        seed_order(
            &pool,
            buyer_one,
            other_store,
            seed_ledger_transaction(&pool, wallet_one).await,
        )
        .await;

        let repo = PgOrderRepository::new(pool);
        let all = repo
            .list_summaries_for_store(store, None, None, 10)
            .await
            .unwrap();
        assert_eq!(all.len(), 2, "only this store's orders");

        let filtered = repo
            .list_summaries_for_store(store, Some(buyer_one), None, 10)
            .await
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, one);
        assert_eq!(filtered[0].buyer.id, buyer_one);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_primary_image_is_the_first_image_of_the_ordered_product(pool: PgPool) {
        let (buyer, wallet) = buyer_with_purchase(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let order = seed_order(
            &pool,
            buyer,
            store,
            seed_ledger_transaction(&pool, wallet).await,
        )
        .await;
        let product_id = sqlx::query_scalar!(
            "SELECT product_id FROM order_items WHERE order_id = $1",
            order.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        for (position, url) in [
            (1_i16, "https://img.test/second"),
            (0_i16, "https://img.test/first"),
        ] {
            let media_id = uuid::Uuid::new_v4();
            sqlx::query!(
                r#"
                INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url)
                VALUES ($1, $2, 'image', 'ready', 'image/jpeg', $3, $4)
                "#,
                media_id,
                seller.as_uuid(),
                format!("ref-{position}"),
                url,
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query!(
                "INSERT INTO product_images (product_id, media_id, url, position) VALUES ($1, $2, $3, $4)",
                product_id,
                media_id,
                url,
                position,
            )
            .execute(&pool)
            .await
            .unwrap();
        }

        let repo = PgOrderRepository::new(pool);
        let rows = repo
            .list_summaries_for_buyer(buyer, None, None, 10)
            .await
            .unwrap();
        assert_eq!(
            rows[0].primary_item_image_url.as_deref(),
            Some("https://img.test/first")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn status_history_of_an_unknown_order_is_empty(pool: PgPool) {
        let repo = PgOrderRepository::new(pool);
        assert!(repo
            .status_history(OrderId::generate())
            .await
            .unwrap()
            .is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn detail_context_has_store_buyer_and_the_first_image_per_line(pool: PgPool) {
        let (buyer, wallet) = buyer_with_purchase(&pool).await;
        let seller = seed_user(&pool).await;
        let store = seed_store(&pool, seller).await;
        let order = seed_order(
            &pool,
            buyer,
            store,
            seed_ledger_transaction(&pool, wallet).await,
        )
        .await;
        let repo = PgOrderRepository::new(pool.clone());

        let bare = repo.detail_context(order).await.unwrap().unwrap();
        assert_eq!(bare.store_name, "store");
        assert_eq!(bare.buyer.id, buyer);
        assert!(bare.item_image_urls.is_empty(), "no image yet");

        let line = sqlx::query!(
            "SELECT id, product_id FROM order_items WHERE order_id = $1",
            order.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        for (position, url) in [
            (1_i16, "https://img.test/second"),
            (0_i16, "https://img.test/first"),
        ] {
            let media_id = uuid::Uuid::new_v4();
            sqlx::query!(
                r#"
                INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url)
                VALUES ($1, $2, 'image', 'ready', 'image/jpeg', $3, $4)
                "#,
                media_id,
                seller.as_uuid(),
                format!("ref-{position}"),
                url,
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query!(
                "INSERT INTO product_images (product_id, media_id, url, position) VALUES ($1, $2, $3, $4)",
                line.product_id,
                media_id,
                url,
                position,
            )
            .execute(&pool)
            .await
            .unwrap();
        }

        let with_image = repo.detail_context(order).await.unwrap().unwrap();
        assert_eq!(
            with_image
                .item_image_urls
                .get(&OrderItemId::from_uuid(line.id))
                .map(String::as_str),
            Some("https://img.test/first")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn detail_context_of_an_unknown_order_is_none(pool: PgPool) {
        let repo = PgOrderRepository::new(pool);
        assert!(repo
            .detail_context(OrderId::generate())
            .await
            .unwrap()
            .is_none());
    }
}

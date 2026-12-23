//! `PgOrderUnitOfWork`: the transactional surface `PlaceOrder`,
//! `ConfirmDelivery`, and `CancelOrder` run inside.
//!
//! One `sqlx::Transaction` per movement, same shape as
//! `crate::postgres::wallet::PgWalletUnitOfWork` — and for the ledger-facing
//! methods (`find_platform_account`, `lock_snapshots`, `pending_debits`,
//! `append`, `save_snapshot`) and idempotency (`claim_idempotency`,
//! `complete_idempotency`), genuinely the *same* SQL, not a lookalike copy:
//! this reuses `crate::postgres::wallet::idempotency_store`'s claim/classify/
//! complete functions and `crate::postgres::wallet::types`' enum conversions
//! directly (both `pub(crate)` for exactly this reason — see that module's
//! doc comment). Only the trait surface is duplicated (`OrderTx` is not
//! `WalletTx` — see `kudicall_domain::commerce::port::order_unit_of_work`'s
//! doc comment for why), not the SQL bodies.

use std::collections::HashMap;

use async_trait::async_trait;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, OrderId, OrderItemId,
    ProductId, StoreId, UserId,
};
use kudicall_domain::commerce::{
    Order, OrderItem, OrderStatus, OrderTx, OrderUnitOfWork, Price, TeamRole,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction};
use kudicall_domain::wallet::port::{CachedResponse, IdempotencyOutcome, RequestFingerprint};
use kudicall_domain::wallet::value_object::LedgerAccountKind;
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;
use crate::postgres::wallet::idempotency_store::{classify_existing, complete_claim, try_claim};
use crate::postgres::wallet::types::{
    DbAccountKind, DbEntryDirection, DbInitiatedVia, DbTransactionKind, DbTransactionStatus,
};
use crate::postgres::wallet::{parse_currency, snapshot_from_row};

/// Opens order transactions against Postgres.
pub struct PgOrderUnitOfWork {
    pool: PgPool,
}

impl PgOrderUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OrderUnitOfWork for PgOrderUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn OrderTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgOrderTx { tx }))
    }
}

/// A live order movement. Dropping this without [`OrderTx::commit`] rolls
/// back everything it did, claim included.
struct PgOrderTx {
    tx: Transaction<'static, Postgres>,
}

fn team_role_from_str(raw: &str) -> Result<TeamRole, DomainError> {
    TeamRole::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown stored team role: {raw}")))
}

#[async_trait]
impl OrderTx for PgOrderTx {
    async fn claim_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError> {
        if try_claim(&mut *self.tx, actor, key, endpoint, fingerprint).await? {
            return Ok(IdempotencyOutcome::Started);
        }
        classify_existing(&mut *self.tx, actor, key, endpoint, fingerprint).await
    }

    async fn complete_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError> {
        complete_claim(&mut *self.tx, actor, key, response).await
    }

    async fn find_product_prices(
        &mut self,
        ids: &[ProductId],
    ) -> Result<HashMap<ProductId, (String, Price, StoreId)>, DomainError> {
        let uuids: Vec<uuid::Uuid> = ids.iter().map(ProductId::as_uuid).collect();
        let rows = sqlx::query!(
            r#"
            SELECT id, store_id, name, price_amount
            FROM products
            WHERE id = ANY($1) AND is_active = true
            "#,
            &uuids,
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let mut resolved = HashMap::with_capacity(rows.len());
        for row in rows {
            let price = Price::new(Money::new(row.price_amount, Currency::Ngn)?)?;
            resolved.insert(
                ProductId::from_uuid(row.id),
                (row.name, price, StoreId::from_uuid(row.store_id)),
            );
        }
        Ok(resolved)
    }

    async fn find_wallet_account(
        &mut self,
        user: UserId,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbAccountKind", owner_user_id, currency, active
            FROM ledger_accounts
            WHERE owner_user_id = $1 AND currency = $2
            "#,
            user.as_uuid(),
            currency.code(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            LedgerAccount::from_stored(
                LedgerAccountId::from_uuid(row.id),
                row.kind.into(),
                row.owner_user_id.map(UserId::from_uuid),
                parse_currency(&row.currency)?,
                row.active,
            )
        })
        .transpose()
    }

    async fn find_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        if kind.is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }

        let row = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbAccountKind", owner_user_id, currency, active
            FROM ledger_accounts
            WHERE kind = $1 AND currency = $2
            "#,
            DbAccountKind::from(kind) as DbAccountKind,
            currency.code(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            LedgerAccount::from_stored(
                LedgerAccountId::from_uuid(row.id),
                row.kind.into(),
                row.owner_user_id.map(UserId::from_uuid),
                parse_currency(&row.currency)?,
                row.active,
            )
        })
        .transpose()
    }

    async fn lock_snapshots(
        &mut self,
        accounts: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError> {
        // Canonical lock order: sort, dedup, take rows one at a time in that
        // order -- same reasoning as `PgWalletTx::lock_snapshots`.
        let mut ordered: Vec<LedgerAccountId> = accounts.to_vec();
        ordered.sort_by_key(|id| id.as_uuid());
        ordered.dedup();

        let mut snapshots = Vec::with_capacity(ordered.len());
        for account_id in ordered {
            let row = sqlx::query!(
                r#"
                SELECT s.account_id, s.balance, s.last_entry_seq, s.updated_at, a.currency
                FROM ledger_balance_snapshots s
                JOIN ledger_accounts a ON a.id = s.account_id
                WHERE s.account_id = $1
                FOR UPDATE OF s
                "#,
                account_id.as_uuid(),
            )
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map_sqlx)?
            .ok_or(DomainError::AccountNotFound)?;

            snapshots.push(snapshot_from_row(
                LedgerAccountId::from_uuid(row.account_id),
                row.balance,
                row.last_entry_seq,
                row.updated_at,
                parse_currency(&row.currency)?,
            )?);
        }

        Ok(snapshots)
    }

    async fn pending_debits(&mut self, account: LedgerAccountId) -> Result<Money, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT a.currency,
                   COALESCE((
                       SELECT SUM(e.amount)
                       FROM ledger_entries e
                       JOIN ledger_transactions t ON t.id = e.transaction_id
                       WHERE e.account_id = a.id
                         AND e.direction = 'debit'::entry_direction
                         AND t.status = 'pending'::ledger_tx_status
                   ), 0) AS "total!"
            FROM ledger_accounts a
            WHERE a.id = $1
            "#,
            account.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::AccountNotFound)?;

        Money::new(row.total, parse_currency(&row.currency)?).map_err(DomainError::from)
    }

    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO ledger_transactions
                (id, kind, status, currency, idempotency_key, initiated_by,
                 initiated_via, reverses, description, created_at, posted_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            transaction.id().as_uuid(),
            DbTransactionKind::from(transaction.kind()) as DbTransactionKind,
            DbTransactionStatus::from(transaction.status()) as DbTransactionStatus,
            transaction.currency().code(),
            transaction.idempotency_key().map(|key| key.as_uuid()),
            transaction.initiated_by().map(|user| user.as_uuid()),
            DbInitiatedVia::from(transaction.initiated_via()) as DbInitiatedVia,
            transaction.reverses().map(|id| id.as_uuid()),
            transaction.description(),
            transaction.created_at(),
            transaction.posted_at(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let mut sequences = Vec::with_capacity(transaction.entries().len());
        for entry in transaction.entries() {
            let seq = sqlx::query_scalar!(
                r#"
                INSERT INTO ledger_entries
                    (id, transaction_id, account_id, direction, amount, created_at)
                VALUES ($1, $2, $3, $4, $5, $6)
                RETURNING seq
                "#,
                uuid::Uuid::new_v4(),
                transaction.id().as_uuid(),
                entry.account_id().as_uuid(),
                DbEntryDirection::from(entry.direction()) as DbEntryDirection,
                entry.amount().amount(),
                transaction.created_at(),
            )
            .fetch_one(&mut *self.tx)
            .await
            .map_err(map_sqlx)?;

            sequences.push(u64::try_from(seq).map_err(|_| {
                DomainError::Storage("negative entry sequence from the database".to_string())
            })?);
        }

        Ok(sequences)
    }

    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError> {
        let last_entry_seq = i64::try_from(snapshot.last_entry_seq()).map_err(|_| {
            DomainError::Storage("entry sequence exceeds the column's range".to_string())
        })?;

        let updated = sqlx::query!(
            r#"
            UPDATE ledger_balance_snapshots
            SET balance = $2, last_entry_seq = $3, updated_at = $4
            WHERE account_id = $1
            "#,
            snapshot.account_id().as_uuid(),
            snapshot.balance().amount(),
            last_entry_seq,
            snapshot.updated_at(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::AccountNotFound);
        }
        Ok(())
    }

    async fn create_order(&mut self, order: &Order) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO orders
                (id, buyer_user_id, store_id, status, fee_amount, ledger_transaction_id,
                 created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            order.id.as_uuid(),
            order.buyer_user_id.as_uuid(),
            order.store_id.as_uuid(),
            order.status.as_str(),
            order.fee.amount(),
            order.ledger_transaction_id.as_uuid(),
            order.created_at,
            order.updated_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        // The first history row goes in with the order, in this same
        // transaction, so an order can never exist without one.
        sqlx::query!(
            r#"
            INSERT INTO order_status_history (order_id, status, occurred_at)
            VALUES ($1, $2, $3)
            "#,
            order.id.as_uuid(),
            order.status.as_str(),
            order.created_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        for item in &order.items {
            let quantity = i32::try_from(item.quantity).map_err(|_| {
                DomainError::Storage("order item quantity exceeds the column's range".to_string())
            })?;
            sqlx::query!(
                r#"
                INSERT INTO order_items (id, order_id, product_id, product_name, unit_price, quantity)
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
                item.id.as_uuid(),
                item.order_id.as_uuid(),
                item.product_id.as_uuid(),
                item.product_name,
                item.unit_price.money().amount(),
                quantity,
            )
            .execute(&mut *self.tx)
            .await
            .map_err(map_sqlx)?;
        }

        Ok(())
    }

    async fn find_order_for_update(&mut self, id: OrderId) -> Result<Option<Order>, DomainError> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT id, buyer_user_id, store_id, status, fee_amount, ledger_transaction_id,
                   created_at, updated_at
            FROM orders
            WHERE id = $1
            FOR UPDATE
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        // Line items are immutable once created (never updated after
        // `create_order`), so unlike the order row itself they need no lock
        // — only the status column can change under us.
        let item_rows = sqlx::query!(
            r#"
            SELECT id, order_id, product_id, product_name, unit_price, quantity
            FROM order_items
            WHERE order_id = $1
            ORDER BY id
            "#,
            row.id,
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let items = item_rows
            .into_iter()
            .map(|item_row| {
                Ok(OrderItem {
                    id: OrderItemId::from_uuid(item_row.id),
                    order_id: OrderId::from_uuid(item_row.order_id),
                    product_id: ProductId::from_uuid(item_row.product_id),
                    product_name: item_row.product_name,
                    unit_price: Price::new(Money::new(item_row.unit_price, Currency::Ngn)?)?,
                    quantity: u32::try_from(item_row.quantity).map_err(|_| {
                        DomainError::Storage("negative stored order item quantity".to_string())
                    })?,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;

        Ok(Some(Order {
            id: OrderId::from_uuid(row.id),
            buyer_user_id: UserId::from_uuid(row.buyer_user_id),
            store_id: StoreId::from_uuid(row.store_id),
            status: OrderStatus::parse(&row.status).ok_or_else(|| {
                DomainError::Storage(format!("unknown stored order status: {}", row.status))
            })?,
            items,
            fee: Money::new(row.fee_amount, Currency::Ngn)?,
            ledger_transaction_id: LedgerTransactionId::from_uuid(row.ledger_transaction_id),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn update_order_status(
        &mut self,
        id: OrderId,
        status: OrderStatus,
    ) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"UPDATE orders SET status = $2, updated_at = now() WHERE id = $1"#,
            id.as_uuid(),
            status.as_str(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::OrderNotFound);
        }
        // now() is the transaction's start time, the same instant the UPDATE
        // above stamped into orders.updated_at, so the two always agree.
        sqlx::query!(
            r#"
            INSERT INTO order_status_history (order_id, status, occurred_at)
            VALUES ($1, $2, now())
            "#,
            id.as_uuid(),
            status.as_str(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_store_membership(
        &mut self,
        store: StoreId,
        user: UserId,
    ) -> Result<Option<TeamRole>, DomainError> {
        let row = sqlx::query!(
            r#"SELECT role FROM store_team_members WHERE store_id = $1 AND user_id = $2"#,
            store.as_uuid(),
            user.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| team_role_from_str(&row.role)).transpose()
    }

    async fn clear_cart(&mut self, buyer: UserId) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            DELETE FROM cart_items
            WHERE cart_id IN (SELECT id FROM carts WHERE buyer_user_id = $1)
            "#,
            buyer.as_uuid(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        self.tx.commit().await.map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::wallet::PgWalletRepository;
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::OrderRepository;
    use kudicall_domain::wallet::entity::Wallet;
    use kudicall_domain::wallet::port::WalletRepository;
    use kudicall_domain::wallet::service::escrow;
    use rust_decimal::{dec, Decimal};

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn naira(amount: Decimal) -> Money {
        Money::new(amount, Currency::Ngn).unwrap()
    }

    fn fp() -> RequestFingerprint {
        RequestFingerprint::new("test-fp")
    }

    async fn insert_user(pool: &PgPool) -> UserId {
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

    /// A user with a wallet whose snapshot has been seeded to `opening`.
    async fn funded_user(pool: &PgPool, opening: Decimal) -> (UserId, LedgerAccount) {
        let user_id = insert_user(pool).await;
        let account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
        let wallet = Wallet::open(kudicall_common::WalletId::generate(), user_id, &account)
            .expect("wallet opens on its account");

        PgWalletRepository::new(pool.clone())
            .create(&wallet, &account)
            .await
            .expect("create wallet");

        sqlx::query!(
            "UPDATE ledger_balance_snapshots SET balance = $2 WHERE account_id = $1",
            account.id().as_uuid(),
            opening,
        )
        .execute(pool)
        .await
        .expect("seed opening balance");

        (user_id, account)
    }

    async fn insert_store(pool: &PgPool, owner: UserId) -> StoreId {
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

    async fn insert_product(pool: &PgPool, store_id: StoreId, price: Decimal) -> ProductId {
        let product_id = ProductId::generate();
        sqlx::query!(
            r#"
            INSERT INTO products (id, store_id, name, price_amount, is_active, created_at, updated_at)
            VALUES ($1, $2, 'Widget', $3, true, now(), now())
            "#,
            product_id.as_uuid(),
            store_id.as_uuid(),
            price,
        )
        .execute(pool)
        .await
        .unwrap();
        product_id
    }

    /// Post a real, balanced `Purchase` transaction (buyer debit, escrow
    /// credit — fee `0` so `build_purchase` yields exactly two legs) and
    /// return its id, so tests that need `orders.ledger_transaction_id` to
    /// satisfy its foreign key have a real row to point at rather than a
    /// dangling generated id.
    async fn seed_purchase_transaction(
        pool: &PgPool,
        buyer_account: &LedgerAccount,
        gross: Decimal,
    ) -> kudicall_common::LedgerTransactionId {
        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();

        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, Currency::Ngn)
            .await
            .unwrap()
            .unwrap();

        let transaction = escrow::build_purchase(
            buyer_account,
            &escrow_account,
            &tx.find_platform_account(LedgerAccountKind::PlatformRevenue, Currency::Ngn)
                .await
                .unwrap()
                .unwrap(),
            naira(gross),
            Money::zero(Currency::Ngn),
            kudicall_domain::wallet::value_object::InitiatedVia::Api,
        )
        .unwrap()
        .post(kudicall_common::LedgerTransactionId::generate(), now())
        .unwrap();

        let sequences = tx.append(&transaction).await.unwrap();
        let mut snapshots = tx
            .lock_snapshots(&[buyer_account.id(), escrow_account.id()])
            .await
            .unwrap();
        let accounts = [buyer_account, &escrow_account];
        for (entry, seq) in transaction.entries().iter().zip(sequences) {
            let account = *accounts
                .iter()
                .find(|a| a.id() == entry.account_id())
                .unwrap();
            let effect = account
                .signed_effect(entry.direction(), entry.amount())
                .unwrap();
            let snapshot = snapshots
                .iter_mut()
                .find(|s| s.account_id() == entry.account_id())
                .unwrap();
            snapshot.apply(seq, effect, now()).unwrap();
            tx.save_snapshot(snapshot).await.unwrap();
        }
        tx.commit().await.unwrap();

        transaction.id()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn idempotency_claim_then_replay(pool: PgPool) {
        let (buyer, _) = funded_user(&pool, dec!(0.00)).await;
        let key = IdempotencyKey::generate();
        let uow = PgOrderUnitOfWork::new(pool.clone());

        let mut tx = uow.begin().await.unwrap();
        let started = tx
            .claim_idempotency(buyer, key, "POST /v1/orders", &fp())
            .await
            .unwrap();
        assert!(matches!(started, IdempotencyOutcome::Started));
        tx.complete_idempotency(buyer, key, CachedResponse::new(r#""receipt""#.to_string()))
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx2 = uow.begin().await.unwrap();
        let replayed = tx2
            .claim_idempotency(buyer, key, "POST /v1/orders", &fp())
            .await
            .unwrap();
        match replayed {
            IdempotencyOutcome::Succeeded(response) => {
                assert_eq!(response.as_str(), r#""receipt""#);
            }
            other => panic!("expected Succeeded, got {other:?}"),
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_product_prices_resolves_active_products_only(pool: PgPool) {
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let active = insert_product(&pool, store, dec!(500.00)).await;
        let inactive = insert_product(&pool, store, dec!(300.00)).await;
        sqlx::query!(
            "UPDATE products SET is_active = false WHERE id = $1",
            inactive.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        let resolved = tx.find_product_prices(&[active, inactive]).await.unwrap();
        assert_eq!(resolved.len(), 1);
        assert!(resolved.contains_key(&active));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_purchase_transaction_posts_and_updates_snapshots(pool: PgPool) {
        let (_buyer, buyer_account) = funded_user(&pool, dec!(10_000.00)).await;
        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();

        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, Currency::Ngn)
            .await
            .unwrap()
            .unwrap();
        let revenue_account = tx
            .find_platform_account(LedgerAccountKind::PlatformRevenue, Currency::Ngn)
            .await
            .unwrap()
            .unwrap();

        let transaction = escrow::build_purchase(
            &buyer_account,
            &escrow_account,
            &revenue_account,
            naira(dec!(1000.00)),
            naira(dec!(50.0000)),
            kudicall_domain::wallet::value_object::InitiatedVia::Api,
        )
        .unwrap()
        .post(kudicall_common::LedgerTransactionId::generate(), now())
        .unwrap();

        let sequences = tx.append(&transaction).await.unwrap();
        let mut snapshots = tx
            .lock_snapshots(&[
                buyer_account.id(),
                escrow_account.id(),
                revenue_account.id(),
            ])
            .await
            .unwrap();
        let accounts = [&buyer_account, &escrow_account, &revenue_account];
        for (entry, seq) in transaction.entries().iter().zip(sequences) {
            let account = *accounts
                .iter()
                .find(|a| a.id() == entry.account_id())
                .unwrap();
            let effect = account
                .signed_effect(entry.direction(), entry.amount())
                .unwrap();
            let snapshot = snapshots
                .iter_mut()
                .find(|s| s.account_id() == entry.account_id())
                .unwrap();
            snapshot.apply(seq, effect, now()).unwrap();
            tx.save_snapshot(snapshot).await.unwrap();
        }
        tx.commit().await.unwrap();

        let buyer_balance = sqlx::query_scalar!(
            "SELECT balance FROM ledger_balance_snapshots WHERE account_id = $1",
            buyer_account.id().as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(buyer_balance, dec!(9000.00));

        let escrow_balance = sqlx::query_scalar!(
            "SELECT balance FROM ledger_balance_snapshots WHERE account_id = $1",
            escrow_account.id().as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(escrow_balance, dec!(950.0000));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_order_and_find_for_update_round_trips(pool: PgPool) {
        let (buyer, buyer_account) = funded_user(&pool, dec!(10_000.00)).await;
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let product = insert_product(&pool, store, dec!(500.00)).await;
        let ledger_transaction_id =
            seed_purchase_transaction(&pool, &buyer_account, dec!(1000.00)).await;

        let order_id = OrderId::generate();
        let order = Order::new(
            order_id,
            buyer,
            store,
            vec![OrderItem {
                id: OrderItemId::generate(),
                order_id,
                product_id: product,
                product_name: "Widget".to_string(),
                unit_price: Price::new(naira(dec!(500.00))).unwrap(),
                quantity: 2,
            }],
            naira(dec!(50.0000)),
            ledger_transaction_id,
            now(),
        );

        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_order(&order).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx2 = uow.begin().await.unwrap();
        let found = tx2.find_order_for_update(order.id).await.unwrap().unwrap();
        assert_eq!(found.id, order.id);
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].quantity, 2);
        assert_eq!(found.fee, naira(dec!(50.0000)));
        assert_eq!(found.status, OrderStatus::Placed);
        tx2.commit().await.unwrap();

        // Placing an order records that it was placed, at the order's own
        // creation time.
        let history =
            crate::postgres::commerce::order_repository::PgOrderRepository::new(pool.clone())
                .status_history(order.id)
                .await
                .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].status, OrderStatus::Placed);
        assert_eq!(history[0].occurred_at, order.created_at);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn update_order_status_persists(pool: PgPool) {
        let (buyer, buyer_account) = funded_user(&pool, dec!(10_000.00)).await;
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let ledger_transaction_id =
            seed_purchase_transaction(&pool, &buyer_account, dec!(1000.00)).await;
        let order = Order::new(
            OrderId::generate(),
            buyer,
            store,
            vec![],
            naira(dec!(0.00)),
            ledger_transaction_id,
            now(),
        );

        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_order(&order).await.unwrap();
        tx.update_order_status(order.id, OrderStatus::Completed)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let status = sqlx::query_scalar!(
            "SELECT status FROM orders WHERE id = $1",
            order.id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status, "completed");

        // The transition is logged after the placement, in the same
        // transaction, and matches the order's own updated_at.
        let history =
            crate::postgres::commerce::order_repository::PgOrderRepository::new(pool.clone())
                .status_history(order.id)
                .await
                .unwrap();
        let statuses: Vec<_> = history.iter().map(|e| e.status).collect();
        assert_eq!(statuses, vec![OrderStatus::Placed, OrderStatus::Completed]);
        let updated_at = sqlx::query_scalar!(
            "SELECT updated_at FROM orders WHERE id = $1",
            order.id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(history[1].occurred_at, updated_at);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_rolled_back_status_change_leaves_no_history(pool: PgPool) {
        let (buyer, buyer_account) = funded_user(&pool, dec!(10_000.00)).await;
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let ledger_transaction_id =
            seed_purchase_transaction(&pool, &buyer_account, dec!(1000.00)).await;
        let order = Order::new(
            OrderId::generate(),
            buyer,
            store,
            vec![],
            naira(dec!(0.00)),
            ledger_transaction_id,
            now(),
        );
        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_order(&order).await.unwrap();
        tx.commit().await.unwrap();

        // Change status, then drop the transaction without committing.
        let mut tx = uow.begin().await.unwrap();
        tx.update_order_status(order.id, OrderStatus::Cancelled)
            .await
            .unwrap();
        drop(tx);

        let history = crate::postgres::commerce::order_repository::PgOrderRepository::new(pool)
            .status_history(order.id)
            .await
            .unwrap();
        let statuses: Vec<_> = history.iter().map(|e| e.status).collect();
        assert_eq!(statuses, vec![OrderStatus::Placed]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_store_membership_resolves_role(pool: PgPool) {
        let (owner, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, owner).await;
        sqlx::query!(
            "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, 'owner', now())",
            store.as_uuid(),
            owner.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        let role = tx.find_store_membership(store, owner).await.unwrap();
        assert_eq!(role, Some(TeamRole::Owner));

        let stranger_role = tx
            .find_store_membership(store, UserId::generate())
            .await
            .unwrap();
        assert_eq!(stranger_role, None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn clear_cart_empties_items_but_keeps_the_cart_row(pool: PgPool) {
        let (buyer, _) = funded_user(&pool, dec!(0.00)).await;
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let product = insert_product(&pool, store, dec!(100.00)).await;

        let cart_id = kudicall_common::CartId::generate();
        sqlx::query!(
            "INSERT INTO carts (id, buyer_user_id, updated_at) VALUES ($1, $2, now())",
            cart_id.as_uuid(),
            buyer.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO cart_items (cart_id, product_id, quantity) VALUES ($1, $2, 1)",
            cart_id.as_uuid(),
            product.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.clear_cart(buyer).await.unwrap();
        tx.commit().await.unwrap();

        let remaining = sqlx::query_scalar!(
            "SELECT COUNT(*) AS \"count!\" FROM cart_items WHERE cart_id = $1",
            cart_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(remaining, 0);

        let cart_still_exists = sqlx::query_scalar!(
            "SELECT COUNT(*) AS \"count!\" FROM carts WHERE id = $1",
            cart_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(cart_still_exists, 1);
    }

    /// A concurrent `find_order_for_update` on the same order must block until
    /// the first transaction commits or rolls back — the exact guarantee
    /// `ConfirmDelivery` vs. `CancelOrder` racing on the same order relies on.
    #[sqlx::test(migrations = "../../migrations")]
    async fn find_order_for_update_blocks_a_concurrent_reader(pool: PgPool) {
        let (buyer, buyer_account) = funded_user(&pool, dec!(10_000.00)).await;
        let (seller, _) = funded_user(&pool, dec!(0.00)).await;
        let store = insert_store(&pool, seller).await;
        let ledger_transaction_id =
            seed_purchase_transaction(&pool, &buyer_account, dec!(1000.00)).await;
        let order = Order::new(
            OrderId::generate(),
            buyer,
            store,
            vec![],
            naira(dec!(0.00)),
            ledger_transaction_id,
            now(),
        );
        let uow = PgOrderUnitOfWork::new(pool.clone());
        let mut setup_tx = uow.begin().await.unwrap();
        setup_tx.create_order(&order).await.unwrap();
        setup_tx.commit().await.unwrap();

        let mut first = uow.begin().await.unwrap();
        first.find_order_for_update(order.id).await.unwrap();
        // `first` now holds the row lock, uncommitted.

        let second_uow = PgOrderUnitOfWork::new(pool.clone());
        let blocked = tokio::time::timeout(std::time::Duration::from_millis(300), async {
            let mut second = second_uow.begin().await.unwrap();
            second.find_order_for_update(order.id).await.unwrap();
        })
        .await;
        assert!(
            blocked.is_err(),
            "a concurrent FOR UPDATE read should block while the first holds the lock"
        );

        first.commit().await.unwrap();

        // Now that the first transaction released the lock, a fresh attempt
        // succeeds promptly.
        let mut third = uow.begin().await.unwrap();
        let found = third.find_order_for_update(order.id).await.unwrap();
        assert!(found.is_some());
    }
}

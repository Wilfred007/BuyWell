//! `FundWallet` (P7-10): credit a wallet from a payment the provider has
//! confirmed.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, LedgerTransactionId, Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::invariant::non_negative;
use kudicall_domain::wallet::port::{IdempotencyOutcome, RequestFingerprint, WalletUnitOfWork};
use kudicall_domain::wallet::service::funding;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerAccountKind};
use serde::{Deserialize, Serialize};

use crate::error::UseCaseError;
use crate::wallet::shared::{decode_receipt, encode_receipt, open_wallet_for, snapshot_for};

/// The "endpoint" a funding key is scoped to. Not an HTTP route: funding
/// arrives by webhook, and the scope exists so a provider reference can never
/// collide with a key a client chose for a transfer.
const ENDPOINT: &str = "webhook:funding";

/// A payment the provider has already confirmed.
pub struct FundWalletCommand {
    /// The user whose wallet is credited.
    pub user_id: UserId,
    /// The confirmed amount. Its currency selects the wallet and the gateway.
    pub amount: Money,
    /// Which provider confirmed it, e.g. `"paystack"`.
    pub provider: String,
    /// The provider's own reference for the payment.
    pub reference: String,
}

/// What a funding produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FundingReceipt {
    /// The ledger transaction that recorded the credit.
    pub transaction_id: LedgerTransactionId,
    /// The user credited.
    pub user_id: UserId,
    /// The amount credited.
    pub amount: Money,
    /// The wallet's balance afterwards.
    pub balance: Money,
}

/// Whether this call credited the wallet or recognised a redelivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FundingOutcome {
    /// The credit happened in this call.
    Credited(FundingReceipt),
    /// This provider reference had already been funded. **No** money moved.
    AlreadyFunded(FundingReceipt),
}

/// Credit a wallet from a settled provider payment.
pub struct FundWallet {
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl FundWallet {
    /// Build the use case.
    pub fn new(
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            unit_of_work,
            clock,
            realtime,
        }
    }

    /// Record a confirmed funding.
    ///
    /// # What this does not do
    ///
    /// It does not decide that a payment happened. The caller — a webhook
    /// handler that has verified the provider's signature — has that
    /// confirmation in hand. Calling this on an unverified event credits a
    /// wallet on a stranger's say-so.
    ///
    /// # Transaction boundary
    ///
    /// One transaction: the idempotency claim, opening the user's wallet if this
    /// is their first money, the locks, the entries, both snapshots, and the
    /// replay record. No external call is inside it — the provider has already
    /// been heard from.
    ///
    /// # Idempotency
    ///
    /// The key is **derived** from `(provider, reference)`
    /// ([`IdempotencyKey::derive`]), because a webhook carries no client key but
    /// every redelivery names the same reference. A redelivered event therefore
    /// finds its own completed claim and returns the original receipt. The
    /// unique index on `ledger_transactions.idempotency_key` is the second
    /// guard, independent of this one.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::IdempotencyInFlight`] if the same event is mid-flight
    ///   on another worker.
    /// - [`UseCaseError::IdempotencyConflict`] if the same reference arrives
    ///   with a **different amount** — a provider contradicting itself, which
    ///   must be looked at rather than guessed at.
    /// - [`DomainError::AccountNotFound`] if no gateway account is seeded for
    ///   the currency.
    pub async fn execute(
        &self,
        command: FundWalletCommand,
    ) -> Result<FundingOutcome, UseCaseError> {
        let currency = command.amount.currency();
        let now = self.clock.now();
        let key = IdempotencyKey::derive(&command.provider, &command.reference);
        // The amount is part of the fingerprint on purpose: the same reference
        // for a different amount is the provider contradicting itself, and
        // replaying the first receipt would hide it.
        let fingerprint = RequestFingerprint::new(format!(
            "{}:{}:{}",
            command.user_id,
            command.amount.amount(),
            currency.code()
        ));

        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(command.user_id, key, ENDPOINT, &fingerprint)
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(FundingOutcome::AlreadyFunded(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "funding claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        // First money for this user is normal, not exceptional: funding is how
        // most people's wallets begin.
        let wallet = match tx.find_wallet(command.user_id, currency).await? {
            Some(wallet) => wallet,
            None => open_wallet_for(&mut tx, command.user_id, currency).await?,
        };

        let wallet_account = tx
            .find_account(wallet.account_id())
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let gateway_account = tx
            .find_platform_account(LedgerAccountKind::PaymentGateway, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        let mut snapshots = tx
            .lock_snapshots(&[wallet_account.id(), gateway_account.id()])
            .await?;

        let transaction = funding::build(
            &gateway_account,
            &wallet_account,
            command.amount,
            InitiatedVia::Webhook,
        )?
        // Names the rail, so one provider's reconciliation job does not mistake
        // another's credits for its own missing ones.
        .description(funding::description_for(&command.provider))
        .idempotency_key(key)
        .post(LedgerTransactionId::generate(), now)?;

        let sequences = tx.append(&transaction).await?;

        for (entry, seq) in transaction.entries().iter().zip(sequences) {
            let account = if entry.account_id() == wallet_account.id() {
                &wallet_account
            } else {
                &gateway_account
            };
            let effect = account.signed_effect(entry.direction(), entry.amount())?;
            let snapshot = snapshots
                .iter_mut()
                .find(|snapshot| snapshot.account_id() == entry.account_id())
                .ok_or(DomainError::AccountNotFound)?;

            non_negative::check(account, snapshot.balance(), effect)?;
            snapshot.apply(seq, effect, now)?;
            tx.save_snapshot(snapshot).await?;
        }

        let receipt = FundingReceipt {
            transaction_id: transaction.id(),
            user_id: command.user_id,
            amount: command.amount,
            balance: snapshot_for(&snapshots, wallet_account.id())?.balance(),
        };

        tx.complete_idempotency(command.user_id, key, encode_receipt(&receipt)?)
            .await?;
        tx.commit().await?;

        // Best-effort, after commit.
        if let Err(e) = self
            .realtime
            .publish(
                command.user_id,
                RealtimeEvent::BalanceUpdated {
                    new_balance: receipt.balance,
                    transaction_kind: "funding".to_string(),
                    amount: receipt.amount,
                    transaction_id: receipt.transaction_id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish BalanceUpdated event: {e}");
        }
        if let Err(e) = self
            .realtime
            .publish(
                command.user_id,
                RealtimeEvent::TransactionNotification {
                    transaction_kind: "funding".to_string(),
                    amount: receipt.amount,
                    description: format!("Wallet funded with {}", receipt.amount),
                    transaction_id: receipt.transaction_id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish TransactionNotification event: {e}");
        }

        Ok(FundingOutcome::Credited(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{FakeWalletUnitOfWork, SharedStore, Store};
    use kudicall_common::{Currency, LedgerAccountId, TestClock, WalletId};
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant"),
        ))
    }

    /// A store with the seeded gateway account and nothing else.
    fn store_with_gateway() -> (SharedStore, LedgerAccountId) {
        let mut store = Store::default();
        let gateway = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PaymentGateway,
            Currency::Ngn,
        )
        .expect("a platform account");
        let id = gateway.id();
        store.with_platform_account(gateway, Money::zero(Currency::Ngn));
        (Arc::new(Mutex::new(store)), id)
    }

    fn use_case(store: &SharedStore) -> FundWallet {
        FundWallet::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(store))),
            clock(),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        )
    }

    fn command(user_id: UserId, amount: rust_decimal::Decimal) -> FundWalletCommand {
        FundWalletCommand {
            user_id,
            amount: naira(amount),
            provider: "paystack".to_string(),
            reference: "T123456789".to_string(),
        }
    }

    #[tokio::test]
    async fn funding_credits_a_first_time_user_and_opens_their_wallet() {
        let (store, gateway) = store_with_gateway();
        let user_id = UserId::generate();

        let outcome = use_case(&store)
            .execute(command(user_id, dec!(5000)))
            .await
            .expect("the funding is recorded");

        let receipt = match outcome {
            FundingOutcome::Credited(receipt) => receipt,
            other => panic!("expected a credit, got {other:?}"),
        };
        assert_eq!(receipt.balance, naira(dec!(5000)));

        let store = store.lock().expect("not poisoned");
        let wallet = store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == user_id)
            .expect("their wallet was opened on the way");
        assert_eq!(store.balance(wallet.account_id()), Some(naira(dec!(5000))));
        // The gateway is debit-normal, so a funding grows it: the processor now
        // owes us this money.
        assert_eq!(store.balance(gateway), Some(naira(dec!(5000))));
    }

    #[tokio::test]
    async fn a_redelivered_webhook_credits_nothing_and_returns_the_first_receipt() {
        // The property the derived key exists for.
        let (store, _) = store_with_gateway();
        let user_id = UserId::generate();
        let use_case = use_case(&store);

        let first = use_case
            .execute(command(user_id, dec!(2500)))
            .await
            .expect("first delivery");
        let second = use_case
            .execute(command(user_id, dec!(2500)))
            .await
            .expect("redelivery");

        match (first, second) {
            (FundingOutcome::Credited(credited), FundingOutcome::AlreadyFunded(replayed)) => {
                assert_eq!(credited, replayed);
            }
            other => panic!("expected credit then replay, got {other:?}"),
        }

        let store = store.lock().expect("not poisoned");
        let wallet = store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == user_id)
            .expect("wallet");
        assert_eq!(
            store.balance(wallet.account_id()),
            Some(naira(dec!(2500))),
            "2500, not 5000"
        );
        assert_eq!(store.transactions.len(), 1);
    }

    #[tokio::test]
    async fn the_same_reference_with_a_different_amount_is_a_conflict() {
        // A provider contradicting itself is something to look at, not to
        // resolve by guessing which amount was real.
        let (store, _) = store_with_gateway();
        let user_id = UserId::generate();
        let use_case = use_case(&store);

        use_case
            .execute(command(user_id, dec!(2500)))
            .await
            .expect("first delivery");

        let conflict = use_case.execute(command(user_id, dec!(9000))).await;
        assert!(matches!(conflict, Err(UseCaseError::IdempotencyConflict)));
    }

    #[tokio::test]
    async fn funding_an_existing_wallet_adds_to_it() {
        let (store, _) = store_with_gateway();
        let user_id = UserId::generate();
        {
            let mut guard = store.lock().expect("not poisoned");
            let account =
                LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
            let wallet = Wallet::open(WalletId::generate(), user_id, &account).expect("opens");
            guard.with_wallet(wallet, account, naira(dec!(1000)));
        }

        let outcome = use_case(&store)
            .execute(command(user_id, dec!(500)))
            .await
            .expect("funding");

        match outcome {
            FundingOutcome::Credited(receipt) => assert_eq!(receipt.balance, naira(dec!(1500))),
            other => panic!("expected a credit, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn funding_without_a_seeded_gateway_account_fails_loudly() {
        // Rather than inventing an account to credit from, which would put money
        // into the ledger from nowhere.
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let refused = use_case(&store)
            .execute(command(UserId::generate(), dec!(100)))
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::AccountNotFound))
        ));
    }

    #[tokio::test]
    async fn publishes_balance_updated_and_transaction_notification_on_credit() {
        let (store, _) = store_with_gateway();
        let user_id = UserId::generate();
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());

        let outcome = FundWallet::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock(),
            realtime.clone(),
        )
        .execute(command(user_id, dec!(2500)))
        .await
        .expect("the funding is recorded");

        let receipt = match outcome {
            FundingOutcome::Credited(receipt) => receipt,
            other => panic!("expected a credit, got {other:?}"),
        };

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 2);
        assert_eq!(published[0].0, user_id);
        assert_eq!(
            published[0].1,
            kudicall_domain::realtime::RealtimeEvent::BalanceUpdated {
                new_balance: receipt.balance,
                transaction_kind: "funding".to_string(),
                amount: receipt.amount,
                transaction_id: receipt.transaction_id,
            }
        );
        assert!(matches!(
            published[1].1,
            kudicall_domain::realtime::RealtimeEvent::TransactionNotification { .. }
        ));
    }

    #[tokio::test]
    async fn a_replayed_redelivery_publishes_nothing() {
        let (store, _) = store_with_gateway();
        let user_id = UserId::generate();
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let use_case = FundWallet::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock(),
            realtime.clone(),
        );

        use_case
            .execute(command(user_id, dec!(2500)))
            .await
            .expect("first delivery");
        realtime.published.lock().unwrap().clear();

        use_case
            .execute(command(user_id, dec!(2500)))
            .await
            .expect("redelivery");

        assert!(
            realtime.published.lock().unwrap().is_empty(),
            "a replay must not publish a second time"
        );
    }
}

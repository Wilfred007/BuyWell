//! `PayFromWallet` (P7-10): pay for a purchase from a wallet, into escrow.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, LedgerTransactionId, Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::invariant::non_negative;
use kudicall_domain::wallet::port::{IdempotencyOutcome, RequestFingerprint, WalletUnitOfWork};
use kudicall_domain::wallet::service::escrow;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerAccountKind};
use serde::{Deserialize, Serialize};

use crate::error::UseCaseError;
use crate::wallet::shared::{decode_receipt, encode_receipt, load_account, snapshot_for};

/// The endpoint a payment key is scoped to.
const ENDPOINT: &str = "POST /v1/wallet/pay";

/// A request to pay for a purchase from a wallet.
///
/// **The fee is an amount, never a rate.** Nothing in this layer knows how it
/// was computed; the caller does, and the commerce phase decides where that
/// number comes from. Keeping the rate out of here is deliberate — a
/// commercial number that lives in code becomes a commercial number nobody
/// remembers agreeing to (O1 decision D-2).
pub struct PayFromWalletCommand {
    /// The paying user.
    pub buyer: UserId,
    /// The total the buyer is charged.
    pub gross: Money,
    /// The platform's cut of `gross`, already computed. May be zero.
    pub fee: Money,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request, so a key reused for a different purchase is
    /// refused rather than answered with the first one's result.
    pub fingerprint: RequestFingerprint,
}

/// What a payment produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentReceipt {
    /// The ledger transaction that recorded the payment.
    pub transaction_id: LedgerTransactionId,
    /// What the buyer was charged.
    pub gross: Money,
    /// The platform's cut.
    pub fee: Money,
    /// What is now held in escrow on the seller's behalf: `gross - fee`.
    pub held_in_escrow: Money,
    /// The buyer's balance afterwards.
    pub buyer_balance: Money,
}

/// Whether this call took the money or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentOutcome {
    /// The payment happened in this call.
    Paid(PaymentReceipt),
    /// This key had already completed; **no** money moved.
    Replayed(PaymentReceipt),
}

/// Pay for a purchase from a wallet, holding the seller's share in escrow.
pub struct PayFromWallet {
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    clock: Arc<dyn Clock>,
}

impl PayFromWallet {
    /// Build the use case.
    pub fn new(unit_of_work: Arc<dyn WalletUnitOfWork>, clock: Arc<dyn Clock>) -> Self {
        Self {
            unit_of_work,
            clock,
        }
    }

    /// Take payment for a purchase.
    ///
    /// Three legs: **debit** the buyer `gross`, **credit** escrow `gross - fee`,
    /// **credit** platform revenue `fee`. A zero fee yields two legs rather than
    /// a zero-amount third one, which would be noise in the journal.
    ///
    /// # Why escrow
    ///
    /// The seller is not paid here. Their share is held until the order
    /// completes, and releasing it is a separate movement — otherwise a buyer's
    /// money is gone the moment they press pay, with delivery still owed.
    ///
    /// # Transaction boundary
    ///
    /// One transaction: the claim, the locks on all three accounts, the
    /// sufficiency check, the entries, every snapshot, and the replay record.
    /// Nothing external is inside it.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::WalletNotFound`] if the buyer has no wallet in the
    ///   currency.
    /// - [`DomainError::InsufficientFunds`] if their spendable balance is short.
    /// - [`DomainError::FeeExceedsGross`] if the fee is larger than the total.
    /// - [`DomainError::AccountNotFound`] if the escrow or revenue account is not
    ///   seeded for the currency.
    pub async fn execute(
        &self,
        command: PayFromWalletCommand,
    ) -> Result<PaymentOutcome, UseCaseError> {
        let currency = command.gross.currency();
        let now = self.clock.now();
        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(
                command.buyer,
                command.idempotency_key,
                ENDPOINT,
                &command.fingerprint,
            )
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(PaymentOutcome::Replayed(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "payment claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        // No wallet is opened for a buyer here, unlike funding or receiving a
        // transfer: paying from an account that has never existed is not a first
        // step, it is a mistake.
        let buyer_wallet =
            tx.find_wallet(command.buyer, currency)
                .await?
                .ok_or(UseCaseError::WalletNotFound {
                    user_id: command.buyer,
                    currency,
                })?;

        let buyer_account = load_account(&mut tx, buyer_wallet.account_id()).await?;
        let escrow_account = tx
            .find_platform_account(LedgerAccountKind::Escrow, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let revenue_account = tx
            .find_platform_account(LedgerAccountKind::PlatformRevenue, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        let mut snapshots = tx
            .lock_snapshots(&[
                buyer_account.id(),
                escrow_account.id(),
                revenue_account.id(),
            ])
            .await?;

        let pending_debits = tx.pending_debits(buyer_account.id()).await?;
        let posted = snapshot_for(&snapshots, buyer_account.id())?.balance();
        let available = buyer_wallet.available_balance(posted, pending_debits)?;
        if (available - command.gross)
            .map_err(DomainError::from)?
            .is_negative()
        {
            return Err(DomainError::InsufficientFunds {
                balance: available,
                required: command.gross,
            }
            .into());
        }

        let transaction = escrow::build_purchase(
            &buyer_account,
            &escrow_account,
            &revenue_account,
            command.gross,
            command.fee,
            InitiatedVia::Api,
        )?
        .initiated_by(command.buyer)
        .idempotency_key(command.idempotency_key)
        .post(LedgerTransactionId::generate(), now)?;

        let sequences = tx.append(&transaction).await?;
        let accounts = [&buyer_account, &escrow_account, &revenue_account];

        for (entry, seq) in transaction.entries().iter().zip(sequences) {
            let account = accounts
                .iter()
                .find(|account| account.id() == entry.account_id())
                .ok_or(DomainError::AccountNotFound)?;
            let effect = account.signed_effect(entry.direction(), entry.amount())?;
            let snapshot = snapshots
                .iter_mut()
                .find(|snapshot| snapshot.account_id() == entry.account_id())
                .ok_or(DomainError::AccountNotFound)?;

            non_negative::check(account, snapshot.balance(), effect)?;
            snapshot.apply(seq, effect, now)?;
            tx.save_snapshot(snapshot).await?;
        }

        let receipt = PaymentReceipt {
            transaction_id: transaction.id(),
            gross: command.gross,
            fee: command.fee,
            held_in_escrow: (command.gross - command.fee).map_err(DomainError::from)?,
            buyer_balance: snapshot_for(&snapshots, buyer_account.id())?.balance(),
        };

        tx.complete_idempotency(
            command.buyer,
            command.idempotency_key,
            encode_receipt(&receipt)?,
        )
        .await?;
        tx.commit().await?;

        Ok(PaymentOutcome::Paid(receipt))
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

    struct Fixture {
        store: SharedStore,
        use_case: PayFromWallet,
        buyer: UserId,
        escrow: LedgerAccountId,
        revenue: LedgerAccountId,
    }

    fn platform(kind: LedgerAccountKind) -> LedgerAccount {
        LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Ngn)
            .expect("a platform account")
    }

    fn fixture(buyer_opening: rust_decimal::Decimal) -> Fixture {
        let mut store = Store::default();

        let buyer = UserId::generate();
        let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), buyer, Currency::Ngn);
        let wallet = Wallet::open(WalletId::generate(), buyer, &account).expect("opens");
        store.with_wallet(wallet, account, naira(buyer_opening));

        let escrow = platform(LedgerAccountKind::Escrow);
        let revenue = platform(LedgerAccountKind::PlatformRevenue);
        let (escrow_id, revenue_id) = (escrow.id(), revenue.id());
        store.with_platform_account(escrow, Money::zero(Currency::Ngn));
        store.with_platform_account(revenue, Money::zero(Currency::Ngn));

        let store: SharedStore = Arc::new(Mutex::new(store));
        Fixture {
            use_case: PayFromWallet::new(
                Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
                clock(),
            ),
            store,
            buyer,
            escrow: escrow_id,
            revenue: revenue_id,
        }
    }

    fn command(
        fixture: &Fixture,
        gross: rust_decimal::Decimal,
        fee: rust_decimal::Decimal,
    ) -> PayFromWalletCommand {
        PayFromWalletCommand {
            buyer: fixture.buyer,
            gross: naira(gross),
            fee: naira(fee),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("order-1"),
        }
    }

    fn buyer_balance(fixture: &Fixture) -> Money {
        let store = fixture.store.lock().expect("not poisoned");
        let account = store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == fixture.buyer)
            .expect("the buyer has a wallet")
            .account_id();
        store.balance(account).expect("a snapshot")
    }

    #[tokio::test]
    async fn a_payment_splits_between_escrow_and_revenue() {
        let fixture = fixture(dec!(10000));

        let outcome = fixture
            .use_case
            .execute(command(&fixture, dec!(5000), dec!(250)))
            .await
            .expect("the payment succeeds");

        let receipt = match outcome {
            PaymentOutcome::Paid(receipt) => receipt,
            other => panic!("expected a payment, got {other:?}"),
        };
        assert_eq!(receipt.held_in_escrow, naira(dec!(4750)));
        assert_eq!(receipt.buyer_balance, naira(dec!(5000)));

        let store = fixture.store.lock().expect("not poisoned");
        assert_eq!(store.balance(fixture.escrow), Some(naira(dec!(4750))));
        assert_eq!(store.balance(fixture.revenue), Some(naira(dec!(250))));
        assert_eq!(store.transactions[0].entries().len(), 3);
    }

    #[tokio::test]
    async fn a_zero_fee_produces_two_legs_not_an_empty_third() {
        let fixture = fixture(dec!(1000));

        fixture
            .use_case
            .execute(command(&fixture, dec!(400), dec!(0)))
            .await
            .expect("a fee-free purchase is still a purchase");

        let store = fixture.store.lock().expect("not poisoned");
        assert_eq!(store.transactions[0].entries().len(), 2);
        assert_eq!(store.balance(fixture.escrow), Some(naira(dec!(400))));
        assert_eq!(store.balance(fixture.revenue), Some(naira(dec!(0))));
    }

    #[tokio::test]
    async fn a_fee_larger_than_the_total_is_refused() {
        // It would credit escrow a negative amount, which is a movement in the
        // wrong direction wearing a fee's clothes.
        let fixture = fixture(dec!(1000));

        let refused = fixture
            .use_case
            .execute(command(&fixture, dec!(100), dec!(150)))
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::FeeExceedsGross))
        ));
        assert_eq!(buyer_balance(&fixture), naira(dec!(1000)));
    }

    #[tokio::test]
    async fn a_buyer_who_cannot_afford_it_is_refused_and_nothing_is_written() {
        let fixture = fixture(dec!(100));

        let refused = fixture
            .use_case
            .execute(command(&fixture, dec!(5000), dec!(50)))
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
        ));
        assert_eq!(buyer_balance(&fixture), naira(dec!(100)));
        let store = fixture.store.lock().expect("not poisoned");
        assert!(store.transactions.is_empty());
        assert!(store.claims.is_empty(), "and the claim was released");
    }

    #[tokio::test]
    async fn a_retried_key_replays_and_charges_once() {
        let fixture = fixture(dec!(10000));
        let command = command(&fixture, dec!(1000), dec!(100));
        let key = command.idempotency_key;

        let first = fixture.use_case.execute(command).await.expect("first");
        let second = fixture
            .use_case
            .execute(PayFromWalletCommand {
                buyer: fixture.buyer,
                gross: naira(dec!(1000)),
                fee: naira(dec!(100)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("order-1"),
            })
            .await
            .expect("retry");

        match (first, second) {
            (PaymentOutcome::Paid(paid), PaymentOutcome::Replayed(replayed)) => {
                assert_eq!(paid, replayed);
            }
            other => panic!("expected pay then replay, got {other:?}"),
        }
        assert_eq!(buyer_balance(&fixture), naira(dec!(9000)));
    }

    #[tokio::test]
    async fn a_buyer_with_no_wallet_is_told_so_rather_than_given_one() {
        // Unlike funding or receiving a transfer, paying from an account that has
        // never existed is a mistake, not a first step.
        let mut store = Store::default();
        store.with_platform_account(
            platform(LedgerAccountKind::Escrow),
            Money::zero(Currency::Ngn),
        );
        store.with_platform_account(
            platform(LedgerAccountKind::PlatformRevenue),
            Money::zero(Currency::Ngn),
        );
        let store: SharedStore = Arc::new(Mutex::new(store));

        let refused = PayFromWallet::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock(),
        )
        .execute(PayFromWalletCommand {
            buyer: UserId::generate(),
            gross: naira(dec!(10)),
            fee: naira(dec!(1)),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("order-x"),
        })
        .await;

        assert!(matches!(refused, Err(UseCaseError::WalletNotFound { .. })));
    }
}

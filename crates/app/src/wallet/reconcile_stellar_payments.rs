//! `ReconcileStellarPayments`: diff Horizon's own record of payments to the
//! platform account against the ledger, and record what disagrees.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, Currency, IdempotencyKey, Money, ReconciliationIssueId};
use kudicall_domain::wallet::entity::{ReconciliationIssue, StellarObservedPayment};
use kudicall_domain::wallet::port::{
    LedgerRepository, ObservationStatus, PaymentProvider, ReconciliationIssueRepository,
    StellarObservedPaymentStore, StellarPaymentFetcher,
};
use kudicall_domain::wallet::service::funding;
use kudicall_domain::wallet::service::reconciliation::{
    classify, LedgerRecord, Mismatch, ProviderRecord, ProviderStatus,
};
use kudicall_domain::wallet::value_object::LedgerTransactionKind;

use crate::error::UseCaseError;
use crate::wallet::reconciliation_outcome::ReconciliationOutcome;

/// How recent a payment must be to be left alone.
///
/// The watcher is a stream and a credit is a few round trips; a payment that
/// closed seconds ago is *in flight*, not missing. Reporting it would page
/// someone for a deposit that is about to credit on its own.
const IN_FLIGHT_GRACE: Duration = Duration::minutes(10);

/// How much earlier than the ledger window the Horizon fetch starts.
///
/// The ledger side of the diff is windowed by when a credit was **written**; the
/// Horizon side by when the payment **closed**. A payment that closed just before
/// the window and was credited just inside it would otherwise appear in the ledger
/// pass with nothing on the provider side to match — a false critical.
const FETCH_MARGIN: Duration = Duration::hours(1);

/// The ledger holds four places; Stellar carries seven.
const LEDGER_SCALE: u32 = 4;

/// Reconcile Stellar deposits against the ledger for a trailing window.
pub struct ReconcileStellarPayments {
    fetcher: Arc<dyn StellarPaymentFetcher>,
    observations: Arc<dyn StellarObservedPaymentStore>,
    ledger: Arc<dyn LedgerRepository>,
    issues: Arc<dyn ReconciliationIssueRepository>,
    clock: Arc<dyn Clock>,
}

impl ReconcileStellarPayments {
    /// Build the use case.
    pub fn new(
        fetcher: Arc<dyn StellarPaymentFetcher>,
        observations: Arc<dyn StellarObservedPaymentStore>,
        ledger: Arc<dyn LedgerRepository>,
        issues: Arc<dyn ReconciliationIssueRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            fetcher,
            observations,
            ledger,
            issues,
            clock,
        }
    }

    /// Run one pass over the trailing `window`.
    ///
    /// # What counts as a mismatch
    ///
    /// Not every payment is supposed to have a ledger entry. A payment the watcher
    /// recorded as held, unmatched or rejected is *correctly* absent from the
    /// ledger — the observation row is its explanation. So the forward direction,
    /// Horizon → ledger, asks three different questions:
    ///
    /// - **No observation at all** (past the in-flight grace): the watcher never
    ///   saw it. Money moved on-chain and nothing recorded it —
    ///   [`Mismatch::MissingFromLedger`].
    /// - **Observed as credited**: the ledger entry must exist, for the same
    ///   amount. Compared through [`classify`], so the severity table is the one
    ///   Paystack's job uses.
    /// - **Observed as anything else**: skipped. A person works that queue; it is
    ///   not a reconciliation finding.
    ///
    /// The reverse direction — a Stellar-marked funding in the ledger that Horizon
    /// never listed — is [`Mismatch::MissingFromProvider`]: a credit with no money
    /// behind it.
    ///
    /// # Errors
    ///
    /// The fetch failing, or a storage error — propagated, never swallowed. A
    /// pass that could not read Horizon must not report itself healthy.
    pub async fn execute(&self, window: Duration) -> Result<ReconciliationOutcome, UseCaseError> {
        let now = self.clock.now();
        let since = now - window;
        let mut outcome = ReconciliationOutcome::default();
        let mut seen_keys: HashSet<IdempotencyKey> = HashSet::new();

        for payment in self.fetcher.list_since(since - FETCH_MARGIN).await? {
            // A failed transaction moved nothing, so there is nothing to agree on.
            if !payment.successful() {
                continue;
            }

            let reference = payment.reference();
            let key = IdempotencyKey::derive(PaymentProvider::Stellar.as_str(), &reference);
            // Counted as seen even if it is not diffed below: the reverse pass
            // asks "did Horizon mention this?", and it did.
            seen_keys.insert(key);

            if now - payment.ledger_closed_at() < IN_FLIGHT_GRACE {
                continue;
            }

            let observed = self
                .observations
                .find(payment.tx_hash(), payment.op_index())
                .await?;

            let mismatch_and_ledger_tx = match observed {
                None => Some((Mismatch::MissingFromLedger, None)),
                Some(recorded) if recorded.status != ObservationStatus::Credited => None,
                Some(_) => {
                    let ledger_tx = self.ledger.find_by_idempotency_key(key).await?;
                    let ledger_record = match &ledger_tx {
                        Some(tx) => Some(LedgerRecord {
                            transaction_id: tx.id(),
                            status: tx.status(),
                            amount: tx.total_credits()?,
                            created_at: tx.created_at(),
                        }),
                        None => None,
                    };
                    let provider_record = ProviderRecord {
                        status: ProviderStatus::Settled,
                        amount: creditable_amount(&payment),
                    };
                    classify(ledger_record.as_ref(), Some(&provider_record), now)
                        .map(|mismatch| (mismatch, ledger_record.map(|l| l.transaction_id)))
                }
            };

            if let Some((mismatch, ledger_transaction_id)) = mismatch_and_ledger_tx {
                self.record(
                    Some(reference),
                    ledger_transaction_id,
                    mismatch,
                    &mut outcome,
                )
                .await?;
            }
        }

        for tx in self
            .ledger
            .find_since(LedgerTransactionKind::Funding, since)
            .await?
        {
            // Only Stellar's own credits. Paystack's are its job's to reconcile,
            // and the two jobs must not each report the other's as missing.
            if funding::marked_provider(tx.description()) != Some(PaymentProvider::Stellar.as_str())
            {
                continue;
            }
            if tx
                .idempotency_key()
                .is_some_and(|key| seen_keys.contains(&key))
            {
                continue;
            }

            let ledger_record = LedgerRecord {
                transaction_id: tx.id(),
                status: tx.status(),
                amount: tx.total_credits()?,
                created_at: tx.created_at(),
            };
            if let Some(mismatch) = classify(Some(&ledger_record), None, now) {
                self.record(None, Some(tx.id()), mismatch, &mut outcome)
                    .await?;
            }
        }

        Ok(outcome)
    }

    async fn record(
        &self,
        provider_reference: Option<String>,
        ledger_transaction_id: Option<kudicall_common::LedgerTransactionId>,
        mismatch: Mismatch,
        outcome: &mut ReconciliationOutcome,
    ) -> Result<(), UseCaseError> {
        self.issues
            .record(&ReconciliationIssue::detected(
                ReconciliationIssueId::generate(),
                PaymentProvider::Stellar,
                provider_reference,
                ledger_transaction_id,
                mismatch,
                self.clock.now(),
            ))
            .await?;
        outcome.record(mismatch.severity());
        Ok(())
    }
}

/// What the ledger should hold for `payment`: its amount truncated to four places,
/// in USD — exactly what `decide` credits.
fn creditable_amount(payment: &StellarObservedPayment) -> Money {
    let narrowed = payment.amount().trunc_with_scale(LEDGER_SCALE);
    // Cannot fail: just cut to the permitted scale. `zero` is the safe fallback, and
    // it would surface as an amount mismatch rather than hide.
    Money::new(narrowed, Currency::Usd).unwrap_or_else(|_| Money::zero(Currency::Usd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::credit_stellar_deposit::CreditStellarDeposit;
    use crate::wallet::fund_wallet::FundWallet;
    use crate::wallet::testing::{
        FakeFundingIntentRepository, FakeLedgerRepository, FakeRealtimePublisher,
        FakeStellarFundingIntents, FakeStellarObservedPaymentStore, FakeStellarPaymentFetcher,
        FakeWalletUnitOfWork, SharedIntents, SharedMemos, SharedObservations, SharedStore, Store,
    };
    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use kudicall_common::{LedgerAccountId, TestClock, UserId};
    use kudicall_domain::error::DomainError;
    use kudicall_domain::wallet::entity::{
        FundingIntent, LedgerAccount, LedgerTransaction, StoredLedgerTransaction,
    };
    use kudicall_domain::wallet::service::stellar_deposit::StellarDepositPolicy;
    use kudicall_domain::wallet::value_object::{
        LedgerAccountKind, StellarAddress, StellarAsset, StellarMemo, StellarTxHash,
    };
    use rust_decimal::{dec, Decimal};
    use std::collections::HashMap;
    use std::sync::Mutex;

    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const SENDER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";
    const MEMO: i64 = 4242;

    fn addr(s: &str) -> StellarAddress {
        StellarAddress::parse(s).unwrap()
    }

    fn t0() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    /// "Now" for the reconciliation pass: well after every payment below closed.
    fn now() -> DateTime<Utc> {
        t0() + Duration::hours(3)
    }

    fn usd(amount: Decimal) -> Money {
        Money::new(amount, Currency::Usd).expect("within the scale bound")
    }

    #[derive(Default)]
    struct FakeIssues(Mutex<Vec<ReconciliationIssue>>);

    #[async_trait]
    impl ReconciliationIssueRepository for FakeIssues {
        async fn record(&self, issue: &ReconciliationIssue) -> Result<(), DomainError> {
            self.0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(issue.clone());
            Ok(())
        }
    }

    struct Fixture {
        credit: CreditStellarDeposit,
        store: SharedStore,
        observations: SharedObservations,
        issues: Arc<FakeIssues>,
    }

    fn fixture() -> Fixture {
        let user_id = UserId::generate();
        let mut store = Store::default();
        store.with_platform_account(
            LedgerAccount::platform(
                LedgerAccountId::generate(),
                LedgerAccountKind::PaymentGateway,
                Currency::Usd,
            )
            .expect("a platform account"),
            Money::zero(Currency::Usd),
        );
        let store: SharedStore = Arc::new(Mutex::new(store));
        let intents: SharedIntents = Arc::new(Mutex::new(vec![FundingIntent::open(
            "kc_ref",
            user_id,
            usd(dec!(50)),
            t0(),
            Duration::hours(24),
        )
        .unwrap()]));
        let memos: SharedMemos =
            Arc::new(Mutex::new(HashMap::from([(MEMO, "kc_ref".to_string())])));
        let observations: SharedObservations = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(TestClock::new(t0() + Duration::hours(2)));

        let credit = CreditStellarDeposit::new(
            StellarDepositPolicy::new(addr(PLATFORM), addr(ISSUER)),
            Arc::new(FakeStellarFundingIntents::new(Arc::clone(&intents), memos)),
            Arc::new(FakeFundingIntentRepository::new(intents)),
            Arc::new(FakeStellarObservedPaymentStore::new(Arc::clone(
                &observations,
            ))),
            Arc::new(FundWallet::new(
                Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
                clock.clone(),
                Arc::new(FakeRealtimePublisher::default()),
            )),
            clock,
        );

        Fixture {
            credit,
            store,
            observations,
            issues: Arc::new(FakeIssues::default()),
        }
    }

    fn payment(
        amount: Decimal,
        memo: StellarMemo,
        closed_at: DateTime<Utc>,
        ok: bool,
    ) -> StellarObservedPayment {
        StellarObservedPayment::new(
            StellarTxHash::parse(HASH).unwrap(),
            0,
            "1",
            addr(SENDER),
            addr(PLATFORM),
            StellarAsset::credit("USDC", addr(ISSUER)).unwrap(),
            amount,
            memo,
            closed_at,
            ok,
        )
        .unwrap()
    }

    fn good() -> StellarObservedPayment {
        payment(
            dec!(50),
            StellarMemo::Id(MEMO as u64),
            t0() + Duration::hours(1),
            true,
        )
    }

    async fn reconcile(
        f: &Fixture,
        fetched: Result<Vec<StellarObservedPayment>, String>,
    ) -> Result<ReconciliationOutcome, UseCaseError> {
        ReconcileStellarPayments::new(
            Arc::new(FakeStellarPaymentFetcher { payments: fetched }),
            Arc::new(FakeStellarObservedPaymentStore::new(Arc::clone(
                &f.observations,
            ))),
            Arc::new(FakeLedgerRepository::new(Arc::clone(&f.store))),
            f.issues.clone(),
            Arc::new(TestClock::new(now())),
        )
        .execute(Duration::hours(24))
        .await
    }

    fn issue_count(f: &Fixture) -> usize {
        f.issues.0.lock().expect("not poisoned").len()
    }

    #[tokio::test]
    async fn a_deposit_that_credited_cleanly_reconciles_clean() {
        let f = fixture();
        f.credit.execute(&good()).await.expect("credited");

        let outcome = reconcile(&f, Ok(vec![good()])).await.expect("reconciled");

        assert!(outcome.is_healthy(), "{outcome:?}");
        assert_eq!(issue_count(&f), 0);
    }

    #[tokio::test]
    async fn a_payment_the_watcher_never_saw_is_critical() {
        let f = fixture();
        let outcome = reconcile(&f, Ok(vec![good()])).await.expect("reconciled");

        assert_eq!(outcome.critical, 1);
        let issues = f.issues.0.lock().expect("not poisoned");
        assert_eq!(issues[0].mismatch(), Mismatch::MissingFromLedger);
        assert_eq!(issues[0].provider(), PaymentProvider::Stellar);
        assert_eq!(
            issues[0].provider_reference(),
            Some(format!("{HASH}:0").as_str())
        );
    }

    #[tokio::test]
    async fn a_payment_still_in_flight_is_left_alone() {
        let f = fixture();
        let fresh = payment(
            dec!(50),
            StellarMemo::Id(MEMO as u64),
            now() - Duration::minutes(2),
            true,
        );

        let outcome = reconcile(&f, Ok(vec![fresh])).await.expect("reconciled");

        assert!(outcome.is_healthy());
    }

    #[tokio::test]
    async fn a_payment_held_for_review_is_not_a_mismatch() {
        // Recorded, explained, and correctly absent from the ledger.
        let f = fixture();
        let wrong = payment(
            dec!(48),
            StellarMemo::Id(MEMO as u64),
            t0() + Duration::hours(1),
            true,
        );
        f.credit.execute(&wrong).await.expect("held");

        let outcome = reconcile(&f, Ok(vec![wrong])).await.expect("reconciled");

        assert!(outcome.is_healthy(), "{outcome:?}");
    }

    #[tokio::test]
    async fn a_failed_transaction_moved_nothing_and_is_ignored() {
        let f = fixture();
        let failed = payment(
            dec!(50),
            StellarMemo::Id(MEMO as u64),
            t0() + Duration::hours(1),
            false,
        );

        let outcome = reconcile(&f, Ok(vec![failed])).await.expect("reconciled");

        assert!(outcome.is_healthy());
    }

    #[tokio::test]
    async fn horizon_and_the_ledger_disagreeing_on_the_amount_is_critical() {
        let f = fixture();
        f.credit.execute(&good()).await.expect("credited 50");

        // Horizon now reports 51 for the same operation.
        let disputed = payment(
            dec!(51),
            StellarMemo::Id(MEMO as u64),
            t0() + Duration::hours(1),
            true,
        );
        let outcome = reconcile(&f, Ok(vec![disputed])).await.expect("reconciled");

        assert_eq!(outcome.critical, 1);
        assert!(matches!(
            f.issues.0.lock().expect("not poisoned")[0].mismatch(),
            Mismatch::AmountMismatch { .. }
        ));
    }

    #[tokio::test]
    async fn dust_does_not_cause_a_false_amount_mismatch() {
        // 50.0000999 on-chain, 50.0000 in the ledger: the truncation is expected.
        let f = fixture();
        let with_dust = payment(
            dec!(50.0000999),
            StellarMemo::Id(MEMO as u64),
            t0() + Duration::hours(1),
            true,
        );
        f.credit.execute(&with_dust).await.expect("credited");

        let outcome = reconcile(&f, Ok(vec![with_dust]))
            .await
            .expect("reconciled");

        assert!(outcome.is_healthy(), "{outcome:?}");
    }

    #[tokio::test]
    async fn a_credit_with_no_payment_behind_it_is_critical() {
        let f = fixture();
        f.credit.execute(&good()).await.expect("credited");

        // Horizon lists nothing: the ledger holds money that never arrived.
        let outcome = reconcile(&f, Ok(vec![])).await.expect("reconciled");

        assert_eq!(outcome.critical, 1);
        assert_eq!(
            f.issues.0.lock().expect("not poisoned")[0].mismatch(),
            Mismatch::MissingFromProvider
        );
    }

    #[tokio::test]
    async fn another_rails_credits_are_not_this_jobs_to_report() {
        let f = fixture();
        // An unmarked funding, as every Paystack credit is.
        f.credit.execute(&good()).await.expect("credited");
        {
            let mut store = f.store.lock().expect("not poisoned");
            let stellar_tx = store.transactions.remove(0);
            assert_eq!(stellar_tx.description(), "wallet funding via stellar");
            // Replace with a Paystack-shaped one: same shape, unmarked description.
            store.transactions.push(
                LedgerTransaction::from_stored(StoredLedgerTransaction {
                    id: stellar_tx.id(),
                    kind: stellar_tx.kind(),
                    status: stellar_tx.status(),
                    entries: stellar_tx.entries().to_vec(),
                    idempotency_key: stellar_tx.idempotency_key(),
                    initiated_by: stellar_tx.initiated_by(),
                    initiated_via: stellar_tx.initiated_via(),
                    reverses: stellar_tx.reverses(),
                    description: "wallet funding".to_string(),
                    created_at: stellar_tx.created_at(),
                    posted_at: stellar_tx.posted_at(),
                })
                .expect("rebuilt"),
            );
        }

        let outcome = reconcile(&f, Ok(vec![])).await.expect("reconciled");

        assert!(outcome.is_healthy(), "{outcome:?}");
    }

    #[tokio::test]
    async fn a_failed_fetch_is_an_error_not_a_clean_bill_of_health() {
        let f = fixture();
        f.credit.execute(&good()).await.expect("credited");

        let result = reconcile(&f, Err("horizon is down".to_string())).await;

        assert!(
            result.is_err(),
            "an unreadable Horizon must not look healthy"
        );
    }
}

//! `CreditStellarDeposit`: turn a payment seen on the platform's Stellar account
//! into a wallet credit — or into a recorded reason it was not one.

use std::sync::Arc;

use kudicall_common::Clock;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{FundingIntentStatus, StellarObservedPayment};
use kudicall_domain::wallet::port::{
    FundingIntentRepository, PaymentProvider, StellarFundingIntents, StellarObservedPaymentStore,
};
use kudicall_domain::wallet::service::stellar_deposit::{
    decide, DepositDecision, StellarDepositPolicy,
};

use crate::error::UseCaseError;
use crate::wallet::fund_wallet::{FundWallet, FundWalletCommand, FundingOutcome};

/// What handling one payment came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepositOutcome {
    /// This call credited a wallet.
    Credited,
    /// Nothing new happened: the payment had already been recorded, or its credit
    /// had already been made. Replays are normal — the watcher resumes from a
    /// cursor that trails the last credit by design.
    AlreadyHandled,
    /// The payment was recorded but **not** credited, for the reason in the
    /// decision. The money is on-chain; this is the audit row that says why it is
    /// not yet in a wallet.
    Held(DepositDecision),
}

/// Handle one payment read from Horizon.
pub struct CreditStellarDeposit {
    policy: StellarDepositPolicy,
    stellar_intents: Arc<dyn StellarFundingIntents>,
    intents: Arc<dyn FundingIntentRepository>,
    observations: Arc<dyn StellarObservedPaymentStore>,
    fund_wallet: Arc<FundWallet>,
    clock: Arc<dyn Clock>,
}

impl CreditStellarDeposit {
    /// Build the use case.
    pub fn new(
        policy: StellarDepositPolicy,
        stellar_intents: Arc<dyn StellarFundingIntents>,
        intents: Arc<dyn FundingIntentRepository>,
        observations: Arc<dyn StellarObservedPaymentStore>,
        fund_wallet: Arc<FundWallet>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            policy,
            stellar_intents,
            intents,
            observations,
            fund_wallet,
            clock,
        }
    }

    /// Decide what to do with `payment`, do it, and record the outcome.
    ///
    /// # Order of operations, and why
    ///
    /// 1. **Short-circuit** if the payment was already recorded. A cheap exit for
    ///    the replay a restart causes; **not** what keeps a credit exactly-once.
    /// 2. **Find the intent** the memo names, if the memo can name one.
    /// 3. **Decide**, purely, in
    ///    [`decide`](kudicall_domain::wallet::service::stellar_deposit::decide).
    /// 4. **Credit** through [`FundWallet`] on a key derived from `tx_hash:op_index`.
    /// 5. **Fulfil the intent.**
    /// 6. **Record** the observation, pointing at the ledger entry the credit made.
    ///
    /// Nothing here is one transaction, and nothing needs to be. The credit is
    /// made exactly-once by its derived key and the ledger's unique index on it,
    /// so a crash between any two steps is repaired by the replay:
    ///
    /// - after 4, before 5 or 6: the replay finds no observation, decides the
    ///   same way, and `FundWallet` answers `AlreadyFunded` with the original
    ///   receipt. The intent is fulfilled and the observation written then.
    /// - after 5, before 6: the intent is already fulfilled, so the replay takes
    ///   the "further payment" branch of `decide` and credits the same amount
    ///   under the same key — `AlreadyFunded` again.
    ///
    /// Record last, because a credited observation without its ledger entry is
    /// refused by the table: the row can only say "credited" once that is true.
    ///
    /// # What differs from the Paystack webhook
    ///
    /// There is no signature to verify: the network's own consensus is the
    /// authority, and `decide` checks the facts that matter — destination, asset,
    /// issuer, success. And a late or mismatched payment is **held**, not
    /// credited; Paystack's handler credits a late one with a log line.
    ///
    /// # Errors
    ///
    /// A storage failure, or the ledger refusing the credit. The payment is **not**
    /// recorded in that case, so the watcher — which does not advance its cursor
    /// past an error — retries it.
    pub async fn execute(
        &self,
        payment: &StellarObservedPayment,
    ) -> Result<DepositOutcome, UseCaseError> {
        if self
            .observations
            .find(payment.tx_hash(), payment.op_index())
            .await?
            .is_some()
        {
            return Ok(DepositOutcome::AlreadyHandled);
        }

        let intent = match payment.memo().intent_memo() {
            Some(memo) => self.stellar_intents.find_by_memo(memo).await?,
            None => None,
        };

        let decision = decide(&self.policy, payment, intent.as_ref());

        let DepositDecision::Credit(credit) = &decision else {
            self.observations.record(payment, &decision, None).await?;
            return Ok(DepositOutcome::Held(decision));
        };

        let funded = self
            .fund_wallet
            .execute(FundWalletCommand {
                user_id: credit.user_id,
                amount: credit.amount,
                provider: PaymentProvider::Stellar.as_str().to_string(),
                reference: payment.reference(),
            })
            .await?;

        let (receipt, newly_credited) = match funded {
            FundingOutcome::Credited(receipt) => (receipt, true),
            FundingOutcome::AlreadyFunded(receipt) => (receipt, false),
        };

        // Fulfil whenever the intent is still pending — not only when *this* call
        // credited. A replay after a crash between the credit and this step sees
        // `AlreadyFunded`, and would otherwise leave the intent pending forever.
        if let Some(mut intent) = intent {
            if credit.fulfils_intent && intent.status() == FundingIntentStatus::Pending {
                intent.fulfil(self.clock.now())?;
                match self.intents.save(&intent).await {
                    Ok(()) => {}
                    // Lost a race to a concurrent handler that fulfilled it first.
                    // The wallet is credited either way; this is not a failure.
                    Err(DomainError::InvalidStatusTransition) => {}
                    Err(other) => return Err(other.into()),
                }
            }
        }

        self.observations
            .record(payment, &decision, Some(receipt.transaction_id))
            .await?;

        Ok(if newly_credited {
            DepositOutcome::Credited
        } else {
            DepositOutcome::AlreadyHandled
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{
        FakeFundingIntentRepository, FakeRealtimePublisher, FakeStellarFundingIntents,
        FakeStellarObservedPaymentStore, FakeWalletUnitOfWork, SharedIntents, SharedMemos,
        SharedObservations, SharedStore, Store,
    };
    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::{Currency, LedgerAccountId, Money, TestClock, UserId};
    use kudicall_domain::wallet::entity::{FundingIntent, LedgerAccount};
    use kudicall_domain::wallet::service::stellar_deposit::{
        RejectReason, ReviewReason, UnmatchedReason,
    };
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

    fn opened() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn usd(amount: Decimal) -> Money {
        Money::new(amount, Currency::Usd).expect("within the scale bound")
    }

    struct Fixture {
        use_case: CreditStellarDeposit,
        store: SharedStore,
        intents: SharedIntents,
        observations: SharedObservations,
        user_id: UserId,
    }

    /// A fixture with a pending 50 USD intent holding `MEMO`.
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
            opened(),
            Duration::hours(24),
        )
        .expect("a well-formed intent")]));
        let memos: SharedMemos =
            Arc::new(Mutex::new(HashMap::from([(MEMO, "kc_ref".to_string())])));
        let observations: SharedObservations = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(TestClock::new(opened() + Duration::hours(2)));

        let use_case = CreditStellarDeposit::new(
            StellarDepositPolicy::new(addr(PLATFORM), addr(ISSUER)),
            Arc::new(FakeStellarFundingIntents::new(Arc::clone(&intents), memos)),
            Arc::new(FakeFundingIntentRepository::new(Arc::clone(&intents))),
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
            use_case,
            store,
            intents,
            observations,
            user_id,
        }
    }

    fn payment(amount: Decimal, memo: StellarMemo, op_index: u32) -> StellarObservedPayment {
        StellarObservedPayment::new(
            StellarTxHash::parse(HASH).unwrap(),
            op_index,
            "1",
            addr(SENDER),
            addr(PLATFORM),
            StellarAsset::credit("USDC", addr(ISSUER)).unwrap(),
            amount,
            memo,
            opened() + Duration::hours(1),
            true,
        )
        .unwrap()
    }

    fn good() -> StellarObservedPayment {
        payment(dec!(50), StellarMemo::Id(MEMO as u64), 0)
    }

    fn balance_of(f: &Fixture) -> Option<Money> {
        let store = f.store.lock().expect("not poisoned");
        store
            .wallets
            .iter()
            .find(|w| w.user_id() == f.user_id)
            .map(|w| store.balance(w.account_id()).expect("a snapshot"))
    }

    fn intent_status(f: &Fixture) -> FundingIntentStatus {
        f.intents.lock().expect("not poisoned")[0].status()
    }

    #[tokio::test]
    async fn a_matching_payment_credits_the_intent_owner_and_fulfils_the_intent() {
        let f = fixture();
        let outcome = f.use_case.execute(&good()).await.expect("handled");

        assert_eq!(outcome, DepositOutcome::Credited);
        assert_eq!(balance_of(&f), Some(usd(dec!(50))));
        assert_eq!(intent_status(&f), FundingIntentStatus::Fulfilled);

        let observations = f.observations.lock().expect("not poisoned");
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].status, "credited");
        assert!(observations[0].ledger_transaction_id.is_some());
        assert_eq!(observations[0].reference, format!("{HASH}:0"));
    }

    #[tokio::test]
    async fn the_same_payment_twice_credits_once() {
        let f = fixture();
        f.use_case.execute(&good()).await.expect("first");
        let second = f.use_case.execute(&good()).await.expect("second");

        assert_eq!(second, DepositOutcome::AlreadyHandled);
        assert_eq!(balance_of(&f), Some(usd(dec!(50))), "not 100");
        assert_eq!(f.observations.lock().expect("not poisoned").len(), 1);
    }

    #[tokio::test]
    async fn two_payments_in_one_transaction_are_two_credits() {
        // Same hash, different operation: the second must not be mistaken for a
        // replay of the first.
        let f = fixture();
        f.use_case.execute(&good()).await.expect("op 0");
        let second = f
            .use_case
            .execute(&payment(dec!(7), StellarMemo::Id(MEMO as u64), 1))
            .await
            .expect("op 1");

        assert_eq!(second, DepositOutcome::Credited);
        assert_eq!(balance_of(&f), Some(usd(dec!(57))));
    }

    #[tokio::test]
    async fn a_crash_after_the_credit_is_repaired_by_the_replay() {
        // Simulate: the credit committed, but the process died before the
        // intent was fulfilled and before the observation was written. The
        // replay must finish the job without crediting twice.
        let f = fixture();
        f.use_case.execute(&good()).await.expect("first");
        f.observations.lock().expect("not poisoned").clear();
        f.intents.lock().expect("not poisoned")[0] = FundingIntent::open(
            "kc_ref",
            f.user_id,
            usd(dec!(50)),
            opened(),
            Duration::hours(24),
        )
        .unwrap();

        let replay = f.use_case.execute(&good()).await.expect("replay");

        assert_eq!(replay, DepositOutcome::AlreadyHandled);
        assert_eq!(balance_of(&f), Some(usd(dec!(50))), "credited exactly once");
        assert_eq!(
            intent_status(&f),
            FundingIntentStatus::Fulfilled,
            "the replay finished fulfilling the intent"
        );
        let observations = f.observations.lock().expect("not poisoned");
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].status, "credited");
    }

    #[tokio::test]
    async fn a_crash_after_the_intent_was_fulfilled_is_also_repaired() {
        // The later crash point: credited and fulfilled, observation never written.
        // The intent is now `Fulfilled`, so `decide` takes its "further payment"
        // branch — which must still land on the same ledger key and not credit twice.
        let f = fixture();
        f.use_case.execute(&good()).await.expect("first");
        f.observations.lock().expect("not poisoned").clear();
        assert_eq!(intent_status(&f), FundingIntentStatus::Fulfilled);

        let replay = f.use_case.execute(&good()).await.expect("replay");

        assert_eq!(replay, DepositOutcome::AlreadyHandled);
        assert_eq!(balance_of(&f), Some(usd(dec!(50))), "credited exactly once");
        let observations = f.observations.lock().expect("not poisoned");
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].status, "credited");
    }

    #[tokio::test]
    async fn a_wrong_amount_is_recorded_and_held_with_nothing_credited() {
        let f = fixture();
        let outcome = f
            .use_case
            .execute(&payment(dec!(48), StellarMemo::Id(MEMO as u64), 0))
            .await
            .expect("handled");

        assert!(matches!(
            outcome,
            DepositOutcome::Held(DepositDecision::PendingReview {
                reason: ReviewReason::AmountDiffersFromIntent { .. },
                ..
            })
        ));
        assert_eq!(balance_of(&f), None, "no wallet was even opened");
        assert_eq!(intent_status(&f), FundingIntentStatus::Pending);

        let observations = f.observations.lock().expect("not poisoned");
        assert_eq!(observations[0].status, "pending_review");
        assert!(observations[0].reason.is_some());
        assert_eq!(observations[0].ledger_transaction_id, None);
    }

    #[tokio::test]
    async fn an_unknown_memo_is_recorded_as_unmatched() {
        let f = fixture();
        let outcome = f
            .use_case
            .execute(&payment(dec!(50), StellarMemo::Id(999), 0))
            .await
            .expect("handled");

        assert_eq!(
            outcome,
            DepositOutcome::Held(DepositDecision::Unmatched {
                reason: UnmatchedReason::UnknownMemo
            })
        );
        assert_eq!(balance_of(&f), None);
        assert_eq!(
            f.observations.lock().expect("not poisoned")[0].status,
            "unmatched"
        );
    }

    #[tokio::test]
    async fn lumens_are_recorded_as_rejected_and_never_credited() {
        let f = fixture();
        let lumens = StellarObservedPayment::new(
            StellarTxHash::parse(HASH).unwrap(),
            0,
            "1",
            addr(SENDER),
            addr(PLATFORM),
            StellarAsset::Native,
            dec!(50),
            StellarMemo::Id(MEMO as u64),
            opened() + Duration::hours(1),
            true,
        )
        .unwrap();

        let outcome = f.use_case.execute(&lumens).await.expect("handled");

        assert_eq!(
            outcome,
            DepositOutcome::Held(DepositDecision::Rejected {
                reason: RejectReason::UnacceptedAsset
            })
        );
        assert_eq!(balance_of(&f), None);
        assert_eq!(intent_status(&f), FundingIntentStatus::Pending);
    }

    #[tokio::test]
    async fn a_held_payment_replayed_is_not_recorded_twice() {
        let f = fixture();
        let unmatched = payment(dec!(50), StellarMemo::None, 0);
        f.use_case.execute(&unmatched).await.expect("first");
        let second = f.use_case.execute(&unmatched).await.expect("second");

        assert_eq!(second, DepositOutcome::AlreadyHandled);
        assert_eq!(f.observations.lock().expect("not poisoned").len(), 1);
    }

    #[tokio::test]
    async fn a_further_payment_on_a_fulfilled_memo_is_credited_to_the_same_user() {
        let f = fixture();
        f.use_case.execute(&good()).await.expect("first");

        let outcome = f
            .use_case
            .execute(&payment(dec!(7.5), StellarMemo::Id(MEMO as u64), 1))
            .await
            .expect("handled");

        assert_eq!(outcome, DepositOutcome::Credited);
        assert_eq!(balance_of(&f), Some(usd(dec!(57.5))));
    }

    #[tokio::test]
    async fn dust_is_truncated_and_the_credit_is_what_the_ledger_can_hold() {
        let f = fixture();
        // 50.0000999: the ledger keeps four places, so 50.0000 — never 50.0001.
        let outcome = f
            .use_case
            .execute(&payment(dec!(50.0000999), StellarMemo::Id(MEMO as u64), 0))
            .await
            .expect("handled");

        assert_eq!(outcome, DepositOutcome::Credited);
        assert_eq!(balance_of(&f), Some(usd(dec!(50.0000))));
    }
}

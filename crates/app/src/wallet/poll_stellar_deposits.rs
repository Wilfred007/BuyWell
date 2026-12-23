//! `PollStellarDeposits`: read the next page of payments to the platform account
//! and handle each one.

use std::sync::Arc;

use kudicall_domain::wallet::port::{StellarPaymentFeed, StellarWatcherCursorStore};
use kudicall_domain::wallet::value_object::StellarAddress;

use crate::error::UseCaseError;
use crate::wallet::credit_stellar_deposit::{CreditStellarDeposit, DepositOutcome};

/// What one poll came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollOutcome {
    /// Wallets credited by this poll.
    pub credited: u32,
    /// Payments recorded but held for a reason.
    pub held: u32,
    /// Payments already handled — replays after a restart.
    pub already_handled: u32,
    /// Whether the feed has nothing newer. The driver sleeps when it does and
    /// polls again immediately when it does not.
    pub caught_up: bool,
}

/// Poll the feed once.
///
/// The long-running loop, the sleep between polls, and shutdown belong to the
/// process that owns the runtime (`server`). This is one step of it, so it can be
/// tested without a clock or a task.
pub struct PollStellarDeposits {
    account: StellarAddress,
    feed: Arc<dyn StellarPaymentFeed>,
    cursors: Arc<dyn StellarWatcherCursorStore>,
    credit: Arc<CreditStellarDeposit>,
}

impl PollStellarDeposits {
    /// Build the use case for the platform `account`.
    pub fn new(
        account: StellarAddress,
        feed: Arc<dyn StellarPaymentFeed>,
        cursors: Arc<dyn StellarWatcherCursorStore>,
        credit: Arc<CreditStellarDeposit>,
    ) -> Self {
        Self {
            account,
            feed,
            cursors,
            credit,
        }
    }

    /// Read one page after the stored cursor and handle every payment in it.
    ///
    /// # The cursor, and when it moves
    ///
    /// It is saved **after** each payment is handled, never before, so a crash
    /// replays that payment and no more. The replay is safe because the credit is
    /// idempotent on `tx_hash:op_index`. Saving first would skip a payment the
    /// process died before crediting — a deposit that never arrives, with nothing
    /// to say it did not.
    ///
    /// After the last payment the cursor moves to the page's own `next_cursor`,
    /// which also covers records that were not payments to us. Without that, a page
    /// of unrelated operations would be re-read forever.
    ///
    /// # Errors
    ///
    /// The feed failing, or any payment failing to be handled. The poll **stops**
    /// there with the cursor left at the last payment that was handled, so the
    /// failing one is the first retried. It is not skipped: a payment that cannot
    /// be handled is money someone is waiting for, and stepping over it would turn
    /// a loud failure into a silent one.
    pub async fn execute(&self) -> Result<PollOutcome, UseCaseError> {
        let cursor = self.cursors.load(&self.account).await?;
        let page = self
            .feed
            .next_page(&self.account, cursor.as_deref())
            .await?;

        let mut outcome = PollOutcome {
            caught_up: page.caught_up,
            ..PollOutcome::default()
        };

        for payment in &page.payments {
            match self.credit.execute(payment).await? {
                DepositOutcome::Credited => outcome.credited += 1,
                DepositOutcome::Held(_) => outcome.held += 1,
                DepositOutcome::AlreadyHandled => outcome.already_handled += 1,
            }
            self.cursors
                .save(&self.account, payment.paging_token())
                .await?;
        }

        if let Some(next) = &page.next_cursor {
            self.cursors.save(&self.account, next).await?;
        }

        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::fund_wallet::FundWallet;
    use crate::wallet::testing::{
        FakeFundingIntentRepository, FakeRealtimePublisher, FakeStellarCursorStore,
        FakeStellarFundingIntents, FakeStellarObservedPaymentStore, FakeStellarPaymentFeed,
        FakeWalletUnitOfWork, SharedIntents, SharedMemos, SharedObservations, SharedStore, Store,
    };
    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::{Currency, LedgerAccountId, Money, TestClock, UserId};
    use kudicall_domain::wallet::entity::{FundingIntent, LedgerAccount, StellarObservedPayment};
    use kudicall_domain::wallet::port::StellarPaymentPage;
    use kudicall_domain::wallet::service::stellar_deposit::StellarDepositPolicy;
    use kudicall_domain::wallet::value_object::{
        LedgerAccountKind, StellarAsset, StellarMemo, StellarTxHash,
    };
    use rust_decimal::{dec, Decimal};
    use std::collections::HashMap;
    use std::sync::Mutex;

    const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
    const SENDER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
    const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
    const MEMO: i64 = 4242;

    fn addr(s: &str) -> StellarAddress {
        StellarAddress::parse(s).unwrap()
    }

    fn t0() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn usd(amount: Decimal) -> Money {
        Money::new(amount, Currency::Usd).unwrap()
    }

    /// A payment with its own hash, so several can sit on one page.
    fn payment(n: u8, amount: Decimal, memo: StellarMemo, token: &str) -> StellarObservedPayment {
        StellarObservedPayment::new(
            StellarTxHash::parse(&format!("{n:02x}").repeat(32)).unwrap(),
            0,
            token,
            addr(SENDER),
            addr(PLATFORM),
            StellarAsset::credit("USDC", addr(ISSUER)).unwrap(),
            amount,
            memo,
            t0() + Duration::hours(1),
            true,
        )
        .unwrap()
    }

    fn page(
        payments: Vec<StellarObservedPayment>,
        next: &str,
        caught_up: bool,
    ) -> StellarPaymentPage {
        StellarPaymentPage {
            payments,
            next_cursor: Some(next.to_string()),
            caught_up,
        }
    }

    struct Fixture {
        poll: PollStellarDeposits,
        feed: Arc<FakeStellarPaymentFeed>,
        cursors: Arc<FakeStellarCursorStore>,
        store: SharedStore,
        observations: SharedObservations,
        user_id: UserId,
    }

    /// Two pending 50 USD intents, on memos `MEMO` and `MEMO + 1`.
    fn fixture(pages: Vec<Result<StellarPaymentPage, String>>) -> Fixture {
        let user_id = UserId::generate();
        let mut store = Store::default();
        store.with_platform_account(
            LedgerAccount::platform(
                LedgerAccountId::generate(),
                LedgerAccountKind::PaymentGateway,
                Currency::Usd,
            )
            .unwrap(),
            Money::zero(Currency::Usd),
        );
        let store: SharedStore = Arc::new(Mutex::new(store));

        let intent = |reference: &str| {
            FundingIntent::open(reference, user_id, usd(dec!(50)), t0(), Duration::hours(24))
                .unwrap()
        };
        let intents: SharedIntents = Arc::new(Mutex::new(vec![intent("kc_a"), intent("kc_b")]));
        let memos: SharedMemos = Arc::new(Mutex::new(HashMap::from([
            (MEMO, "kc_a".to_string()),
            (MEMO + 1, "kc_b".to_string()),
        ])));
        let observations: SharedObservations = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(TestClock::new(t0() + Duration::hours(2)));

        let credit = Arc::new(CreditStellarDeposit::new(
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
        ));

        let feed = Arc::new(FakeStellarPaymentFeed::new(pages));
        let cursors = Arc::new(FakeStellarCursorStore::default());

        Fixture {
            poll: PollStellarDeposits::new(addr(PLATFORM), feed.clone(), cursors.clone(), credit),
            feed,
            cursors,
            store,
            observations,
            user_id,
        }
    }

    fn balance(f: &Fixture) -> Option<Money> {
        let store = f.store.lock().unwrap();
        store
            .wallets
            .iter()
            .find(|w| w.user_id() == f.user_id)
            .map(|w| store.balance(w.account_id()).unwrap())
    }

    #[tokio::test]
    async fn a_page_of_payments_is_handled_and_the_cursor_moves_to_its_end() {
        let f = fixture(vec![Ok(page(
            vec![
                payment(1, dec!(50), StellarMemo::Id(MEMO as u64), "10"),
                payment(2, dec!(50), StellarMemo::Id(MEMO as u64 + 1), "20"),
            ],
            "25",
            false,
        ))]);

        let outcome = f.poll.execute().await.expect("polled");

        assert_eq!(
            outcome,
            PollOutcome {
                credited: 2,
                held: 0,
                already_handled: 0,
                caught_up: false
            }
        );
        assert_eq!(balance(&f), Some(usd(dec!(100))));
        // After each payment, then the page's own end — which is past the last
        // payment because "25" was some unrelated operation after it.
        assert_eq!(*f.cursors.saved.lock().unwrap(), vec!["10", "20", "25"]);
    }

    #[tokio::test]
    async fn the_next_poll_resumes_from_where_the_last_one_ended() {
        let f = fixture(vec![
            Ok(page(
                vec![payment(1, dec!(50), StellarMemo::Id(MEMO as u64), "10")],
                "10",
                false,
            )),
            Ok(page(vec![], "30", true)),
        ]);

        f.poll.execute().await.expect("first");
        let second = f.poll.execute().await.expect("second");

        assert!(second.caught_up);
        assert_eq!(
            *f.feed.requested.lock().unwrap(),
            vec![None, Some("10".to_string())],
            "the first poll starts from the beginning, the second from its end"
        );
    }

    #[tokio::test]
    async fn a_page_of_nothing_relevant_still_moves_the_cursor() {
        let f = fixture(vec![Ok(page(vec![], "99", false))]);

        f.poll.execute().await.expect("polled");

        assert_eq!(*f.cursors.saved.lock().unwrap(), vec!["99"]);
    }

    #[tokio::test]
    async fn an_empty_caught_up_feed_changes_nothing() {
        let f = fixture(vec![]);

        let outcome = f.poll.execute().await.expect("polled");

        assert!(outcome.caught_up);
        assert!(f.cursors.saved.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_replayed_page_credits_nothing_twice() {
        // The process died after crediting but before the cursor reached the end:
        // the same page comes back.
        let same = || {
            Ok(page(
                vec![payment(1, dec!(50), StellarMemo::Id(MEMO as u64), "10")],
                "10",
                false,
            ))
        };
        let f = fixture(vec![same(), same()]);

        f.poll.execute().await.expect("first");
        let replay = f.poll.execute().await.expect("replay");

        assert_eq!(replay.already_handled, 1);
        assert_eq!(replay.credited, 0);
        assert_eq!(balance(&f), Some(usd(dec!(50))), "not 100");
    }

    #[tokio::test]
    async fn held_payments_are_counted_and_recorded_and_do_not_stop_the_page() {
        let f = fixture(vec![Ok(page(
            vec![
                payment(1, dec!(48), StellarMemo::Id(MEMO as u64), "10"), // wrong amount
                payment(2, dec!(50), StellarMemo::Id(MEMO as u64 + 1), "20"), // fine
            ],
            "20",
            false,
        ))]);

        let outcome = f.poll.execute().await.expect("polled");

        assert_eq!((outcome.credited, outcome.held), (1, 1));
        assert_eq!(f.observations.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_feed_failure_is_an_error_and_leaves_the_cursor_alone() {
        let f = fixture(vec![Err("horizon is down".to_string())]);

        assert!(f.poll.execute().await.is_err());
        assert!(f.cursors.saved.lock().unwrap().is_empty());
    }
}

//! `HandlePaystackWebhook` (P7-11): turn a signed collection event into a
//! wallet credit.

use std::sync::Arc;

use kudicall_common::Clock;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    ChargeEvent, ChargeEventKind, ChargeWebhookGateway, FundingIntentRepository, PaymentProvider,
    WebhookClaim, WebhookEventStore,
};

use crate::error::UseCaseError;
use crate::wallet::fund_wallet::{FundWallet, FundWalletCommand, FundingOutcome};

/// What the handler did with an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookOutcome {
    /// A wallet was credited.
    Credited,
    /// The event had already been seen. Providers redeliver; nothing to do.
    Duplicate,
    /// A verified event we have no interest in — a failed charge, a dispute
    /// notification. Recorded, not acted on.
    Ignored,
}

/// Handle Paystack collection webhooks.
pub struct HandlePaystackWebhook {
    gateway: Arc<dyn ChargeWebhookGateway>,
    events: Arc<dyn WebhookEventStore>,
    intents: Arc<dyn FundingIntentRepository>,
    fund_wallet: Arc<FundWallet>,
    clock: Arc<dyn Clock>,
}

impl HandlePaystackWebhook {
    /// Build the use case.
    pub fn new(
        gateway: Arc<dyn ChargeWebhookGateway>,
        events: Arc<dyn WebhookEventStore>,
        intents: Arc<dyn FundingIntentRepository>,
        fund_wallet: Arc<FundWallet>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            gateway,
            events,
            intents,
            fund_wallet,
            clock,
        }
    }

    /// Verify, claim, and act on one webhook delivery.
    ///
    /// # Order of operations, and why
    ///
    /// 1. **Verify the signature** over the raw bytes. Nothing else looks at the
    ///    body first — an unverified body is a string a stranger sent.
    /// 2. **Claim the event** in `webhook_events`. A redelivery loses the
    ///    `ON CONFLICT DO NOTHING` race and stops here.
    /// 3. **Resolve the funding intent** by reference, and check the amount
    ///    against what the user actually asked to pay.
    /// 4. **Credit**, via `FundWallet`, whose idempotency key is derived from
    ///    the same provider reference.
    ///
    /// Steps 2 and 4 are **not** in one transaction, and do not need to be. The
    /// derived key is what makes the credit exactly-once: if this process dies
    /// between them, the provider redelivers, the claim is already ours, and the
    /// ledger's unique index refuses the second credit. The claim is an audit
    /// row and a cheap short-circuit, not the correctness guard.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidWebhookSignature`] — not from Paystack, or
    ///   altered in flight. The api layer answers 401 and nothing is recorded:
    ///   an unverified body is not evidence of anything.
    /// - [`DomainError::UnknownFundingReference`] — a payment against a
    ///   reference we never issued. Recorded as failed for a human to look at,
    ///   because the money is real even though the attribution is not.
    /// - [`DomainError::FundingAmountMismatch`] — the provider reported a figure
    ///   the user never asked for.
    pub async fn execute(
        &self,
        raw_body: &[u8],
        signature: &str,
    ) -> Result<WebhookOutcome, UseCaseError> {
        let now = self.clock.now();

        // Fails closed: an unverifiable body is never recorded, never parsed,
        // and never acted on.
        let event = self.gateway.verify_and_read(raw_body, signature)?;

        let claim = self
            .events
            .claim(
                PaymentProvider::Paystack,
                &event.reference,
                &event.event_type,
                &String::from_utf8_lossy(raw_body),
                true,
                now,
            )
            .await?;

        if claim == WebhookClaim::AlreadySeen {
            return Ok(WebhookOutcome::Duplicate);
        }

        if event.kind != ChargeEventKind::Succeeded {
            // A failed charge or a dispute notice is a real event we have no
            // action for. Marking it processed is honest: we saw it and chose
            // nothing, rather than leaving it looking unhandled forever.
            self.events
                .mark_processed(PaymentProvider::Paystack, &event.reference, now)
                .await?;
            return Ok(WebhookOutcome::Ignored);
        }

        match self.credit(&event).await {
            Ok(outcome) => {
                self.events
                    .mark_processed(PaymentProvider::Paystack, &event.reference, now)
                    .await?;
                Ok(outcome)
            }
            Err(error) => {
                // Record why before returning. A failure nobody can see is a
                // payment nobody can find.
                self.events
                    .mark_failed(
                        PaymentProvider::Paystack,
                        &event.reference,
                        &error.to_string(),
                    )
                    .await?;
                Err(error)
            }
        }
    }

    /// Resolve the intent, check it, and credit the wallet.
    async fn credit(&self, event: &ChargeEvent) -> Result<WebhookOutcome, UseCaseError> {
        let now = self.clock.now();

        let mut intent = self
            .intents
            .find_by_reference(&event.reference)
            .await?
            .ok_or_else(|| DomainError::UnknownFundingReference {
                reference: event.reference.clone(),
            })?;

        intent.accepts(event.amount)?;

        if intent.is_expired(now) {
            // Late, not fraudulent. The money is real and the amount matches, so
            // refusing to credit would strand a payment the user actually made;
            // the expiry earns a log line, not a rejection.
            tracing::warn!(
                reference = %event.reference,
                "funding arrived after its intent expired; crediting anyway"
            );
        }

        let outcome = self
            .fund_wallet
            .execute(FundWalletCommand {
                user_id: intent.user_id(),
                amount: event.amount,
                provider: PaymentProvider::Paystack.as_str().to_string(),
                reference: event.reference.clone(),
            })
            .await?;

        // Only the delivery that actually credited moves the intent. A
        // redelivery that raced past the claim finds it already fulfilled and
        // must not fail the whole handling for it.
        match outcome {
            FundingOutcome::Credited(_) => {
                intent.fulfil(now)?;
                self.intents.save(&intent).await?;
                Ok(WebhookOutcome::Credited)
            }
            FundingOutcome::AlreadyFunded(_) => Ok(WebhookOutcome::Duplicate),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{
        FakeChargeWebhookGateway, FakeFundingIntentRepository, FakeWalletUnitOfWork,
        FakeWebhookEventStore, SharedEvents, SharedIntents, SharedStore, Store,
    };
    use kudicall_common::{Currency, LedgerAccountId, Money, TestClock, UserId};
    use kudicall_domain::wallet::entity::{FundingIntent, LedgerAccount};
    use kudicall_domain::wallet::value_object::LedgerAccountKind;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    struct Fixture {
        handler: HandlePaystackWebhook,
        store: SharedStore,
        events: SharedEvents,
        intents: SharedIntents,
        user_id: UserId,
    }

    /// A fixture whose gateway will read `event`, with a matching intent.
    fn fixture(event: ChargeEvent, intent_amount: Money, expired: bool) -> Fixture {
        let user_id = UserId::generate();
        let reference = event.reference.clone();

        let mut store = Store::default();
        store.with_platform_account(
            LedgerAccount::platform(
                LedgerAccountId::generate(),
                LedgerAccountKind::PaymentGateway,
                Currency::Ngn,
            )
            .expect("a platform account"),
            Money::zero(Currency::Ngn),
        );
        let store: SharedStore = Arc::new(Mutex::new(store));

        let opened_at = if expired {
            now() - chrono::Duration::hours(48)
        } else {
            now()
        };
        let intents: SharedIntents = Arc::new(Mutex::new(vec![FundingIntent::open(
            reference.clone(),
            user_id,
            intent_amount,
            opened_at,
            chrono::Duration::hours(24),
        )
        .expect("a well-formed intent")]));

        let events: SharedEvents = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(TestClock::new(now()));

        let handler = HandlePaystackWebhook::new(
            Arc::new(FakeChargeWebhookGateway::returning(event)),
            Arc::new(FakeWebhookEventStore::new(Arc::clone(&events))),
            Arc::new(FakeFundingIntentRepository::new(Arc::clone(&intents))),
            Arc::new(FundWallet::new(
                Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
                clock.clone(),
                Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
            )),
            clock,
        );

        Fixture {
            handler,
            store,
            events,
            intents,
            user_id,
        }
    }

    fn event(kind: ChargeEventKind, amount: Money) -> ChargeEvent {
        ChargeEvent {
            provider: PaymentProvider::Paystack,
            reference: "kc_fund_1".to_string(),
            kind,
            event_type: "charge.success".to_string(),
            amount,
        }
    }

    fn balance_of(fixture: &Fixture) -> Option<Money> {
        let store = fixture.store.lock().expect("not poisoned");
        store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == fixture.user_id)
            .map(|wallet| store.balance(wallet.account_id()).expect("a snapshot"))
    }

    #[tokio::test]
    async fn a_successful_charge_credits_the_intent_owner() {
        let fixture = fixture(
            event(ChargeEventKind::Succeeded, naira(dec!(5000))),
            naira(dec!(5000)),
            false,
        );

        let outcome = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("handled");

        assert_eq!(outcome, WebhookOutcome::Credited);
        assert_eq!(balance_of(&fixture), Some(naira(dec!(5000))));

        let intents = fixture.intents.lock().expect("not poisoned");
        assert_eq!(
            intents[0].status(),
            kudicall_domain::wallet::entity::FundingIntentStatus::Fulfilled
        );

        let events = fixture.events.lock().expect("not poisoned");
        assert_eq!(events[0].status, "processed");
    }

    #[tokio::test]
    async fn a_redelivery_is_recognised_and_credits_nothing() {
        let fixture = fixture(
            event(ChargeEventKind::Succeeded, naira(dec!(5000))),
            naira(dec!(5000)),
            false,
        );

        fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("first delivery");
        let second = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("redelivery");

        assert_eq!(second, WebhookOutcome::Duplicate);
        assert_eq!(balance_of(&fixture), Some(naira(dec!(5000))));
    }

    #[tokio::test]
    async fn an_amount_the_user_never_asked_for_is_refused_and_recorded() {
        let fixture = fixture(
            event(ChargeEventKind::Succeeded, naira(dec!(9000))),
            naira(dec!(5000)),
            false,
        );

        let refused = fixture.handler.execute(b"{}", "signature").await;
        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(
                DomainError::FundingAmountMismatch { .. }
            ))
        ));
        assert_eq!(balance_of(&fixture), None, "no wallet was credited");

        let events = fixture.events.lock().expect("not poisoned");
        assert_eq!(events[0].status, "failed");
        assert!(events[0].last_error.is_some());
    }

    #[tokio::test]
    async fn a_payment_against_an_unknown_reference_is_recorded_for_a_human() {
        let fixture = fixture(
            event(ChargeEventKind::Succeeded, naira(dec!(5000))),
            naira(dec!(5000)),
            false,
        );
        fixture.intents.lock().expect("not poisoned").clear();

        let refused = fixture.handler.execute(b"{}", "signature").await;
        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(
                DomainError::UnknownFundingReference { .. }
            ))
        ));

        let events = fixture.events.lock().expect("not poisoned");
        assert_eq!(events[0].status, "failed");
    }

    #[tokio::test]
    async fn a_late_payment_is_still_credited() {
        // The money is real and the amount matches. Refusing it would strand a
        // payment the user actually made.
        let fixture = fixture(
            event(ChargeEventKind::Succeeded, naira(dec!(1500))),
            naira(dec!(1500)),
            true,
        );

        let outcome = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("handled");
        assert_eq!(outcome, WebhookOutcome::Credited);
        assert_eq!(balance_of(&fixture), Some(naira(dec!(1500))));
    }

    #[tokio::test]
    async fn a_failed_charge_is_recorded_and_ignored() {
        let fixture = fixture(
            event(ChargeEventKind::Failed, naira(dec!(5000))),
            naira(dec!(5000)),
            false,
        );

        let outcome = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("handled");

        assert_eq!(outcome, WebhookOutcome::Ignored);
        assert_eq!(balance_of(&fixture), None);
        let events = fixture.events.lock().expect("not poisoned");
        assert_eq!(
            events[0].status, "processed",
            "seen, and deliberately not acted on"
        );
    }

    #[tokio::test]
    async fn an_unverifiable_body_is_never_recorded() {
        let user_id = UserId::generate();
        let events: SharedEvents = Arc::new(Mutex::new(Vec::new()));
        let intents: SharedIntents = Arc::new(Mutex::new(Vec::new()));
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(now()));
        let _ = user_id;

        let handler = HandlePaystackWebhook::new(
            Arc::new(FakeChargeWebhookGateway::rejecting()),
            Arc::new(FakeWebhookEventStore::new(Arc::clone(&events))),
            Arc::new(FakeFundingIntentRepository::new(intents)),
            Arc::new(FundWallet::new(
                Arc::new(FakeWalletUnitOfWork::new(store)),
                clock.clone(),
                Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
            )),
            clock,
        );

        let refused = handler.execute(b"{}", "not-a-signature").await;
        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::InvalidWebhookSignature))
        ));
        assert!(
            events.lock().expect("not poisoned").is_empty(),
            "an unverified body is not evidence of anything and must leave no row"
        );
    }
}

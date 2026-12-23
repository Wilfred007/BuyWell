//! Tests for `ReconcileMonnifyDisbursements` (P9-02).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Duration;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, TestClock, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{LedgerAccount, LedgerTransaction, ReconciliationIssue};
use kudicall_domain::wallet::port::{
    FetchedDisbursement, MonnifyDisbursementFetcher, ReconciliationIssueRepository,
};
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use kudicall_domain::wallet::service::withdrawal::Withdrawal;
use kudicall_domain::wallet::value_object::LedgerAccountKind;

use crate::wallet::reconcile_monnify_disbursements::ReconcileMonnifyDisbursements;
use crate::wallet::testing::{FakeLedgerRepository, Store};

fn naira(amount: rust_decimal::Decimal) -> Money {
    Money::new(amount, Currency::Ngn).expect("test fixture within scale")
}

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
}

fn wallet_account() -> LedgerAccount {
    LedgerAccount::user_wallet(
        LedgerAccountId::generate(),
        UserId::generate(),
        Currency::Ngn,
    )
}

fn settlement_account() -> LedgerAccount {
    LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::SettlementBank,
        Currency::Ngn,
    )
    .expect("a platform account")
}

fn revenue_account() -> LedgerAccount {
    LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::PlatformRevenue,
        Currency::Ngn,
    )
    .expect("a platform account")
}

/// A withdrawal debit transaction built the real way — through the domain
/// service — so its shape (which entry is the disbursed amount vs. the fee)
/// is exactly what production writes, not a hand-rolled approximation.
fn withdrawal_transaction(
    amount: rust_decimal::Decimal,
    fee: rust_decimal::Decimal,
    key: IdempotencyKey,
    posted: bool,
    created_at: chrono::DateTime<chrono::Utc>,
    settlement: &LedgerAccount,
) -> LedgerTransaction {
    let wallet = wallet_account();
    let revenue = revenue_account();
    let (_debited, mut transaction) = Withdrawal::request(
        wallet.owner_user_id().unwrap(),
        naira(amount),
        naira(fee),
        key,
    )
    .expect("a positive withdrawal is requestable")
    .debit(
        &wallet,
        settlement,
        &revenue,
        LedgerTransactionId::generate(),
        created_at,
    )
    .expect("the debit balances");
    if posted {
        transaction
            .post(created_at)
            .expect("a pending transaction can post");
    }
    transaction
}

struct FakeFetcher {
    responses: std::collections::HashMap<String, Option<FetchedDisbursement>>,
}

#[async_trait]
impl MonnifyDisbursementFetcher for FakeFetcher {
    async fn fetch_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FetchedDisbursement>, DomainError> {
        Ok(self.responses.get(reference).cloned().flatten())
    }
}

#[derive(Default)]
struct FakeIssueRepository {
    recorded: Mutex<Vec<ReconciliationIssue>>,
}

#[async_trait]
impl ReconciliationIssueRepository for FakeIssueRepository {
    async fn record(&self, issue: &ReconciliationIssue) -> Result<(), DomainError> {
        self.recorded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(issue.clone());
        Ok(())
    }
}

fn use_case(
    fetcher: FakeFetcher,
    store: Store,
    issues: Arc<FakeIssueRepository>,
) -> ReconcileMonnifyDisbursements {
    ReconcileMonnifyDisbursements::new(
        Arc::new(fetcher),
        Arc::new(FakeLedgerRepository::new(Arc::new(Mutex::new(store)))),
        issues,
        Arc::new(TestClock::new(now())),
    )
}

fn store_with_settlement(settlement: &LedgerAccount) -> Store {
    let mut store = Store::default();
    store.accounts.insert(settlement.id(), settlement.clone());
    store
}

#[tokio::test]
async fn a_settled_disbursement_matching_the_ledger_is_healthy() {
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        true,
        now(),
        &settlement,
    ));

    let mut responses = std::collections::HashMap::new();
    responses.insert(
        key.as_uuid().to_string(),
        Some(FetchedDisbursement {
            status: ProviderStatus::Settled,
            amount: naira(rust_decimal::dec!(5000)),
        }),
    );

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(outcome.is_healthy());
    assert!(issues.recorded.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_ledger_amount_compared_excludes_the_fee() {
    // Regression guard: the debit leg is amount+fee, but only `amount` ever
    // reaches Monnify. Comparing against the debit total would manufacture a
    // false AmountMismatch on every fee-charging withdrawal.
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        true,
        now(),
        &settlement,
    ));

    let mut responses = std::collections::HashMap::new();
    // Monnify reports exactly the disbursed amount, not amount+fee.
    responses.insert(
        key.as_uuid().to_string(),
        Some(FetchedDisbursement {
            status: ProviderStatus::Settled,
            amount: naira(rust_decimal::dec!(5000)),
        }),
    );

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(
        outcome.is_healthy(),
        "comparing against amount+fee would have manufactured a mismatch here"
    );
}

#[tokio::test]
async fn a_pending_debit_stuck_past_the_threshold_pages_high() {
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        false,
        now() - Duration::hours(25),
        &settlement,
    ));

    // Monnify has never heard of this reference — the outbox dispatch was
    // lost.
    let mut responses = std::collections::HashMap::new();
    responses.insert(key.as_uuid().to_string(), None);

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(48)).await.unwrap();
    assert_eq!(outcome.high, 1);
    assert_eq!(issues.recorded.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_posted_debit_absent_from_monnify_is_missing_from_provider_and_critical() {
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        true,
        now(),
        &settlement,
    ));

    let mut responses = std::collections::HashMap::new();
    responses.insert(key.as_uuid().to_string(), None);

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(outcome.critical, 1);
}

#[tokio::test]
async fn a_missed_webhook_is_a_status_mismatch_and_medium() {
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        false,
        now(),
        &settlement,
    ));

    let mut responses = std::collections::HashMap::new();
    responses.insert(
        key.as_uuid().to_string(),
        Some(FetchedDisbursement {
            status: ProviderStatus::Settled,
            amount: naira(rust_decimal::dec!(5000)),
        }),
    );

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(outcome.medium, 1);
}

#[tokio::test]
async fn a_differing_amount_is_reported_as_critical() {
    let settlement = settlement_account();
    let key = IdempotencyKey::generate();
    let mut store = store_with_settlement(&settlement);
    store.transactions.push(withdrawal_transaction(
        rust_decimal::dec!(5000),
        rust_decimal::dec!(10),
        key,
        true,
        now(),
        &settlement,
    ));

    let mut responses = std::collections::HashMap::new();
    responses.insert(
        key.as_uuid().to_string(),
        Some(FetchedDisbursement {
            status: ProviderStatus::Settled,
            amount: naira(rust_decimal::dec!(4999)),
        }),
    );

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(FakeFetcher { responses }, store, issues.clone());

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(outcome.critical, 1);
}

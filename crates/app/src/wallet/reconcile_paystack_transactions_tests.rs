//! Tests for `ReconcilePaystackTransactions` (P9-01).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Duration;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, TestClock, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{
    LedgerAccount, LedgerTransaction, LedgerTransactionDraft, ReconciliationIssue,
    StoredLedgerTransaction,
};
use kudicall_domain::wallet::port::{
    FetchedTransaction, PaystackTransactionFetcher, ReconciliationIssueRepository,
};
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use kudicall_domain::wallet::value_object::{InitiatedVia, LedgerTransactionKind};

use crate::wallet::reconcile_paystack_transactions::ReconcilePaystackTransactions;
use crate::wallet::testing::{FakeLedgerRepository, SharedStore, Store};

fn naira(amount: rust_decimal::Decimal) -> Money {
    Money::new(amount, Currency::Ngn).expect("test fixture within scale")
}

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
}

fn gateway() -> LedgerAccount {
    LedgerAccount::platform(
        LedgerAccountId::generate(),
        kudicall_domain::wallet::value_object::LedgerAccountKind::PaymentGateway,
        Currency::Ngn,
    )
    .expect("a platform account")
}

fn wallet() -> LedgerAccount {
    LedgerAccount::user_wallet(
        LedgerAccountId::generate(),
        UserId::generate(),
        Currency::Ngn,
    )
}

/// A funding transaction whose idempotency key is derived exactly the way
/// `FundWallet` derives it — the same round trip the use case under test
/// performs.
fn funding_transaction(
    reference: &str,
    amount: rust_decimal::Decimal,
    posted: bool,
    created_at: chrono::DateTime<chrono::Utc>,
) -> LedgerTransaction {
    let gateway = gateway();
    let wallet = wallet();
    let draft = LedgerTransactionDraft::new(LedgerTransactionKind::Funding, InitiatedVia::Webhook)
        .entry(
            kudicall_domain::wallet::entity::LedgerEntry::debit(&gateway, naira(amount)).unwrap(),
        )
        .entry(
            kudicall_domain::wallet::entity::LedgerEntry::credit(&wallet, naira(amount)).unwrap(),
        )
        .idempotency_key(IdempotencyKey::derive("paystack", reference));

    let id = LedgerTransactionId::generate();
    if posted {
        draft.post(id, created_at).unwrap()
    } else {
        draft.pending(id, created_at).unwrap()
    }
}

struct FakeFetcher {
    transactions: Vec<FetchedTransaction>,
}

#[async_trait]
impl PaystackTransactionFetcher for FakeFetcher {
    async fn list_since(
        &self,
        _since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<FetchedTransaction>, DomainError> {
        Ok(self.transactions.clone())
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
    store: SharedStore,
    issues: Arc<FakeIssueRepository>,
) -> ReconcilePaystackTransactions {
    ReconcilePaystackTransactions::new(
        Arc::new(fetcher),
        Arc::new(FakeLedgerRepository::new(store)),
        issues,
        Arc::new(TestClock::new(now())),
    )
}

#[tokio::test]
async fn a_provider_transaction_with_no_matching_ledger_entry_is_missing_from_ledger() {
    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![FetchedTransaction {
                reference: "T_UNKNOWN".to_string(),
                status: ProviderStatus::Settled,
                amount: naira(rust_decimal::dec!(1000)),
            }],
        },
        Arc::new(Mutex::new(Store::default())),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(outcome.critical, 1);
    assert!(outcome.high == 0 && outcome.medium == 0);
    assert_eq!(issues.recorded.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_matching_settled_transaction_with_the_same_amount_is_healthy() {
    let mut store = Store::default();
    store.transactions.push(funding_transaction(
        "T_OK",
        rust_decimal::dec!(1000),
        true,
        now(),
    ));

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![FetchedTransaction {
                reference: "T_OK".to_string(),
                status: ProviderStatus::Settled,
                amount: naira(rust_decimal::dec!(1000)),
            }],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(outcome.is_healthy());
    assert!(issues.recorded.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_differing_amount_is_reported_as_critical() {
    let mut store = Store::default();
    store.transactions.push(funding_transaction(
        "T_BAD",
        rust_decimal::dec!(1000),
        true,
        now(),
    ));

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![FetchedTransaction {
                reference: "T_BAD".to_string(),
                status: ProviderStatus::Settled,
                amount: naira(rust_decimal::dec!(999)),
            }],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(outcome.critical, 1);
}

#[tokio::test]
async fn a_posted_ledger_transaction_the_fetch_never_mentions_is_missing_from_provider() {
    let mut store = Store::default();
    store.transactions.push(funding_transaction(
        "T_GHOST",
        rust_decimal::dec!(1000),
        true,
        now(),
    ));

    let issues = Arc::new(FakeIssueRepository::default());
    // The fetch returns nothing at all — this transaction's reference is
    // never seen, so it must be found by the reverse-direction sweep.
    let uc = use_case(
        FakeFetcher {
            transactions: vec![],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert_eq!(
        outcome.critical, 1,
        "posted-but-unseen is MissingFromProvider, critical"
    );
}

#[tokio::test]
async fn another_rails_posted_credit_is_not_reported_as_missing_from_paystack() {
    // Regression: both rails write `Funding`-kind transactions and a ledger row
    // does not record its provider, so this job's reverse sweep used to flag every
    // Stellar deposit as a critical "recorded, never moved" mismatch. The rail now
    // names itself in the description, and this job leaves other rails' alone.
    let unmarked = funding_transaction("T_PAYSTACK", rust_decimal::dec!(1000), true, now());
    let stellar = LedgerTransaction::from_stored(StoredLedgerTransaction {
        id: LedgerTransactionId::generate(),
        kind: unmarked.kind(),
        status: unmarked.status(),
        entries: unmarked.entries().to_vec(),
        idempotency_key: Some(IdempotencyKey::derive("stellar", "hash:0")),
        initiated_by: None,
        initiated_via: unmarked.initiated_via(),
        reverses: None,
        description: "wallet funding via stellar".to_string(),
        created_at: now(),
        posted_at: Some(now()),
    })
    .expect("a well-formed stored transaction");

    let mut store = Store::default();
    store.transactions.push(stellar);

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(outcome.is_healthy(), "{outcome:?}");
    assert!(issues.recorded.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_fresh_pending_transaction_the_fetch_never_mentions_is_not_yet_a_mismatch() {
    let mut store = Store::default();
    store.transactions.push(funding_transaction(
        "T_FRESH",
        rust_decimal::dec!(1000),
        false,
        now(),
    ));

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(
        outcome.is_healthy(),
        "still inside the stuck-pending grace window"
    );
}

#[tokio::test]
async fn a_matched_transaction_is_excluded_from_the_reverse_sweep() {
    // Regression guard: a transaction the fetch DID see must not also be
    // flagged by the "the ledger has something the fetch never mentioned"
    // pass — that would double-report the same transaction under two
    // different classes.
    let mut store = Store::default();
    store.transactions.push(funding_transaction(
        "T_SEEN",
        rust_decimal::dec!(1000),
        true,
        now(),
    ));

    let issues = Arc::new(FakeIssueRepository::default());
    let uc = use_case(
        FakeFetcher {
            transactions: vec![FetchedTransaction {
                reference: "T_SEEN".to_string(),
                status: ProviderStatus::Settled,
                amount: naira(rust_decimal::dec!(1000)),
            }],
        },
        Arc::new(Mutex::new(store)),
        issues.clone(),
    );

    let outcome = uc.execute(Duration::hours(1)).await.unwrap();
    assert!(outcome.is_healthy());
}

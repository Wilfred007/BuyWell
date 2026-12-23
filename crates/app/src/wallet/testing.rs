//! An in-memory wallet unit of work, for use-case tests.
//!
//! It models the one property the real adapter is trusted for: a movement's
//! writes are invisible until it commits, and vanish if it does not. `begin`
//! hands out a **copy** of the store, every operation mutates the copy, and
//! `commit` publishes it. Dropping the handle throws the copy away, which is
//! exactly what a rolled-back transaction does.
//!
//! It does not model contention — one movement at a time. Concurrency is tested
//! against a real database in `infra`, where it can actually happen.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{
    BalanceSnapshot, FundingIntent, LedgerAccount, LedgerTransaction, StellarObservedPayment,
    Wallet,
};
use kudicall_domain::wallet::port::{
    CachedResponse, ChargeAuthorization, ChargeEvent, ChargeProvider, ChargeRequest,
    ChargeWebhookGateway, ClaimedOutboxMessage, FundingIntentRepository, IdempotencyOutcome,
    LedgerRepository, MemoClaim, ObservationClaim, ObservationStatus, Outbox, OutboxMessage,
    OutboxMessageKind, PaymentProvider, PayoutAcknowledgement, PayoutEvent, PayoutProvider,
    PayoutWebhookGateway, RecordedObservation, RequestFingerprint, StellarFundingIntents,
    StellarObservedPaymentStore, StellarPaymentFeed, StellarPaymentFetcher, StellarPaymentPage,
    StellarPayoutResult, StellarPayoutSender, StellarWatcherCursorStore, WalletRepository,
    WalletTx, WalletUnitOfWork, WebhookClaim, WebhookEventStore,
};
use kudicall_domain::wallet::service::stellar_deposit::DepositDecision;
use kudicall_domain::wallet::service::withdrawal::StellarPayoutInstruction;
use kudicall_domain::wallet::value_object::{EntryDirection, LedgerAccountKind};
use kudicall_domain::wallet::value_object::{StellarAddress, StellarTxHash};

/// A stored idempotency claim.
#[derive(Clone, Debug)]
pub struct Claim {
    /// The endpoint the key was claimed against.
    pub endpoint: String,
    /// The fingerprint of the original request.
    pub fingerprint: String,
    /// The response to replay, once there is one.
    pub response: Option<String>,
}

/// Everything the fake knows.
#[derive(Clone, Default)]
pub struct Store {
    /// Wallets by user and currency code.
    pub wallets: Vec<Wallet>,
    /// Ledger accounts by id.
    pub accounts: HashMap<LedgerAccountId, LedgerAccount>,
    /// Balance snapshots by account id.
    pub snapshots: HashMap<LedgerAccountId, BalanceSnapshot>,
    /// Committed transactions, in order.
    pub transactions: Vec<LedgerTransaction>,
    /// Idempotency claims by user and key.
    pub claims: HashMap<(UserId, IdempotencyKey), Claim>,
    /// Side effects queued inside a movement, in order. Like every other field
    /// here they are only visible once the movement commits, which is what lets
    /// a test assert that a refused withdrawal queued no payout.
    pub outbox: Vec<OutboxMessage>,
    /// The next entry sequence to hand out.
    pub next_seq: u64,
    /// Entry sequences by transaction id, in the same order as that
    /// transaction's entries — what `append` handed out, kept around so
    /// `find_transaction_for_update` can return the same numbers back rather
    /// than inventing fresh ones for a transaction it did not just create.
    pub entry_sequences: HashMap<LedgerTransactionId, Vec<u64>>,
}

impl Store {
    /// Register a platform account and its snapshot, with an opening balance.
    pub fn with_platform_account(&mut self, account: LedgerAccount, opening: Money) {
        self.snapshots.insert(
            account.id(),
            BalanceSnapshot::from_stored(
                account.id(),
                opening,
                0,
                chrono::DateTime::<chrono::Utc>::UNIX_EPOCH,
            ),
        );
        self.accounts.insert(account.id(), account);
    }

    /// Register an account, its snapshot and its wallet, with an opening
    /// balance.
    pub fn with_wallet(&mut self, wallet: Wallet, account: LedgerAccount, opening: Money) {
        self.snapshots.insert(
            account.id(),
            BalanceSnapshot::from_stored(
                account.id(),
                opening,
                0,
                chrono::DateTime::<chrono::Utc>::UNIX_EPOCH,
            ),
        );
        self.accounts.insert(account.id(), account);
        self.wallets.push(wallet);
    }

    /// The balance a snapshot currently reports.
    pub fn balance(&self, account_id: LedgerAccountId) -> Option<Money> {
        self.snapshots
            .get(&account_id)
            .map(|snapshot| snapshot.balance())
    }
}

/// A handle to the shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`WalletUnitOfWork`].
pub struct FakeWalletUnitOfWork {
    /// The published store — what committed movements have produced.
    pub store: SharedStore,
}

impl FakeWalletUnitOfWork {
    /// Wrap a store.
    pub fn new(store: SharedStore) -> Self {
        Self { store }
    }
}

#[async_trait]
impl WalletUnitOfWork for FakeWalletUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn WalletTx>, DomainError> {
        let working = self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        Ok(Box::new(FakeWalletTx {
            published: Arc::clone(&self.store),
            working,
        }))
    }
}

/// One in-flight movement against a private copy of the store.
struct FakeWalletTx {
    published: SharedStore,
    working: Store,
}

#[async_trait]
impl WalletTx for FakeWalletTx {
    async fn claim_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError> {
        match self.working.claims.get(&(user_id, key)) {
            None => {
                self.working.claims.insert(
                    (user_id, key),
                    Claim {
                        endpoint: endpoint.to_string(),
                        fingerprint: fingerprint.as_str().to_string(),
                        response: None,
                    },
                );
                Ok(IdempotencyOutcome::Started)
            }
            Some(claim) => {
                // Fingerprint before status, as the real store does.
                if claim.fingerprint != fingerprint.as_str() || claim.endpoint != endpoint {
                    return Ok(IdempotencyOutcome::Conflict);
                }
                Ok(match &claim.response {
                    Some(response) => {
                        IdempotencyOutcome::Succeeded(CachedResponse::new(response.clone()))
                    }
                    None => IdempotencyOutcome::InProgress,
                })
            }
        }
    }

    async fn complete_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError> {
        match self.working.claims.get_mut(&(user_id, key)) {
            Some(claim) => {
                claim.response = Some(response.as_str().to_string());
                Ok(())
            }
            None => Err(DomainError::Storage(
                "no in-progress idempotency claim to complete".to_string(),
            )),
        }
    }

    async fn find_wallet(
        &mut self,
        user_id: UserId,
        currency: Currency,
    ) -> Result<Option<Wallet>, DomainError> {
        Ok(self
            .working
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == user_id && wallet.currency() == currency)
            .cloned())
    }

    async fn open_wallet(
        &mut self,
        wallet: &Wallet,
        account: &LedgerAccount,
    ) -> Result<(), DomainError> {
        self.working.with_wallet(
            wallet.clone(),
            account.clone(),
            Money::zero(wallet.currency()),
        );
        Ok(())
    }

    async fn find_account(
        &mut self,
        account_id: LedgerAccountId,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        Ok(self.working.accounts.get(&account_id).cloned())
    }

    async fn find_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        if kind.is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }
        Ok(self
            .working
            .accounts
            .values()
            .find(|account| account.kind() == kind && account.currency() == currency)
            .cloned())
    }

    async fn lock_snapshots(
        &mut self,
        account_ids: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError> {
        let mut ordered: Vec<LedgerAccountId> = account_ids.to_vec();
        ordered.sort_by_key(|id| id.as_uuid());
        ordered.dedup();

        ordered
            .into_iter()
            .map(|account_id| {
                self.working
                    .snapshots
                    .get(&account_id)
                    .cloned()
                    .ok_or(DomainError::AccountNotFound)
            })
            .collect()
    }

    async fn pending_debits(&mut self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        let currency = self
            .working
            .accounts
            .get(&account_id)
            .map(|account| account.currency())
            .ok_or(DomainError::AccountNotFound)?;

        let mut total = Money::zero(currency);
        for transaction in &self.working.transactions {
            if transaction.is_posted() {
                continue;
            }
            for entry in transaction.entries() {
                if entry.account_id() == account_id && entry.direction() == EntryDirection::Debit {
                    total = (total + entry.amount())?;
                }
            }
        }
        Ok(total)
    }

    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError> {
        let mut sequences = Vec::with_capacity(transaction.entries().len());
        for _ in transaction.entries() {
            self.working.next_seq += 1;
            sequences.push(self.working.next_seq);
        }
        self.working
            .entry_sequences
            .insert(transaction.id(), sequences.clone());
        self.working.transactions.push(transaction.clone());
        Ok(sequences)
    }

    async fn find_transaction_for_update(
        &mut self,
        id: LedgerTransactionId,
    ) -> Result<Option<(LedgerTransaction, Vec<u64>)>, DomainError> {
        let Some(transaction) = self
            .working
            .transactions
            .iter()
            .find(|transaction| transaction.id() == id)
            .cloned()
        else {
            return Ok(None);
        };
        let sequences = self
            .working
            .entry_sequences
            .get(&id)
            .cloned()
            .unwrap_or_default();
        Ok(Some((transaction, sequences)))
    }

    async fn save_transaction_status(
        &mut self,
        transaction: &LedgerTransaction,
    ) -> Result<(), DomainError> {
        let slot = self
            .working
            .transactions
            .iter_mut()
            .find(|stored| stored.id() == transaction.id())
            .ok_or(DomainError::InvalidStatusTransition)?;
        *slot = transaction.clone();
        Ok(())
    }

    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError> {
        if !self.working.snapshots.contains_key(&snapshot.account_id()) {
            return Err(DomainError::AccountNotFound);
        }
        self.working
            .snapshots
            .insert(snapshot.account_id(), snapshot.clone());
        Ok(())
    }

    async fn enqueue_outbox(&mut self, message: &OutboxMessage) -> Result<(), DomainError> {
        self.working.outbox.push(message.clone());
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        let mut published = self
            .published
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *published = self.working;
        Ok(())
    }
}

/// A shared list of funding intents.
pub type SharedIntents = Arc<Mutex<Vec<FundingIntent>>>;

/// In-memory [`FundingIntentRepository`].
pub struct FakeFundingIntentRepository {
    /// The shared intents.
    pub intents: SharedIntents,
}

impl FakeFundingIntentRepository {
    /// Wrap a shared list.
    pub fn new(intents: SharedIntents) -> Self {
        Self { intents }
    }
}

#[async_trait]
impl FundingIntentRepository for FakeFundingIntentRepository {
    async fn create(&self, intent: &FundingIntent) -> Result<(), DomainError> {
        let mut intents = self
            .intents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if intents
            .iter()
            .any(|stored| stored.reference() == intent.reference())
        {
            return Err(DomainError::Storage(
                "duplicate funding reference".to_string(),
            ));
        }
        intents.push(intent.clone());
        Ok(())
    }

    async fn find_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FundingIntent>, DomainError> {
        Ok(self
            .intents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find(|intent| intent.reference() == reference)
            .cloned())
    }

    async fn save(&self, intent: &FundingIntent) -> Result<(), DomainError> {
        let mut intents = self
            .intents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let slot = intents
            .iter_mut()
            .find(|stored| stored.reference() == intent.reference())
            .ok_or(DomainError::InvalidStatusTransition)?;
        *slot = intent.clone();
        Ok(())
    }
}

/// A recorded webhook delivery.
#[derive(Clone, Debug)]
pub struct RecordedEvent {
    /// The provider's wire name.
    pub provider: String,
    /// The event's reference.
    pub reference: String,
    /// Where handling got to: `received`, `processed`, or `failed`.
    pub status: String,
    /// Why handling failed, when it did.
    pub last_error: Option<String>,
}

/// A shared list of recorded webhook deliveries.
pub type SharedEvents = Arc<Mutex<Vec<RecordedEvent>>>;

/// In-memory [`WebhookEventStore`].
pub struct FakeWebhookEventStore {
    /// The shared events.
    pub events: SharedEvents,
}

impl FakeWebhookEventStore {
    /// Wrap a shared list.
    pub fn new(events: SharedEvents) -> Self {
        Self { events }
    }
}

#[async_trait]
impl WebhookEventStore for FakeWebhookEventStore {
    async fn claim(
        &self,
        provider: PaymentProvider,
        reference: &str,
        _event_type: &str,
        _payload: &str,
        _signature_ok: bool,
        _received_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<WebhookClaim, DomainError> {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if events
            .iter()
            .any(|event| event.provider == provider.as_str() && event.reference == reference)
        {
            return Ok(WebhookClaim::AlreadySeen);
        }
        events.push(RecordedEvent {
            provider: provider.as_str().to_string(),
            reference: reference.to_string(),
            status: "received".to_string(),
            last_error: None,
        });
        Ok(WebhookClaim::Claimed)
    }

    async fn mark_processed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        _at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        self.set_status(provider, reference, "processed", None)
    }

    async fn mark_failed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        error: &str,
    ) -> Result<(), DomainError> {
        self.set_status(provider, reference, "failed", Some(error.to_string()))
    }
}

impl FakeWebhookEventStore {
    fn set_status(
        &self,
        provider: PaymentProvider,
        reference: &str,
        status: &str,
        error: Option<String>,
    ) -> Result<(), DomainError> {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let event = events
            .iter_mut()
            .find(|event| event.provider == provider.as_str() && event.reference == reference)
            .ok_or_else(|| DomainError::Storage("no webhook event to update".to_string()))?;
        event.status = status.to_string();
        event.last_error = error;
        Ok(())
    }
}

/// A [`ChargeWebhookGateway`] that returns a fixed event, or always refuses.
///
/// The real gateway's cryptography is tested in `infra`; what a use-case test
/// needs is the *decision* it produces.
pub struct FakeChargeWebhookGateway {
    outcome: Result<ChargeEvent, DomainError>,
}

impl FakeChargeWebhookGateway {
    /// Read every body as this event.
    pub fn returning(event: ChargeEvent) -> Self {
        Self { outcome: Ok(event) }
    }

    /// Refuse every body, as an unverifiable signature would.
    pub fn rejecting() -> Self {
        Self {
            outcome: Err(DomainError::InvalidWebhookSignature),
        }
    }
}

impl ChargeWebhookGateway for FakeChargeWebhookGateway {
    fn verify_and_read(
        &self,
        _raw_body: &[u8],
        _signature: &str,
    ) -> Result<ChargeEvent, DomainError> {
        self.outcome.clone()
    }
}

/// A [`PayoutWebhookGateway`] that returns a fixed event, or always refuses.
///
/// The real gateway's cryptography is tested in `infra`; what a use-case test
/// needs is the *decision* it produces.
pub struct FakePayoutWebhookGateway {
    outcome: Result<PayoutEvent, DomainError>,
}

impl FakePayoutWebhookGateway {
    /// Read every body as this event.
    pub fn returning(event: PayoutEvent) -> Self {
        Self { outcome: Ok(event) }
    }

    /// Refuse every body, as an unverifiable signature would.
    pub fn rejecting() -> Self {
        Self {
            outcome: Err(DomainError::InvalidWebhookSignature),
        }
    }
}

impl PayoutWebhookGateway for FakePayoutWebhookGateway {
    fn verify_and_read(
        &self,
        _raw_body: &[u8],
        _signature: &str,
    ) -> Result<PayoutEvent, DomainError> {
        self.outcome.clone()
    }
}

/// In-memory [`LedgerRepository`], reading the same [`SharedStore`]
/// [`FakeWalletUnitOfWork`] publishes to.
///
/// Only [`find_by_idempotency_key`](LedgerRepository::find_by_idempotency_key)
/// and [`find`](LedgerRepository::find) are implemented — the two
/// `HandleMonnifyWebhook` actually calls. The rest are `unimplemented!()`
/// rather than a second copy of logic [`FakeWalletTx`] already has: a fake
/// that quietly drifts from the one under test is worse than one that panics
/// the moment something calls it that should not.
pub struct FakeLedgerRepository {
    store: SharedStore,
}

impl FakeLedgerRepository {
    /// Wrap a store.
    pub fn new(store: SharedStore) -> Self {
        Self { store }
    }
}

#[async_trait]
impl LedgerRepository for FakeLedgerRepository {
    async fn append(&self, _transaction: &LedgerTransaction) -> Result<(), DomainError> {
        unimplemented!("HandleMonnifyWebhook never appends through LedgerRepository")
    }

    async fn find(
        &self,
        id: kudicall_common::LedgerTransactionId,
    ) -> Result<Option<LedgerTransaction>, DomainError> {
        Ok(self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .transactions
            .iter()
            .find(|transaction| transaction.id() == id)
            .cloned())
    }

    async fn find_by_idempotency_key(
        &self,
        key: IdempotencyKey,
    ) -> Result<Option<LedgerTransaction>, DomainError> {
        Ok(self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .transactions
            .iter()
            .find(|transaction| transaction.idempotency_key() == Some(key))
            .cloned())
    }

    async fn balance(&self, _account_id: LedgerAccountId) -> Result<Money, DomainError> {
        unimplemented!("HandleMonnifyWebhook never reads a balance through LedgerRepository")
    }

    async fn recompute_balance(&self, _account_id: LedgerAccountId) -> Result<Money, DomainError> {
        unimplemented!("HandleMonnifyWebhook never recomputes a balance through LedgerRepository")
    }

    async fn find_account(
        &self,
        _account_id: LedgerAccountId,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        unimplemented!("HandleMonnifyWebhook never looks up an account through LedgerRepository")
    }

    async fn find_platform_account(
        &self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        Ok(self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .accounts
            .values()
            .find(|account| account.kind() == kind && account.currency() == currency)
            .cloned())
    }

    async fn find_since(
        &self,
        kind: kudicall_domain::wallet::value_object::LedgerTransactionKind,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<LedgerTransaction>, DomainError> {
        Ok(self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .transactions
            .iter()
            .filter(|transaction| transaction.kind() == kind && transaction.created_at() >= since)
            .cloned()
            .collect())
    }
}

/// In-memory [`Outbox`], reading the same [`SharedStore`]
/// [`FakeWalletUnitOfWork`] publishes to.
///
/// Only [`find_payout_payload_by_debit_transaction`](Outbox::find_payout_payload_by_debit_transaction)
/// is implemented — the one `HandleMonnifyWebhook` calls. The rest are
/// `unimplemented!()`: this use case never enqueues or claims a message, only
/// reads one back.
pub struct FakeOutbox {
    store: SharedStore,
}

impl FakeOutbox {
    /// Wrap a store.
    pub fn new(store: SharedStore) -> Self {
        Self { store }
    }
}

#[async_trait]
impl Outbox for FakeOutbox {
    async fn enqueue(&self, _message: &OutboxMessage) -> Result<(), DomainError> {
        unimplemented!("HandleMonnifyWebhook never enqueues through Outbox")
    }

    async fn claim(
        &self,
        _limit: u32,
        _now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        unimplemented!("HandleMonnifyWebhook never claims through Outbox")
    }

    async fn find_payout_payload_by_debit_transaction(
        &self,
        debit_transaction_id: kudicall_common::LedgerTransactionId,
    ) -> Result<Option<String>, DomainError> {
        let needle = debit_transaction_id.as_uuid().to_string();
        Ok(self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .outbox
            .iter()
            .find(|message| {
                serde_json::from_str::<serde_json::Value>(message.payload())
                    .ok()
                    .and_then(|value| value["debit_transaction_id"].as_str().map(str::to_owned))
                    .as_deref()
                    == Some(needle.as_str())
            })
            .map(|message| message.payload().to_string()))
    }

    async fn mark_dispatched(
        &self,
        _id: kudicall_common::OutboxMessageId,
        _at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        unimplemented!("HandleMonnifyWebhook never marks an outbox message dispatched")
    }

    async fn mark_failed(
        &self,
        _id: kudicall_common::OutboxMessageId,
        _next_attempt_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        unimplemented!("HandleMonnifyWebhook never marks an outbox message failed")
    }

    async fn mark_dead(
        &self,
        _id: kudicall_common::OutboxMessageId,
        _at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        unimplemented!("HandleMonnifyWebhook never marks an outbox message dead")
    }
}

/// One user's wallet as the fake repository holds it.
pub struct StoredWallet {
    /// The wallet itself.
    pub wallet: Wallet,
    /// Its account's current snapshot.
    pub snapshot: BalanceSnapshot,
    /// Debits already claimed by transactions that have not settled.
    pub pending_debits: Money,
}

/// An in-memory [`WalletRepository`] for read-path tests.
///
/// Read-only on purpose: `create` is unimplemented rather than silently
/// succeeding, because the use cases that open wallets do it inside a
/// transaction through [`FakeWalletUnitOfWork`], and a second write path here
/// would let a test pass against behaviour production does not have.
pub struct FakeWalletRepository {
    wallets: Vec<StoredWallet>,
}

impl FakeWalletRepository {
    /// Build a repository holding these wallets.
    pub fn new(wallets: Vec<StoredWallet>) -> Self {
        Self { wallets }
    }
}

#[async_trait]
impl WalletRepository for FakeWalletRepository {
    async fn find_by_user(
        &self,
        user_id: UserId,
        currency: Currency,
    ) -> Result<Option<Wallet>, DomainError> {
        Ok(self
            .wallets
            .iter()
            .find(|stored| {
                stored.wallet.user_id() == user_id && stored.wallet.currency() == currency
            })
            .map(|stored| stored.wallet.clone()))
    }

    async fn create(&self, _wallet: &Wallet, _account: &LedgerAccount) -> Result<(), DomainError> {
        unimplemented!("wallets are opened through the unit of work, not this fake")
    }

    async fn snapshot(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<Option<BalanceSnapshot>, DomainError> {
        Ok(self
            .wallets
            .iter()
            .find(|stored| stored.wallet.account_id() == account_id)
            .map(|stored| stored.snapshot.clone()))
    }

    async fn pending_debits(&self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        self.wallets
            .iter()
            .find(|stored| stored.wallet.account_id() == account_id)
            .map(|stored| stored.pending_debits)
            .ok_or(DomainError::AccountNotFound)
    }
}

/// One row of a [`FakeWorkerOutbox`].
#[derive(Clone)]
struct WorkerOutboxRow {
    kind: OutboxMessageKind,
    payload: String,
    status: WorkerOutboxStatus,
    attempts: u32,
    next_attempt_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WorkerOutboxStatus {
    Pending,
    Dispatched,
    Dead,
}

/// In-memory [`Outbox`] with a real claim/dispatch/fail/dead lifecycle, for
/// outbox-worker tests.
///
/// Distinct from [`FakeOutbox`]: that one only ever answers a payload lookup,
/// because `HandleMonnifyWebhook` never claims or marks a message. A worker
/// does nothing else, so this fake models the state machine `PgOutbox` runs in
/// Postgres — `claim` never changes `status` (mirroring `FOR UPDATE SKIP
/// LOCKED`, which releases its lock on commit without altering the row), only
/// `mark_dispatched`/`mark_failed`/`mark_dead` do.
///
/// Cheaply `Clone`: every clone shares the same rows, so a test can hand one
/// clone to the use case under test as `Arc<dyn Outbox>` and keep another to
/// assert against afterwards.
#[derive(Clone)]
pub struct FakeWorkerOutbox {
    rows: Arc<Mutex<HashMap<kudicall_common::OutboxMessageId, WorkerOutboxRow>>>,
}

impl FakeWorkerOutbox {
    /// An empty outbox.
    pub fn new() -> Self {
        Self {
            rows: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Seed one pending message, due now.
    pub fn seed(
        &self,
        id: kudicall_common::OutboxMessageId,
        kind: OutboxMessageKind,
        payload: impl Into<String>,
        next_attempt_at: chrono::DateTime<chrono::Utc>,
    ) {
        self.rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(
                id,
                WorkerOutboxRow {
                    kind,
                    payload: payload.into(),
                    status: WorkerOutboxStatus::Pending,
                    attempts: 0,
                    next_attempt_at,
                },
            );
    }

    /// How many attempts a message has recorded.
    pub fn attempts(&self, id: kudicall_common::OutboxMessageId) -> u32 {
        self.rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .map(|row| row.attempts)
            .unwrap_or_default()
    }

    /// Whether a message ended up dispatched.
    pub fn is_dispatched(&self, id: kudicall_common::OutboxMessageId) -> bool {
        self.rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .is_some_and(|row| row.status == WorkerOutboxStatus::Dispatched)
    }

    /// Whether a message ended up dead.
    pub fn is_dead(&self, id: kudicall_common::OutboxMessageId) -> bool {
        self.rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .is_some_and(|row| row.status == WorkerOutboxStatus::Dead)
    }

    /// A still-pending message's scheduled retry instant.
    pub fn next_attempt_at(
        &self,
        id: kudicall_common::OutboxMessageId,
    ) -> Option<chrono::DateTime<chrono::Utc>> {
        self.rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .filter(|row| row.status == WorkerOutboxStatus::Pending)
            .map(|row| row.next_attempt_at)
    }
}

impl Default for FakeWorkerOutbox {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Outbox for FakeWorkerOutbox {
    async fn enqueue(&self, _message: &OutboxMessage) -> Result<(), DomainError> {
        unimplemented!("the outbox worker never enqueues through Outbox")
    }

    async fn claim(
        &self,
        limit: u32,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        let rows = self
            .rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut due: Vec<_> = rows
            .iter()
            .filter(|(_, row)| {
                row.status == WorkerOutboxStatus::Pending && row.next_attempt_at <= now
            })
            .collect();
        due.sort_by_key(|(_, row)| row.next_attempt_at);
        Ok(due
            .into_iter()
            .take(limit as usize)
            .map(|(id, row)| {
                ClaimedOutboxMessage::new(*id, row.kind, row.payload.clone(), row.attempts)
            })
            .collect())
    }

    async fn claim_kind(
        &self,
        kind: OutboxMessageKind,
        limit: u32,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        let rows = self
            .rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut due: Vec<_> = rows
            .iter()
            .filter(|(_, row)| {
                row.status == WorkerOutboxStatus::Pending
                    && row.kind == kind
                    && row.next_attempt_at <= now
            })
            .collect();
        due.sort_by_key(|(_, row)| row.next_attempt_at);
        Ok(due
            .into_iter()
            .take(limit as usize)
            .map(|(id, row)| {
                ClaimedOutboxMessage::new(*id, row.kind, row.payload.clone(), row.attempts)
            })
            .collect())
    }

    async fn mark_dispatched(
        &self,
        id: kudicall_common::OutboxMessageId,
        _at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        let mut rows = self
            .rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let row = rows
            .get_mut(&id)
            .ok_or_else(|| DomainError::Storage("no such outbox message".to_string()))?;
        row.status = WorkerOutboxStatus::Dispatched;
        row.attempts += 1;
        Ok(())
    }

    async fn mark_failed(
        &self,
        id: kudicall_common::OutboxMessageId,
        next_attempt_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        let mut rows = self
            .rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let row = rows
            .get_mut(&id)
            .ok_or_else(|| DomainError::Storage("no such outbox message".to_string()))?;
        row.attempts += 1;
        row.next_attempt_at = next_attempt_at;
        Ok(())
    }

    async fn find_payout_payload_by_debit_transaction(
        &self,
        _debit_transaction_id: kudicall_common::LedgerTransactionId,
    ) -> Result<Option<String>, DomainError> {
        unimplemented!(
            "the outbox worker already holds the payload from its own claim, never looks it up"
        )
    }

    async fn mark_dead(
        &self,
        id: kudicall_common::OutboxMessageId,
        _at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        let mut rows = self
            .rows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let row = rows
            .get_mut(&id)
            .ok_or_else(|| DomainError::Storage("no such outbox message".to_string()))?;
        row.status = WorkerOutboxStatus::Dead;
        row.attempts += 1;
        Ok(())
    }
}

/// A [`PayoutProvider`] that records every instruction and returns one fixed
/// outcome — what the real dispatch call's synchronous response would be.
pub struct FakePayoutProvider {
    /// Every instruction handed to `dispatch`, in order.
    pub calls: Mutex<Vec<kudicall_domain::wallet::service::withdrawal::PayoutInstruction>>,
    outcome: Result<PayoutAcknowledgement, DomainError>,
}

impl FakePayoutProvider {
    /// Acknowledge every dispatch the same way.
    pub fn returning(ack: PayoutAcknowledgement) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outcome: Ok(ack),
        }
    }

    /// Fail every dispatch, as a transport error or timeout would.
    pub fn erroring(error: DomainError) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outcome: Err(error),
        }
    }
}

#[async_trait]
impl PayoutProvider for FakePayoutProvider {
    async fn dispatch(
        &self,
        instruction: &kudicall_domain::wallet::service::withdrawal::PayoutInstruction,
    ) -> Result<PayoutAcknowledgement, DomainError> {
        self.calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(instruction.clone());
        self.outcome.clone()
    }
}

/// Records every [`ChargeRequest`] it is given, and either accepts or refuses.
pub struct FakeChargeProvider {
    /// Every request, in order.
    pub requests: Mutex<Vec<ChargeRequest>>,
    accepts: bool,
}

impl FakeChargeProvider {
    /// A provider that opens a checkout for anything.
    pub fn accepting() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            accepts: true,
        }
    }

    /// A provider that refuses, as an unreachable or unhappy Paystack would.
    pub fn refusing() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            accepts: false,
        }
    }
}

#[async_trait]
impl ChargeProvider for FakeChargeProvider {
    async fn initiate(&self, request: &ChargeRequest) -> Result<ChargeAuthorization, DomainError> {
        self.requests
            .lock()
            .expect("not poisoned")
            .push(request.clone());
        if self.accepts {
            Ok(ChargeAuthorization::new(
                "https://checkout.example/pay",
                "acc_test",
            ))
        } else {
            Err(DomainError::Storage(
                "the provider refused to open a charge".to_string(),
            ))
        }
    }
}

/// In-memory [`RealtimePublisher`](kudicall_domain::realtime::RealtimePublisher),
/// recording every event published.
#[derive(Default)]
pub struct FakeRealtimePublisher {
    /// Every `(user_id, event)` pair published, in order.
    pub published: Mutex<Vec<(UserId, kudicall_domain::realtime::RealtimeEvent)>>,
}

#[async_trait]
impl kudicall_domain::realtime::RealtimePublisher for FakeRealtimePublisher {
    async fn publish(
        &self,
        user_id: UserId,
        event: kudicall_domain::realtime::RealtimeEvent,
    ) -> Result<(), DomainError> {
        self.published
            .lock()
            .expect("not poisoned")
            .push((user_id, event));
        Ok(())
    }
}

/// The memos allocated so far, alongside the shared intents.
pub type SharedMemos = Arc<Mutex<HashMap<i64, String>>>;

/// In-memory [`StellarFundingIntents`], backed by the same intent list the
/// Paystack fake uses so a test can read an intent back through either.
pub struct FakeStellarFundingIntents {
    /// The shared intents.
    pub intents: SharedIntents,
    /// Which reference owns each memo.
    pub memos: SharedMemos,
}

impl FakeStellarFundingIntents {
    /// Wrap shared state.
    pub fn new(intents: SharedIntents, memos: SharedMemos) -> Self {
        Self { intents, memos }
    }
}

#[async_trait]
impl StellarFundingIntents for FakeStellarFundingIntents {
    async fn create(&self, intent: &FundingIntent, memo: i64) -> Result<MemoClaim, DomainError> {
        let mut memos = self
            .memos
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if memos.contains_key(&memo) {
            return Ok(MemoClaim::MemoTaken);
        }
        let mut intents = self
            .intents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if intents
            .iter()
            .any(|stored| stored.reference() == intent.reference())
        {
            return Err(DomainError::Storage(
                "duplicate funding reference".to_string(),
            ));
        }
        memos.insert(memo, intent.reference().to_string());
        intents.push(intent.clone());
        Ok(MemoClaim::Created)
    }

    async fn find_by_memo(&self, memo: i64) -> Result<Option<FundingIntent>, DomainError> {
        let memos = self
            .memos
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(reference) = memos.get(&memo) else {
            return Ok(None);
        };
        Ok(self
            .intents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find(|intent| intent.reference() == reference)
            .cloned())
    }
}

/// One recorded observation, with everything a test might assert on.
#[derive(Clone, Debug)]
pub struct RecordedStellarObservation {
    /// The payment's `tx_hash:op_index`.
    pub reference: String,
    /// The stored status label.
    pub status: &'static str,
    /// The stored reason, absent for a credit.
    pub reason: Option<String>,
    /// The ledger entry a credit made.
    pub ledger_transaction_id: Option<LedgerTransactionId>,
}

/// The observations recorded so far.
pub type SharedObservations = Arc<Mutex<Vec<RecordedStellarObservation>>>;

/// In-memory [`StellarObservedPaymentStore`].
pub struct FakeStellarObservedPaymentStore {
    /// The shared observations.
    pub observations: SharedObservations,
}

impl FakeStellarObservedPaymentStore {
    /// Wrap a shared list.
    pub fn new(observations: SharedObservations) -> Self {
        Self { observations }
    }
}

#[async_trait]
impl StellarObservedPaymentStore for FakeStellarObservedPaymentStore {
    async fn find(
        &self,
        tx_hash: &StellarTxHash,
        op_index: u32,
    ) -> Result<Option<RecordedObservation>, DomainError> {
        let reference = format!("{tx_hash}:{op_index}");
        Ok(self
            .observations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .find(|observation| observation.reference == reference)
            .map(|observation| RecordedObservation {
                status: match observation.status {
                    "credited" => ObservationStatus::Credited,
                    "pending_review" => ObservationStatus::PendingReview,
                    "unmatched" => ObservationStatus::Unmatched,
                    _ => ObservationStatus::Rejected,
                },
                ledger_transaction_id: observation.ledger_transaction_id,
            }))
    }

    async fn record(
        &self,
        payment: &StellarObservedPayment,
        decision: &DepositDecision,
        ledger_transaction_id: Option<LedgerTransactionId>,
    ) -> Result<ObservationClaim, DomainError> {
        // The table's own CHECKs, restated: a credit has a ledger entry and
        // nothing else does. A fake that accepted anything would let a use case
        // pass here and fail against Postgres.
        let is_credit = decision.status() == "credited";
        if is_credit != ledger_transaction_id.is_some() {
            return Err(DomainError::Storage(
                "stellar_observed_payments_credit_has_ledger_transaction".to_string(),
            ));
        }

        let mut observations = self
            .observations
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let reference = payment.reference();
        if observations.iter().any(|o| o.reference == reference) {
            return Ok(ObservationClaim::AlreadyRecorded);
        }
        observations.push(RecordedStellarObservation {
            reference,
            status: decision.status(),
            reason: decision.reason(),
            ledger_transaction_id,
        });
        Ok(ObservationClaim::New)
    }
}

/// A fixed answer for [`StellarPaymentFetcher`].
pub struct FakeStellarPaymentFetcher {
    /// What Horizon "says". `Err` is returned as a storage failure.
    pub payments: Result<Vec<StellarObservedPayment>, String>,
}

#[async_trait]
impl StellarPaymentFetcher for FakeStellarPaymentFetcher {
    async fn list_since(
        &self,
        _since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<StellarObservedPayment>, DomainError> {
        self.payments.clone().map_err(DomainError::Storage)
    }
}

/// A scripted [`StellarPaymentFeed`]: hands out its pages in order, remembering
/// the cursor each call asked for.
pub struct FakeStellarPaymentFeed {
    /// Pages still to hand out. An empty queue answers with a caught-up page.
    pub pages: Mutex<Vec<Result<StellarPaymentPage, String>>>,
    /// The cursor each call was made with, in order.
    pub requested: Mutex<Vec<Option<String>>>,
}

impl FakeStellarPaymentFeed {
    /// A feed that will answer with `pages`, then report being caught up.
    pub fn new(pages: Vec<Result<StellarPaymentPage, String>>) -> Self {
        Self {
            pages: Mutex::new(pages),
            requested: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl StellarPaymentFeed for FakeStellarPaymentFeed {
    async fn next_page(
        &self,
        _account: &StellarAddress,
        cursor: Option<&str>,
    ) -> Result<StellarPaymentPage, DomainError> {
        self.requested
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(cursor.map(str::to_string));
        let mut pages = self
            .pages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pages.is_empty() {
            return Ok(StellarPaymentPage {
                payments: vec![],
                next_cursor: None,
                caught_up: true,
            });
        }
        pages.remove(0).map_err(DomainError::Storage)
    }
}

/// In-memory [`StellarWatcherCursorStore`].
#[derive(Default)]
pub struct FakeStellarCursorStore {
    /// The stored token, and every token ever saved, in order.
    pub saved: Mutex<Vec<String>>,
}

#[async_trait]
impl StellarWatcherCursorStore for FakeStellarCursorStore {
    async fn load(&self, _account: &StellarAddress) -> Result<Option<String>, DomainError> {
        Ok(self
            .saved
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .last()
            .cloned())
    }

    async fn save(&self, _account: &StellarAddress, paging_token: &str) -> Result<(), DomainError> {
        self.saved
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(paging_token.to_string());
        Ok(())
    }
}

/// A scripted [`StellarPayoutSender`]: answers each call from its script, in order,
/// and remembers every instruction it was handed.
pub struct FakeStellarPayoutSender {
    /// Answers still to give. `Err` is returned as a storage failure. An empty
    /// script answers `Pending`, the safe default.
    pub script: Mutex<Vec<Result<StellarPayoutResult, String>>>,
    /// Every instruction sent, in order.
    pub sent: Mutex<Vec<StellarPayoutInstruction>>,
}

impl FakeStellarPayoutSender {
    /// A sender that will answer with `script`.
    pub fn new(script: Vec<Result<StellarPayoutResult, String>>) -> Self {
        Self {
            script: Mutex::new(script),
            sent: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl StellarPayoutSender for FakeStellarPayoutSender {
    async fn send(
        &self,
        instruction: &StellarPayoutInstruction,
    ) -> Result<StellarPayoutResult, DomainError> {
        self.sent
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(instruction.clone());
        let mut script = self
            .script
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if script.is_empty() {
            return Ok(StellarPayoutResult::Pending { tx_hash: None });
        }
        script.remove(0).map_err(DomainError::Storage)
    }
}

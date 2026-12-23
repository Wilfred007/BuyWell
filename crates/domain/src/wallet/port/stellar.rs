//! Ports for the Stellar deposit rail: allocating and finding the intent a memo
//! names, keeping the watcher's place, recording what was seen, and reading
//! Horizon's own record for reconciliation.
//!
//! Defined ahead of their implementations (Phase 4), so the use cases in `app`
//! can be written and tested against fakes.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{IdempotencyKey, LedgerTransactionId};

use crate::error::DomainError;
use crate::wallet::entity::{FundingIntent, StellarObservedPayment};
use crate::wallet::service::stellar_deposit::DepositDecision;
use crate::wallet::service::withdrawal::StellarPayoutInstruction;
use crate::wallet::value_object::{StellarAddress, StellarTxHash};

/// Whether a funding intent could be stored with the memo it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoClaim {
    /// The intent was stored and now owns the memo.
    Created,
    /// Another intent already holds this memo. **Nothing was written**; the
    /// caller allocates a different memo and tries again.
    MemoTaken,
}

/// Stores Stellar funding intents and finds the one a memo was allocated to.
///
/// Separate from [`FundingIntentRepository`](super::FundingIntentRepository) on
/// purpose. That trait is keyed by reference and implemented by the Paystack
/// path too; widening it would force every implementor and test fake to learn
/// about a rail they do not use, and would put the memo on an entity whose
/// existing persistence would then silently drop it.
#[async_trait]
pub trait StellarFundingIntents: Send + Sync {
    /// Store `intent` as the owner of `memo`.
    ///
    /// A collision on the memo is an **expected** outcome, reported as
    /// [`MemoClaim::MemoTaken`], not an error: memos are allocated at random and
    /// the unique constraint is what makes a collision safe. A collision on the
    /// intent's reference is a different matter — that is our bug, and an error.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn create(&self, intent: &FundingIntent, memo: i64) -> Result<MemoClaim, DomainError>;

    /// The intent whose memo is `memo`, if any.
    ///
    /// `memo` has already been range-checked by
    /// [`StellarMemo::intent_memo`](crate::wallet::value_object::StellarMemo::intent_memo).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_by_memo(&self, memo: i64) -> Result<Option<FundingIntent>, DomainError>;
}

/// Remembers how far the watcher has read.
///
/// # Ordering
///
/// `save` is called only **after** the credit it covers has committed. A crash
/// between the two replays that payment on restart, which is safe because the
/// credit is idempotent on `tx_hash:op_index`; the opposite order would skip it.
#[async_trait]
pub trait StellarWatcherCursorStore: Send + Sync {
    /// Horizon's `paging_token` for the last payment fully handled on `account`,
    /// or `None` to start from the beginning.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn load(&self, account: &StellarAddress) -> Result<Option<String>, DomainError>;

    /// Record `paging_token` as the new high-water mark for `account`.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn save(&self, account: &StellarAddress, paging_token: &str) -> Result<(), DomainError>;
}

/// What became of a payment the watcher recorded. Mirrors
/// `stellar_observed_payments.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationStatus {
    /// The wallet was credited.
    Credited,
    /// Matched an intent; waiting for a person.
    PendingReview,
    /// No intent could be found for it.
    Unmatched,
    /// Not a deposit we accept.
    Rejected,
}

/// A stored observation, as far as the use cases need to read it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedObservation {
    /// What was decided.
    pub status: ObservationStatus,
    /// The ledger entry it made. `Some` exactly when `status` is
    /// [`ObservationStatus::Credited`].
    pub ledger_transaction_id: Option<LedgerTransactionId>,
}

/// Whether recording an observation was new or a replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationClaim {
    /// First time this operation was recorded.
    New,
    /// This `(tx_hash, op_index)` was already recorded; nothing was written.
    AlreadyRecorded,
}

/// The audit trail of everything seen on the platform account.
#[async_trait]
pub trait StellarObservedPaymentStore: Send + Sync {
    /// What was recorded for this operation, if anything. A cheap short-circuit
    /// for replays and the reconciliation job's lookup — **not** the correctness
    /// guard against a double credit (the unique index and the ledger's
    /// idempotency key are).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find(
        &self,
        tx_hash: &StellarTxHash,
        op_index: u32,
    ) -> Result<Option<RecordedObservation>, DomainError>;

    /// Record a payment and what was decided about it.
    ///
    /// `ledger_transaction_id` is `Some` exactly when `decision` is a credit; the
    /// table refuses a credit without one, and any other decision with one. A
    /// credit is therefore recorded **after** the ledger write it points at.
    ///
    /// Idempotent: a second call for the same operation returns
    /// [`ObservationClaim::AlreadyRecorded`] and changes nothing.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn record(
        &self,
        payment: &StellarObservedPayment,
        decision: &DepositDecision,
        ledger_transaction_id: Option<LedgerTransactionId>,
    ) -> Result<ObservationClaim, DomainError>;
}

/// Horizon's own record of payments to the platform account, for
/// reconciliation against the ledger.
#[async_trait]
pub trait StellarPaymentFetcher: Send + Sync {
    /// Every payment to the platform account whose ledger closed at or after
    /// `since`, **including** failed transactions and assets we do not accept —
    /// the reconciliation job decides what matters.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] — a transport or parse failure. The caller must
    /// not run its diff against a partial or empty result and conclude the ledger
    /// is healthy; a failed fetch is propagated, not swallowed.
    async fn list_since(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<StellarObservedPayment>, DomainError>;
}

/// One page of incoming payments, read in ledger order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarPaymentPage {
    /// Payments **to** the account in this page, oldest first. Outgoing payments,
    /// account creations and every other operation type are not here.
    pub payments: Vec<StellarObservedPayment>,
    /// The cursor of the last record **examined**, whether or not it was a payment
    /// to us. `None` only if the page held no records at all.
    ///
    /// Distinct from the last payment's own token on purpose: a page of nothing but
    /// unrelated operations still has to move the cursor forward, or the watcher
    /// would read the same page forever.
    pub next_cursor: Option<String>,
    /// Whether this page ended the stream — the feed has nothing newer to give.
    /// The caller sleeps when it is `true` and reads again at once when it is not.
    pub caught_up: bool,
}

/// The live feed of payments to the platform account.
#[async_trait]
pub trait StellarPaymentFeed: Send + Sync {
    /// The next page of payments after `cursor`, or from the beginning if `None`.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] for a transport or parse failure. A record that is
    /// a payment **to** `account` but cannot be understood is an error, not a skip:
    /// silently passing over it would be a deposit nobody sees. An operation type
    /// that is simply not a payment is skipped.
    async fn next_page(
        &self,
        account: &StellarAddress,
        cursor: Option<&str>,
    ) -> Result<StellarPaymentPage, DomainError>;
}

/// Why a Stellar payout is **known** not to have happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarPayoutRejection {
    /// The destination cannot receive USDC: the account does not exist, has no
    /// trustline to the asset, or has not authorised it. The user's to fix.
    DestinationCannotReceive,
    /// **We** could not afford it — the platform account's USDC (or the XLM for the
    /// fee) ran short. Not the user's fault, and an alarm for us.
    PlatformUnderfunded,
    /// The network applied the transaction and it failed for another reason. The
    /// text is the network's own result code, for the log.
    Failed(String),
}

/// What became of a Stellar payout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarPayoutResult {
    /// The transaction is in a closed ledger and succeeded. The money has moved.
    Settled {
        /// The transaction's hash, kept as the provider reference.
        tx_hash: StellarTxHash,
    },
    /// The payment is **proven not to have happened**: the network rejected it, or
    /// it expired un-applied. Only this makes it safe to refund the user.
    Rejected(StellarPayoutRejection),
    /// Submitted, outcome not yet known. It may yet apply. The caller must **not**
    /// refund and must ask again later.
    Pending {
        /// The hash to look for, if one had been computed.
        tx_hash: Option<StellarTxHash>,
    },
}

/// Sends USDC on Stellar.
///
/// # The one rule that matters
///
/// [`Rejected`](StellarPayoutResult::Rejected) means *provably not applied*, and
/// nothing weaker. A timeout, a dropped connection, or a `5xx` after submission is
/// **not** rejection: the transaction may have reached the network and applied. A
/// sender that reported such a case as `Rejected` would have the caller refund a
/// user whose payment then lands on-chain — the same money paid out twice.
/// Uncertainty is [`Pending`](StellarPayoutResult::Pending) or an `Err`, never
/// `Rejected`.
///
/// # Idempotency
///
/// Keyed on the instruction's idempotency key, and **durable**: the same key must
/// always refer to the same payment, across calls and across restarts. An
/// implementation that builds a fresh transaction on each call, with a fresh
/// sequence number, turns every retry into a second payment.
#[async_trait]
pub trait StellarPayoutSender: Send + Sync {
    /// Send, or find out what became of an earlier attempt at, one payout.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] for a failure that leaves the outcome unknown. The
    /// caller retries with the same instruction; it never refunds on an error.
    async fn send(
        &self,
        instruction: &StellarPayoutInstruction,
    ) -> Result<StellarPayoutResult, DomainError>;
}

/// Where a stored payout transaction stands, as far as we know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutEnvelopeStatus {
    /// Built and signed; may not have been sent.
    Built,
    /// Sent at least once. May or may not be on the ledger.
    Submitted,
    /// On the ledger and successful. Final.
    Settled,
    /// Proven never to apply. Final.
    Failed,
}

impl PayoutEnvelopeStatus {
    /// The label stored in `stellar_payouts.status`.
    pub const fn as_str(self) -> &'static str {
        match self {
            PayoutEnvelopeStatus::Built => "built",
            PayoutEnvelopeStatus::Submitted => "submitted",
            PayoutEnvelopeStatus::Settled => "settled",
            PayoutEnvelopeStatus::Failed => "failed",
        }
    }

    /// The status a stored label names.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "built" => Some(Self::Built),
            "submitted" => Some(Self::Submitted),
            "settled" => Some(Self::Settled),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    /// Whether the transaction may still be on, or reach, the network.
    pub const fn is_unresolved(self) -> bool {
        matches!(self, Self::Built | Self::Submitted)
    }
}

/// A payout's signed transaction, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPayoutEnvelope {
    /// The withdrawal's idempotency key. One envelope per key, ever.
    pub idempotency_key: IdempotencyKey,
    /// The transaction's hash — what to look for on the ledger.
    pub tx_hash: StellarTxHash,
    /// The signed envelope, base64 XDR, exactly as it is submitted.
    pub envelope_xdr: String,
    /// The source account sequence number it uses.
    pub sequence: i64,
    /// After this ledger close time it can no longer apply.
    pub max_time: DateTime<Utc>,
    /// What we last learned.
    pub status: PayoutEnvelopeStatus,
    /// Why it failed, present exactly when `status` is `Failed`.
    pub failure: Option<String>,
}

/// Whether saving an envelope stored it or found one already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeClaim {
    /// Stored.
    Inserted,
    /// An envelope for this key already existed; **nothing was written**. The caller
    /// must use the existing one — building a second is exactly the double payment
    /// this store exists to prevent.
    AlreadyExists,
}

/// Durable storage for the transactions behind Stellar payouts.
///
/// An implementation detail of the Stellar sender, but a port, so the sender can be
/// tested without a database and the database adapter without a network.
#[async_trait]
pub trait StellarPayoutEnvelopeStore: Send + Sync {
    /// The envelope stored for `key`, if any.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find(&self, key: IdempotencyKey) -> Result<Option<StoredPayoutEnvelope>, DomainError>;

    /// Save a newly built envelope. Must be durable before this returns: the caller
    /// submits it to the network next.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn insert(&self, envelope: &StoredPayoutEnvelope) -> Result<EnvelopeClaim, DomainError>;

    /// Record what was learned about the envelope for `key`. Moving a **final**
    /// status (`Settled` or `Failed`) to anything else must be refused: a payout
    /// that settled never un-settles.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::InvalidStatusTransition`] if the
    /// stored status is already final and differs.
    async fn update(
        &self,
        key: IdempotencyKey,
        status: PayoutEnvelopeStatus,
        failure: Option<&str>,
    ) -> Result<(), DomainError>;

    /// The highest sequence number among envelopes that are still unresolved, so
    /// the next one can take the number after it.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn highest_unresolved_sequence(&self) -> Result<Option<i64>, DomainError>;
}

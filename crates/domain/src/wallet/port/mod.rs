//! Wallet ports: the traits the application layer depends on and `infra`
//! implements — the ledger repository, wallet repository, idempotency store,
//! payout provider, and outbox.
//!
//! Every signature speaks domain types only. No `sqlx`, no HTTP, and no provider
//! DTOs cross this boundary, which is what lets `cargo test -p kudicall-domain`
//! run with no database, no network, and no Docker.
//!
//! # The transactional surface
//!
//! Most of these are the plain read/append operations. A money *movement* needs
//! more: a lock taken before a balance check and held to `COMMIT`, spanning the
//! ledger, the snapshots and the idempotency claim as one unit of work. That is
//! [`WalletUnitOfWork`], added when `TransferFunds` became the first caller able
//! to say what it needed — rather than guessed at in O1 and rewritten here.

pub mod charge_provider;
pub mod funding_intent_repository;
pub mod idempotency_store;
pub mod ledger_repository;
pub mod monnify_disbursement_fetcher;
pub mod outbox;
pub mod payout_provider;
pub mod paystack_transaction_fetcher;
pub mod reconciliation_issue_repository;
pub mod stellar;
pub mod unit_of_work;
pub mod wallet_repository;
pub mod webhook;

pub use charge_provider::{ChargeAuthorization, ChargeProvider, ChargeRequest};
pub use funding_intent_repository::FundingIntentRepository;
pub use idempotency_store::{
    CachedResponse, IdempotencyOutcome, IdempotencyStore, RequestFingerprint,
};
pub use ledger_repository::LedgerRepository;
pub use monnify_disbursement_fetcher::{FetchedDisbursement, MonnifyDisbursementFetcher};
pub use outbox::{ClaimedOutboxMessage, Outbox, OutboxMessage, OutboxMessageKind};
pub use payout_provider::{PayoutAcknowledgement, PayoutProvider, PayoutStatus};
pub use paystack_transaction_fetcher::{FetchedTransaction, PaystackTransactionFetcher};
pub use reconciliation_issue_repository::ReconciliationIssueRepository;
pub use stellar::{
    EnvelopeClaim, MemoClaim, ObservationClaim, ObservationStatus, PayoutEnvelopeStatus,
    RecordedObservation, StellarFundingIntents, StellarObservedPaymentStore, StellarPaymentFeed,
    StellarPaymentFetcher, StellarPaymentPage, StellarPayoutEnvelopeStore, StellarPayoutRejection,
    StellarPayoutResult, StellarPayoutSender, StellarWatcherCursorStore, StoredPayoutEnvelope,
};
pub use unit_of_work::{WalletTx, WalletUnitOfWork};
pub use wallet_repository::WalletRepository;
pub use webhook::{
    ChargeEvent, ChargeEventKind, ChargeWebhookGateway, PaymentProvider, PayoutEvent,
    PayoutEventKind, PayoutWebhookGateway, WebhookClaim, WebhookEventStore,
};

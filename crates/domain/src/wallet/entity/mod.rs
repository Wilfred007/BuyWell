//! Wallet entities: accounts, transactions, entries, and balance snapshots.
//!
//! No entity carries a balance field. Balances are projections over entries
//! ([`BalanceSnapshot`] is a cache of one, with a high-water mark that proves
//! how stale it is), so there is nothing here for a caller to `UPDATE` its way
//! into an inconsistent state.

pub mod balance_snapshot;
pub mod funding_intent;
pub mod ledger_account;
pub mod ledger_entry;
pub mod ledger_transaction;
pub mod payment_request;
pub mod reconciliation_issue;
pub mod stellar_observed_payment;
pub mod wallet;

pub use balance_snapshot::BalanceSnapshot;
pub use funding_intent::{FundingIntent, FundingIntentStatus};
pub use ledger_account::LedgerAccount;
pub use ledger_entry::LedgerEntry;
pub use ledger_transaction::{LedgerTransaction, LedgerTransactionDraft, StoredLedgerTransaction};
pub use payment_request::{PaymentRequest, PaymentRequestStatus};
pub use reconciliation_issue::ReconciliationIssue;
pub use stellar_observed_payment::{StellarObservedPayment, STELLAR_SCALE};
pub use wallet::Wallet;

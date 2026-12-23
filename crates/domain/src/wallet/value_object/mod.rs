//! Wallet value objects: account kind, entry direction, transaction status and
//! kind, normal balance, and who initiated a movement.
//!
//! Each mirrors a Postgres enum defined in the money schema (O2), and each
//! exposes an `as_str()` whose output is exactly the enum label, so the mapping
//! in `infra` is a lookup rather than a second source of truth.

pub mod account_kind;
pub mod entry_direction;
pub mod normal_balance;
pub mod transaction_kind;
pub mod transaction_status;

pub use account_kind::LedgerAccountKind;
pub use entry_direction::EntryDirection;
pub use normal_balance::NormalBalance;
pub use transaction_kind::{InitiatedVia, LedgerTransactionKind};
pub use transaction_status::TransactionStatus;

//! The [`WalletId`] and [`LedgerAccountId`] newtypes.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a user-facing wallet.
    WalletId
}

newtype_id! {
    /// Unique identifier for a ledger account — the double-entry account a
    /// wallet's balance derives from. Distinct from [`WalletId`]: a wallet is a
    /// product concept, a ledger account is an accounting concept.
    LedgerAccountId
}

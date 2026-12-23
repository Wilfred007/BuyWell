//! Wallet invariants: the rules that must hold for every ledger operation —
//! double-entry balance, non-negative user wallets, single currency per
//! transaction, and bounded scale.

pub mod currency_match;
pub mod double_entry;
pub mod non_negative;
pub mod scale_bound;

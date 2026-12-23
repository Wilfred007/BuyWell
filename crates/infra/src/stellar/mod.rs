//! The Stellar adapters: reading payments to the platform account off Horizon.
//!
//! Deposits only. Payouts (building, signing and submitting transactions) are a
//! separate piece of work and bring their own dependencies; nothing here can move
//! money, and nothing here holds a secret key.

mod horizon_client;
mod payment_parser;
mod payout_sender;
mod signer;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod testnet_tests;
mod transaction;

pub use horizon_client::{HorizonClient, HorizonConfig};
pub use payment_parser::checked_address;
pub use payout_sender::{HorizonPayoutSender, StellarPayoutConfig};
pub use signer::{SecretKeySigner, SignerError, TransactionSigner};

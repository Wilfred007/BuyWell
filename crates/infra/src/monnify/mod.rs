//! Monnify adapter: the payout provider client, DTOs, and webhook signature
//! verification.
//!
//! Endpoints and payload shapes are transcribed from the legacy integration
//! (`crates/legacy/src/services/monnify.rs`), which is the only record of what
//! this merchant account actually accepts — nothing here is inferred from
//! documentation we have not run against. What is deliberately *not* carried
//! over is legacy's `f64` amounts, its login-on-every-call, and its logging of
//! raw provider responses.
//!
mod payout_provider;
mod reconciliation_client;
mod webhook;

pub use payout_provider::{MonnifyConfig, MonnifyPayoutProvider};
pub use reconciliation_client::{MonnifyReconciliationClient, MonnifyReconciliationConfig};
pub use webhook::MonnifyWebhookGateway;

#[cfg(test)]
mod payout_provider_tests;
#[cfg(test)]
mod reconciliation_client_tests;

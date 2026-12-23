//! Paystack adapter: the charge provider client, DTOs, and constant-time webhook signature verification.
//!
//! Both halves exist: `PaystackChargeClient` initiates a collection against a
//! reference we chose, and `PaystackWebhookGateway` verifies and reads the
//! event that reports it paid. The shared string between them is that
//! reference — it is what makes an anonymous signed payload attributable to a
//! user.

mod bvn_verifier;
mod charge_provider;
mod reconciliation_client;
mod webhook;

pub use bvn_verifier::{PaystackBvnConfig, PaystackBvnVerifier};
pub use charge_provider::{PaystackChargeClient, PaystackConfig};
pub use reconciliation_client::{PaystackReconciliationClient, PaystackReconciliationConfig};
pub use webhook::PaystackWebhookGateway;

#[cfg(test)]
mod bvn_verifier_tests;
#[cfg(test)]
mod charge_provider_tests;
#[cfg(test)]
mod reconciliation_client_tests;

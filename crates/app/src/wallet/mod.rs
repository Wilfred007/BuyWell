//! Wallet use cases. Each file owns one use case and its transaction boundary;
//! money-mutating use cases require an idempotency key and dispatch external
//! calls via the outbox rather than inside the transaction.

pub mod approve_payment_request;
pub mod create_payment_request;
pub mod credit_stellar_deposit;
pub mod dispatch_outbox_payouts;
pub mod dispatch_stellar_payouts;
pub mod fund_wallet;
pub mod get_balance;
pub mod handle_monnify_webhook;
pub mod handle_paystack_webhook;
pub mod list_transactions;
pub mod outbox_backoff;
pub mod pay_from_wallet;
pub mod poll_stellar_deposits;
pub mod reconcile_monnify_disbursements;
pub mod reconcile_paystack_transactions;
pub mod reconcile_stellar_payments;
pub mod reconciliation_outcome;
mod shared;
pub mod start_funding;
pub mod start_stellar_funding;
pub mod testing;
pub mod transfer_funds;
pub mod withdraw_funds;
pub mod withdrawal_fee;

#[cfg(test)]
mod reconcile_monnify_disbursements_tests;
#[cfg(test)]
mod reconcile_paystack_transactions_tests;
#[cfg(test)]
mod stellar_withdrawal_tests;

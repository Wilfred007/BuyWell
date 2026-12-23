//! Wallet domain services: operations that span more than one account, such as
//! transfers and escrow. They build balanced transactions but perform no I/O.

pub mod escrow;
pub mod funding;
pub mod reconciliation;
pub mod stellar_deposit;
pub mod transfer;
pub mod withdrawal;

pub use withdrawal::{
    Compensation, PayoutDestination, PayoutFailureReason, PayoutInstruction, Withdrawal,
};

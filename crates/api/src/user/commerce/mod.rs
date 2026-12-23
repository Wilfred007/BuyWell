//! The commerce slice: `/v1/stores/*`, `/v1/products/*`.

pub mod dto;
pub mod handlers;
pub mod liked_cursor;
pub mod order_cursor;

/// Authenticated service quote wire contracts.
pub mod quote_dto;
/// Vendor submission and customer quote reads.
pub mod quote_handlers;

/// Customer-owned service quote dismissal.
pub mod quote_dismissal;
/// Canonical vendor cart sync and buyer clear endpoints.
pub mod vendor_cart;

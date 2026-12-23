//! PostgreSQL adapters: money and identity repositories, the idempotency store,
//! the outbox, and read-only reporting queries. Organised by context; SQLx
//! macros live here only.

pub mod advisory_lock;
pub mod catalog;
// Kept adjacent to, rather than reordering, the bounded-context exports that
// predate the calls adapter.
pub mod calls;
pub mod commerce;
pub mod contacts;
pub mod favourites;
pub mod geo;
pub mod identity;
pub mod kyc;
pub mod media;
pub mod messaging;
pub mod notification;
pub mod presence;
pub mod privacy;
pub mod promotion;
pub mod wallet;

use kudicall_domain::error::DomainError;

/// Map any `sqlx::Error` to an opaque `DomainError::Storage`, so no SQLSTATE or
/// connection detail escapes `infra`. The detail is kept for logs.
pub fn map_sqlx(error: sqlx::Error) -> DomainError {
    DomainError::Storage(error.to_string())
}

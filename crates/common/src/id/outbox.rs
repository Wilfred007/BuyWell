//! The [`OutboxMessageId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for an outbox message — one queued side effect (a
    /// payout instruction, a webhook, a push) written inside the database
    /// transaction that caused it and performed by a worker afterwards.
    ///
    /// The outbox exists because an external call must never happen inside an
 /// open transaction: the call cannot be rolled back, and
    /// holding a row lock across a network round trip exhausts the pool.
    OutboxMessageId
}

//! The [`PaymentRequestId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a pending chat payment request.
    PaymentRequestId
}

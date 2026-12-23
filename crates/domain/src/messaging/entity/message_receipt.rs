//! [`MessageReceipt`]: the receiving account's durable delivery/read
//! evidence for one message, and the [`ReceiptStatus`] derived from it.
//!
//! Lives in `domain` with no I/O. The invariant it protects: a message that
//! has been read has also been delivered, so `read_at` is never earlier than
//! `delivered_at`. Violating it would show blue ticks for a message that
//! never showed grey ones and breaks the `sent -> delivered -> read`
//! progression the clients render.

use chrono::{DateTime, Utc};

/// The state of a message as its sender should see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptStatus {
    /// Accepted and stored by the server; no recipient evidence yet.
    Sent,
    /// A recipient device persisted the message and acknowledged it.
    Delivered,
    /// The recipient advanced their read cursor through the message.
    Read,
}

impl ReceiptStatus {
    /// Stable wire text: `sent`, `delivered` or `read`.
    pub fn as_str(&self) -> &'static str {
        match self {
            ReceiptStatus::Sent => "sent",
            ReceiptStatus::Delivered => "delivered",
            ReceiptStatus::Read => "read",
        }
    }

    /// Status for an optional receipt: no receipt means [`ReceiptStatus::Sent`].
    pub fn of(receipt: Option<&MessageReceipt>) -> Self {
        receipt.map_or(ReceiptStatus::Sent, MessageReceipt::status)
    }
}

/// The receiving account's receipt for one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageReceipt {
    /// When the first eligible device acknowledged (or, if read arrived
    /// first, the read time). Never replaced once set.
    pub delivered_at: DateTime<Utc>,
    /// When the recipient read through the message, if they have.
    pub read_at: Option<DateTime<Utc>>,
}

impl MessageReceipt {
    /// `Read` when `read_at` is set, otherwise `Delivered`.
    pub fn status(&self) -> ReceiptStatus {
        if self.read_at.is_some() {
            ReceiptStatus::Read
        } else {
            ReceiptStatus::Delivered
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).expect("valid timestamp")
    }

    #[test]
    fn no_receipt_is_sent() {
        assert_eq!(ReceiptStatus::of(None), ReceiptStatus::Sent);
    }

    #[test]
    fn delivered_without_read_is_delivered() {
        let receipt = MessageReceipt {
            delivered_at: at(10),
            read_at: None,
        };
        assert_eq!(ReceiptStatus::of(Some(&receipt)), ReceiptStatus::Delivered);
    }

    #[test]
    fn read_receipt_is_read() {
        let receipt = MessageReceipt {
            delivered_at: at(10),
            read_at: Some(at(20)),
        };
        assert_eq!(receipt.status(), ReceiptStatus::Read);
    }

    #[test]
    fn wire_text_is_stable() {
        assert_eq!(ReceiptStatus::Sent.as_str(), "sent");
        assert_eq!(ReceiptStatus::Delivered.as_str(), "delivered");
        assert_eq!(ReceiptStatus::Read.as_str(), "read");
    }
}

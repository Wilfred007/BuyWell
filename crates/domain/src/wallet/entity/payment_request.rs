//! Pending, non-ledger chat payment requests.

use chrono::{DateTime, Utc};
use kudicall_common::{Money, PaymentRequestId, UserId};

use crate::DomainError;

/// Lifecycle of a request for another chat participant to pay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentRequestStatus {
    /// Awaiting a payer decision.
    Pending,
    /// Accepted by the payer.
    Approved,
    /// Rejected by the payer.
    Declined,
    /// Withdrawn by the requester.
    Cancelled,
}

impl PaymentRequestStatus {
    /// Stable database and wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Declined => "declined",
            Self::Cancelled => "cancelled",
        }
    }

    /// Parses the stable database and wire representation.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "declined" => Some(Self::Declined),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// A request for one user to pay another. Creation never moves money.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRequest {
    /// Stable request identity.
    pub id: PaymentRequestId,
    /// User asking to be paid.
    pub requester_id: UserId,
    /// User being asked to pay.
    pub payer_id: UserId,
    /// Strictly positive requested amount.
    pub amount: Money,
    /// Current lifecycle state.
    pub status: PaymentRequestStatus,
    /// Creation time.
    pub created_at: DateTime<Utc>,
}

impl PaymentRequest {
    /// Creates a pending request after enforcing participant-independent invariants.
    pub fn new(
        id: PaymentRequestId,
        requester_id: UserId,
        payer_id: UserId,
        amount: Money,
        created_at: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if requester_id == payer_id {
            return Err(DomainError::CannotRequestMoneyFromSelf);
        }
        if amount.is_zero() || amount.is_negative() {
            return Err(DomainError::NonPositivePaymentRequestAmount);
        }
        Ok(Self {
            id,
            requester_id,
            payer_id,
            amount,
            status: PaymentRequestStatus::Pending,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn at() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn money(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).unwrap()
    }

    #[test]
    fn rejects_a_self_request() {
        let user = UserId::generate();
        assert_eq!(
            PaymentRequest::new(
                PaymentRequestId::generate(),
                user,
                user,
                money(dec!(1)),
                at()
            ),
            Err(DomainError::CannotRequestMoneyFromSelf)
        );
    }

    #[test]
    fn requires_a_strictly_positive_amount() {
        for amount in [dec!(0), dec!(-1)] {
            assert_eq!(
                PaymentRequest::new(
                    PaymentRequestId::generate(),
                    UserId::generate(),
                    UserId::generate(),
                    money(amount),
                    at(),
                ),
                Err(DomainError::NonPositivePaymentRequestAmount)
            );
        }
    }

    #[test]
    fn status_wire_forms_round_trip() {
        for status in [
            PaymentRequestStatus::Pending,
            PaymentRequestStatus::Approved,
            PaymentRequestStatus::Declined,
            PaymentRequestStatus::Cancelled,
        ] {
            assert_eq!(PaymentRequestStatus::parse(status.as_str()), Some(status));
        }
    }
}

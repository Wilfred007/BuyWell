//! The [`FundingIntent`] entity: what a user asked to pay, recorded before any
//! money exists.

use chrono::{DateTime, Utc};
use kudicall_common::{Money, UserId};

use crate::error::DomainError;

/// Where an intent sits in its short life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FundingIntentStatus {
    /// Waiting for the provider to report a payment.
    Pending,
    /// A payment arrived and the wallet was credited.
    Fulfilled,
    /// Given up on — expired, or cancelled before payment.
    Abandoned,
}

impl FundingIntentStatus {
    /// The lowercase wire form stored in the `status` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            FundingIntentStatus::Pending => "pending",
            FundingIntentStatus::Fulfilled => "fulfilled",
            FundingIntentStatus::Abandoned => "abandoned",
        }
    }
}

/// A user's stated intention to fund their wallet with a specific amount.
///
/// # Why this exists
///
/// A provider webhook is signed, but it is not *attributed*: it names a
/// reference, not one of our users. This binds the reference to a user and an
/// amount **before** any money moves, so a payment can only ever be credited to
/// the person who asked for it, in the figure they asked for. Trusting the
/// payload to say who and how much is a smaller mechanism, and a smaller
/// mechanism to get wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FundingIntent {
    reference: String,
    user_id: UserId,
    amount: Money,
    status: FundingIntentStatus,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    fulfilled_at: Option<DateTime<Utc>>,
}

impl FundingIntent {
    /// Open a new intent.
    ///
    /// The reference is **ours** — generated here and handed to the provider at
    /// initiation, so the provider echoes it back rather than inventing one.
    ///
    /// # Errors
    ///
    /// - [`DomainError::NonPositiveEntryAmount`] if `amount` is zero or negative.
    ///   Funding nothing is not funding.
    /// - [`DomainError::InvalidFundingReference`] if `reference` is empty.
    pub fn open(
        reference: impl Into<String>,
        user_id: UserId,
        amount: Money,
        now: DateTime<Utc>,
        valid_for: chrono::Duration,
    ) -> Result<Self, DomainError> {
        let reference = reference.into();
        if reference.trim().is_empty() {
            return Err(DomainError::InvalidFundingReference);
        }
        if amount.is_zero() || amount.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }

        Ok(Self {
            reference,
            user_id,
            amount,
            status: FundingIntentStatus::Pending,
            created_at: now,
            expires_at: now + valid_for,
            fulfilled_at: None,
        })
    }

    /// Rebuild an intent from its stored row.
    pub fn from_stored(
        reference: String,
        user_id: UserId,
        amount: Money,
        status: FundingIntentStatus,
        created_at: DateTime<Utc>,
        expires_at: DateTime<Utc>,
        fulfilled_at: Option<DateTime<Utc>>,
    ) -> Result<Self, DomainError> {
        if (status == FundingIntentStatus::Fulfilled) != fulfilled_at.is_some() {
            return Err(DomainError::InvalidStatusTransition);
        }
        Ok(Self {
            reference,
            user_id,
            amount,
            status,
            created_at,
            expires_at,
            fulfilled_at,
        })
    }

    /// The provider-facing reference.
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// Whose intent this is.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The amount the user asked to pay.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// Where it sits in its life.
    pub fn status(&self) -> FundingIntentStatus {
        self.status
    }

    /// When it was opened.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    /// When a payment against it stops being expected.
    pub fn expires_at(&self) -> DateTime<Utc> {
        self.expires_at
    }

    /// When it was fulfilled, if it was.
    pub fn fulfilled_at(&self) -> Option<DateTime<Utc>> {
        self.fulfilled_at
    }

    /// Whether `now` is past the point where a payment is still expected.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now > self.expires_at
    }

    /// Check that a reported payment is the one this intent describes.
    ///
    /// # Errors
    ///
    /// [`DomainError::FundingAmountMismatch`] if the provider reports an amount
    /// this user never asked for. Crediting it anyway would mean the figure on
    /// the screen and the figure in the ledger came from different places.
    pub fn accepts(&self, reported: Money) -> Result<(), DomainError> {
        if reported != self.amount {
            return Err(DomainError::FundingAmountMismatch {
                expected: self.amount,
                reported,
            });
        }
        Ok(())
    }

    /// Mark the intent fulfilled.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStatusTransition`] if it is not pending. A second
    /// fulfilment would mean a second credit went with it.
    pub fn fulfil(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.status != FundingIntentStatus::Pending {
            return Err(DomainError::InvalidStatusTransition);
        }
        self.status = FundingIntentStatus::Fulfilled;
        self.fulfilled_at = Some(now);
        Ok(())
    }

    /// Give up on the intent.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStatusTransition`] if it has already been
    /// fulfilled — money arrived, so abandoning it would be a lie.
    pub fn abandon(&mut self) -> Result<(), DomainError> {
        if self.status == FundingIntentStatus::Fulfilled {
            return Err(DomainError::InvalidStatusTransition);
        }
        self.status = FundingIntentStatus::Abandoned;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn intent() -> FundingIntent {
        FundingIntent::open(
            "kc_fund_123",
            UserId::generate(),
            naira(dec!(5000)),
            now(),
            chrono::Duration::hours(1),
        )
        .expect("a well-formed intent")
    }

    #[test]
    fn an_intent_starts_pending_and_unfulfilled() {
        let intent = intent();
        assert_eq!(intent.status(), FundingIntentStatus::Pending);
        assert_eq!(intent.fulfilled_at(), None);
        assert!(!intent.is_expired(now()));
        assert!(intent.is_expired(now() + chrono::Duration::hours(2)));
    }

    #[test]
    fn an_empty_reference_or_a_zero_amount_is_refused() {
        assert!(matches!(
            FundingIntent::open(
                "  ",
                UserId::generate(),
                naira(dec!(10)),
                now(),
                chrono::Duration::hours(1)
            ),
            Err(DomainError::InvalidFundingReference)
        ));
        assert!(matches!(
            FundingIntent::open(
                "kc_fund_1",
                UserId::generate(),
                Money::zero(Currency::Ngn),
                now(),
                chrono::Duration::hours(1)
            ),
            Err(DomainError::NonPositiveEntryAmount)
        ));
    }

    #[test]
    fn a_reported_amount_must_match_exactly() {
        let intent = intent();
        assert!(intent.accepts(naira(dec!(5000))).is_ok());
        // Not even in the user's favour: a figure we did not ask for means the
        // screen and the ledger disagree about what happened.
        assert!(matches!(
            intent.accepts(naira(dec!(5000.01))),
            Err(DomainError::FundingAmountMismatch { .. })
        ));
        assert!(matches!(
            intent.accepts(naira(dec!(4999.99))),
            Err(DomainError::FundingAmountMismatch { .. })
        ));
    }

    #[test]
    fn an_intent_can_only_be_fulfilled_once() {
        let mut intent = intent();
        intent.fulfil(now()).expect("first fulfilment");
        assert_eq!(intent.status(), FundingIntentStatus::Fulfilled);
        assert_eq!(intent.fulfilled_at(), Some(now()));

        // A second fulfilment would have a second credit behind it.
        assert!(matches!(
            intent.fulfil(now()),
            Err(DomainError::InvalidStatusTransition)
        ));
        assert!(matches!(
            intent.abandon(),
            Err(DomainError::InvalidStatusTransition)
        ));
    }

    #[test]
    fn a_stored_intent_whose_status_and_timestamp_disagree_is_refused() {
        assert!(matches!(
            FundingIntent::from_stored(
                "kc_fund_1".to_string(),
                UserId::generate(),
                naira(dec!(10)),
                FundingIntentStatus::Fulfilled,
                now(),
                now(),
                None,
            ),
            Err(DomainError::InvalidStatusTransition)
        ));
    }
}

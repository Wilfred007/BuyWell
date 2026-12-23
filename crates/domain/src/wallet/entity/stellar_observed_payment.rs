//! [`StellarObservedPayment`]: one payment seen on the platform's Stellar
//! account, before anyone has decided what to do with it.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::error::DomainError;
use crate::wallet::value_object::{StellarAddress, StellarAsset, StellarMemo, StellarTxHash};

/// Stellar's own precision: seven decimal places.
///
/// Finer than the four places [`Money`](kudicall_common::Money) holds. What was
/// observed is kept exactly; narrowing to ledger scale happens once, in the
/// deposit decision, where the remainder is accounted for rather than lost.
pub const STELLAR_SCALE: u32 = 7;

/// A payment operation Horizon reported, parsed into domain types.
///
/// # Identity
///
/// `(tx_hash, op_index)`. A transaction can carry many payments, so the hash
/// alone would collapse two distinct deposits into one — and the second would be
/// silently dropped as a duplicate.
///
/// # What this is not
///
/// A decision. Nothing here says the payment is acceptable, matches an intent,
/// or should be credited; [`decide`](crate::wallet::service::stellar_deposit::decide)
/// does that. This only holds what the network said, validated for internal
/// consistency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarObservedPayment {
    tx_hash: StellarTxHash,
    op_index: u32,
    paging_token: String,
    source: StellarAddress,
    destination: StellarAddress,
    asset: StellarAsset,
    amount: Decimal,
    memo: StellarMemo,
    ledger_closed_at: DateTime<Utc>,
    successful: bool,
}

impl StellarObservedPayment {
    /// Build an observation.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarPayment`] if the amount is not positive or
    /// has more than [`STELLAR_SCALE`] places, if `op_index` does not fit the
    /// stored `INTEGER`, or if the paging token is empty — an empty cursor would
    /// restart the watcher from the beginning without anyone noticing.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tx_hash: StellarTxHash,
        op_index: u32,
        paging_token: impl Into<String>,
        source: StellarAddress,
        destination: StellarAddress,
        asset: StellarAsset,
        amount: Decimal,
        memo: StellarMemo,
        ledger_closed_at: DateTime<Utc>,
        successful: bool,
    ) -> Result<Self, DomainError> {
        let paging_token = paging_token.into();
        if amount <= Decimal::ZERO
            || amount.scale() > STELLAR_SCALE
            || i32::try_from(op_index).is_err()
            || paging_token.is_empty()
        {
            return Err(DomainError::InvalidStellarPayment);
        }

        Ok(Self {
            tx_hash,
            op_index,
            paging_token,
            source,
            destination,
            asset,
            amount,
            memo,
            ledger_closed_at,
            successful,
        })
    }

    /// The transaction this payment is in.
    pub fn tx_hash(&self) -> &StellarTxHash {
        &self.tx_hash
    }

    /// The operation's position within its transaction.
    pub fn op_index(&self) -> u32 {
        self.op_index
    }

    /// Horizon's cursor for this payment — what the watcher stores to resume.
    pub fn paging_token(&self) -> &str {
        &self.paging_token
    }

    /// Who sent it.
    pub fn source(&self) -> &StellarAddress {
        &self.source
    }

    /// Who it was sent to.
    pub fn destination(&self) -> &StellarAddress {
        &self.destination
    }

    /// What was sent.
    pub fn asset(&self) -> &StellarAsset {
        &self.asset
    }

    /// How much, to Stellar's seven places.
    pub fn amount(&self) -> Decimal {
        self.amount
    }

    /// The transaction's memo.
    pub fn memo(&self) -> &StellarMemo {
        &self.memo
    }

    /// When the ledger that closed the transaction closed. The clock expiry is
    /// judged against: a payment made in time but noticed late — the watcher was
    /// down — is not a late payment.
    pub fn ledger_closed_at(&self) -> DateTime<Utc> {
        self.ledger_closed_at
    }

    /// Whether the transaction succeeded on the network.
    pub fn successful(&self) -> bool {
        self.successful
    }

    /// This payment's name for the rest of the system: `tx_hash:op_index`.
    ///
    /// It is the provider reference passed to `FundWallet` and the key the
    /// webhook-event claim and the ledger's idempotency key are derived from, so
    /// the same payment replayed after a restart finds its own earlier credit.
    pub fn reference(&self) -> String {
        format!("{}:{}", self.tx_hash, self.op_index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

    fn address(seed: &str) -> StellarAddress {
        StellarAddress::parse(seed).unwrap()
    }

    fn build(
        amount: Decimal,
        op_index: u32,
        token: &str,
    ) -> Result<StellarObservedPayment, DomainError> {
        StellarObservedPayment::new(
            StellarTxHash::parse(HASH).unwrap(),
            op_index,
            token,
            address("GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H"),
            address("GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7"),
            StellarAsset::Native,
            amount,
            StellarMemo::Id(42),
            DateTime::from_timestamp(1_786_000_000, 0).unwrap(),
            true,
        )
    }

    #[test]
    fn a_payment_is_named_by_its_transaction_and_operation() {
        let a = build(dec!(10), 0, "1").unwrap();
        let b = build(dec!(10), 1, "2").unwrap();
        assert_eq!(a.reference(), format!("{HASH}:0"));
        assert_ne!(a.reference(), b.reference());
    }

    #[test]
    fn seven_places_are_kept_exactly() {
        let p = build(dec!(12.3456789), 0, "1").unwrap();
        assert_eq!(p.amount(), dec!(12.3456789));
    }

    #[test]
    fn nonsense_is_refused() {
        assert!(build(dec!(0), 0, "1").is_err());
        assert!(build(dec!(-1), 0, "1").is_err());
        assert!(build(dec!(1.12345678), 0, "1").is_err(), "eight places");
        assert!(build(dec!(1), u32::MAX, "1").is_err(), "overflows INTEGER");
        assert!(build(dec!(1), 0, "").is_err(), "empty cursor");
    }
}

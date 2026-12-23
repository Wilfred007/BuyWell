//! The [`BalanceSnapshot`] entity: a materialised balance with a high-water
//! mark.

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, LedgerAccountId, Money};

use crate::error::DomainError;

/// A cached balance for one account, plus the sequence number of the last entry
/// folded into it.
///
/// Summing every entry on every balance read does not scale, so the balance is
/// materialised. The high-water mark is what keeps that safe: a reader takes the
/// snapshot and adds only the entries *after* `last_entry_seq`, so a stale
/// snapshot yields a correct answer rather than a wrong one.
///
/// This is where homegrown ledgers rot. Three defences, of which this type
/// carries the first:
///
/// 1. [`apply`](Self::apply) refuses an out-of-order or replayed sequence, so
///    the same entry cannot be counted twice.
/// 2. The snapshot is updated in the same database transaction as the entry
///    insert, under a row lock (O2/O3).
/// 3. A property test asserts snapshot equals recomputation after arbitrary
///    operation sequences, and a nightly job asserts the same in production.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceSnapshot {
    account_id: LedgerAccountId,
    balance: Money,
    last_entry_seq: u64,
    updated_at: DateTime<Utc>,
}

impl BalanceSnapshot {
    /// The snapshot of a brand-new account: zero, with nothing folded in yet.
    ///
    /// Sequence `0` means "no entry applied". Entry sequence numbers start at 1,
    /// matching the `BIGINT GENERATED ALWAYS AS IDENTITY` column.
    pub fn opening(account_id: LedgerAccountId, currency: Currency, now: DateTime<Utc>) -> Self {
        Self {
            account_id,
            balance: Money::zero(currency),
            last_entry_seq: 0,
            updated_at: now,
        }
    }

    /// Rebuild a snapshot from its stored row.
    pub fn from_stored(
        account_id: LedgerAccountId,
        balance: Money,
        last_entry_seq: u64,
        updated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            account_id,
            balance,
            last_entry_seq,
            updated_at,
        }
    }

    /// The account this snapshot describes.
    pub fn account_id(&self) -> LedgerAccountId {
        self.account_id
    }

    /// The materialised balance, oriented to the account's normal balance.
    pub fn balance(&self) -> Money {
        self.balance
    }

    /// The sequence number of the last entry folded in. `0` means none.
    pub fn last_entry_seq(&self) -> u64 {
        self.last_entry_seq
    }

    /// When the snapshot was last advanced.
    pub fn updated_at(&self) -> DateTime<Utc> {
        self.updated_at
    }

    /// Whether entry `seq` has already been folded in.
    pub fn has_applied(&self, seq: u64) -> bool {
        seq <= self.last_entry_seq
    }

    /// Fold one entry's balance effect in, advancing the high-water mark.
    ///
    /// `effect` is the *oriented* effect on this account, as produced by
    /// [`LedgerAccount::signed_effect`](crate::wallet::entity::LedgerAccount::signed_effect):
    /// positive when the entry increases the account.
    ///
    /// # Errors
    ///
    /// - [`DomainError::StaleSnapshotSequence`] if `seq` is at or below the
    ///   high-water mark. That is either a replay or an out-of-order apply, and
    ///   accepting it double-counts — the precise way a snapshot silently drifts
    ///   from the entries it is supposed to summarise.
    /// - [`DomainError::CurrencyMismatch`] if `effect` is in another currency.
    pub fn apply(
        &mut self,
        seq: u64,
        effect: Money,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if self.has_applied(seq) {
            return Err(DomainError::StaleSnapshotSequence);
        }
        self.balance = (self.balance + effect)?;
        self.last_entry_seq = seq;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    fn opening() -> BalanceSnapshot {
        BalanceSnapshot::opening(LedgerAccountId::generate(), Currency::Ngn, now())
    }

    #[test]
    fn a_new_snapshot_is_zero_with_nothing_applied() {
        let snapshot = opening();
        assert_eq!(snapshot.balance(), Money::zero(Currency::Ngn));
        assert_eq!(snapshot.last_entry_seq(), 0);
        assert!(!snapshot.has_applied(1));
    }

    #[test]
    fn applying_entries_in_order_accumulates() {
        let mut snapshot = opening();
        snapshot.apply(1, ngn(dec!(500.00)), now()).unwrap();
        snapshot.apply(2, ngn(dec!(-200.00)), now()).unwrap();
        assert_eq!(snapshot.balance(), ngn(dec!(300.00)));
        assert_eq!(snapshot.last_entry_seq(), 2);
    }

    #[test]
    fn replaying_an_entry_is_refused() {
        // The double-count that makes a snapshot drift from its entries.
        let mut snapshot = opening();
        snapshot.apply(7, ngn(dec!(500.00)), now()).unwrap();
        assert_eq!(
            snapshot.apply(7, ngn(dec!(500.00)), now()).unwrap_err(),
            DomainError::StaleSnapshotSequence
        );
        assert_eq!(snapshot.balance(), ngn(dec!(500.00)));
        assert_eq!(snapshot.last_entry_seq(), 7);
    }

    #[test]
    fn an_out_of_order_entry_is_refused() {
        let mut snapshot = opening();
        snapshot.apply(7, ngn(dec!(500.00)), now()).unwrap();
        assert_eq!(
            snapshot.apply(6, ngn(dec!(100.00)), now()).unwrap_err(),
            DomainError::StaleSnapshotSequence
        );
    }

    #[test]
    fn a_gap_in_sequence_numbers_is_allowed() {
        // Entry ids are global, not per-account, so an account's own entries are
        // sparse in that sequence. Only going backwards is an error.
        let mut snapshot = opening();
        snapshot.apply(1, ngn(dec!(100.00)), now()).unwrap();
        assert!(snapshot.apply(9_999, ngn(dec!(100.00)), now()).is_ok());
        assert_eq!(snapshot.last_entry_seq(), 9_999);
    }

    #[test]
    fn a_foreign_currency_effect_is_refused() {
        let mut snapshot = opening();
        let usd = Money::new(dec!(1.00), Currency::Usd).unwrap();
        assert_eq!(
            snapshot.apply(1, usd, now()).unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
        assert_eq!(snapshot.last_entry_seq(), 0);
    }

    #[test]
    fn a_snapshot_may_hold_a_negative_balance() {
        // Whether that is legal is the account kind's business (non_negative),
        // not the snapshot's. A gateway account goes negative legitimately.
        let mut snapshot = opening();
        snapshot.apply(1, ngn(dec!(-50.00)), now()).unwrap();
        assert!(snapshot.balance().is_negative());
    }
}

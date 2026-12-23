//! The [`LedgerEntry`] entity: a single debit or credit against one account.

use kudicall_common::{Currency, LedgerAccountId, Money};

use crate::error::DomainError;
use crate::wallet::entity::LedgerAccount;
use crate::wallet::value_object::EntryDirection;

/// One leg of a [`LedgerTransaction`](crate::wallet::entity::LedgerTransaction):
/// an amount posted to one side of one account.
///
/// Entries are immutable in the database (`ledger_entries` carries rules that
/// make `UPDATE` and `DELETE` no-ops) and immutable here: the fields are
/// private and nothing mutates them. A mistake is corrected by a compensating
/// entry, never by editing this one.
///
/// The amount is always **strictly positive**. Direction, not sign, carries the
/// sense of the movement, so there is exactly one representation of any leg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    account_id: LedgerAccountId,
    direction: EntryDirection,
    amount: Money,
}

impl LedgerEntry {
    /// Build an entry against a known account id.
    ///
    /// Prefer [`against`](Self::against) where the account itself is in hand: it
    /// additionally checks the account is open and the currency agrees.
    ///
    /// # Errors
    ///
    /// [`DomainError::NonPositiveEntryAmount`] if `amount` is zero or negative.
    /// A zero-amount leg is noise in the journal; a negative one is a direction
    /// expressed twice, and the two would eventually disagree.
    pub fn new(
        account_id: LedgerAccountId,
        direction: EntryDirection,
        amount: Money,
    ) -> Result<Self, DomainError> {
        if amount.is_zero() || amount.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        Ok(Self {
            account_id,
            direction,
            amount,
        })
    }

    /// Build an entry against an account, checking that the account is open and
    /// denominated in the entry's currency.
    ///
    /// # Errors
    ///
    /// [`DomainError::NonPositiveEntryAmount`], plus whatever
    /// [`LedgerAccount::accepts`] rejects.
    pub fn against(
        account: &LedgerAccount,
        direction: EntryDirection,
        amount: Money,
    ) -> Result<Self, DomainError> {
        account.accepts(amount)?;
        Self::new(account.id(), direction, amount)
    }

    /// A debit leg against `account`.
    ///
    /// # Errors
    ///
    /// As [`against`](Self::against).
    pub fn debit(account: &LedgerAccount, amount: Money) -> Result<Self, DomainError> {
        Self::against(account, EntryDirection::Debit, amount)
    }

    /// A credit leg against `account`.
    ///
    /// # Errors
    ///
    /// As [`against`](Self::against).
    pub fn credit(account: &LedgerAccount, amount: Money) -> Result<Self, DomainError> {
        Self::against(account, EntryDirection::Credit, amount)
    }

    /// The account this leg posts to.
    pub fn account_id(&self) -> LedgerAccountId {
        self.account_id
    }

    /// Which side of the account this leg posts to.
    pub fn direction(&self) -> EntryDirection {
        self.direction
    }

    /// The (strictly positive) amount.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// The currency of the amount.
    pub fn currency(&self) -> Currency {
        self.amount.currency()
    }

    /// Whether this is a debit leg.
    pub fn is_debit(&self) -> bool {
        matches!(self.direction, EntryDirection::Debit)
    }

    /// The same leg with its direction flipped. This is the whole mechanism of
    /// a compensating transaction: a reversal is every leg, flipped.
    pub fn flipped(&self) -> Self {
        Self {
            account_id: self.account_id,
            direction: self.direction.flip(),
            amount: self.amount,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::LedgerAccountKind;
    use kudicall_common::UserId;
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    #[test]
    fn an_entry_keeps_its_account_direction_and_amount() {
        let account = wallet();
        let entry = LedgerEntry::debit(&account, ngn(dec!(1250.5000))).unwrap();
        assert_eq!(entry.account_id(), account.id());
        assert_eq!(entry.direction(), EntryDirection::Debit);
        assert_eq!(entry.amount(), ngn(dec!(1250.5000)));
        assert_eq!(entry.currency(), Currency::Ngn);
        assert!(entry.is_debit());
    }

    #[test]
    fn a_zero_amount_entry_is_rejected() {
        let account = wallet();
        assert_eq!(
            LedgerEntry::credit(&account, Money::zero(Currency::Ngn)).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn a_negative_amount_entry_is_rejected() {
        let account = wallet();
        assert_eq!(
            LedgerEntry::credit(&account, ngn(dec!(-0.0001))).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn the_smallest_representable_amount_is_accepted() {
        // One ten-thousandth of a naira — the smallest thing NUMERIC(20,4)
        // holds. Sub-kobo amounts are legitimate ledger intermediates.
        let account = wallet();
        let entry = LedgerEntry::debit(&account, ngn(dec!(0.0001))).unwrap();
        assert_eq!(entry.amount(), ngn(dec!(0.0001)));
    }

    #[test]
    fn an_entry_cannot_post_to_a_closed_account() {
        let mut account = wallet();
        account.deactivate();
        assert_eq!(
            LedgerEntry::debit(&account, ngn(dec!(10.00))).unwrap_err(),
            DomainError::InactiveAccount
        );
    }

    #[test]
    fn an_entry_cannot_post_a_foreign_currency() {
        let account = wallet();
        let usd = Money::new(dec!(10.00), Currency::Usd).unwrap();
        assert_eq!(
            LedgerEntry::debit(&account, usd).unwrap_err(),
            DomainError::AccountCurrencyMismatch
        );
    }

    #[test]
    fn flipping_changes_only_the_direction() {
        let account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        let entry = LedgerEntry::credit(&account, ngn(dec!(4750.00))).unwrap();
        let flipped = entry.flipped();
        assert_eq!(flipped.direction(), EntryDirection::Debit);
        assert_eq!(flipped.amount(), entry.amount());
        assert_eq!(flipped.account_id(), entry.account_id());
        assert_eq!(flipped.flipped(), entry);
    }

    #[test]
    fn new_bypasses_account_checks_but_not_the_amount_check() {
        // `new` exists for infra rebuilding rows, where the account is not
        // loaded. It still refuses a non-positive amount.
        let id = LedgerAccountId::generate();
        assert!(LedgerEntry::new(id, EntryDirection::Credit, ngn(dec!(1.00))).is_ok());
        assert_eq!(
            LedgerEntry::new(id, EntryDirection::Credit, Money::zero(Currency::Ngn)).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }
}

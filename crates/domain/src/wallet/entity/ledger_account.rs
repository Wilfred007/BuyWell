//! The [`LedgerAccount`] entity: one account in the double-entry ledger.

use kudicall_common::{Currency, LedgerAccountId, Money, UserId};

use crate::error::DomainError;
use crate::wallet::value_object::{EntryDirection, LedgerAccountKind, NormalBalance};

/// One account in the double-entry ledger.
///
/// An account is an *accounting* concept, distinct from the product-facing
/// [`Wallet`](crate::wallet::entity::Wallet) that points at it. A balance is
/// deliberately **not** a field: it is a projection over
/// [`LedgerEntry`](crate::wallet::entity::LedgerEntry) rows, so there is no
/// column anyone could be tempted to `UPDATE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerAccount {
    id: LedgerAccountId,
    kind: LedgerAccountKind,
    owner_user_id: Option<UserId>,
    currency: Currency,
    active: bool,
}

impl LedgerAccount {
    /// Open a user's wallet account. Active on creation.
    pub fn user_wallet(id: LedgerAccountId, owner: UserId, currency: Currency) -> Self {
        Self {
            id,
            kind: LedgerAccountKind::UserWallet,
            owner_user_id: Some(owner),
            currency,
            active: true,
        }
    }

    /// Open a platform account: escrow, revenue, gateway, or settlement.
    ///
    /// # Errors
    ///
    /// [`DomainError::UnexpectedAccountKind`] if `kind` is user-owned. A user
    /// wallet with no owner is an orphan nobody could ever be paid from, so the
    /// two constructors stay apart rather than sharing one that takes an
    /// `Option` and hopes the caller passes the right thing.
    pub fn platform(
        id: LedgerAccountId,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Self, DomainError> {
        if kind.is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }
        Ok(Self {
            id,
            kind,
            owner_user_id: None,
            currency,
            active: true,
        })
    }

    /// Rebuild an account from a trusted source — a row this domain wrote,
    /// whose constraints already held when it was written. Not for client input.
    ///
    /// # Errors
    ///
    /// [`DomainError::UnexpectedAccountKind`] if the stored owner and kind
    /// disagree (a user wallet with no owner, or a platform account with one).
    /// That combination means the row is corrupt; reading it back in silence
    /// would spread the corruption into a balance.
    pub fn from_stored(
        id: LedgerAccountId,
        kind: LedgerAccountKind,
        owner_user_id: Option<UserId>,
        currency: Currency,
        active: bool,
    ) -> Result<Self, DomainError> {
        if kind.is_user_owned() != owner_user_id.is_some() {
            return Err(DomainError::UnexpectedAccountKind);
        }
        Ok(Self {
            id,
            kind,
            owner_user_id,
            currency,
            active,
        })
    }

    /// This account's identifier.
    pub fn id(&self) -> LedgerAccountId {
        self.id
    }

    /// What kind of account this is.
    pub fn kind(&self) -> LedgerAccountKind {
        self.kind
    }

    /// The owning user for a user wallet; `None` for a platform account.
    pub fn owner_user_id(&self) -> Option<UserId> {
        self.owner_user_id
    }

    /// The currency every entry against this account must be denominated in.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// Whether the account may take new movements.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The side this account increases on, derived from its kind.
    pub fn normal_balance(&self) -> NormalBalance {
        self.kind.normal_balance()
    }

    /// Whether this account is permitted to hold a negative balance.
    pub fn may_go_negative(&self) -> bool {
        self.kind.may_go_negative()
    }

    /// Close the account to new movements. Existing entries are untouched —
    /// history is never rewritten — so the balance stays readable afterwards.
    pub fn deactivate(&mut self) {
        self.active = false;
    }

    /// Check that this account can take a movement of `amount`.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InactiveAccount`] if the account is closed.
    /// - [`DomainError::AccountCurrencyMismatch`] if `amount` is in another
    ///   currency. Posting NGN against a USD account yields a balance that is a
    ///   sum of two units and means nothing.
    pub fn accepts(&self, amount: Money) -> Result<(), DomainError> {
        if !self.active {
            return Err(DomainError::InactiveAccount);
        }
        if amount.currency() != self.currency {
            return Err(DomainError::AccountCurrencyMismatch);
        }
        Ok(())
    }

    /// The signed effect of posting `amount` to `direction` **on this account's
    /// balance**: positive when the direction matches the account's normal
    /// balance, negative when it opposes it.
    ///
    /// This is the single place the orientation rule is applied. Note it is
    /// *not* the quantity conservation sums over — see
    /// [`double_entry`](crate::wallet::invariant::double_entry) for why the two
    /// differ.
    ///
    /// # Errors
    ///
    /// Whatever [`accepts`](Self::accepts) rejects.
    pub fn signed_effect(
        &self,
        direction: EntryDirection,
        amount: Money,
    ) -> Result<Money, DomainError> {
        self.accepts(amount)?;
        if direction.increases(self.normal_balance()) {
            Ok(amount)
        } else {
            Ok((Money::zero(self.currency) - amount)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn a_user_wallet_carries_its_owner_and_is_credit_normal() {
        let owner = UserId::generate();
        let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), owner, Currency::Ngn);
        assert_eq!(account.owner_user_id(), Some(owner));
        assert_eq!(account.kind(), LedgerAccountKind::UserWallet);
        assert_eq!(account.normal_balance(), NormalBalance::Credit);
        assert!(account.is_active());
        assert!(!account.may_go_negative());
    }

    #[test]
    fn a_platform_account_has_no_owner() {
        let account = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        assert_eq!(account.owner_user_id(), None);
        assert!(!account.may_go_negative());
    }

    #[test]
    fn a_user_wallet_cannot_be_opened_as_a_platform_account() {
        let err = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::UserWallet,
            Currency::Ngn,
        )
        .unwrap_err();
        assert_eq!(err, DomainError::UnexpectedAccountKind);
    }

    #[test]
    fn from_stored_rejects_a_row_whose_owner_and_kind_disagree() {
        // A user wallet with no owner.
        assert_eq!(
            LedgerAccount::from_stored(
                LedgerAccountId::generate(),
                LedgerAccountKind::UserWallet,
                None,
                Currency::Ngn,
                true,
            )
            .unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
        // A platform account with one.
        assert_eq!(
            LedgerAccount::from_stored(
                LedgerAccountId::generate(),
                LedgerAccountKind::PlatformRevenue,
                Some(UserId::generate()),
                Currency::Ngn,
                true,
            )
            .unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
    }

    #[test]
    fn from_stored_round_trips_a_closed_account() {
        let id = LedgerAccountId::generate();
        let account = LedgerAccount::from_stored(
            id,
            LedgerAccountKind::UserWallet,
            Some(UserId::generate()),
            Currency::Ngn,
            false,
        )
        .unwrap();
        assert!(!account.is_active());
        assert_eq!(account.id(), id);
    }

    #[test]
    fn a_closed_account_accepts_nothing() {
        let mut account = wallet();
        account.deactivate();
        assert_eq!(
            account.accepts(ngn(dec!(10.00))).unwrap_err(),
            DomainError::InactiveAccount
        );
    }

    #[test]
    fn an_account_rejects_a_foreign_currency() {
        let account = wallet();
        let usd = Money::new(dec!(10.00), Currency::Usd).unwrap();
        assert_eq!(
            account.accepts(usd).unwrap_err(),
            DomainError::AccountCurrencyMismatch
        );
    }

    #[test]
    fn crediting_a_credit_normal_account_is_positive() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Credit, ngn(dec!(250.00)))
            .unwrap();
        assert_eq!(effect, ngn(dec!(250.00)));
    }

    #[test]
    fn debiting_a_credit_normal_account_is_negative() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Debit, ngn(dec!(250.00)))
            .unwrap();
        assert_eq!(effect, ngn(dec!(-250.00)));
        assert!(effect.is_negative());
    }

    #[test]
    fn debiting_a_debit_normal_account_is_positive() {
        let gateway = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PaymentGateway,
            Currency::Ngn,
        )
        .unwrap();
        assert_eq!(
            gateway
                .signed_effect(EntryDirection::Debit, ngn(dec!(500.00)))
                .unwrap(),
            ngn(dec!(500.00))
        );
        assert_eq!(
            gateway
                .signed_effect(EntryDirection::Credit, ngn(dec!(500.00)))
                .unwrap(),
            ngn(dec!(-500.00))
        );
    }
}

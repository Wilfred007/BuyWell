//! The [`Wallet`] entity: the product-facing view of a user's ledger account.

use kudicall_common::{Currency, LedgerAccountId, Money, UserId, WalletId};

use crate::error::DomainError;
use crate::wallet::entity::LedgerAccount;

/// A user's wallet: the product concept the app shows, pointing at the
/// accounting concept underneath.
///
/// The split is deliberate. A wallet is what a user has ("your KudiCall
/// wallet"); a [`LedgerAccount`] is what the books have. Keeping them apart
/// means product changes — naming, per-currency wallets, wallet-level settings —
/// never reach into the ledger, and the wallet carries no balance field of its
/// own to drift from the entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wallet {
    id: WalletId,
    user_id: UserId,
    account_id: LedgerAccountId,
    currency: Currency,
}

impl Wallet {
    /// Open a wallet over an existing ledger account.
    ///
    /// # Errors
    ///
    /// - [`DomainError::UnexpectedAccountKind`] if `account` is not a user
    ///   wallet account, or belongs to a different user.
    /// - [`DomainError::InactiveAccount`] if the account is closed.
    pub fn open(
        id: WalletId,
        user_id: UserId,
        account: &LedgerAccount,
    ) -> Result<Self, DomainError> {
        if account.owner_user_id() != Some(user_id) || !account.kind().is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }
        if !account.is_active() {
            return Err(DomainError::InactiveAccount);
        }
        Ok(Self {
            id,
            user_id,
            account_id: account.id(),
            currency: account.currency(),
        })
    }

    /// Rebuild a wallet from its stored row. Performs no cross-checks against
    /// the ledger account — the foreign key already did.
    pub fn from_stored(
        id: WalletId,
        user_id: UserId,
        account_id: LedgerAccountId,
        currency: Currency,
    ) -> Self {
        Self {
            id,
            user_id,
            account_id,
            currency,
        }
    }

    /// This wallet's identifier.
    pub fn id(&self) -> WalletId {
        self.id
    }

    /// The owning user.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The ledger account this wallet's balance derives from.
    pub fn account_id(&self) -> LedgerAccountId {
        self.account_id
    }

    /// The currency this wallet is denominated in.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// The balance a user may actually spend: posted, less money already
    /// committed by pending transactions.
    ///
    /// This is the number to show before a withdrawal, and the number to check a
    /// withdrawal against. Showing the posted balance instead lets a user
    /// initiate a second withdrawal against money the first has already claimed
    /// but not yet moved — the pending debit has not reduced the posted balance,
    /// because nothing has settled.
    ///
    /// The result may be negative if pending debits exceed the posted balance
    /// (possible after a manual adjustment). That is information the caller must
    /// act on, not an error to swallow here.
    ///
    /// # Errors
    ///
    /// - [`DomainError::NonPositiveEntryAmount`] if `pending_debits` is
    ///   negative. Pending debits are a magnitude; a negative one would silently
    ///   *increase* what the user can spend.
    /// - [`DomainError::CurrencyMismatch`] if the two arguments disagree.
    pub fn available_balance(
        &self,
        posted: Money,
        pending_debits: Money,
    ) -> Result<Money, DomainError> {
        if pending_debits.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        if posted.currency() != self.currency {
            return Err(DomainError::AccountCurrencyMismatch);
        }
        Ok((posted - pending_debits)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::LedgerAccountKind;
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn account_for(user_id: UserId) -> LedgerAccount {
        LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn)
    }

    fn wallet_for(user_id: UserId) -> Wallet {
        let account = account_for(user_id);
        Wallet::open(WalletId::generate(), user_id, &account).unwrap()
    }

    #[test]
    fn a_wallet_points_at_its_account() {
        let user_id = UserId::generate();
        let account = account_for(user_id);
        let id = WalletId::generate();
        let wallet = Wallet::open(id, user_id, &account).unwrap();

        assert_eq!(wallet.id(), id);
        assert_eq!(wallet.user_id(), user_id);
        assert_eq!(wallet.account_id(), account.id());
        assert_eq!(wallet.currency(), Currency::Ngn);
    }

    #[test]
    fn a_wallet_cannot_be_opened_over_another_users_account() {
        let owner = UserId::generate();
        let account = account_for(owner);
        assert_eq!(
            Wallet::open(WalletId::generate(), UserId::generate(), &account).unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
    }

    #[test]
    fn a_wallet_cannot_be_opened_over_a_platform_account() {
        let escrow = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        assert_eq!(
            Wallet::open(WalletId::generate(), UserId::generate(), &escrow).unwrap_err(),
            DomainError::UnexpectedAccountKind
        );
    }

    #[test]
    fn a_wallet_cannot_be_opened_over_a_closed_account() {
        let user_id = UserId::generate();
        let mut account = account_for(user_id);
        account.deactivate();
        assert_eq!(
            Wallet::open(WalletId::generate(), user_id, &account).unwrap_err(),
            DomainError::InactiveAccount
        );
    }

    #[test]
    fn available_balance_subtracts_pending_debits() {
        let wallet = wallet_for(UserId::generate());
        assert_eq!(
            wallet
                .available_balance(ngn(dec!(5000.00)), ngn(dec!(1500.00)))
                .unwrap(),
            ngn(dec!(3500.00))
        );
    }

    #[test]
    fn with_nothing_pending_available_equals_posted() {
        let wallet = wallet_for(UserId::generate());
        assert_eq!(
            wallet
                .available_balance(ngn(dec!(5000.00)), Money::zero(Currency::Ngn))
                .unwrap(),
            ngn(dec!(5000.00))
        );
    }

    #[test]
    fn available_balance_may_be_negative_and_says_so() {
        let wallet = wallet_for(UserId::generate());
        let available = wallet
            .available_balance(ngn(dec!(100.00)), ngn(dec!(250.00)))
            .unwrap();
        assert!(available.is_negative());
        assert_eq!(available, ngn(dec!(-150.00)));
    }

    #[test]
    fn a_negative_pending_debit_is_refused() {
        // Otherwise it would *increase* spendable funds.
        let wallet = wallet_for(UserId::generate());
        assert_eq!(
            wallet
                .available_balance(ngn(dec!(100.00)), ngn(dec!(-250.00)))
                .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn a_foreign_currency_posted_balance_is_refused() {
        let wallet = wallet_for(UserId::generate());
        let usd = Money::new(dec!(100.00), Currency::Usd).unwrap();
        assert_eq!(
            wallet
                .available_balance(usd, Money::zero(Currency::Usd))
                .unwrap_err(),
            DomainError::AccountCurrencyMismatch
        );
    }
}

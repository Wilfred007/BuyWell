//! Use case: read a wallet's current balance.

use std::sync::Arc;

use kudicall_common::{Currency, Money, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::WalletRepository;

use crate::error::UseCaseError;

/// Whose balance, in which currency.
pub struct GetBalanceQuery {
    /// The user asking. Always the authenticated caller — this use case has no
    /// notion of reading someone else's balance.
    pub user_id: UserId,
    /// The wallet's currency.
    pub currency: Currency,
}

/// A wallet's two balances.
///
/// Both are reported because they answer different questions and a client that
/// only sees one will eventually show the wrong number: `posted` is what the
/// books say, `available` is what the user can actually spend right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletBalance {
    /// The posted balance — every entry the ledger has recorded.
    pub posted: Money,
    /// The spendable balance: `posted` minus debits belonging to transactions
    /// that are still pending. A withdrawal that has been claimed but not yet
    /// settled is already spoken for, and must not fund a second one.
    pub available: Money,
}

/// Read a user's wallet balance.
pub struct GetBalance {
    wallets: Arc<dyn WalletRepository>,
}

impl GetBalance {
    /// Build the use case.
    pub fn new(wallets: Arc<dyn WalletRepository>) -> Self {
        Self { wallets }
    }

    /// Read the balance.
    ///
    /// # Transaction boundary
    ///
    /// None. This is a read of a materialised snapshot plus a sum of pending
    /// debits, and it takes no locks: a balance is a number that was true a
    /// moment ago, and any caller acting on it must re-check under a lock in
    /// the movement that spends it — which every money use case here does.
    ///
    /// # Why no wallet is opened
    ///
    /// A user with no wallet yet gets [`UseCaseError::WalletNotFound`], not a
    /// zero balance and not a freshly created wallet. A `GET` that writes is a
    /// surprise, and inventing a zero would hide a real "this user was never
    /// set up" from the caller.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::WalletNotFound`] if the user has no wallet in this
    ///   currency.
    /// - [`DomainError::AccountNotFound`] if the wallet's account has no
    ///   snapshot row — an inconsistency, since the two are written together.
    /// - [`DomainError::Storage`] on a persistence failure.
    pub async fn execute(&self, query: GetBalanceQuery) -> Result<WalletBalance, UseCaseError> {
        let wallet = self
            .wallets
            .find_by_user(query.user_id, query.currency)
            .await?
            .ok_or(UseCaseError::WalletNotFound {
                user_id: query.user_id,
                currency: query.currency,
            })?;

        let snapshot = self
            .wallets
            .snapshot(wallet.account_id())
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        let pending_debits = self.wallets.pending_debits(wallet.account_id()).await?;
        let posted = snapshot.balance();
        let available = wallet.available_balance(posted, pending_debits)?;

        Ok(WalletBalance { posted, available })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{FakeWalletRepository, StoredWallet};
    use kudicall_common::{LedgerAccountId, WalletId};
    use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, Wallet};
    use rust_decimal::dec;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    /// A user whose wallet holds `posted`, with `pending` already claimed.
    fn fixture(posted: Money, pending: Money) -> (UserId, GetBalance) {
        let user_id = UserId::generate();
        let account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
        let wallet = Wallet::open(WalletId::generate(), user_id, &account).expect("a valid wallet");
        let snapshot = BalanceSnapshot::from_stored(account.id(), posted, 1, now());

        let repository = FakeWalletRepository::new(vec![StoredWallet {
            wallet,
            snapshot,
            pending_debits: pending,
        }]);
        (user_id, GetBalance::new(Arc::new(repository)))
    }

    #[tokio::test]
    async fn a_wallet_with_nothing_pending_reports_the_posted_balance_as_available() {
        let (user_id, use_case) = fixture(naira(dec!(5000)), Money::zero(Currency::Ngn));

        let balance = use_case
            .execute(GetBalanceQuery {
                user_id,
                currency: Currency::Ngn,
            })
            .await
            .expect("the balance is read");

        assert_eq!(balance.posted, naira(dec!(5000)));
        assert_eq!(balance.available, naira(dec!(5000)));
    }

    #[tokio::test]
    async fn a_pending_debit_is_not_spendable() {
        // The reason both numbers are reported: money already claimed by a
        // withdrawal in flight must not look like it can fund a second one.
        let (user_id, use_case) = fixture(naira(dec!(5000)), naira(dec!(2000)));

        let balance = use_case
            .execute(GetBalanceQuery {
                user_id,
                currency: Currency::Ngn,
            })
            .await
            .expect("the balance is read");

        assert_eq!(balance.posted, naira(dec!(5000)));
        assert_eq!(balance.available, naira(dec!(3000)));
    }

    #[tokio::test]
    async fn a_user_with_no_wallet_is_not_reported_as_empty() {
        let (_, use_case) = fixture(naira(dec!(5000)), Money::zero(Currency::Ngn));

        let refused = use_case
            .execute(GetBalanceQuery {
                user_id: UserId::generate(),
                currency: Currency::Ngn,
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::WalletNotFound { .. })));
    }

    #[tokio::test]
    async fn a_wallet_in_another_currency_is_not_substituted() {
        let (user_id, use_case) = fixture(naira(dec!(5000)), Money::zero(Currency::Ngn));

        let refused = use_case
            .execute(GetBalanceQuery {
                user_id,
                currency: Currency::Usd,
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::WalletNotFound { .. })));
    }
}

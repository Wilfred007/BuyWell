//! The [`WalletRepository`] port: user wallets and their balance snapshots.

use async_trait::async_trait;
use kudicall_common::{Currency, LedgerAccountId, Money, UserId};

use crate::error::DomainError;
use crate::wallet::entity::{BalanceSnapshot, LedgerAccount, Wallet};

/// Persistence for the product-facing wallet and the materialised balance
/// behind it.
///
/// Split from [`LedgerRepository`](crate::wallet::port::LedgerRepository)
/// because the two answer different questions: "what does this user have?"
/// versus "what do the books say?". The wallet side is what an API handler
/// reaches for; the ledger side is what finance and reconciliation reach for.
#[async_trait]
pub trait WalletRepository: Send + Sync {
    /// Find a user's wallet in a currency.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_by_user(
        &self,
        user_id: UserId,
        currency: Currency,
    ) -> Result<Option<Wallet>, DomainError>;

    /// Create a wallet together with the ledger account it derives from, and
    /// that account's opening snapshot.
    ///
    /// All three in one call because all three must exist together: a wallet
    /// pointing at a missing account, or an account with no snapshot row, is a
    /// balance read that fails at the worst moment.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], including the unique violation when a user
    /// already has a wallet in this currency.
    async fn create(&self, wallet: &Wallet, account: &LedgerAccount) -> Result<(), DomainError>;

    /// The current balance snapshot for an account.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn snapshot(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<Option<BalanceSnapshot>, DomainError>;

    /// The total of debits against this account belonging to transactions that
    /// are still pending.
    ///
    /// Subtracted from the posted balance to get the spendable balance
    /// ([`Wallet::available_balance`](crate::wallet::entity::Wallet::available_balance)).
    /// Without it a user can start a second withdrawal against money the first
    /// has already claimed but not yet moved.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn pending_debits(&self, account_id: LedgerAccountId) -> Result<Money, DomainError>;
}

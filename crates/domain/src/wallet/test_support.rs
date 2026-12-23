//! An in-memory ledger for tests: the same rules as the real one, with a
//! `BTreeMap` where Postgres would be.
//!
//! Available inside this crate's tests, and to other crates through the
//! **`test-support`** feature (off by default, so nothing here reaches a
//! production build).
//!
//! It exists because the ledger's most important properties — money is
//! conserved, snapshots equal recomputation, wallets never go negative — are
//! statements about *sequences* of operations. Checking them needs hundreds of
//! generated operations per test run, which is milliseconds here and minutes
//! against a database.
//!
//! What it is not: a mock. It applies the real invariants, orients balances the
//! real way, and rejects what the real ledger rejects. What it does not model is
//! concurrency — there are no locks here, because there is one thread. The
//! properties it proves are about ledger arithmetic; the properties about
//! *contention* need a real database and belong to O3's concurrency tests.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, LedgerAccountId, Money, UserId};

use crate::error::DomainError;
use crate::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction};
use crate::wallet::invariant::non_negative;
use crate::wallet::value_object::{EntryDirection, LedgerAccountKind};

/// A whole ledger held in memory: accounts, their snapshots, and every
/// transaction applied to it.
#[derive(Debug, Clone)]
pub struct InMemoryLedger {
    accounts: BTreeMap<LedgerAccountId, LedgerAccount>,
    snapshots: BTreeMap<LedgerAccountId, BalanceSnapshot>,
    transactions: Vec<LedgerTransaction>,
    next_seq: u64,
    now: DateTime<Utc>,
}

impl InMemoryLedger {
    /// An empty ledger whose clock is fixed at `now`.
    ///
    /// The clock is injected, never read from the system: a test that depends on
    /// wall-clock time fails on a slow machine and nowhere else.
    pub fn new(now: DateTime<Utc>) -> Self {
        Self {
            accounts: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            transactions: Vec::new(),
            next_seq: 0,
            now,
        }
    }

    /// Add an account, with an opening snapshot of zero.
    pub fn open_account(&mut self, account: LedgerAccount) -> LedgerAccountId {
        let id = account.id();
        self.snapshots.insert(
            id,
            BalanceSnapshot::opening(id, account.currency(), self.now),
        );
        self.accounts.insert(id, account);
        id
    }

    /// Open a user's wallet account.
    pub fn open_user_wallet(&mut self, owner: UserId, currency: Currency) -> LedgerAccountId {
        self.open_account(LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            owner,
            currency,
        ))
    }

    /// Open a platform account.
    ///
    /// # Errors
    ///
    /// [`DomainError::UnexpectedAccountKind`] if `kind` is user-owned.
    pub fn open_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<LedgerAccountId, DomainError> {
        let account = LedgerAccount::platform(LedgerAccountId::generate(), kind, currency)?;
        Ok(self.open_account(account))
    }

    /// Look an account up.
    pub fn account(&self, id: LedgerAccountId) -> Option<&LedgerAccount> {
        self.accounts.get(&id)
    }

    /// Every account, in id order.
    pub fn accounts(&self) -> impl Iterator<Item = &LedgerAccount> {
        self.accounts.values()
    }

    /// Every transaction applied, in order.
    pub fn transactions(&self) -> &[LedgerTransaction] {
        &self.transactions
    }

    /// Apply a transaction.
    ///
    /// **All or nothing.** Every account's resulting balance is staged and
    /// checked first; if any check fails, nothing is written — no half-applied
    /// transaction, no advanced sequence, no trace of the attempt. That is the
    /// same guarantee the database transaction gives in production, and property
    /// tests depend on it: a rejected operation must leave the ledger exactly as
    /// it was.
    ///
    /// A **pending** transaction is recorded but moves no balances, matching
    /// [`TransactionStatus::counts_toward_balance`](crate::wallet::value_object::TransactionStatus::counts_toward_balance).
    ///
    /// # Errors
    ///
    /// - [`DomainError::AccountNotFound`] if any leg names an unknown account.
    /// - [`DomainError::InsufficientFunds`] if any account that may not go
    ///   negative would.
    /// - [`DomainError::AccountCurrencyMismatch`], [`DomainError::InactiveAccount`]
    ///   from a leg the account will not take.
    pub fn apply(&mut self, transaction: &LedgerTransaction) -> Result<(), DomainError> {
        for entry in transaction.entries() {
            if !self.accounts.contains_key(&entry.account_id()) {
                return Err(DomainError::AccountNotFound);
            }
        }

        if !transaction.is_posted() {
            self.transactions.push(transaction.clone());
            return Ok(());
        }

        // Stage every affected snapshot before touching anything.
        let mut staged: BTreeMap<LedgerAccountId, BalanceSnapshot> = BTreeMap::new();
        let mut seq = self.next_seq;
        for entry in transaction.entries() {
            let account = self
                .accounts
                .get(&entry.account_id())
                .ok_or(DomainError::AccountNotFound)?;
            let effect = account.signed_effect(entry.direction(), entry.amount())?;
            let snapshot = match staged.get_mut(&entry.account_id()) {
                Some(existing) => existing,
                None => {
                    let current = self
                        .snapshots
                        .get(&entry.account_id())
                        .ok_or(DomainError::AccountNotFound)?
                        .clone();
                    staged.entry(entry.account_id()).or_insert(current)
                }
            };
            seq += 1;
            snapshot.apply(seq, effect, self.now)?;
        }

        for (id, snapshot) in &staged {
            let account = self.accounts.get(id).ok_or(DomainError::AccountNotFound)?;
            non_negative::check_balance(account, snapshot.balance())?;
        }

        // Everything checked out: commit.
        for (id, snapshot) in staged {
            self.snapshots.insert(id, snapshot);
        }
        self.next_seq = seq;
        self.transactions.push(transaction.clone());
        Ok(())
    }

    /// The account's balance as the snapshot has it — the cheap read.
    ///
    /// # Errors
    ///
    /// [`DomainError::AccountNotFound`].
    pub fn balance(&self, id: LedgerAccountId) -> Result<Money, DomainError> {
        self.snapshots
            .get(&id)
            .map(BalanceSnapshot::balance)
            .ok_or(DomainError::AccountNotFound)
    }

    /// The account's balance recomputed from every posted entry — the expensive
    /// read that reconciliation trusts.
    ///
    /// If this ever disagrees with [`balance`](Self::balance), the snapshot has
    /// drifted, which is the failure the whole high-water-mark mechanism exists
    /// to prevent.
    ///
    /// # Errors
    ///
    /// [`DomainError::AccountNotFound`], or a money arithmetic failure.
    pub fn recompute(&self, id: LedgerAccountId) -> Result<Money, DomainError> {
        let account = self.accounts.get(&id).ok_or(DomainError::AccountNotFound)?;
        let mut total = Money::zero(account.currency());
        for transaction in self.transactions.iter().filter(|t| t.is_posted()) {
            for entry in transaction
                .entries()
                .iter()
                .filter(|e| e.account_id() == id)
            {
                let effect = account.signed_effect(entry.direction(), entry.amount())?;
                total = (total + effect)?;
            }
        }
        Ok(total)
    }

    /// The system-wide sum of **raw** debits minus credits in `currency`, over
    /// posted transactions.
    ///
    /// This is the conservation quantity, and it is always zero for a correct
    /// ledger. It is deliberately *not* the sum of [`balance`](Self::balance)
    /// over accounts: those are oriented by normal balance, and their sum is not
    /// zero even when everything is right (assets are debit-normal, liabilities
    /// credit-normal), so a property written over them would fail on correct
    /// data.
    ///
    /// # Errors
    ///
    /// A money arithmetic failure.
    pub fn signed_sum(&self, currency: Currency) -> Result<Money, DomainError> {
        let mut total = Money::zero(currency);
        for transaction in self
            .transactions
            .iter()
            .filter(|t| t.is_posted() && t.currency() == currency)
        {
            for entry in transaction.entries() {
                total = match entry.direction() {
                    EntryDirection::Debit => (total + entry.amount())?,
                    EntryDirection::Credit => (total - entry.amount())?,
                };
            }
        }
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::service::transfer;
    use crate::wallet::value_object::InitiatedVia;
    use kudicall_common::LedgerTransactionId;
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    /// A ledger with a funded wallet and a second empty one.
    fn funded() -> (InMemoryLedger, LedgerAccountId, LedgerAccountId) {
        let mut ledger = InMemoryLedger::new(now());
        let gateway = ledger
            .open_platform_account(LedgerAccountKind::PaymentGateway, Currency::Ngn)
            .unwrap();
        let alice = ledger.open_user_wallet(UserId::generate(), Currency::Ngn);
        let bob = ledger.open_user_wallet(UserId::generate(), Currency::Ngn);

        let funding = transfer::build(
            ledger.account(gateway).unwrap(),
            ledger.account(alice).unwrap(),
            ngn(dec!(10_000.00)),
            InitiatedVia::Webhook,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();
        ledger.apply(&funding).unwrap();

        (ledger, alice, bob)
    }

    fn transfer_between(
        ledger: &InMemoryLedger,
        from: LedgerAccountId,
        to: LedgerAccountId,
        amount: Decimal,
    ) -> LedgerTransaction {
        transfer::build(
            ledger.account(from).unwrap(),
            ledger.account(to).unwrap(),
            ngn(amount),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap()
    }

    #[test]
    fn a_new_account_opens_at_zero() {
        let mut ledger = InMemoryLedger::new(now());
        let id = ledger.open_user_wallet(UserId::generate(), Currency::Ngn);
        assert_eq!(ledger.balance(id).unwrap(), Money::zero(Currency::Ngn));
        assert_eq!(ledger.recompute(id).unwrap(), Money::zero(Currency::Ngn));
    }

    #[test]
    fn applying_a_transfer_moves_both_balances() {
        let (mut ledger, alice, bob) = funded();
        let tx = transfer_between(&ledger, alice, bob, dec!(2500.00));
        ledger.apply(&tx).unwrap();

        assert_eq!(ledger.balance(alice).unwrap(), ngn(dec!(7500.00)));
        assert_eq!(ledger.balance(bob).unwrap(), ngn(dec!(2500.00)));
        assert_eq!(ledger.recompute(alice).unwrap(), ngn(dec!(7500.00)));
        assert_eq!(ledger.recompute(bob).unwrap(), ngn(dec!(2500.00)));
    }

    #[test]
    fn an_overdraft_is_rejected_and_leaves_no_trace() {
        let (mut ledger, alice, bob) = funded();
        let before_alice = ledger.balance(alice).unwrap();
        let before_bob = ledger.balance(bob).unwrap();
        let applied = ledger.transactions().len();

        let tx = transfer_between(&ledger, alice, bob, dec!(10_000.01));
        assert!(matches!(
            ledger.apply(&tx).unwrap_err(),
            DomainError::InsufficientFunds { .. }
        ));

        // Nothing moved, and the credit leg did not land either.
        assert_eq!(ledger.balance(alice).unwrap(), before_alice);
        assert_eq!(ledger.balance(bob).unwrap(), before_bob);
        assert_eq!(ledger.transactions().len(), applied);
    }

    #[test]
    fn a_transaction_naming_an_unknown_account_is_rejected() {
        let (mut ledger, alice, _) = funded();
        let stranger = LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        );
        let tx = transfer::build(
            ledger.account(alice).unwrap(),
            &stranger,
            ngn(dec!(1.00)),
            InitiatedVia::Api,
        )
        .unwrap()
        .post(LedgerTransactionId::generate(), now())
        .unwrap();

        assert_eq!(ledger.apply(&tx).unwrap_err(), DomainError::AccountNotFound);
    }

    #[test]
    fn a_pending_transaction_is_recorded_but_moves_nothing() {
        let (mut ledger, alice, bob) = funded();
        let before = ledger.balance(alice).unwrap();
        let pending = transfer::build(
            ledger.account(alice).unwrap(),
            ledger.account(bob).unwrap(),
            ngn(dec!(100.00)),
            InitiatedVia::Api,
        )
        .unwrap()
        .pending(LedgerTransactionId::generate(), now())
        .unwrap();

        ledger.apply(&pending).unwrap();
        assert_eq!(ledger.balance(alice).unwrap(), before);
        assert_eq!(ledger.recompute(alice).unwrap(), before);
        assert_eq!(ledger.transactions().len(), 2);
    }

    #[test]
    fn funding_a_wallet_grows_the_gateway_asset() {
        // Both sides go up, and that is correct double entry: the gateway holds
        // our money (asset, debit-normal, debited) and we now owe the user
        // (liability, credit-normal, credited).
        let (ledger, alice, _) = funded();
        let gateway = ledger
            .accounts()
            .find(|a| a.kind() == LedgerAccountKind::PaymentGateway)
            .unwrap();
        assert_eq!(ledger.balance(gateway.id()).unwrap(), ngn(dec!(10_000.00)));
        assert_eq!(ledger.balance(alice).unwrap(), ngn(dec!(10_000.00)));
        // Conservation still holds: raw debits and credits cancel.
        assert_eq!(
            ledger.signed_sum(Currency::Ngn).unwrap(),
            Money::zero(Currency::Ngn)
        );
    }

    #[test]
    fn the_settlement_float_may_go_negative() {
        // Paying a user out credits the settlement bank — an asset going down,
        // below zero if the float has not been topped up. That is the legitimate
        // negative balance non_negative exempts, and it must not be rejected.
        let (mut ledger, alice, _) = funded();
        let settlement = ledger
            .open_platform_account(LedgerAccountKind::SettlementBank, Currency::Ngn)
            .unwrap();
        let payout = transfer_between(&ledger, alice, settlement, dec!(4000.00));
        ledger.apply(&payout).unwrap();

        assert_eq!(ledger.balance(settlement).unwrap(), ngn(dec!(-4000.00)));
        assert!(ledger.balance(settlement).unwrap().is_negative());
        assert_eq!(ledger.balance(alice).unwrap(), ngn(dec!(6000.00)));
    }

    #[test]
    fn conservation_holds_after_a_sequence_of_operations() {
        let (mut ledger, alice, bob) = funded();
        for amount in [dec!(1.00), dec!(250.5000), dec!(0.0001)] {
            let tx = transfer_between(&ledger, alice, bob, amount);
            ledger.apply(&tx).unwrap();
        }
        assert_eq!(
            ledger.signed_sum(Currency::Ngn).unwrap(),
            Money::zero(Currency::Ngn)
        );
    }

    #[test]
    fn reversing_restores_every_balance() {
        let (mut ledger, alice, bob) = funded();
        let before = (ledger.balance(alice).unwrap(), ledger.balance(bob).unwrap());

        let tx = transfer_between(&ledger, alice, bob, dec!(1234.5678));
        ledger.apply(&tx).unwrap();
        let reversal = tx
            .reverse()
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        ledger.apply(&reversal).unwrap();

        assert_eq!(
            (ledger.balance(alice).unwrap(), ledger.balance(bob).unwrap()),
            before
        );
    }
}

//! The [`Withdrawal<S>`](Withdrawal) typestate: a payout whose illegal
//! transitions do not compile.
//!
//! # The bug this makes unrepresentable
//!
//! The legacy withdrawal path discarded the result of its debit and dispatched
//! the payout regardless. Money left the building against a wallet that was
//! never debited, and nothing in the type system objected — `debit()` returned a
//! `Result` that a `let _ =` threw away.
//!
//! Here, [`enqueue`](Withdrawal::enqueue) exists **only** on
//! `Withdrawal<Debited>`, and the only way to obtain one is
//! [`debit`](Withdrawal::debit), which hands back the balanced ledger
//! transaction alongside it. There is no path from "requested" to "money sent"
//! that skips the debit, because there is no function with that signature.
//!
//! ```text
//! Requested ──debit()──▶ Debited ──enqueue()──▶ Dispatched ──settle()──▶ Settled
//!                                                     │
//!                                                     └──fail()──▶ Failed ──compensate()──▶
//! ```
//!
//! # Why the states carry data
//!
//! Each state is a real struct holding what that stage knows — the debit
//! transaction id from `Debited` onwards, the destination from `Dispatched`, the
//! provider reference from `Settled`. The alternative, a `PhantomData` marker
//! plus `Option` fields on one struct, would mean every accessor returns an
//! `Option` that is provably `Some` at that stage, and provably-`Some` options
//! get unwrapped.

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, IdempotencyKey, LedgerTransactionId, Money, UserId};

use crate::error::DomainError;
use crate::wallet::entity::{
    LedgerAccount, LedgerEntry, LedgerTransaction, LedgerTransactionDraft,
};
use crate::wallet::value_object::StellarPayoutDestination;
use crate::wallet::value_object::{InitiatedVia, LedgerAccountKind, LedgerTransactionKind};

/// Where a payout is going: a Nigerian bank account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayoutDestination {
    bank_code: String,
    account_number: String,
}

impl PayoutDestination {
    /// Validate and build a destination.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidPayoutDestination`] unless `bank_code` is exactly
    /// three digits (NIP) and `account_number` exactly ten (NUBAN). Shape is all
    /// that can be checked without the bank; whether the account *exists* is the
    /// provider's name-enquiry call, in `infra`.
    pub fn new(bank_code: &str, account_number: &str) -> Result<Self, DomainError> {
        let valid = bank_code.len() == 3
            && bank_code.chars().all(|c| c.is_ascii_digit())
            && account_number.len() == 10
            && account_number.chars().all(|c| c.is_ascii_digit());
        if !valid {
            return Err(DomainError::InvalidPayoutDestination);
        }
        Ok(Self {
            bank_code: bank_code.to_owned(),
            account_number: account_number.to_owned(),
        })
    }

    /// The three-digit NIP bank code.
    pub fn bank_code(&self) -> &str {
        &self.bank_code
    }

    /// The ten-digit NUBAN account number.
    pub fn account_number(&self) -> &str {
        &self.account_number
    }
}

/// Where a payout goes, whichever rail carries it.
///
/// The typestate only ever *holds* a destination — nothing downstream reads a
/// bank code out of a [`Dispatched`] withdrawal — so widening it from a bank
/// account to "a bank account or a Stellar account" changes no existing logic. What
/// each rail's worker needs is carried in its own instruction type, built at
/// `enqueue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayoutTarget {
    /// A Nigerian bank account, paid by the bank provider.
    Bank(PayoutDestination),
    /// A Stellar account, paid in USDC on-chain.
    Stellar(StellarPayoutDestination),
}

impl From<PayoutDestination> for PayoutTarget {
    fn from(destination: PayoutDestination) -> Self {
        PayoutTarget::Bank(destination)
    }
}

impl From<StellarPayoutDestination> for PayoutTarget {
    fn from(destination: StellarPayoutDestination) -> Self {
        PayoutTarget::Stellar(destination)
    }
}

/// Which rail a withdrawal is on. Chosen when the wallet is debited, because it
/// decides the journal description and, for Stellar, the currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutRail {
    /// A Nigerian bank account.
    Bank,
    /// A Stellar account, in USDC.
    Stellar,
}

impl PayoutRail {
    /// The journal description of a withdrawal on this rail.
    ///
    /// Distinct per rail so a reconciliation job can tell one rail's withdrawals
    /// from another's, the same way funding descriptions name their provider.
    pub const fn description(self) -> &'static str {
        match self {
            PayoutRail::Bank => "withdrawal to bank account",
            PayoutRail::Stellar => "withdrawal to stellar account",
        }
    }
}

/// Why a dispatched payout did not settle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutFailureReason {
    /// The provider rejected the instruction outright.
    Rejected,
    /// The destination account was invalid or closed.
    InvalidAccount,
    /// The provider errored or timed out and later confirmed non-delivery.
    ProviderError,
}

/// What the provider must be told to move the money.
///
/// Carries our idempotency key so the provider sees the *same* key on every
/// retry: a redelivered instruction must not pay twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayoutInstruction {
    idempotency_key: IdempotencyKey,
    amount: Money,
    destination: PayoutDestination,
    debit_transaction_id: LedgerTransactionId,
}

impl PayoutInstruction {
    /// Rebuild an instruction from a stored payout payload.
    ///
    /// The normal construction path is [`Withdrawal::enqueue`], which only
    /// ever runs once, at the moment a user asks to withdraw. The outbox
    /// worker dispatches later, in a different process, holding nothing but
    /// the payload that was written to the outbox at that moment — this is
    /// how it rebuilds the same instruction to hand the provider.
    pub fn from_stored(
        idempotency_key: IdempotencyKey,
        amount: Money,
        destination: PayoutDestination,
        debit_transaction_id: LedgerTransactionId,
    ) -> Self {
        Self {
            idempotency_key,
            amount,
            destination,
            debit_transaction_id,
        }
    }

    /// The idempotency key to send with every attempt.
    pub fn idempotency_key(&self) -> IdempotencyKey {
        self.idempotency_key
    }

    /// The amount the recipient receives — net of our fee.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// Where the money is going.
    pub fn destination(&self) -> &PayoutDestination {
        &self.destination
    }

    /// The ledger transaction that debited the wallet. The link that lets a
    /// provider callback find the movement it refers to.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.debit_transaction_id
    }
}

/// What the Stellar sender must be told to move the money.
///
/// The Stellar counterpart of [`PayoutInstruction`], and like it carries our
/// idempotency key so that every attempt — including one after a timeout — refers
/// to the **same** payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StellarPayoutInstruction {
    idempotency_key: IdempotencyKey,
    amount: Money,
    destination: StellarPayoutDestination,
    debit_transaction_id: LedgerTransactionId,
}

impl StellarPayoutInstruction {
    /// Rebuild an instruction from a stored payout payload, in the outbox worker.
    ///
    /// # Errors
    ///
    /// [`DomainError::CurrencyMismatch`] unless `amount` is in USD. USDC is a dollar
    /// asset; a stored naira amount would send the wrong number of dollars.
    pub fn from_stored(
        idempotency_key: IdempotencyKey,
        amount: Money,
        destination: StellarPayoutDestination,
        debit_transaction_id: LedgerTransactionId,
    ) -> Result<Self, DomainError> {
        require_usd(amount)?;
        Ok(Self {
            idempotency_key,
            amount,
            destination,
            debit_transaction_id,
        })
    }

    /// The key every attempt must carry.
    pub fn idempotency_key(&self) -> IdempotencyKey {
        self.idempotency_key
    }

    /// What the recipient receives, in USD (= USDC) — net of our fee.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// Where it goes.
    pub fn destination(&self) -> &StellarPayoutDestination {
        &self.destination
    }

    /// The ledger transaction that debited the wallet.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.debit_transaction_id
    }
}

fn require_usd(amount: Money) -> Result<(), DomainError> {
    if amount.currency() == Currency::Usd {
        Ok(())
    } else {
        Err(DomainError::CurrencyMismatch {
            left: Currency::Usd,
            right: amount.currency(),
        })
    }
}

/// How a failed payout was made good.
///
/// Which one applies depends on whether the debit had posted, and the difference
/// is not cosmetic: compensating a movement that never happened would invent one
/// in the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compensation {
    /// The debit was still pending — the money never left — so it was archived.
    /// Nothing to reverse.
    Archived,
    /// The debit had posted, so a compensating transaction was produced. The
    /// caller must persist it in the same database transaction.
    Reversed(Box<LedgerTransaction>),
}

/// A withdrawal in state `S`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal<S> {
    user_id: UserId,
    amount: Money,
    fee: Money,
    idempotency_key: IdempotencyKey,
    state: S,
}

/// Requested, nothing done yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requested;

/// The wallet has been debited; the ledger transaction exists and is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Debited {
    debit_transaction_id: LedgerTransactionId,
}

/// Handed to the outbox for the payout provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispatched {
    debit_transaction_id: LedgerTransactionId,
    destination: PayoutTarget,
}

/// The provider confirmed the money arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    debit_transaction_id: LedgerTransactionId,
    provider_reference: String,
}

/// The provider confirmed the money did not arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    debit_transaction_id: LedgerTransactionId,
    reason: PayoutFailureReason,
}

impl<S> Withdrawal<S> {
    /// The user withdrawing.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The amount the user receives.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// The fee the platform keeps.
    pub fn fee(&self) -> Money {
        self.fee
    }

    /// The idempotency key of the originating request.
    pub fn idempotency_key(&self) -> IdempotencyKey {
        self.idempotency_key
    }

    /// What leaves the wallet: the amount plus the fee.
    ///
    /// # Errors
    ///
    /// [`DomainError::CurrencyMismatch`] if amount and fee disagree — refused at
    /// construction, so unreachable afterwards.
    pub fn total_debit(&self) -> Result<Money, DomainError> {
        Ok((self.amount + self.fee)?)
    }
}

impl Withdrawal<Requested> {
    /// Record a withdrawal request.
    ///
    /// # Errors
    ///
    /// - [`DomainError::NonPositiveEntryAmount`] if `amount` is not strictly
    ///   positive or `fee` is negative.
    /// - [`DomainError::CurrencyMismatch`] if the two disagree.
    pub fn request(
        user_id: UserId,
        amount: Money,
        fee: Money,
        idempotency_key: IdempotencyKey,
    ) -> Result<Self, DomainError> {
        if amount.is_zero() || amount.is_negative() || fee.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        if amount.currency() != fee.currency() {
            return Err(DomainError::CurrencyMismatch {
                left: amount.currency(),
                right: fee.currency(),
            });
        }
        Ok(Self {
            user_id,
            amount,
            fee,
            idempotency_key,
            state: Requested,
        })
    }

    /// Debit the wallet, producing the ledger transaction and the only value
    /// from which a payout can be enqueued.
    ///
    /// ```text
    /// debit  user_wallet     amount + fee
    /// credit settlement_bank amount
    /// credit platform_revenue fee
    /// ```
    ///
    /// The transaction is **pending**, not posted: the money has been reserved
    /// but has not left. It posts when the provider settles
    /// ([`settle`](Withdrawal::settle)); if the payout fails it is archived, so
    /// the journal never claims a movement that did not happen.
    ///
    /// Sufficiency is not checked here — that needs a balance under a row lock,
    /// which is [`non_negative`](crate::wallet::invariant::non_negative) applied
    /// by the use case.
    ///
    /// # Errors
    ///
    /// - [`DomainError::UnexpectedAccountKind`] if `wallet` is not this user's
    ///   wallet, `settlement` is not the settlement float, or `revenue` is not
    ///   platform revenue.
    /// - [`DomainError::InactiveAccount`], [`DomainError::AccountCurrencyMismatch`]
    ///   from any leg.
    pub fn debit(
        self,
        wallet: &LedgerAccount,
        settlement: &LedgerAccount,
        revenue: &LedgerAccount,
        transaction_id: LedgerTransactionId,
        now: DateTime<Utc>,
    ) -> Result<(Withdrawal<Debited>, LedgerTransaction), DomainError> {
        self.debit_via(
            PayoutRail::Bank,
            wallet,
            settlement,
            revenue,
            transaction_id,
            now,
        )
    }

    /// [`debit`](Self::debit) on a named rail.
    ///
    /// # Errors
    ///
    /// Everything [`debit`](Self::debit) returns, and additionally
    /// [`DomainError::CurrencyMismatch`] for a Stellar withdrawal that is not in USD:
    /// the rail is a dollar asset, and refusing here means no Stellar payout can be
    /// debited in the wrong currency, whatever the caller does.
    pub fn debit_via(
        self,
        rail: PayoutRail,
        wallet: &LedgerAccount,
        settlement: &LedgerAccount,
        revenue: &LedgerAccount,
        transaction_id: LedgerTransactionId,
        now: DateTime<Utc>,
    ) -> Result<(Withdrawal<Debited>, LedgerTransaction), DomainError> {
        if rail == PayoutRail::Stellar {
            require_usd(self.amount)?;
        }
        if wallet.kind() != LedgerAccountKind::UserWallet
            || wallet.owner_user_id() != Some(self.user_id)
            || settlement.kind() != LedgerAccountKind::SettlementBank
            || revenue.kind() != LedgerAccountKind::PlatformRevenue
        {
            return Err(DomainError::UnexpectedAccountKind);
        }

        let total = self.total_debit()?;
        let mut draft =
            LedgerTransactionDraft::new(LedgerTransactionKind::Withdrawal, InitiatedVia::Api)
                .entry(LedgerEntry::debit(wallet, total)?)
                .entry(LedgerEntry::credit(settlement, self.amount)?)
                .initiated_by(self.user_id)
                .idempotency_key(self.idempotency_key)
                .description(rail.description());
        if !self.fee.is_zero() {
            draft = draft.entry(LedgerEntry::credit(revenue, self.fee)?);
        }

        let transaction = draft.pending(transaction_id, now)?;
        Ok((
            Withdrawal {
                user_id: self.user_id,
                amount: self.amount,
                fee: self.fee,
                idempotency_key: self.idempotency_key,
                state: Debited {
                    debit_transaction_id: transaction.id(),
                },
            },
            transaction,
        ))
    }
}

impl Withdrawal<Debited> {
    /// The ledger transaction that debited the wallet.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.state.debit_transaction_id
    }

    /// Hand the payout to the outbox.
    ///
    /// **This method exists on no other state.** That is the entire point: a
    /// `Withdrawal<Requested>` has no `enqueue`, so no code path can send money
    /// without first producing the debit.
    ///
    /// Note this only builds the instruction. The actual provider call happens
    /// in the outbox worker, *after* the database transaction commits — never
    /// inside it.
    pub fn enqueue(
        self,
        destination: PayoutDestination,
    ) -> (Withdrawal<Dispatched>, PayoutInstruction) {
        let instruction = PayoutInstruction {
            idempotency_key: self.idempotency_key,
            amount: self.amount,
            destination: destination.clone(),
            debit_transaction_id: self.state.debit_transaction_id,
        };
        (
            Withdrawal {
                user_id: self.user_id,
                amount: self.amount,
                fee: self.fee,
                idempotency_key: self.idempotency_key,
                state: Dispatched {
                    debit_transaction_id: self.state.debit_transaction_id,
                    destination: destination.into(),
                },
            },
            instruction,
        )
    }

    /// Hand a **Stellar** payout to the outbox. Exists only on `Withdrawal<Debited>`,
    /// for the same reason [`enqueue`](Self::enqueue) does.
    ///
    /// # Errors
    ///
    /// [`DomainError::CurrencyMismatch`] unless the withdrawal is in USD. Redundant
    /// with [`debit_via`](Withdrawal::debit_via)'s check on the normal path, kept so
    /// that no sequence of calls can produce a Stellar instruction in another currency.
    pub fn enqueue_stellar(
        self,
        destination: StellarPayoutDestination,
    ) -> Result<(Withdrawal<Dispatched>, StellarPayoutInstruction), DomainError> {
        require_usd(self.amount)?;
        let instruction = StellarPayoutInstruction {
            idempotency_key: self.idempotency_key,
            amount: self.amount,
            destination: destination.clone(),
            debit_transaction_id: self.state.debit_transaction_id,
        };
        Ok((
            Withdrawal {
                user_id: self.user_id,
                amount: self.amount,
                fee: self.fee,
                idempotency_key: self.idempotency_key,
                state: Dispatched {
                    debit_transaction_id: self.state.debit_transaction_id,
                    destination: destination.into(),
                },
            },
            instruction,
        ))
    }
}

/// The fields of a dispatched withdrawal, for rebuilding one from storage.
///
/// Used by `HandleMonnifyWebhook` (`app`) to resume a withdrawal it does not
/// hold in memory — the normal construction chain
/// (`request` → `debit` → `enqueue`) only ever runs once, at the moment a user
/// asks to withdraw; a provider webhook arrives later, in a different request,
/// with nothing but a reference to work from.
///
/// A named struct rather than a five-argument constructor: at the call site in
/// `app` every field is visible, so two same-typed values cannot be swapped
/// silently.
#[derive(Debug, Clone)]
pub struct StoredDispatchedWithdrawal {
    /// The user who requested the withdrawal.
    pub user_id: UserId,
    /// What the user asked to receive.
    pub amount: Money,
    /// What the platform charged.
    pub fee: Money,
    /// The idempotency key of the originating request — the same value the
    /// provider echoes back as its reference on every delivery attempt.
    pub idempotency_key: IdempotencyKey,
    /// The pending ledger transaction this withdrawal debited.
    pub debit_transaction_id: LedgerTransactionId,
    /// Where the payout was sent.
    pub destination: PayoutTarget,
}

impl Withdrawal<Dispatched> {
    /// Rebuild a dispatched withdrawal from stored fields.
    ///
    /// The invariants `request` enforces are re-run rather than trusted, for
    /// the same reason [`LedgerTransaction::from_stored`] re-runs its own: a
    /// row that no longer satisfies them means something is wrong upstream,
    /// and the cheapest place to find out is on read.
    ///
    /// # Errors
    ///
    /// - [`DomainError::NonPositiveEntryAmount`] if `amount` is not strictly
    ///   positive or `fee` is negative.
    /// - [`DomainError::CurrencyMismatch`] if `amount` and `fee` disagree.
    pub fn from_stored(stored: StoredDispatchedWithdrawal) -> Result<Self, DomainError> {
        if stored.amount.is_zero() || stored.amount.is_negative() || stored.fee.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        if stored.amount.currency() != stored.fee.currency() {
            return Err(DomainError::CurrencyMismatch {
                left: stored.amount.currency(),
                right: stored.fee.currency(),
            });
        }
        Ok(Self {
            user_id: stored.user_id,
            amount: stored.amount,
            fee: stored.fee,
            idempotency_key: stored.idempotency_key,
            state: Dispatched {
                debit_transaction_id: stored.debit_transaction_id,
                destination: stored.destination,
            },
        })
    }

    /// The ledger transaction that debited the wallet.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.state.debit_transaction_id
    }

    /// Where the payout was sent.
    pub fn destination(&self) -> &PayoutTarget {
        &self.state.destination
    }

    /// The provider confirmed delivery: post the pending debit.
    ///
    /// Posting is done *here*, against the transaction the caller passes in,
    /// rather than left as a second thing to remember. Settling without posting
    /// would leave money permanently reserved and invisible in every balance.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidStatusTransition`] if `debit_transaction` is not
    ///   the pending transaction this withdrawal debited — a mismatched id means
    ///   the caller is about to post someone else's movement.
    pub fn settle(
        self,
        debit_transaction: &mut LedgerTransaction,
        provider_reference: impl Into<String>,
        now: DateTime<Utc>,
    ) -> Result<Withdrawal<Settled>, DomainError> {
        if debit_transaction.id() != self.state.debit_transaction_id {
            return Err(DomainError::InvalidStatusTransition);
        }
        debit_transaction.post(now)?;
        Ok(Withdrawal {
            user_id: self.user_id,
            amount: self.amount,
            fee: self.fee,
            idempotency_key: self.idempotency_key,
            state: Settled {
                debit_transaction_id: self.state.debit_transaction_id,
                provider_reference: provider_reference.into(),
            },
        })
    }

    /// The provider confirmed non-delivery.
    ///
    /// The debit is not undone here — that is [`compensate`](Withdrawal::compensate),
    /// which needs the transaction itself. Keeping "we know it failed" separate
    /// from "we have made it good" means a failure cannot be recorded as
    /// resolved before the ledger actually says so.
    pub fn fail(self, reason: PayoutFailureReason) -> Withdrawal<Failed> {
        Withdrawal {
            user_id: self.user_id,
            amount: self.amount,
            fee: self.fee,
            idempotency_key: self.idempotency_key,
            state: Failed {
                debit_transaction_id: self.state.debit_transaction_id,
                reason,
            },
        }
    }
}

impl Withdrawal<Settled> {
    /// The ledger transaction that debited the wallet.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.state.debit_transaction_id
    }

    /// The provider's reference for the completed payout.
    pub fn provider_reference(&self) -> &str {
        &self.state.provider_reference
    }
}

impl Withdrawal<Failed> {
    /// The ledger transaction that debited the wallet.
    pub fn debit_transaction_id(&self) -> LedgerTransactionId {
        self.state.debit_transaction_id
    }

    /// Why the payout failed.
    pub fn reason(&self) -> PayoutFailureReason {
        self.state.reason
    }

    /// Give the user their money back.
    ///
    /// Two shapes, and the difference matters:
    ///
    /// - The debit is still **pending** — the normal case, since a withdrawal
    ///   only posts on settlement. The money never left, so the transaction is
    ///   *archived* and nothing is compensated. Reversing it would put a
    ///   movement in the journal that never happened.
    /// - The debit has **posted** — a late failure or a clawback after
    ///   settlement. Now a real movement must be undone, so a compensating
    ///   transaction is returned for the caller to persist.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidStatusTransition`] if `debit_transaction` is not
    ///   the one this withdrawal debited, or is already archived.
    pub fn compensate(
        self,
        debit_transaction: &mut LedgerTransaction,
        now: DateTime<Utc>,
    ) -> Result<Compensation, DomainError> {
        if debit_transaction.id() != self.state.debit_transaction_id {
            return Err(DomainError::InvalidStatusTransition);
        }
        if debit_transaction.is_posted() {
            let reversal = debit_transaction
                .reverse()?
                .description("withdrawal failed at provider")
                .post(LedgerTransactionId::generate(), now)?;
            return Ok(Compensation::Reversed(Box::new(reversal)));
        }
        debit_transaction.archive()?;
        Ok(Compensation::Archived)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::TransactionStatus;
    use kudicall_common::{Currency, LedgerAccountId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    fn platform(kind: LedgerAccountKind) -> LedgerAccount {
        LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Ngn).unwrap()
    }

    struct Fixture {
        user_id: UserId,
        wallet: LedgerAccount,
        settlement: LedgerAccount,
        revenue: LedgerAccount,
    }

    fn fixture() -> Fixture {
        let user_id = UserId::generate();
        Fixture {
            user_id,
            wallet: LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn),
            settlement: platform(LedgerAccountKind::SettlementBank),
            revenue: platform(LedgerAccountKind::PlatformRevenue),
        }
    }

    fn requested(f: &Fixture, amount: Decimal, fee: Decimal) -> Withdrawal<Requested> {
        Withdrawal::request(f.user_id, ngn(amount), ngn(fee), IdempotencyKey::generate()).unwrap()
    }

    fn destination() -> PayoutDestination {
        PayoutDestination::new("058", "0123456789").unwrap()
    }

    fn debited(f: &Fixture) -> (Withdrawal<Debited>, LedgerTransaction) {
        requested(f, dec!(5000.00), dec!(50.00))
            .debit(
                &f.wallet,
                &f.settlement,
                &f.revenue,
                LedgerTransactionId::generate(),
                now(),
            )
            .unwrap()
    }

    #[test]
    fn a_debit_produces_a_pending_balanced_transaction() {
        let f = fixture();
        let (withdrawal, tx) = debited(&f);

        assert_eq!(tx.status(), TransactionStatus::Pending);
        assert_eq!(tx.kind(), LedgerTransactionKind::Withdrawal);
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
        assert_eq!(tx.entries().len(), 3);
        // The wallet is debited the amount *plus* the fee.
        assert_eq!(
            tx.raw_signed_effect_on(f.wallet.id()).unwrap(),
            ngn(dec!(5050.00))
        );
        assert_eq!(
            tx.raw_signed_effect_on(f.settlement.id()).unwrap(),
            ngn(dec!(-5000.00))
        );
        assert_eq!(
            tx.raw_signed_effect_on(f.revenue.id()).unwrap(),
            ngn(dec!(-50.00))
        );
        assert_eq!(withdrawal.debit_transaction_id(), tx.id());
    }

    #[test]
    fn the_debit_carries_the_idempotency_key_and_actor() {
        let f = fixture();
        let key = IdempotencyKey::generate();
        let (_, tx) = Withdrawal::request(
            f.user_id,
            ngn(dec!(100.00)),
            Money::zero(Currency::Ngn),
            key,
        )
        .unwrap()
        .debit(
            &f.wallet,
            &f.settlement,
            &f.revenue,
            LedgerTransactionId::generate(),
            now(),
        )
        .unwrap();
        assert_eq!(tx.idempotency_key(), Some(key));
        assert_eq!(tx.initiated_by(), Some(f.user_id));
    }

    #[test]
    fn a_zero_fee_withdrawal_has_two_legs() {
        let f = fixture();
        let (_, tx) = Withdrawal::request(
            f.user_id,
            ngn(dec!(100.00)),
            Money::zero(Currency::Ngn),
            IdempotencyKey::generate(),
        )
        .unwrap()
        .debit(
            &f.wallet,
            &f.settlement,
            &f.revenue,
            LedgerTransactionId::generate(),
            now(),
        )
        .unwrap();
        assert_eq!(tx.entries().len(), 2);
    }

    #[test]
    fn a_withdrawal_cannot_debit_another_users_wallet() {
        let f = fixture();
        let stranger = LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        );
        let err = requested(&f, dec!(100.00), dec!(0.00))
            .debit(
                &stranger,
                &f.settlement,
                &f.revenue,
                LedgerTransactionId::generate(),
                now(),
            )
            .unwrap_err();
        assert_eq!(err, DomainError::UnexpectedAccountKind);
    }

    #[test]
    fn the_credit_legs_must_be_settlement_and_revenue() {
        let f = fixture();
        let err = requested(&f, dec!(100.00), dec!(1.00))
            .debit(
                &f.wallet,
                &platform(LedgerAccountKind::PaymentGateway),
                &f.revenue,
                LedgerTransactionId::generate(),
                now(),
            )
            .unwrap_err();
        assert_eq!(err, DomainError::UnexpectedAccountKind);
    }

    #[test]
    fn a_zero_or_negative_withdrawal_is_refused() {
        let f = fixture();
        let key = IdempotencyKey::generate();
        assert_eq!(
            Withdrawal::request(
                f.user_id,
                Money::zero(Currency::Ngn),
                Money::zero(Currency::Ngn),
                key
            )
            .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
        assert_eq!(
            Withdrawal::request(f.user_id, ngn(dec!(-1.00)), Money::zero(Currency::Ngn), key)
                .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
        assert_eq!(
            Withdrawal::request(f.user_id, ngn(dec!(100.00)), ngn(dec!(-1.00)), key).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn a_fee_in_another_currency_is_refused() {
        let f = fixture();
        assert_eq!(
            Withdrawal::request(
                f.user_id,
                ngn(dec!(100.00)),
                Money::new(dec!(1.00), Currency::Usd).unwrap(),
                IdempotencyKey::generate(),
            )
            .unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }

    #[test]
    fn the_payout_instruction_carries_the_net_amount_and_our_key() {
        let f = fixture();
        let (withdrawal, tx) = debited(&f);
        let key = withdrawal.idempotency_key();
        let (dispatched, instruction) = withdrawal.enqueue(destination());

        // The recipient gets the amount, not amount + fee.
        assert_eq!(instruction.amount(), ngn(dec!(5000.00)));
        assert_eq!(instruction.idempotency_key(), key);
        assert_eq!(instruction.debit_transaction_id(), tx.id());
        assert_eq!(instruction.destination().bank_code(), "058");
        assert_eq!(instruction.destination().account_number(), "0123456789");
        assert_eq!(dispatched.debit_transaction_id(), tx.id());
    }

    #[test]
    fn an_instruction_rebuilds_from_stored_fields_identically_to_a_freshly_enqueued_one() {
        let f = fixture();
        let (withdrawal, tx) = debited(&f);
        let key = withdrawal.idempotency_key();
        let (_dispatched, enqueued) = withdrawal.enqueue(destination());

        let rebuilt =
            PayoutInstruction::from_stored(key, ngn(dec!(5000.00)), destination(), tx.id());

        assert_eq!(rebuilt, enqueued);
    }

    #[test]
    fn settling_posts_the_pending_debit() {
        let f = fixture();
        let (withdrawal, mut tx) = debited(&f);
        let (dispatched, _) = withdrawal.enqueue(destination());

        let settled = dispatched
            .settle(&mut tx, "MNFY|20260805|001", now())
            .unwrap();
        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(tx.posted_at(), Some(now()));
        assert_eq!(settled.provider_reference(), "MNFY|20260805|001");
    }

    #[test]
    fn settling_against_the_wrong_transaction_is_refused() {
        let f = fixture();
        let (withdrawal, _) = debited(&f);
        let (_other_withdrawal, mut other_tx) = debited(&f);

        let (dispatched, _) = withdrawal.enqueue(destination());
        let err = dispatched
            .settle(&mut other_tx, "MNFY|1", now())
            .unwrap_err();
        assert_eq!(err, DomainError::InvalidStatusTransition);
        // The other transaction was not posted as a side effect.
        assert_eq!(other_tx.status(), TransactionStatus::Pending);
    }

    #[test]
    fn a_failed_payout_archives_the_pending_debit_rather_than_reversing_it() {
        // The money never left, so there is nothing to compensate. A reversal
        // here would record a movement that never happened.
        let f = fixture();
        let (withdrawal, mut tx) = debited(&f);
        let (dispatched, _) = withdrawal.enqueue(destination());

        let failed = dispatched.fail(PayoutFailureReason::InvalidAccount);
        assert_eq!(failed.reason(), PayoutFailureReason::InvalidAccount);

        let outcome = failed.compensate(&mut tx, now()).unwrap();
        assert_eq!(outcome, Compensation::Archived);
        assert_eq!(tx.status(), TransactionStatus::Archived);
    }

    #[test]
    fn a_failure_after_settlement_produces_a_compensating_transaction() {
        let f = fixture();
        let (withdrawal, mut tx) = debited(&f);
        let (dispatched, _) = withdrawal.enqueue(destination());
        // Settle first, then learn it failed (a clawback).
        let debit_id = dispatched.debit_transaction_id();
        let settled_route = dispatched.fail(PayoutFailureReason::ProviderError);
        tx.post(now()).unwrap();

        let outcome = settled_route.compensate(&mut tx, now()).unwrap();
        let Compensation::Reversed(reversal) = outcome else {
            panic!("a posted debit must be compensated, not archived");
        };
        assert_eq!(reversal.reverses(), Some(debit_id));
        assert_eq!(reversal.kind(), LedgerTransactionKind::Reversal);
        // Every account is returned to where it started.
        for account in [f.wallet.id(), f.settlement.id(), f.revenue.id()] {
            let net = (tx.raw_signed_effect_on(account).unwrap()
                + reversal.raw_signed_effect_on(account).unwrap())
            .unwrap();
            assert_eq!(net, Money::zero(Currency::Ngn));
        }
    }

    #[test]
    fn compensating_the_wrong_transaction_is_refused() {
        let f = fixture();
        let (withdrawal, _) = debited(&f);
        let (_, mut other_tx) = debited(&f);
        let (dispatched, _) = withdrawal.enqueue(destination());
        let failed = dispatched.fail(PayoutFailureReason::Rejected);

        assert_eq!(
            failed.compensate(&mut other_tx, now()).unwrap_err(),
            DomainError::InvalidStatusTransition
        );
        assert_eq!(other_tx.status(), TransactionStatus::Pending);
    }

    #[test]
    fn a_destination_must_be_a_three_digit_bank_code_and_ten_digit_nuban() {
        assert!(PayoutDestination::new("058", "0123456789").is_ok());
        for (bank, account) in [
            ("58", "0123456789"),   // short bank code
            ("0588", "0123456789"), // long bank code
            ("05a", "0123456789"),  // non-numeric bank code
            ("058", "012345678"),   // short NUBAN
            ("058", "01234567890"), // long NUBAN
            ("058", "012345678a"),  // non-numeric NUBAN
            ("", ""),
        ] {
            assert_eq!(
                PayoutDestination::new(bank, account).unwrap_err(),
                DomainError::InvalidPayoutDestination,
                "{bank}/{account} must be rejected"
            );
        }
    }

    #[test]
    fn total_debit_is_amount_plus_fee() {
        let f = fixture();
        let w = requested(&f, dec!(5000.00), dec!(50.00));
        assert_eq!(w.total_debit().unwrap(), ngn(dec!(5050.00)));
    }

    fn stored_dispatched(f: &Fixture) -> StoredDispatchedWithdrawal {
        StoredDispatchedWithdrawal {
            user_id: f.user_id,
            amount: ngn(dec!(5000.00)),
            fee: ngn(dec!(50.00)),
            idempotency_key: IdempotencyKey::generate(),
            debit_transaction_id: LedgerTransactionId::generate(),
            destination: destination().into(),
        }
    }

    #[test]
    fn a_dispatched_withdrawal_rebuilds_from_stored_fields() {
        let f = fixture();
        let stored = stored_dispatched(&f);
        let debit_transaction_id = stored.debit_transaction_id;
        let key = stored.idempotency_key;

        let withdrawal = Withdrawal::<Dispatched>::from_stored(stored).unwrap();

        assert_eq!(withdrawal.user_id(), f.user_id);
        assert_eq!(withdrawal.amount(), ngn(dec!(5000.00)));
        assert_eq!(withdrawal.fee(), ngn(dec!(50.00)));
        assert_eq!(withdrawal.idempotency_key(), key);
        assert_eq!(withdrawal.debit_transaction_id(), debit_transaction_id);
        assert_eq!(withdrawal.destination(), &PayoutTarget::Bank(destination()));
    }

    #[test]
    fn a_rebuilt_withdrawal_can_settle_the_transaction_it_names() {
        let f = fixture();
        let (_, mut tx) = debited(&f);
        let mut stored = stored_dispatched(&f);
        stored.debit_transaction_id = tx.id();

        let withdrawal = Withdrawal::<Dispatched>::from_stored(stored).unwrap();
        let settled = withdrawal.settle(&mut tx, "MNFY|1", now()).unwrap();

        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(settled.provider_reference(), "MNFY|1");
    }

    #[test]
    fn rebuilding_with_a_zero_amount_is_refused() {
        let f = fixture();
        let mut stored = stored_dispatched(&f);
        stored.amount = Money::zero(Currency::Ngn);
        assert_eq!(
            Withdrawal::<Dispatched>::from_stored(stored).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn rebuilding_with_mismatched_currencies_is_refused() {
        let f = fixture();
        let mut stored = stored_dispatched(&f);
        stored.fee = Money::new(dec!(1.00), Currency::Usd).unwrap();
        assert_eq!(
            Withdrawal::<Dispatched>::from_stored(stored).unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }

    // ── the Stellar rail ──────────────────────────────────────────────────

    fn usd(v: Decimal) -> Money {
        Money::new(v, Currency::Usd).expect("test fixture within scale")
    }

    fn usd_fixture() -> Fixture {
        let user_id = UserId::generate();
        let platform_usd = |kind| {
            LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Usd).unwrap()
        };
        Fixture {
            user_id,
            wallet: LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Usd),
            settlement: platform_usd(LedgerAccountKind::SettlementBank),
            revenue: platform_usd(LedgerAccountKind::PlatformRevenue),
        }
    }

    fn stellar_destination() -> StellarPayoutDestination {
        StellarPayoutDestination::new(
            crate::wallet::value_object::StellarAddress::parse(
                "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H",
            )
            .unwrap(),
            crate::wallet::value_object::StellarMemo::Id(77),
        )
        .unwrap()
    }

    fn stellar_debited(f: &Fixture) -> (Withdrawal<Debited>, LedgerTransaction) {
        Withdrawal::request(
            f.user_id,
            usd(dec!(50)),
            usd(dec!(1)),
            IdempotencyKey::generate(),
        )
        .unwrap()
        .debit_via(
            PayoutRail::Stellar,
            &f.wallet,
            &f.settlement,
            &f.revenue,
            LedgerTransactionId::generate(),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn a_stellar_debit_is_the_same_three_legs_with_its_own_description() {
        let f = usd_fixture();
        let (_, tx) = stellar_debited(&f);

        assert_eq!(tx.description(), "withdrawal to stellar account");
        assert_eq!(tx.status(), TransactionStatus::Pending);
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
        assert_eq!(
            tx.raw_signed_effect_on(f.wallet.id()).unwrap(),
            usd(dec!(51))
        );
    }

    #[test]
    fn the_bank_rail_keeps_its_original_description() {
        let f = fixture();
        let (_, tx) = debited(&f);
        assert_eq!(tx.description(), "withdrawal to bank account");
    }

    #[test]
    fn a_stellar_withdrawal_in_naira_cannot_be_debited() {
        let f = fixture();
        let naira_request = Withdrawal::request(
            f.user_id,
            ngn(dec!(5000)),
            ngn(dec!(10)),
            IdempotencyKey::generate(),
        )
        .unwrap();

        let refused = naira_request.debit_via(
            PayoutRail::Stellar,
            &f.wallet,
            &f.settlement,
            &f.revenue,
            LedgerTransactionId::generate(),
            now(),
        );

        assert!(
            matches!(refused, Err(DomainError::CurrencyMismatch { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn enqueueing_stellar_yields_an_instruction_with_the_net_amount_and_the_key() {
        let f = usd_fixture();
        let (debited, tx) = stellar_debited(&f);
        let key = debited.idempotency_key();

        let (dispatched, instruction) = debited.enqueue_stellar(stellar_destination()).unwrap();

        assert_eq!(
            instruction.amount(),
            usd(dec!(50)),
            "the recipient gets the amount, not amount + fee"
        );
        assert_eq!(instruction.idempotency_key(), key);
        assert_eq!(instruction.debit_transaction_id(), tx.id());
        assert_eq!(instruction.destination(), &stellar_destination());
        assert_eq!(
            dispatched.destination(),
            &PayoutTarget::Stellar(stellar_destination())
        );
    }

    #[test]
    fn a_dispatched_stellar_withdrawal_settles_and_posts_the_debit() {
        let f = usd_fixture();
        let (debited, mut tx) = stellar_debited(&f);
        let (dispatched, _) = debited.enqueue_stellar(stellar_destination()).unwrap();

        let settled = dispatched.settle(&mut tx, "abc123", now()).unwrap();

        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(settled.provider_reference(), "abc123");
    }

    #[test]
    fn a_failed_stellar_withdrawal_is_made_good_the_same_way_as_a_bank_one() {
        let f = usd_fixture();
        let (debited, mut tx) = stellar_debited(&f);
        let (dispatched, _) = debited.enqueue_stellar(stellar_destination()).unwrap();

        let compensation = dispatched
            .fail(PayoutFailureReason::InvalidAccount)
            .compensate(&mut tx, now())
            .unwrap();

        assert_eq!(
            compensation,
            Compensation::Archived,
            "a pending debit is discarded, not reversed"
        );
        assert_eq!(tx.status(), TransactionStatus::Archived);
    }

    #[test]
    fn a_stored_stellar_instruction_in_naira_is_refused() {
        let refused = StellarPayoutInstruction::from_stored(
            IdempotencyKey::generate(),
            ngn(dec!(5000)),
            stellar_destination(),
            LedgerTransactionId::generate(),
        );
        assert!(matches!(refused, Err(DomainError::CurrencyMismatch { .. })));
    }
}

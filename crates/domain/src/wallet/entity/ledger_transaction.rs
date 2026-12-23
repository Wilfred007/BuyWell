//! The [`LedgerTransaction`] entity: a balanced set of ledger entries, and the
//! [`LedgerTransactionDraft`] builder that is the only way to make one.

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, IdempotencyKey, LedgerTransactionId, Money, UserId};

use crate::error::DomainError;
use crate::wallet::entity::LedgerEntry;
use crate::wallet::invariant::{currency_match, double_entry, scale_bound};
use crate::wallet::value_object::{
    EntryDirection, InitiatedVia, LedgerTransactionKind, TransactionStatus,
};

/// One atomic movement of money: a set of entries that balance.
///
/// **An unbalanced transaction is unconstructible.** Every field is private and
/// the only way in is [`LedgerTransactionDraft`], whose finishers run the
/// balance, currency, and scale invariants before a value exists. Code
/// downstream never has to ask whether a `LedgerTransaction` balances — holding
/// one is the proof.
///
/// Mutation is limited to the status lifecycle (`Pending → Posted | Archived`).
/// Entries are never added, removed, or edited after construction: a correction
/// is a compensating transaction built with [`reverse`](Self::reverse).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerTransaction {
    id: LedgerTransactionId,
    kind: LedgerTransactionKind,
    status: TransactionStatus,
    entries: Vec<LedgerEntry>,
    currency: Currency,
    idempotency_key: Option<IdempotencyKey>,
    initiated_by: Option<UserId>,
    initiated_via: InitiatedVia,
    reverses: Option<LedgerTransactionId>,
    description: String,
    created_at: DateTime<Utc>,
    posted_at: Option<DateTime<Utc>>,
}

/// The fields of a stored transaction, for rebuilding one from a database row.
///
/// A named struct rather than a ten-argument constructor: at the call site in
/// `infra` every field is visible, so two same-typed columns cannot be swapped
/// silently.
#[derive(Debug, Clone)]
pub struct StoredLedgerTransaction {
    /// The stored identifier.
    pub id: LedgerTransactionId,
    /// What the transaction represents.
    pub kind: LedgerTransactionKind,
    /// Where it sits in its lifecycle.
    pub status: TransactionStatus,
    /// Its legs, in insertion order.
    pub entries: Vec<LedgerEntry>,
    /// The originating request's idempotency key, if it had one.
    pub idempotency_key: Option<IdempotencyKey>,
    /// The acting user, if there was one.
    pub initiated_by: Option<UserId>,
    /// The channel it arrived through.
    pub initiated_via: InitiatedVia,
    /// The transaction this one compensates, if it is a reversal.
    pub reverses: Option<LedgerTransactionId>,
    /// The human-readable description shown in the journal.
    pub description: String,
    /// When the row was created.
    pub created_at: DateTime<Utc>,
    /// When it posted, if it has.
    pub posted_at: Option<DateTime<Utc>>,
}

impl LedgerTransaction {
    /// Rebuild a transaction from a stored row.
    ///
    /// The invariants are re-run rather than trusted. A row that no longer
    /// balances means the database has been tampered with or a migration went
    /// wrong, and the cheapest place to find out is on read — not after the
    /// number has been shown to a user.
    ///
    /// # Errors
    ///
    /// Any invariant failure, plus [`DomainError::InvalidStatusTransition`] if
    /// `posted_at` and `status` disagree (posted without a timestamp, or a
    /// timestamp without being posted).
    pub fn from_stored(stored: StoredLedgerTransaction) -> Result<Self, DomainError> {
        let currency = validate_entries(&stored.entries)?;
        if (stored.status == TransactionStatus::Posted) != stored.posted_at.is_some() {
            return Err(DomainError::InvalidStatusTransition);
        }
        Ok(Self {
            id: stored.id,
            kind: stored.kind,
            status: stored.status,
            entries: stored.entries,
            currency,
            idempotency_key: stored.idempotency_key,
            initiated_by: stored.initiated_by,
            initiated_via: stored.initiated_via,
            reverses: stored.reverses,
            description: stored.description,
            created_at: stored.created_at,
            posted_at: stored.posted_at,
        })
    }

    /// This transaction's identifier.
    pub fn id(&self) -> LedgerTransactionId {
        self.id
    }

    /// What this transaction represents.
    pub fn kind(&self) -> LedgerTransactionKind {
        self.kind
    }

    /// Where it sits in its lifecycle.
    pub fn status(&self) -> TransactionStatus {
        self.status
    }

    /// Its legs, in the order they were added.
    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// The single currency every leg is denominated in.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// The originating request's idempotency key, if it had one.
    pub fn idempotency_key(&self) -> Option<IdempotencyKey> {
        self.idempotency_key
    }

    /// The acting user, if there was one. `None` for webhook- and
    /// scheduler-driven movements.
    pub fn initiated_by(&self) -> Option<UserId> {
        self.initiated_by
    }

    /// The channel this transaction arrived through.
    pub fn initiated_via(&self) -> InitiatedVia {
        self.initiated_via
    }

    /// The transaction this one compensates, if it is a reversal.
    pub fn reverses(&self) -> Option<LedgerTransactionId> {
        self.reverses
    }

    /// The human-readable description shown in the journal.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// When this transaction was created.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }

    /// When it posted, if it has.
    pub fn posted_at(&self) -> Option<DateTime<Utc>> {
        self.posted_at
    }

    /// Whether its entries count toward posted balances.
    pub fn is_posted(&self) -> bool {
        self.status.counts_toward_balance()
    }

    /// The sum of the debit legs.
    ///
    /// # Errors
    ///
    /// None in practice — the legs were validated at construction — but the
    /// signature keeps the money arithmetic honest rather than unwrapping.
    pub fn total_debits(&self) -> Result<Money, DomainError> {
        Ok(double_entry::totals(&self.entries)?.0)
    }

    /// The sum of the credit legs. Equal to [`total_debits`](Self::total_debits)
    /// for every constructible transaction.
    ///
    /// # Errors
    ///
    /// As [`total_debits`](Self::total_debits).
    pub fn total_credits(&self) -> Result<Money, DomainError> {
        Ok(double_entry::totals(&self.entries)?.1)
    }

    /// The **raw** signed effect on one account: debits positive, credits
    /// negative, regardless of that account's normal balance.
    ///
    /// This is the quantity conservation is stated over. For the effect on a
    /// *balance* — which flips with the account's orientation — use
    /// [`LedgerAccount::signed_effect`](crate::wallet::entity::LedgerAccount::signed_effect)
    /// per entry instead.
    ///
    /// # Errors
    ///
    /// A money arithmetic failure, which the construction invariants make
    /// unreachable.
    pub fn raw_signed_effect_on(
        &self,
        account_id: kudicall_common::LedgerAccountId,
    ) -> Result<Money, DomainError> {
        let mut total = Money::zero(self.currency);
        for entry in self.entries.iter().filter(|e| e.account_id() == account_id) {
            total = match entry.direction() {
                EntryDirection::Debit => (total + entry.amount())?,
                EntryDirection::Credit => (total - entry.amount())?,
            };
        }
        Ok(total)
    }

    /// Post a pending transaction: the money has now really moved.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStatusTransition`] if it is not pending. Posting
    /// twice would be harmless here but is a symptom — the caller has lost track
    /// of the lifecycle, and the next thing they double-apply may be the entries.
    pub fn post(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.status != TransactionStatus::Pending {
            return Err(DomainError::InvalidStatusTransition);
        }
        self.status = TransactionStatus::Posted;
        self.posted_at = Some(now);
        Ok(())
    }

    /// Archive a pending transaction that will never post — the provider
    /// rejected it, or it expired.
    ///
    /// Archiving is for money that never left the building. Anything already
    /// posted is compensated with [`reverse`](Self::reverse) instead, so the
    /// journal keeps both the movement and its correction.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStatusTransition`] if it is not pending.
    pub fn archive(&mut self) -> Result<(), DomainError> {
        if self.status != TransactionStatus::Pending {
            return Err(DomainError::InvalidStatusTransition);
        }
        self.status = TransactionStatus::Archived;
        Ok(())
    }

    /// Begin a compensating transaction: every leg of this one, flipped.
    ///
    /// Returns a *draft* rather than a finished transaction so the caller
    /// supplies the new id, its own idempotency key, and the acting operator —
    /// a refund is initiated by someone, and that someone is rarely whoever
    /// initiated the original.
    ///
    /// Applying the result restores every affected account to the balance it
    /// held before the original: the compensation property in the ledger
    /// property suite asserts exactly this.
    ///
    /// # Errors
    ///
    /// [`DomainError::CannotReverseUnposted`] if this transaction is not posted.
    /// Money that never moved is archived, not compensated; compensating it
    /// would invent a movement that never happened.
    pub fn reverse(&self) -> Result<LedgerTransactionDraft, DomainError> {
        if self.status != TransactionStatus::Posted {
            return Err(DomainError::CannotReverseUnposted);
        }
        Ok(LedgerTransactionDraft {
            kind: LedgerTransactionKind::Reversal,
            entries: self.entries.iter().map(LedgerEntry::flipped).collect(),
            idempotency_key: None,
            initiated_by: self.initiated_by,
            initiated_via: self.initiated_via,
            reverses: Some(self.id),
            description: format!("reversal of {}", self.id),
        })
    }
}

/// The builder for a [`LedgerTransaction`], and the only way to construct one.
///
/// The invariants run in [`post`](Self::post) and [`pending`](Self::pending), so
/// an unbalanced or mixed-currency set fails there instead of becoming a value
/// that later code has to keep re-checking.
#[derive(Debug, Clone)]
pub struct LedgerTransactionDraft {
    kind: LedgerTransactionKind,
    entries: Vec<LedgerEntry>,
    idempotency_key: Option<IdempotencyKey>,
    initiated_by: Option<UserId>,
    initiated_via: InitiatedVia,
    reverses: Option<LedgerTransactionId>,
    description: String,
}

impl LedgerTransactionDraft {
    /// Start a draft of the given kind, arriving through `initiated_via`.
    pub fn new(kind: LedgerTransactionKind, initiated_via: InitiatedVia) -> Self {
        Self {
            kind,
            entries: Vec::new(),
            idempotency_key: None,
            initiated_by: None,
            initiated_via,
            reverses: None,
            description: String::new(),
        }
    }

    /// Add one leg.
    #[must_use]
    pub fn entry(mut self, entry: LedgerEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Add several legs.
    #[must_use]
    pub fn entries(mut self, entries: impl IntoIterator<Item = LedgerEntry>) -> Self {
        self.entries.extend(entries);
        self
    }

    /// Attach the originating request's idempotency key. Required on every
    /// money-mutating path; optional here because reversals and
    /// scheduler-driven movements carry their own, or none.
    #[must_use]
    pub fn idempotency_key(mut self, key: IdempotencyKey) -> Self {
        self.idempotency_key = Some(key);
        self
    }

    /// Record the acting user.
    #[must_use]
    pub fn initiated_by(mut self, user_id: UserId) -> Self {
        self.initiated_by = Some(user_id);
        self
    }

    /// Set the journal description.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Finish as a **posted** transaction: the money has moved.
    ///
    /// # Errors
    ///
    /// Any of the construction invariants: [`DomainError::TooFewEntries`],
    /// [`DomainError::UnbalancedTransaction`], [`DomainError::CurrencyMismatch`],
    /// [`DomainError::NonPositiveEntryAmount`],
    /// [`DomainError::MoneyScaleExceeded`].
    pub fn post(
        self,
        id: LedgerTransactionId,
        now: DateTime<Utc>,
    ) -> Result<LedgerTransaction, DomainError> {
        self.finish(id, TransactionStatus::Posted, now)
    }

    /// Finish as a **pending** transaction: recorded, but the money has not
    /// moved yet. A withdrawal is pending until the provider settles it.
    ///
    /// # Errors
    ///
    /// As [`post`](Self::post).
    pub fn pending(
        self,
        id: LedgerTransactionId,
        now: DateTime<Utc>,
    ) -> Result<LedgerTransaction, DomainError> {
        self.finish(id, TransactionStatus::Pending, now)
    }

    fn finish(
        self,
        id: LedgerTransactionId,
        status: TransactionStatus,
        now: DateTime<Utc>,
    ) -> Result<LedgerTransaction, DomainError> {
        let currency = validate_entries(&self.entries)?;
        Ok(LedgerTransaction {
            id,
            kind: self.kind,
            status,
            entries: self.entries,
            currency,
            idempotency_key: self.idempotency_key,
            initiated_by: self.initiated_by,
            initiated_via: self.initiated_via,
            reverses: self.reverses,
            description: self.description,
            created_at: now,
            posted_at: match status {
                TransactionStatus::Posted => Some(now),
                TransactionStatus::Pending | TransactionStatus::Archived => None,
            },
        })
    }
}

/// Run every construction invariant over `entries` and return their currency.
///
/// Order matters for the error the caller sees: currency first (a mixed-currency
/// set has no meaningful debit/credit sum), then scale and positivity, then
/// balance.
fn validate_entries(entries: &[LedgerEntry]) -> Result<Currency, DomainError> {
    if entries.len() < double_entry::MIN_ENTRIES {
        return Err(DomainError::TooFewEntries);
    }
    let currency = currency_match::common_currency(entries)?;
    scale_bound::check(entries)?;
    double_entry::check(entries)?;
    Ok(currency)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::entity::LedgerAccount;
    use crate::wallet::value_object::LedgerAccountKind;
    use kudicall_common::{LedgerAccountId, UserId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    fn balanced_draft(from: &LedgerAccount, to: &LedgerAccount) -> LedgerTransactionDraft {
        LedgerTransactionDraft::new(LedgerTransactionKind::Transfer, InitiatedVia::Api)
            .entry(LedgerEntry::debit(from, ngn(dec!(500.00))).unwrap())
            .entry(LedgerEntry::credit(to, ngn(dec!(500.00))).unwrap())
            .description("test transfer")
    }

    #[test]
    fn a_balanced_draft_posts() {
        let (from, to) = (wallet(), wallet());
        let id = LedgerTransactionId::generate();
        let tx = balanced_draft(&from, &to).post(id, now()).unwrap();

        assert_eq!(tx.id(), id);
        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(tx.posted_at(), Some(now()));
        assert_eq!(tx.created_at(), now());
        assert_eq!(tx.currency(), Currency::Ngn);
        assert_eq!(tx.entries().len(), 2);
        assert!(tx.is_posted());
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
    }

    #[test]
    fn a_pending_transaction_has_no_posted_timestamp() {
        let (from, to) = (wallet(), wallet());
        let tx = balanced_draft(&from, &to)
            .pending(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(tx.status(), TransactionStatus::Pending);
        assert_eq!(tx.posted_at(), None);
        assert!(!tx.is_posted());
    }

    #[test]
    fn an_unbalanced_draft_cannot_become_a_transaction() {
        let (from, to) = (wallet(), wallet());
        let err = LedgerTransactionDraft::new(LedgerTransactionKind::Transfer, InitiatedVia::Api)
            .entry(LedgerEntry::debit(&from, ngn(dec!(500.00))).unwrap())
            .entry(LedgerEntry::credit(&to, ngn(dec!(499.99))).unwrap())
            .post(LedgerTransactionId::generate(), now())
            .unwrap_err();
        assert_eq!(
            err,
            DomainError::UnbalancedTransaction {
                debits: ngn(dec!(500.00)),
                credits: ngn(dec!(499.99)),
            }
        );
    }

    #[test]
    fn a_one_legged_draft_is_rejected() {
        let from = wallet();
        let err =
            LedgerTransactionDraft::new(LedgerTransactionKind::Funding, InitiatedVia::Webhook)
                .entry(LedgerEntry::debit(&from, ngn(dec!(500.00))).unwrap())
                .post(LedgerTransactionId::generate(), now())
                .unwrap_err();
        assert_eq!(err, DomainError::TooFewEntries);
    }

    #[test]
    fn a_mixed_currency_draft_is_rejected_as_a_currency_mismatch_not_an_imbalance() {
        let ngn_account = wallet();
        let usd_account = LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Usd,
        );
        let err = LedgerTransactionDraft::new(LedgerTransactionKind::Transfer, InitiatedVia::Api)
            .entry(LedgerEntry::debit(&ngn_account, ngn(dec!(500.00))).unwrap())
            .entry(
                LedgerEntry::credit(
                    &usd_account,
                    Money::new(dec!(500.00), Currency::Usd).unwrap(),
                )
                .unwrap(),
            )
            .post(LedgerTransactionId::generate(), now())
            .unwrap_err();
        assert_eq!(
            err,
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }

    #[test]
    fn audit_fields_survive_construction() {
        let (from, to) = (wallet(), wallet());
        let actor = UserId::generate();
        let key = IdempotencyKey::generate();
        let tx = balanced_draft(&from, &to)
            .initiated_by(actor)
            .idempotency_key(key)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        assert_eq!(tx.initiated_by(), Some(actor));
        assert_eq!(tx.idempotency_key(), Some(key));
        assert_eq!(tx.initiated_via(), InitiatedVia::Api);
        assert_eq!(tx.kind(), LedgerTransactionKind::Transfer);
        assert_eq!(tx.description(), "test transfer");
        assert_eq!(tx.reverses(), None);
    }

    #[test]
    fn raw_effect_is_debit_positive_regardless_of_orientation() {
        let (from, to) = (wallet(), wallet());
        let tx = balanced_draft(&from, &to)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        assert_eq!(
            tx.raw_signed_effect_on(from.id()).unwrap(),
            ngn(dec!(500.00))
        );
        assert_eq!(
            tx.raw_signed_effect_on(to.id()).unwrap(),
            ngn(dec!(-500.00))
        );
        // An account not party to the transaction is unaffected.
        assert_eq!(
            tx.raw_signed_effect_on(LedgerAccountId::generate())
                .unwrap(),
            Money::zero(Currency::Ngn)
        );
    }

    #[test]
    fn raw_effects_sum_to_zero_across_a_three_leg_purchase() {
        let buyer = wallet();
        let escrow = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::Escrow,
            Currency::Ngn,
        )
        .unwrap();
        let revenue = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PlatformRevenue,
            Currency::Ngn,
        )
        .unwrap();

        let tx = LedgerTransactionDraft::new(LedgerTransactionKind::Purchase, InitiatedVia::Api)
            .entry(LedgerEntry::debit(&buyer, ngn(dec!(5000.00))).unwrap())
            .entry(LedgerEntry::credit(&escrow, ngn(dec!(4750.00))).unwrap())
            .entry(LedgerEntry::credit(&revenue, ngn(dec!(250.00))).unwrap())
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        let total = ((tx.raw_signed_effect_on(buyer.id()).unwrap()
            + tx.raw_signed_effect_on(escrow.id()).unwrap())
        .unwrap()
            + tx.raw_signed_effect_on(revenue.id()).unwrap())
        .unwrap();
        assert_eq!(total, Money::zero(Currency::Ngn));
    }

    #[test]
    fn a_pending_transaction_posts_once_and_only_once() {
        let (from, to) = (wallet(), wallet());
        let mut tx = balanced_draft(&from, &to)
            .pending(LedgerTransactionId::generate(), now())
            .unwrap();

        assert!(tx.post(now()).is_ok());
        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(
            tx.post(now()).unwrap_err(),
            DomainError::InvalidStatusTransition
        );
    }

    #[test]
    fn a_posted_transaction_cannot_be_archived() {
        let (from, to) = (wallet(), wallet());
        let mut tx = balanced_draft(&from, &to)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(
            tx.archive().unwrap_err(),
            DomainError::InvalidStatusTransition
        );
    }

    #[test]
    fn a_pending_transaction_archives_without_a_posted_timestamp() {
        let (from, to) = (wallet(), wallet());
        let mut tx = balanced_draft(&from, &to)
            .pending(LedgerTransactionId::generate(), now())
            .unwrap();
        assert!(tx.archive().is_ok());
        assert_eq!(tx.status(), TransactionStatus::Archived);
        assert_eq!(tx.posted_at(), None);
    }

    #[test]
    fn reversing_flips_every_leg_and_links_back() {
        let (from, to) = (wallet(), wallet());
        let original = balanced_draft(&from, &to)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        let reversal = original
            .reverse()
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        assert_eq!(reversal.kind(), LedgerTransactionKind::Reversal);
        assert_eq!(reversal.reverses(), Some(original.id()));
        assert_eq!(reversal.entries().len(), original.entries().len());
        // Every raw effect is the exact negation of the original's.
        for account in [from.id(), to.id()] {
            let before = original.raw_signed_effect_on(account).unwrap();
            let after = reversal.raw_signed_effect_on(account).unwrap();
            assert_eq!((before + after).unwrap(), Money::zero(Currency::Ngn));
        }
    }

    #[test]
    fn a_reversal_carries_its_own_idempotency_key_not_the_originals() {
        let (from, to) = (wallet(), wallet());
        let original = balanced_draft(&from, &to)
            .idempotency_key(IdempotencyKey::generate())
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        let bare = original
            .reverse()
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(bare.idempotency_key(), None);

        let refund_key = IdempotencyKey::generate();
        let keyed = original
            .reverse()
            .unwrap()
            .idempotency_key(refund_key)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(keyed.idempotency_key(), Some(refund_key));
    }

    #[test]
    fn a_pending_transaction_cannot_be_reversed() {
        let (from, to) = (wallet(), wallet());
        let tx = balanced_draft(&from, &to)
            .pending(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(
            tx.reverse().unwrap_err(),
            DomainError::CannotReverseUnposted
        );
    }

    #[test]
    fn an_archived_transaction_cannot_be_reversed() {
        let (from, to) = (wallet(), wallet());
        let mut tx = balanced_draft(&from, &to)
            .pending(LedgerTransactionId::generate(), now())
            .unwrap();
        tx.archive().unwrap();
        assert_eq!(
            tx.reverse().unwrap_err(),
            DomainError::CannotReverseUnposted
        );
    }

    #[test]
    fn from_stored_rebuilds_and_revalidates() {
        let (from, to) = (wallet(), wallet());
        let original = balanced_draft(&from, &to)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        let rebuilt = LedgerTransaction::from_stored(StoredLedgerTransaction {
            id: original.id(),
            kind: original.kind(),
            status: original.status(),
            entries: original.entries().to_vec(),
            idempotency_key: original.idempotency_key(),
            initiated_by: original.initiated_by(),
            initiated_via: original.initiated_via(),
            reverses: original.reverses(),
            description: original.description().to_owned(),
            created_at: original.created_at(),
            posted_at: original.posted_at(),
        })
        .unwrap();
        assert_eq!(rebuilt, original);
    }

    #[test]
    fn from_stored_rejects_an_unbalanced_row() {
        // A row that no longer balances means tampering or a bad migration.
        // Finding out on read is far cheaper than after the number is shown.
        let (from, to) = (wallet(), wallet());
        let err = LedgerTransaction::from_stored(StoredLedgerTransaction {
            id: LedgerTransactionId::generate(),
            kind: LedgerTransactionKind::Transfer,
            status: TransactionStatus::Posted,
            entries: vec![
                LedgerEntry::debit(&from, ngn(dec!(500.00))).unwrap(),
                LedgerEntry::credit(&to, ngn(dec!(400.00))).unwrap(),
            ],
            idempotency_key: None,
            initiated_by: None,
            initiated_via: InitiatedVia::Api,
            reverses: None,
            description: String::new(),
            created_at: now(),
            posted_at: Some(now()),
        })
        .unwrap_err();
        assert!(matches!(err, DomainError::UnbalancedTransaction { .. }));
    }

    #[test]
    fn from_stored_rejects_a_status_that_disagrees_with_its_timestamp() {
        let (from, to) = (wallet(), wallet());
        let entries = vec![
            LedgerEntry::debit(&from, ngn(dec!(500.00))).unwrap(),
            LedgerEntry::credit(&to, ngn(dec!(500.00))).unwrap(),
        ];
        let stored = |status, posted_at| StoredLedgerTransaction {
            id: LedgerTransactionId::generate(),
            kind: LedgerTransactionKind::Transfer,
            status,
            entries: entries.clone(),
            idempotency_key: None,
            initiated_by: None,
            initiated_via: InitiatedVia::Api,
            reverses: None,
            description: String::new(),
            created_at: now(),
            posted_at,
        };

        // Posted with no timestamp.
        assert_eq!(
            LedgerTransaction::from_stored(stored(TransactionStatus::Posted, None)).unwrap_err(),
            DomainError::InvalidStatusTransition
        );
        // Pending with one.
        assert_eq!(
            LedgerTransaction::from_stored(stored(TransactionStatus::Pending, Some(now())))
                .unwrap_err(),
            DomainError::InvalidStatusTransition
        );
    }
}

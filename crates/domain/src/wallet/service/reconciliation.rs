//! Reconciliation mismatch classification (P9-03).
//!
//! Matches a payment provider's record of a transaction against our own
//! ledger's record of the same transaction and decides what, if anything, is
//! wrong — the five classes from the architecture reference §4.7. Pure
//! decision logic: no I/O, no knowledge of Paystack's or Monnify's wire
//! formats. `app` fetches from the provider and the ledger and normalizes
//! each into a [`ProviderRecord`]/[`LedgerRecord`] before calling in here.

use chrono::{DateTime, Duration, Utc};
use kudicall_common::{LedgerTransactionId, Money};

use crate::wallet::value_object::TransactionStatus;

/// A provider's settlement state for one transaction, normalized away from
/// Paystack's `success`/`failed`/`abandoned` or Monnify's
/// `SUCCESS`/`PENDING`/`FAILED` (and whatever a third provider calls the same
/// three ideas tomorrow) — classification only ever needs to know which of
/// these buckets a raw provider status falls into. Each infra adapter owns
/// its own mapping into this type; `domain` never parses a provider's JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderStatus {
    /// The money moved for real.
    Settled,
    /// The provider is still working on it.
    Pending,
    /// The provider will never complete it.
    Failed,
}

/// What the provider reports for one transaction or disbursement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderRecord {
    /// The provider's own settlement state.
    pub status: ProviderStatus,
    /// What the provider says moved.
    pub amount: Money,
}

/// What our own ledger records for the same transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerRecord {
    /// The transaction being reconciled.
    pub transaction_id: LedgerTransactionId,
    /// Where it sits in its lifecycle.
    pub status: TransactionStatus,
    /// What the ledger says moved.
    pub amount: Money,
    /// When the transaction was written. Only load-bearing for a `pending`
    /// transaction the provider has no record of — it is what
    /// [`STUCK_PENDING_AFTER`] is measured against.
    pub created_at: DateTime<Utc>,
}

/// How urgently a [`Mismatch`] needs a human, per the architecture
/// reference's own table (§4.7).
///
/// Ordered `Medium < High < Critical` so a caller can compare severities
/// (e.g. "page only at High or above") without matching on the class list by
/// hand and risking a new class silently falling through unranked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Usually a missed webhook. Auto-heals once the webhook redelivers or a
    /// later reconciliation pass sees the provider catch up; still worth
    /// surfacing in case it doesn't.
    Medium,
    /// A stuck outbox message or a lost dispatch — money is reserved
    /// (`pending`) and going nowhere.
    High,
    /// Money moved and was never recorded, was recorded and never moved, or
    /// the two sides disagree on how much. Always page.
    Critical,
}

/// One of the five reconciliation mismatch classes (architecture reference
/// §4.7), each carrying a fixed [`Severity`] — a class can never be
/// constructed with the wrong one, so a caller cannot accidentally under-page
/// a critical mismatch by mis-ranking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// In the provider, not in the ledger: we were charged or credited and
    /// never recorded it.
    MissingFromLedger,
    /// In the ledger as `posted`, not in the provider: we recorded a
    /// settlement that never happened.
    MissingFromProvider,
    /// Both sides have the transaction, but the amounts disagree — rounding,
    /// truncation, or fee misattribution.
    AmountMismatch {
        /// What the ledger says moved.
        ledger: Money,
        /// What the provider says moved.
        provider: Money,
    },
    /// In the ledger as `pending` for more than [`STUCK_PENDING_AFTER`],
    /// still absent from the provider.
    StuckPending,
    /// Both sides have the transaction and the amounts agree, but the
    /// statuses disagree.
    StatusMismatch {
        /// The ledger's status.
        ledger: TransactionStatus,
        /// The provider's status.
        provider: ProviderStatus,
    },
}

impl Mismatch {
    /// The severity this class always carries.
    pub const fn severity(&self) -> Severity {
        match self {
            Mismatch::MissingFromLedger
            | Mismatch::MissingFromProvider
            | Mismatch::AmountMismatch { .. } => Severity::Critical,
            Mismatch::StuckPending => Severity::High,
            Mismatch::StatusMismatch { .. } => Severity::Medium,
        }
    }
}

/// How long a `pending` transaction may go without a provider record before
/// it counts as [`Mismatch::StuckPending`] rather than merely "still in
/// flight" — the architecture reference's own "> 24h" (§4.7).
pub const STUCK_PENDING_AFTER: Duration = Duration::hours(24);

/// Compare one provider record against the ledger's record of the same
/// transaction (matched beforehand by `app` on `external_ref`) and classify
/// the disagreement, if any.
///
/// `None` means the two sides agree, or agree closely enough that there is
/// nothing to report yet (a fresh `pending` transaction with no provider
/// record, still inside the grace window). Neither argument is optional in
/// isolation for the same reason: a transaction the ledger has never heard
/// of is `ledger: None`; one the provider fetch genuinely does not list
/// (never one the fetch merely *failed* to check — `app` must not call this
/// for a fetch that itself errored) is `provider: None`.
pub fn classify(
    ledger: Option<&LedgerRecord>,
    provider: Option<&ProviderRecord>,
    now: DateTime<Utc>,
) -> Option<Mismatch> {
    match (ledger, provider) {
        (None, None) => None,
        (None, Some(_)) => Some(Mismatch::MissingFromLedger),
        (Some(l), None) => match l.status {
            TransactionStatus::Posted => Some(Mismatch::MissingFromProvider),
            TransactionStatus::Pending if now - l.created_at >= STUCK_PENDING_AFTER => {
                Some(Mismatch::StuckPending)
            }
            // Pending, still inside the grace window (nothing wrong yet), or
            // Archived (never happened, so the provider having nothing is
            // correct, not a mismatch).
            TransactionStatus::Pending | TransactionStatus::Archived => None,
        },
        (Some(l), Some(p)) => {
            if l.amount != p.amount {
                Some(Mismatch::AmountMismatch {
                    ledger: l.amount,
                    provider: p.amount,
                })
            } else if !statuses_agree(l.status, p.status) {
                Some(Mismatch::StatusMismatch {
                    ledger: l.status,
                    provider: p.status,
                })
            } else {
                None
            }
        }
    }
}

/// Whether a ledger status and a provider status describe the same real
/// state. The only three pairings that do.
fn statuses_agree(ledger: TransactionStatus, provider: ProviderStatus) -> bool {
    matches!(
        (ledger, provider),
        (TransactionStatus::Posted, ProviderStatus::Settled)
            | (TransactionStatus::Pending, ProviderStatus::Pending)
            | (TransactionStatus::Archived, ProviderStatus::Failed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn ledger(
        status: TransactionStatus,
        amount: rust_decimal::Decimal,
        age: Duration,
    ) -> LedgerRecord {
        LedgerRecord {
            transaction_id: LedgerTransactionId::generate(),
            status,
            amount: naira(amount),
            created_at: now() - age,
        }
    }

    fn provider(status: ProviderStatus, amount: rust_decimal::Decimal) -> ProviderRecord {
        ProviderRecord {
            status,
            amount: naira(amount),
        }
    }

    #[test]
    fn nothing_on_either_side_is_not_this_functions_problem() {
        assert_eq!(classify(None, None, now()), None);
    }

    #[test]
    fn in_provider_not_in_ledger_is_missing_from_ledger_and_critical() {
        let p = provider(ProviderStatus::Settled, dec!(1000));
        let found = classify(None, Some(&p), now()).unwrap();
        assert_eq!(found, Mismatch::MissingFromLedger);
        assert_eq!(found.severity(), Severity::Critical);
    }

    #[test]
    fn posted_in_ledger_absent_from_provider_is_missing_from_provider_and_critical() {
        let l = ledger(TransactionStatus::Posted, dec!(1000), Duration::hours(1));
        let found = classify(Some(&l), None, now()).unwrap();
        assert_eq!(found, Mismatch::MissingFromProvider);
        assert_eq!(found.severity(), Severity::Critical);
    }

    #[test]
    fn archived_in_ledger_absent_from_provider_is_not_a_mismatch() {
        // Archived means it never happened — the provider having nothing is
        // the correct state, not a gap.
        let l = ledger(TransactionStatus::Archived, dec!(1000), Duration::days(3));
        assert_eq!(classify(Some(&l), None, now()), None);
    }

    #[test]
    fn a_fresh_pending_transaction_absent_from_the_provider_is_not_yet_a_mismatch() {
        let l = ledger(TransactionStatus::Pending, dec!(1000), Duration::hours(1));
        assert_eq!(classify(Some(&l), None, now()), None);
    }

    #[test]
    fn a_pending_transaction_stuck_past_the_threshold_is_stuck_pending_and_high() {
        let l = ledger(TransactionStatus::Pending, dec!(1000), STUCK_PENDING_AFTER);
        let found = classify(Some(&l), None, now()).unwrap();
        assert_eq!(found, Mismatch::StuckPending);
        assert_eq!(found.severity(), Severity::High);
    }

    #[test]
    fn just_under_the_stuck_threshold_is_not_yet_a_mismatch() {
        let l = ledger(
            TransactionStatus::Pending,
            dec!(1000),
            STUCK_PENDING_AFTER - Duration::minutes(1),
        );
        assert_eq!(classify(Some(&l), None, now()), None);
    }

    #[test]
    fn matching_amount_and_agreeing_status_is_healthy() {
        let l = ledger(TransactionStatus::Posted, dec!(1000), Duration::hours(1));
        let p = provider(ProviderStatus::Settled, dec!(1000));
        assert_eq!(classify(Some(&l), Some(&p), now()), None);

        let l = ledger(TransactionStatus::Pending, dec!(1000), Duration::hours(1));
        let p = provider(ProviderStatus::Pending, dec!(1000));
        assert_eq!(classify(Some(&l), Some(&p), now()), None);

        let l = ledger(TransactionStatus::Archived, dec!(1000), Duration::hours(1));
        let p = provider(ProviderStatus::Failed, dec!(1000));
        assert_eq!(classify(Some(&l), Some(&p), now()), None);
    }

    #[test]
    fn a_differing_amount_is_reported_even_if_the_status_also_disagrees() {
        // Amount takes priority: it is the more actionable finding, and a
        // caller fixing an amount problem does not also need a separate
        // status ticket for the same root cause.
        let l = ledger(TransactionStatus::Pending, dec!(1000), Duration::hours(1));
        let p = provider(ProviderStatus::Settled, dec!(999));
        let found = classify(Some(&l), Some(&p), now()).unwrap();
        assert_eq!(
            found,
            Mismatch::AmountMismatch {
                ledger: naira(dec!(1000)),
                provider: naira(dec!(999)),
            }
        );
        assert_eq!(found.severity(), Severity::Critical);
    }

    #[test]
    fn a_missed_webhook_is_a_status_mismatch_and_medium() {
        // The textbook case: provider settled, our webhook never arrived, so
        // the ledger is still pending.
        let l = ledger(TransactionStatus::Pending, dec!(1000), Duration::hours(1));
        let p = provider(ProviderStatus::Settled, dec!(1000));
        let found = classify(Some(&l), Some(&p), now()).unwrap();
        assert_eq!(
            found,
            Mismatch::StatusMismatch {
                ledger: TransactionStatus::Pending,
                provider: ProviderStatus::Settled,
            }
        );
        assert_eq!(found.severity(), Severity::Medium);
    }

    #[test]
    fn severities_are_ordered_critical_highest() {
        assert!(Severity::Critical > Severity::High);
        assert!(Severity::High > Severity::Medium);
    }
}

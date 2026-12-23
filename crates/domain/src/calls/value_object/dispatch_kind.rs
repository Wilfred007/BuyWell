//! The [`DispatchKind`] value object: which of the calls domain's three live
//! dispatch mechanisms a call uses, per
//! `artifacts/specs/2026-08-18-phase14-calls-slice.md` §2's traced call
//! graph. `Routed` is a marker, not a payload — see `calls/mod.rs`'s doc
//! comment for why (no FK from `calls` to `routing_sessions`).
//!
//! `BulkDispatchCandidate`/`BulkDispatchState` were `[Unverified]` when
//! sub-step A wrote this module. Sub-step B1 read
//! `crates/legacy/src/services/call/bulk_dispatch.rs` in full and corrected
//! the shape — see `artifacts/plans/2026-08-19-phase14-b1-app-calls.md`
//! "Finding 1" for the full citation trail. `DispatchKind::StoreFanout` also
//! gained a `callee_user_id` field it was missing — see that plan's
//! "Finding 2".

use chrono::{DateTime, Utc};
use kudicall_common::{KeywordId, StoreId, UserId};
use rust_decimal::Decimal;

/// How a call's destination is dispatched. Mirrors `calls.id_type`'s four
/// live values (`callee_id`, `store_id`, `category_id`, `keyword_id`).
#[derive(Debug, Clone, PartialEq)]
pub enum DispatchKind {
    /// Ring one known user directly. `calls.callee_user_id`.
    Direct {
        /// Who is being called.
        callee_user_id: UserId,
    },
    /// Ring every team member of a store simultaneously, no ranking. One
    /// `Call` row exists per resolved recipient, all sharing a `channel_id`
    /// — `callee_user_id` is *this row's* recipient, not the whole team
    /// (`control::mark_accepted`/`mark_declined` scope every mutation to one
    /// `(channel_id, callee_id)` pair; see this plan's "Finding 2").
    StoreFanout {
        /// The store whose team is being rung.
        store_id: StoreId,
        /// This row's recipient (one of the store's team members).
        callee_user_id: UserId,
    },
    /// A direct category/keyword call, dispatched immediately against a
    /// ranked candidate pool embedded on the call itself (no
    /// `routing_sessions`/`vendor_queue` involvement — spec §2 item 3).
    Bulk {
        /// Which target this bulk dispatch is against.
        target: BulkTarget,
        /// The embedded ranking/attempt state.
        state: BulkDispatchState,
    },
    /// A category/keyword call that went through the batch-preview flow
    /// first (`POST /v1/calls/batch-candidates`). No payload: correlates to
    /// its `RoutingSession` via the shared `channel_id`, not an embedded id.
    Routed,
}

/// What a [`DispatchKind::Bulk`] or a `RoutingSession` is dispatching
/// against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkTarget {
    /// A catalog category. Plain `i32`, not a typed id — see this field's
    /// original doc note (memory `kudicall-keyword-listing-defect`): do not
    /// assume it is stable identity beyond a single read.
    Category(i32),
    /// A catalog keyword.
    Keyword(KeywordId),
}

/// How one bulk-dispatch candidate's ring attempt concluded. Mirrors
/// `bulk_dispatch.rs`'s literal `AttemptRecord.outcome` strings exactly
/// (`:767` accepted, `:774` declined, `:761` timeout, `:805` cancelled) —
/// **not** [`crate::calls::value_object::VendorQueueStatus`], which models a
/// different mechanism's different, larger, in-flight vocabulary and has no
/// `Cancelled` equivalent at all (see this plan's "Finding 1").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkDispatchOutcome {
    /// A team member of this store accepted — terminal for the whole
    /// dispatch, not just this candidate.
    Accepted,
    /// This store declined.
    Declined,
    /// No response within the ring window.
    TimedOut,
    /// The caller hung up while this candidate was ringing.
    Cancelled,
}

impl BulkDispatchOutcome {
    /// The stable text form persisted in `attempt_history[].outcome`.
    pub fn as_str(&self) -> &'static str {
        match self {
            BulkDispatchOutcome::Accepted => "accepted",
            BulkDispatchOutcome::Declined => "declined",
            BulkDispatchOutcome::TimedOut => "timeout",
            BulkDispatchOutcome::Cancelled => "cancelled",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "accepted" => Some(BulkDispatchOutcome::Accepted),
            "declined" => Some(BulkDispatchOutcome::Declined),
            "timeout" => Some(BulkDispatchOutcome::TimedOut),
            "cancelled" => Some(BulkDispatchOutcome::Cancelled),
            _ => None,
        }
    }
}

/// One candidate in a [`DispatchKind::Bulk`]'s ranked queue. Mirrors
/// `bulk_dispatch.rs::DispatchQueueEntry` (the ranking snapshot) plus, once
/// settled, `AttemptRecord` (the outcome) — collapsed into one struct since
/// both describe the same candidate at different points in its lifecycle.
#[derive(Debug, Clone, PartialEq)]
pub struct BulkDispatchCandidate {
    /// The store being tried.
    pub store_id: StoreId,
    /// Everyone at this store who gets rung if this candidate's turn comes
    /// (owner + active team members, resolved once at ranking time).
    pub user_ids: Vec<UserId>,
    /// This candidate's ranking score at build time (`DispatchQueueEntry.
    /// relevance_score`) — a ranking-transparency figure, not money;
    /// `Decimal` per this project's `f64`-ban applying project-wide, not
    /// just to money (matches `VendorQueueAttempt::rating_score`'s
    /// precedent).
    pub relevance_score: Decimal,
    /// How this candidate's ring attempt concluded. `None` while not yet
    /// reached or currently in-flight.
    pub outcome: Option<BulkDispatchOutcome>,
    /// When this candidate started ringing.
    pub ring_started_at: Option<DateTime<Utc>>,
    /// When this candidate's ring ended (outcome settled).
    pub ring_ended_at: Option<DateTime<Utc>>,
}

/// The embedded dispatch state for a [`DispatchKind::Bulk`] call. Mirrors
/// `calls.dispatch_queue` (the fixed-order `queue`, written once) +
/// `calls.current_attempt_index` (the cursor) — `calls.attempt_history` is
/// not a separate field here because every candidate already carries its own
/// settled outcome once tried; nothing is lost by not keeping a second,
/// derivable list.
#[derive(Debug, Clone, PartialEq)]
pub struct BulkDispatchState {
    /// The full ranked candidate list, in ring order. Fixed once built —
    /// never reordered or pruned.
    pub queue: Vec<BulkDispatchCandidate>,
    /// Index into `queue` of the candidate currently being tried (or about
    /// to be, if dispatch has not started).
    pub current_attempt_index: u32,
}

impl BulkDispatchState {
    /// The candidate currently being tried (or about to be), if the queue
    /// is not exhausted.
    pub fn current(&self) -> Option<&BulkDispatchCandidate> {
        self.queue.get(self.current_attempt_index as usize)
    }

    /// Stamp the current candidate's ring-start time. A no-op if the queue
    /// is already exhausted.
    pub fn mark_current_ringing(&mut self, now: DateTime<Utc>) {
        if let Some(candidate) = self.queue.get_mut(self.current_attempt_index as usize) {
            candidate.ring_started_at = Some(now);
        }
    }

    /// Record `outcome` for the current candidate and advance the cursor by
    /// one. Callers must call this at most once per settled attempt — a
    /// second call for the same attempt double-advances the cursor.
    pub fn record_outcome(&mut self, outcome: BulkDispatchOutcome, now: DateTime<Utc>) {
        if let Some(candidate) = self.queue.get_mut(self.current_attempt_index as usize) {
            candidate.outcome = Some(outcome);
            candidate.ring_ended_at = Some(now);
        }
        self.current_attempt_index += 1;
    }

    /// Whether every candidate has been tried with no acceptance.
    pub fn is_exhausted(&self) -> bool {
        self.current_attempt_index as usize >= self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::StoreId;
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn candidate(store_id: StoreId) -> BulkDispatchCandidate {
        BulkDispatchCandidate {
            store_id,
            user_ids: vec![UserId::generate()],
            relevance_score: dec!(0.75),
            outcome: None,
            ring_started_at: None,
            ring_ended_at: None,
        }
    }

    #[test]
    fn bulk_target_variants_are_distinct() {
        assert_ne!(BulkTarget::Category(1), BulkTarget::Category(2));
        assert_ne!(
            BulkTarget::Keyword(KeywordId::generate()),
            BulkTarget::Keyword(KeywordId::generate())
        );
    }

    #[test]
    fn bulk_dispatch_outcome_round_trips_through_text() {
        for o in [
            BulkDispatchOutcome::Accepted,
            BulkDispatchOutcome::Declined,
            BulkDispatchOutcome::TimedOut,
            BulkDispatchOutcome::Cancelled,
        ] {
            assert_eq!(BulkDispatchOutcome::parse(o.as_str()), Some(o));
        }
        assert_eq!(BulkDispatchOutcome::parse("???"), None);
    }

    #[test]
    fn dispatch_kind_store_fanout_carries_the_store_and_this_rows_callee() {
        let store_id = StoreId::generate();
        let callee_user_id = UserId::generate();
        let kind = DispatchKind::StoreFanout {
            store_id,
            callee_user_id,
        };
        match kind {
            DispatchKind::StoreFanout {
                store_id: s,
                callee_user_id: c,
            } => {
                assert_eq!(s, store_id);
                assert_eq!(c, callee_user_id);
            }
            _ => panic!("expected StoreFanout"),
        }
    }

    #[test]
    fn dispatch_kind_routed_carries_no_payload() {
        assert_eq!(DispatchKind::Routed, DispatchKind::Routed);
    }

    #[test]
    fn current_is_none_once_exhausted() {
        let state = BulkDispatchState {
            queue: vec![candidate(StoreId::generate())],
            current_attempt_index: 1,
        };
        assert!(state.current().is_none());
        assert!(state.is_exhausted());
    }

    #[test]
    fn record_outcome_settles_the_current_candidate_and_advances_the_cursor() {
        let mut state = BulkDispatchState {
            queue: vec![
                candidate(StoreId::generate()),
                candidate(StoreId::generate()),
            ],
            current_attempt_index: 0,
        };
        state.mark_current_ringing(now());
        state.record_outcome(BulkDispatchOutcome::Declined, now());

        assert_eq!(state.current_attempt_index, 1);
        assert_eq!(state.queue[0].outcome, Some(BulkDispatchOutcome::Declined));
        assert_eq!(state.queue[0].ring_started_at, Some(now()));
        assert_eq!(state.queue[0].ring_ended_at, Some(now()));
        assert!(!state.is_exhausted());
        assert_eq!(state.current().unwrap().store_id, state.queue[1].store_id);
    }

    #[test]
    fn a_fresh_queue_is_not_exhausted() {
        let state = BulkDispatchState {
            queue: vec![candidate(StoreId::generate())],
            current_attempt_index: 0,
        };
        assert!(!state.is_exhausted());
    }
}

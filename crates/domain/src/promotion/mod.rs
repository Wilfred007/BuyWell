//! The promotion bounded context: an append-only activity log and the
//! leaderboard computed over it, for a time-boxed engagement promotion.
//!
//! Distinct from [`crate::rewards`] (the loyalty-points ledger — a
//! different unit, redeemable for naira): this context tracks nothing
//! redeemable. It only measures and ranks activity so an operator can
//! decide, off-platform, who to pay — no code path in this context ever
//! moves money.
//!
//! **Known gap, to close once the KYC slice merges:** the intent is that
//! only KYC-verified users are eligible for the podium (an un-gated
//! leaderboard is a bot-farming target for a real cash prize). That gate
//! is not wired yet because the KYC domain module lives on an unmerged
//! sibling branch at the time this context was built. [`ActivityEventRepository::leaderboard`]
//! currently ranks every recorded user unfiltered — an operator reading it
//! today must independently confirm a candidate's KYC status before
//! paying out. Wiring the real gate is a follow-up once both branches are
//! on `dev` together.

mod entity;
mod port;
mod value_object;

pub use entity::{ActivityEvent, LeaderboardEntry};
pub use port::ActivityEventRepository;
pub use value_object::ActivityActionType;

/// The current promotion season's boundaries.
///
/// Hardcoded for this first season — a later admin-panel phase adds
/// reset/timeline controls. Until then, starting a new season means
/// changing these two functions (and, given the activity log is append-
/// only and dated, nothing else: a query for the new window just works).
pub mod season {
    use chrono::{DateTime, TimeZone, Utc};

    /// 2026-09-01T00:00:00Z.
    pub fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 1, 0, 0, 0).unwrap()
    }

    /// 2027-01-01T00:00:00Z — the exclusive end of 2026-12-31, so the
    /// window is `[start, end)` with no last-instant-of-the-year edge case.
    pub fn end() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::season;

    #[test]
    fn season_window_covers_september_through_december_2026() {
        assert!(season::start() < season::end());
        assert_eq!(season::start().to_rfc3339(), "2026-09-01T00:00:00+00:00");
        assert_eq!(season::end().to_rfc3339(), "2027-01-01T00:00:00+00:00");
    }
}

//! The calls bounded context: call lifecycle, routing, and sequential
//! dispatch. Direct/routed calls use [`entity::Call`] and
//! [`entity::RoutingSession`], correlated by a shared `channel_id`, while
//! [`entity::CallQueueEntry`] represents store calls waiting for a busy
//! recipient. `Call` and `RoutingSession` are correlated by channel, not a
//! foreign key; see `artifacts/plans/2026-08-18-phase14-a-domain.md`'s
//! discrepancy note for why. Because there is no foreign key, whoever builds
//! the `RoutingSessionRepository` port in a later sub-step needs a
//! `find_by_channel_id` lookup method — a direct id join is not available.
//!
//! Sub-step A left `BulkDispatchCandidate`/`BulkDispatchState`/`CallStatus`
//! `[Unverified]` against the real legacy source. Sub-step B1 grounded all
//! three against `crates/legacy/src/services/call/bulk_dispatch.rs` and the
//! full set of `UPDATE calls SET status = ...` sites, and corrected the
//! shape — see `artifacts/plans/2026-08-19-phase14-b1-app-calls.md`
//! "Finding 1", "Finding 2", and "Finding 3" for the resolved citation
//! trails.
//!
//! Routing persistence, candidate selection, and event delivery are exposed
//! through domain-only ports implemented by outer layers.

pub mod entity;
pub mod port;
pub mod value_object;

pub use entity::{
    recalculate_queue_positions, Call, CallParticipant, CallParticipantStatus, CallQueueEntry,
    CallQueueRequest, CallType, OfflineContactCall, OfflineContactCallStatus, RoutingSession,
    VendorQueueAttempt,
};
pub use value_object::{
    BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, CallIntentType,
    CallQueueStatus, CallStatus, DispatchKind, FrequencyType, LocationType, Questionnaire,
    RoutingSessionStatus, TerminalReason, UrgencyLevel, VendorQueueStatus,
};

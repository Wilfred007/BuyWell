//! User-facing call contract types and route names.
//!
//! HTTP handlers are deliberately added by later units. This module freezes
//! the DTO and routing vocabulary those handlers share.

pub mod calculator;
pub mod dto;
pub mod handlers;

/// Route paths used by every calls handler registration.
///
/// Static resources have their own constants so callers register them before
/// dynamic `/{id}` resources and cannot accidentally shadow them.
pub mod routes {
    /// The authenticated calls API scope.
    pub const CALLS_BASE: &str = "/v1/calls";
    /// Call history, registered before [`CALL_BY_ID`].
    pub const HISTORY: &str = "/history";
    /// Connect the authenticated participant to one live call.
    pub const JOIN: &str = "/join";
    /// Batch-routing collection, registered before [`CALL_BY_ID`].
    pub const BATCHES: &str = "/batches";
    /// One batch-routing session beneath [`BATCHES`].
    pub const BATCH_BY_ID: &str = "/batches/{batch_id}";
    /// Routed dispatch attempts, separate from ordinary calls.
    pub const DISPATCH_ATTEMPTS: &str = "/dispatch-attempts";
    /// One routed dispatch attempt.
    pub const DISPATCH_ATTEMPT_BY_ID: &str = "/dispatch-attempts/{attempt_id}";
    /// Store-call queue collection, registered before [`CALL_BY_ID`].
    pub const QUEUE: &str = "/queue";
    /// One caller-owned queue entry.
    pub const QUEUE_BY_ID: &str = "/queue/{queue_id}";
    /// One ordinary call or signaling channel.
    pub const CALL_BY_ID: &str = "/{id}";
    /// Share an ephemeral calculator display within an accepted call.
    pub const CALL_CALCULATOR: &str = "/{id}/calculator";
    /// Accept one ordinary call.
    pub const CALL_ACCEPT: &str = "/{id}/accept";
    /// Decline one ordinary call.
    pub const CALL_DECLINE: &str = "/{id}/decline";
    /// End one ordinary call.
    pub const CALL_END: &str = "/{id}/end";
    /// Disconnect one participant from a call.
    pub const CALL_LEAVE: &str = "/{id}/leave";
    /// List live participants in one call.
    pub const CALL_PARTICIPANTS: &str = "/{id}/participants";
    /// Mark one ordinary bulk call as being reviewed.
    pub const CALL_REVIEWING: &str = "/{id}/reviewing";
    /// Replace a live store or bulk call's questionnaire.
    pub const CALL_QUESTIONNAIRE: &str = "/{id}/questionnaire";
    /// Start a customer-owned routed batch after its server/app workflow has a channel.
    pub const BATCH_START: &str = "/batches/{batch_id}/start";
    /// Accept one routed dispatch attempt.
    pub const DISPATCH_ATTEMPT_ACCEPT: &str = "/dispatch-attempts/{attempt_id}/accept";
    /// Decline one routed dispatch attempt.
    pub const DISPATCH_ATTEMPT_DECLINE: &str = "/dispatch-attempts/{attempt_id}/decline";
    /// Mark one routed dispatch attempt as being reviewed.
    pub const DISPATCH_ATTEMPT_REVIEWING: &str = "/dispatch-attempts/{attempt_id}/reviewing";
}

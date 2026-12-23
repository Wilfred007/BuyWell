//! Ports the `calls` bounded context's app-layer use cases depend on.
//! Adapters live in `infra` (sub-step C). B1 (`Call`/`DispatchKind`) and B2
//! (`RoutingSession`/`VendorQueueAttempt`) built these independently in
//! parallel worktrees and merge mechanically here, as anticipated by both
//! branches' own plans.

mod bulk_candidate_ranker;
mod bulk_dispatch_signal;
mod call_participant_repository;
mod call_queue_repository;
mod call_repository;
mod livekit_webhook;
mod offline_call_invite_sender;
mod offline_contact_call_repository;
mod pstn_dispatch_guard;
mod routing_candidate_source;
mod routing_event_publisher;
mod routing_session_repository;
mod sfu_provider;
mod store_call_settings_provider;

pub use bulk_candidate_ranker::{BulkCandidateRanker, BulkRankingContext};
pub use bulk_dispatch_signal::{BulkDispatchSignal, BulkDispatchSignalRegistry};
pub use call_participant_repository::{CallParticipantRepository, LeaveParticipantOutcome};
pub use call_queue_repository::{
    AddToQueueOutcome, AddToQueueRequest, BeginQueueConnectionOutcome, CallQueueRepository,
    CancelQueuedCallOutcome, MarkQueueConnectedOutcome, QueuePosition,
};
pub use call_repository::{
    AcceptAttemptOutcome, CallRepository, DeclineAttemptOutcome, QuestionnaireUpdateOutcome,
    TerminateChannelOutcome,
};
pub use livekit_webhook::{LiveKitWebhookEvent, LiveKitWebhookVerifier};
pub use offline_call_invite_sender::OfflineCallInviteSender;
pub use offline_contact_call_repository::OfflineContactCallRepository;
pub use pstn_dispatch_guard::{
    ClaimAndReserveSimOutcome, OfflineCallClaimOutcome, PstnDispatchGuard,
};
pub use routing_candidate_source::{RoutingCandidate, RoutingCandidateSource};
pub use routing_event_publisher::{RoutingEvent, RoutingEventPublisher};
pub use routing_session_repository::{
    AcceptAttemptWriteOutcome, AdvanceDispatchWriteOutcome, ReviewAttemptWriteOutcome,
    RoutingSessionRepository, StartDispatchWriteOutcome,
};
pub use sfu_provider::SfuProvider;
pub use store_call_settings_provider::{StoreCallSettings, StoreCallSettingsProvider};

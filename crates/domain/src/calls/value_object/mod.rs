//! Value objects for the calls bounded context.

pub mod call_queue_status;
pub mod call_status;
pub mod dispatch_kind;
pub mod questionnaire;
pub mod routing_session_status;
pub mod vendor_queue_status;

pub use call_queue_status::CallQueueStatus;
pub use call_status::CallStatus;
pub use dispatch_kind::{
    BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, DispatchKind,
};
pub use questionnaire::{CallIntentType, FrequencyType, LocationType, Questionnaire, UrgencyLevel};
pub use routing_session_status::{RoutingSessionStatus, TerminalReason};
pub use vendor_queue_status::VendorQueueStatus;

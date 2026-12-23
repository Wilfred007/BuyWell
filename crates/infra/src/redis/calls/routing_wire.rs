//! Conversion from routing-domain events into the shared realtime wire.

use kudicall_domain::calls::port::RoutingEvent;
use kudicall_domain::realtime::RealtimeEvent;

/// Convert a routing-port event to the identical variant carried by the
/// shared realtime transport.
pub(super) fn into_realtime_event(event: RoutingEvent) -> RealtimeEvent {
    match event {
        RoutingEvent::DispatchStarted {
            batch_id,
            channel_id,
            queue_size,
            revision,
        } => RealtimeEvent::DispatchStarted {
            batch_id,
            channel_id,
            queue_size,
            revision,
        },
        RoutingEvent::CandidateUpdated {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            position,
            status,
            ring_started_at,
            ring_expires_at,
            revision,
        } => RealtimeEvent::CandidateUpdated {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            position,
            status,
            ring_started_at,
            ring_expires_at,
            revision,
        },
        RoutingEvent::IncomingRoutedCall {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            caller_id,
            call_type,
            questionnaire,
        } => RealtimeEvent::IncomingRoutedCall {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            caller_id,
            call_type,
            questionnaire,
        },
        RoutingEvent::DispatchAccepted {
            batch_id,
            channel_id,
            attempt_id,
            accepted_by,
            revision,
        } => RealtimeEvent::DispatchAccepted {
            batch_id,
            channel_id,
            attempt_id,
            accepted_by,
            revision,
        },
        RoutingEvent::DispatchFailed {
            batch_id,
            channel_id,
            reason,
            tried_count,
            revision,
        } => RealtimeEvent::DispatchFailed {
            batch_id,
            channel_id,
            reason,
            tried_count,
            revision,
        },
    }
}

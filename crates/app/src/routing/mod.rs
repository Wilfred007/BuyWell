//! Application use cases for the sequential/batch routing context —
//! `RoutingSession`/`VendorQueueAttempt`, kept structurally separate from
//! `crate::calls` (the `Call`/`DispatchKind` aggregate B1 owns). One file
//! per use case, filled in as B2's tasks land.
//!
//! Use-case modules are `pub` from the moment they're filled in, matching
//! `crate::calls`' own convention — not gated behind a final integration
//! task. `dispatch_next` stays private: it's an internal notification
//! helper the use cases share, not part of this context's public surface.

mod dispatch_next;

pub mod accept_dispatch_attempt;
pub mod decline_dispatch_attempt;
pub mod get_batch_state;
pub mod handle_dispatch_timeout;
pub mod mark_dispatch_attempt_reviewing;
pub mod preview_batch_candidates;
pub mod start_batch_dispatch;

#[cfg(test)]
pub mod testing;

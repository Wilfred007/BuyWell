//! The presence bounded context: whether a user is online and when they were
//! last seen, and who may see it. Zero I/O; the ports here are implemented by
//! `infra`. Liveness (who is connected right now) and last seen (the last
//! observed activity) are separate ports because they are stored separately.

pub mod entity;
pub mod port;

pub use entity::{PresenceSnapshot, PresenceVisibility};
pub use port::{
    ConnectionId, LastSeenRepository, PresenceChangeNotifier, PresenceRelations, PresenceTracker,
    PresenceWatchers, SessionEnd, SessionStart, SessionTouch,
};

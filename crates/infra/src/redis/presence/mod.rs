//! Redis presence adapter: which sockets are alive right now.

pub mod presence_tracker;
pub mod presence_watchers;

pub use presence_tracker::RedisPresenceTracker;
pub use presence_watchers::RedisPresenceWatchers;

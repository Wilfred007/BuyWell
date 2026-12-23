//! The [`PresenceTracker`] port: which sockets are alive right now.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use uuid::Uuid;

use crate::error::DomainError;

/// Identifies one socket within a user's connections (phone, tablet, tab).
pub type ConnectionId = Uuid;

/// The result of registering a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionStart {
    /// `true` if this was the user's first live connection, so they just came
    /// online.
    pub became_online: bool,
    /// `true` if the caller should persist this activity as last seen now.
    pub persist_last_seen: bool,
}

/// The result of an activity touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionTouch {
    /// `true` if the caller should persist this activity as last seen now.
    /// The tracker throttles this so a chatty socket does not write on every
    /// frame.
    pub persist_last_seen: bool,
}

/// The result of removing a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionEnd {
    /// `true` if that was the user's last live connection, so they just went
    /// offline.
    pub became_offline: bool,
    /// The removed connection's last observed activity, if it was known. This,
    /// not the time the disconnect was noticed, is the user's last seen: a
    /// socket that went silent is only detected up to a minute and a half
    /// later, and that delay must not count as activity.
    pub last_activity: Option<DateTime<Utc>>,
}

/// Aggregates a user's live connections across every replica.
///
/// A connection that stops being refreshed expires on its own, so a crash,
/// suspended app or lost network never needs a clean close to go offline. The
/// account is online while any connection is live; one device leaving does not
/// take the others offline.
#[async_trait]
pub trait PresenceTracker: Send + Sync {
    /// Register a freshly authenticated connection at `now`.
    async fn connect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionStart, DomainError>;

    /// Record activity on a connection (ping, pong, heartbeat or any frame) at
    /// `now`, keeping it alive.
    async fn touch(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionTouch, DomainError>;

    /// Remove a connection (clean close, timeout, or logout). Removing one that
    /// is already gone is not an error.
    async fn disconnect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionEnd, DomainError>;

    /// Whether the user has at least one live connection at `now`.
    async fn is_online(&self, user_id: UserId, now: DateTime<Utc>) -> Result<bool, DomainError>;
}

//! In-memory fakes of the presence ports, for use-case unit tests. They follow
//! the real adapters' rules: a connection is live for [`LIVENESS_TTL`] after its
//! last activity, the persist signal is throttled to [`PERSIST_EVERY`] per user,
//! and a stored last seen never moves backwards.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::{
    ConnectionId, LastSeenRepository, PresenceRelations, PresenceTracker, PresenceWatchers,
    SessionEnd, SessionStart, SessionTouch,
};

/// How long a connection stays live after its last activity.
pub const LIVENESS_TTL: Duration = Duration::seconds(75);
/// The minimum gap between two "persist last seen" signals for one user.
pub const PERSIST_EVERY: Duration = Duration::seconds(30);

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Live connections and their last activity.
    pub sessions: HashMap<(UserId, ConnectionId), DateTime<Utc>>,
    /// When each user last got a persist signal.
    pub persisted_at: HashMap<UserId, DateTime<Utc>>,
    /// Stored last-seen times.
    pub last_seen: HashMap<UserId, DateTime<Utc>>,
    /// How many times a last seen was actually written, per user.
    pub last_seen_writes: HashMap<UserId, usize>,
    /// Unordered pairs of users who share a conversation.
    pub conversations: HashSet<(UserId, UserId)>,
    /// Users who turned presence sharing off.
    pub sharing_off: HashSet<UserId>,
    /// Directional blocks, `(blocker, blocked)`.
    pub blocks: HashSet<(UserId, UserId)>,
    /// Watches, `(viewer, target)`.
    pub watches: HashSet<(UserId, UserId)>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// An empty store.
pub fn new_store() -> SharedStore {
    Arc::new(Mutex::new(Store::default()))
}

fn pair(a: UserId, b: UserId) -> (UserId, UserId) {
    if a.as_uuid() <= b.as_uuid() {
        (a, b)
    } else {
        (b, a)
    }
}

impl Store {
    /// Make two users share a conversation.
    pub fn share_conversation(&mut self, a: UserId, b: UserId) {
        self.conversations.insert(pair(a, b));
    }

    fn live(&self, user: UserId, now: DateTime<Utc>) -> bool {
        self.sessions
            .iter()
            .any(|((u, _), at)| *u == user && now - *at < LIVENESS_TTL)
    }

    fn should_persist(&mut self, user: UserId, now: DateTime<Utc>) -> bool {
        match self.persisted_at.get(&user) {
            Some(prev) if now - *prev < PERSIST_EVERY => false,
            _ => {
                self.persisted_at.insert(user, now);
                true
            }
        }
    }
}

/// In-memory [`PresenceTracker`].
pub struct FakePresenceTracker {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PresenceTracker for FakePresenceTracker {
    async fn connect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionStart, DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        let became_online = !s.live(user_id, now);
        s.sessions.insert((user_id, connection), now);
        let persist_last_seen = s.should_persist(user_id, now);
        Ok(SessionStart {
            became_online,
            persist_last_seen,
        })
    }

    async fn touch(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionTouch, DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        s.sessions.insert((user_id, connection), now);
        let persist_last_seen = s.should_persist(user_id, now);
        Ok(SessionTouch { persist_last_seen })
    }

    async fn disconnect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
        now: DateTime<Utc>,
    ) -> Result<SessionEnd, DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        let last_activity = s.sessions.remove(&(user_id, connection));
        let became_offline = last_activity.is_some() && !s.live(user_id, now);
        Ok(SessionEnd {
            became_offline,
            last_activity,
        })
    }

    async fn is_online(&self, user_id: UserId, now: DateTime<Utc>) -> Result<bool, DomainError> {
        Ok(self.store.lock().expect("store mutex").live(user_id, now))
    }
}

/// In-memory [`LastSeenRepository`] that never moves a time backwards.
pub struct FakeLastSeenRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl LastSeenRepository for FakeLastSeenRepository {
    async fn record(&self, user_id: UserId, at: DateTime<Utc>) -> Result<(), DomainError> {
        let mut s = self.store.lock().expect("store mutex");
        *s.last_seen_writes.entry(user_id).or_default() += 1;
        let entry = s.last_seen.entry(user_id).or_insert(at);
        if at > *entry {
            *entry = at;
        }
        Ok(())
    }

    async fn get(&self, user_id: UserId) -> Result<Option<DateTime<Utc>>, DomainError> {
        Ok(self
            .store
            .lock()
            .expect("store mutex")
            .last_seen
            .get(&user_id)
            .copied())
    }
}

/// In-memory [`PresenceRelations`].
pub struct FakePresenceRelations {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PresenceRelations for FakePresenceRelations {
    async fn share_conversation(&self, a: UserId, b: UserId) -> Result<bool, DomainError> {
        Ok(self
            .store
            .lock()
            .expect("store mutex")
            .conversations
            .contains(&pair(a, b)))
    }

    async fn shares_presence(&self, user_id: UserId) -> Result<bool, DomainError> {
        Ok(!self
            .store
            .lock()
            .expect("store mutex")
            .sharing_off
            .contains(&user_id))
    }

    async fn blocked_either_way(&self, a: UserId, b: UserId) -> Result<bool, DomainError> {
        let s = self.store.lock().expect("store mutex");
        Ok(s.blocks.contains(&(a, b)) || s.blocks.contains(&(b, a)))
    }
}

/// In-memory [`PresenceWatchers`].
pub struct FakePresenceWatchers {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PresenceWatchers for FakePresenceWatchers {
    async fn watch(&self, viewer: UserId, target: UserId) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .watches
            .insert((viewer, target));
        Ok(())
    }

    async fn watchers_of(&self, target: UserId) -> Result<Vec<UserId>, DomainError> {
        let mut out: Vec<UserId> = self
            .store
            .lock()
            .expect("store mutex")
            .watches
            .iter()
            .filter(|(_, t)| *t == target)
            .map(|(v, _)| *v)
            .collect();
        out.sort_by_key(|u| u.as_uuid());
        Ok(out)
    }

    async fn watching(&self, viewer: UserId) -> Result<Vec<UserId>, DomainError> {
        let mut out: Vec<UserId> = self
            .store
            .lock()
            .expect("store mutex")
            .watches
            .iter()
            .filter(|(v, _)| *v == viewer)
            .map(|(_, t)| *t)
            .collect();
        out.sort_by_key(|u| u.as_uuid());
        Ok(out)
    }

    async fn clear_viewer(&self, viewer: UserId) -> Result<(), DomainError> {
        self.store
            .lock()
            .expect("store mutex")
            .watches
            .retain(|(v, _)| *v != viewer);
        Ok(())
    }
}

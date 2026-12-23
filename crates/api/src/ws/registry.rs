//! [`Registry`]: this replica's live WebSocket sessions, keyed by user.
//! Local only — cross-replica delivery is `fanout`'s job, not this type's;
//! a user connected to a different replica is invisible here by design.

use actix_ws::{CloseCode, CloseReason, Session};
use dashmap::DashMap;
use kudicall_common::UserId;
use uuid::Uuid;

use crate::ws::message::WsOutgoingMessage;

/// Identifies one connection within a user's entry, so a specific
/// disconnecting session can be removed without touching that same user's
/// other open connections (multiple devices/tabs).
pub type ConnectionId = Uuid;

/// Every session live on this replica, keyed by the user it belongs to.
#[derive(Default)]
pub struct Registry {
    connections: DashMap<UserId, Vec<(ConnectionId, Session)>>,
}

impl Registry {
    /// Register a freshly upgraded session under `user_id`, returning the
    /// id its own read loop must pass back to [`Registry::unregister`] on
    /// disconnect.
    pub fn register(&self, user_id: UserId, session: Session) -> ConnectionId {
        let connection_id = Uuid::new_v4();
        self.connections
            .entry(user_id)
            .or_default()
            .push((connection_id, session));
        connection_id
    }

    /// Remove one session. A no-op if it is already gone — the graceful-
    /// shutdown path and a client-initiated disconnect can race to remove
    /// the same entry, and neither should treat that as an error.
    pub fn unregister(&self, user_id: UserId, connection_id: ConnectionId) {
        let Some(mut entry) = self.connections.get_mut(&user_id) else {
            return;
        };
        entry.retain(|(id, _)| *id != connection_id);
        let empty = entry.is_empty();
        drop(entry);
        if empty {
            self.connections.remove(&user_id);
        }
    }

    /// Push `message` to every session `user_id` holds open on this
    /// replica. Best-effort: a session whose send fails (closed, dead) is
    /// pruned in the same pass rather than retried.
    ///
    /// Clones the user's session list before sending rather than holding
    /// the `DashMap` shard's lock across each `.await` — a slow or stalled
    /// write must not block `register`/`unregister` for this same user, or
    /// (via a shard collision) an unrelated one.
    pub async fn send_to(&self, user_id: UserId, message: &WsOutgoingMessage) {
        let sessions: Vec<(ConnectionId, Session)> = match self.connections.get(&user_id) {
            Some(entry) => entry.value().clone(),
            None => return,
        };

        let payload = match serde_json::to_string(message) {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(%error, "could not encode a realtime event for a WS session");
                return;
            }
        };

        let mut dead = Vec::new();
        for (connection_id, mut session) in sessions {
            if session.text(payload.clone()).await.is_err() {
                dead.push(connection_id);
            }
        }

        if dead.is_empty() {
            return;
        }
        let Some(mut entry) = self.connections.get_mut(&user_id) else {
            return;
        };
        entry.retain(|(id, _)| !dead.contains(id));
        let empty = entry.is_empty();
        drop(entry);
        if empty {
            self.connections.remove(&user_id);
        }
    }

    /// Every session currently registered, for graceful shutdown to close
    /// cleanly before the process exits.
    pub fn all_sessions(&self) -> Vec<Session> {
        self.connections
            .iter()
            .flat_map(|entry| {
                entry
                    .value()
                    .iter()
                    .map(|(_, session)| session.clone())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Close every session currently registered with a "going away" frame —
    /// the graceful-shutdown path (`server::shutdown`). Keeps `actix_ws`'s
    /// `CloseCode`/`CloseReason` types inside this crate rather than
    /// leaking them across the `api`/`server` boundary for one call site.
    pub async fn close_all(&self) {
        for session in self.all_sessions() {
            let _ = session
                .close(Some(CloseReason::from(CloseCode::Away)))
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `actix_ws::Session` is only constructed through a real handshake
    /// (`actix_ws::handle`, which needs an `HttpRequest`/`Payload` pair),
    /// so the send/prune path is exercised in `crate::ws::session`'s own
    /// tests (built via `actix_web::test::TestRequest`) rather than here —
    /// this module's tests cover the id-bookkeeping half in isolation.
    #[test]
    fn a_fresh_registry_has_no_users() {
        let registry = Registry::default();
        assert!(registry.all_sessions().is_empty());
    }

    #[test]
    fn unregistering_an_unknown_connection_is_not_an_error() {
        let registry = Registry::default();
        registry.unregister(UserId::generate(), Uuid::new_v4());
        assert!(registry.all_sessions().is_empty());
    }
}

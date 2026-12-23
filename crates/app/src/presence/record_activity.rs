//! [`RecordActivity`]: keep a user's presence current as their sockets open,
//! show activity, and close.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::presence::{ConnectionId, LastSeenRepository, PresenceTracker};

use crate::error::UseCaseError;
use crate::presence::publish_presence::PublishPresence;

/// Records socket activity for presence.
pub struct RecordActivity {
    tracker: Arc<dyn PresenceTracker>,
    last_seen: Arc<dyn LastSeenRepository>,
    publish: Arc<PublishPresence>,
    clock: Arc<dyn Clock>,
}

impl RecordActivity {
    /// Builds the use case over its ports.
    pub fn new(
        tracker: Arc<dyn PresenceTracker>,
        last_seen: Arc<dyn LastSeenRepository>,
        publish: Arc<PublishPresence>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            tracker,
            last_seen,
            publish,
            clock,
        }
    }

    /// A connection was authenticated. Returns `true` if the user just came
    /// online (this was their first live connection), in which case their
    /// watchers are told.
    ///
    /// # Transaction boundary
    ///
    /// None: one liveness write, and a last-seen write only when the tracker's
    /// throttle allows it. There is nothing to roll back together, and a lost
    /// last-seen write is repaired by the next activity.
    ///
    /// # Errors
    ///
    /// Storage failures only.
    pub async fn connect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
    ) -> Result<bool, UseCaseError> {
        let now = self.clock.now();
        let start = self.tracker.connect(user_id, connection, now).await?;
        if start.persist_last_seen {
            self.last_seen.record(user_id, now).await?;
        }
        if start.became_online {
            // Best effort: the user is already recorded as online, and a watcher
            // that misses the push gets the truth on its next lookup.
            if let Err(error) = self.publish.announce(user_id).await {
                tracing::warn!(%user_id, %error, "could not announce that a user came online");
            }
        }
        Ok(start.became_online)
    }

    /// A connection showed activity (ping, pong, heartbeat or any frame).
    /// Keeps it live and, at most once per throttle window, persists the
    /// server's current time as last seen. The time is the server's, never the
    /// client's.
    ///
    /// # Errors
    ///
    /// Storage failures only.
    pub async fn touch(
        &self,
        user_id: UserId,
        connection: ConnectionId,
    ) -> Result<(), UseCaseError> {
        let now = self.clock.now();
        let touch = self.tracker.touch(user_id, connection, now).await?;
        if touch.persist_last_seen {
            self.last_seen.record(user_id, now).await?;
        }
        Ok(())
    }

    /// A connection ended (clean close, timeout, or logout). Returns `true` if
    /// the user just went offline (it was their last live connection), in which
    /// case their watchers are told and the user's own watches are dropped.
    ///
    /// Only the final connection writes last seen, using that connection's last
    /// observed activity and not the time the end was noticed. A socket that
    /// went silent is only detected after the idle timeout, and that delay must
    /// not count as the user being active. One of several devices leaving writes
    /// nothing, because the others are still showing activity.
    ///
    /// # Errors
    ///
    /// Storage failures only.
    pub async fn disconnect(
        &self,
        user_id: UserId,
        connection: ConnectionId,
    ) -> Result<bool, UseCaseError> {
        let now = self.clock.now();
        let end = self.tracker.disconnect(user_id, connection, now).await?;
        if end.became_offline {
            if let Some(at) = end.last_activity {
                self.last_seen.record(user_id, at).await?;
            }
            // After the last seen is stored, so the pushed snapshot carries it.
            if let Err(error) = self.publish.went_offline(user_id).await {
                tracing::warn!(%user_id, %error, "could not announce that a user went offline");
            }
        }
        Ok(end.became_offline)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use uuid::Uuid;

    use super::*;
    use crate::messaging::testing::FakeRealtimePublisher;
    use crate::presence::testing::{
        new_store, FakeLastSeenRepository, FakePresenceRelations, FakePresenceTracker,
        FakePresenceWatchers, SharedStore,
    };
    use crate::presence::view::PresenceView;
    use kudicall_domain::presence::PresenceVisibility;
    use kudicall_domain::realtime::RealtimeEvent;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    fn build_with_publisher(
        store: &SharedStore,
        clock: Arc<TestClock>,
    ) -> (RecordActivity, Arc<FakeRealtimePublisher>) {
        let tracker = Arc::new(FakePresenceTracker {
            store: store.clone(),
        });
        let last_seen = Arc::new(FakeLastSeenRepository {
            store: store.clone(),
        });
        let watchers = Arc::new(FakePresenceWatchers {
            store: store.clone(),
        });
        let publisher = Arc::new(FakeRealtimePublisher::default());
        let view = Arc::new(PresenceView::new(
            Arc::new(FakePresenceRelations {
                store: store.clone(),
            }),
            tracker.clone(),
            last_seen.clone(),
            clock.clone(),
        ));
        let publish = Arc::new(PublishPresence::new(view, watchers, publisher.clone()));
        (
            RecordActivity::new(tracker, last_seen, publish, clock),
            publisher,
        )
    }

    fn build(store: &SharedStore, clock: Arc<TestClock>) -> RecordActivity {
        build_with_publisher(store, clock).0
    }

    fn last_seen(store: &SharedStore, user: UserId) -> Option<chrono::DateTime<Utc>> {
        store.lock().unwrap().last_seen.get(&user).copied()
    }

    fn writes(store: &SharedStore, user: UserId) -> usize {
        store
            .lock()
            .unwrap()
            .last_seen_writes
            .get(&user)
            .copied()
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn the_first_connection_brings_a_user_online_and_a_second_does_not() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let user = UserId::generate();
        assert!(uc.connect(user, Uuid::new_v4()).await.unwrap());
        assert!(!uc.connect(user, Uuid::new_v4()).await.unwrap());
    }

    #[tokio::test]
    async fn last_seen_is_written_once_per_throttle_window() {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(&store, clock.clone());
        let (user, conn) = (UserId::generate(), Uuid::new_v4());
        uc.connect(user, conn).await.unwrap();
        assert_eq!(writes(&store, user), 1);

        for _ in 0..5 {
            clock.advance(Duration::seconds(5));
            uc.touch(user, conn).await.unwrap();
        }
        // 25s of activity inside the 30s window: still just the first write
        assert_eq!(writes(&store, user), 1);

        clock.advance(Duration::seconds(10));
        uc.touch(user, conn).await.unwrap();
        assert_eq!(writes(&store, user), 2);
        assert_eq!(last_seen(&store, user), Some(t0() + Duration::seconds(35)));
    }

    #[tokio::test]
    async fn one_device_leaving_keeps_the_user_online_and_writes_nothing() {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(&store, clock.clone());
        let (user, phone, tablet) = (UserId::generate(), Uuid::new_v4(), Uuid::new_v4());
        uc.connect(user, phone).await.unwrap();
        uc.connect(user, tablet).await.unwrap();
        let before = writes(&store, user);

        clock.advance(Duration::seconds(10));
        assert!(!uc.disconnect(user, phone).await.unwrap());
        assert_eq!(writes(&store, user), before);
        assert!(store.lock().unwrap().sessions.contains_key(&(user, tablet)));

        clock.advance(Duration::seconds(10));
        assert!(uc.disconnect(user, tablet).await.unwrap());
    }

    #[tokio::test]
    async fn the_last_disconnect_records_the_last_activity_not_the_time_it_was_noticed() {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(&store, clock.clone());
        let (user, conn) = (UserId::generate(), Uuid::new_v4());
        uc.connect(user, conn).await.unwrap();
        clock.advance(Duration::seconds(20));
        uc.touch(user, conn).await.unwrap();
        // the socket goes silent; the idle timeout only notices 80s later
        clock.advance(Duration::seconds(80));
        assert!(uc.disconnect(user, conn).await.unwrap());
        assert_eq!(last_seen(&store, user), Some(t0() + Duration::seconds(20)));
    }

    #[tokio::test]
    async fn disconnecting_an_unknown_connection_is_a_no_op() {
        let store = new_store();
        let uc = build(&store, Arc::new(TestClock::new(t0())));
        let user = UserId::generate();
        assert!(!uc.disconnect(user, Uuid::new_v4()).await.unwrap());
        assert_eq!(last_seen(&store, user), None);
    }

    #[tokio::test]
    async fn a_connection_that_stops_refreshing_goes_offline_without_a_close() {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(&store, clock.clone());
        let (user, conn) = (UserId::generate(), Uuid::new_v4());
        uc.connect(user, conn).await.unwrap();

        let tracker = FakePresenceTracker {
            store: store.clone(),
        };
        assert!(tracker.is_online(user, t0()).await.unwrap());
        // no close frame ever arrives: after the liveness window it is offline
        let later = t0() + crate::presence::testing::LIVENESS_TTL;
        assert!(!tracker.is_online(user, later).await.unwrap());
    }

    /// The presence snapshots pushed, as `(viewer, snapshot)`.
    fn pushed(
        publisher: &FakeRealtimePublisher,
    ) -> Vec<(UserId, kudicall_domain::presence::PresenceSnapshot)> {
        publisher
            .published
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(viewer, event)| match event {
                RealtimeEvent::PresenceChanged { snapshot } => Some((*viewer, snapshot.clone())),
                _ => None,
            })
            .collect()
    }

    /// `watcher` watches `target` and the two share a conversation.
    fn watch(store: &SharedStore, watcher: UserId, target: UserId) {
        let mut s = store.lock().unwrap();
        s.share_conversation(watcher, target);
        s.watches.insert((watcher, target));
    }

    #[tokio::test]
    async fn a_watcher_is_told_when_the_user_comes_online_but_not_for_a_second_device() {
        let store = new_store();
        let (uc, publisher) = build_with_publisher(&store, Arc::new(TestClock::new(t0())));
        let (watcher, user) = (UserId::generate(), UserId::generate());
        watch(&store, watcher, user);

        uc.connect(user, Uuid::new_v4()).await.unwrap();
        let sent = pushed(&publisher);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, watcher);
        assert_eq!(sent[0].1.user_id(), user);
        assert_eq!(sent[0].1.is_online(), Some(true));

        uc.connect(user, Uuid::new_v4()).await.unwrap();
        assert_eq!(pushed(&publisher).len(), 1);
    }

    #[tokio::test]
    async fn the_last_disconnect_pushes_offline_with_the_last_activity_and_drops_the_users_watches()
    {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let (uc, publisher) = build_with_publisher(&store, clock.clone());
        let (watcher, user, other) = (UserId::generate(), UserId::generate(), UserId::generate());
        watch(&store, watcher, user);
        // the user is also watching someone else
        watch(&store, user, other);
        let conn = Uuid::new_v4();
        uc.connect(user, conn).await.unwrap();
        clock.advance(Duration::seconds(20));
        uc.touch(user, conn).await.unwrap();
        clock.advance(Duration::seconds(80));

        uc.disconnect(user, conn).await.unwrap();

        let sent = pushed(&publisher);
        let last = &sent.last().unwrap().1;
        assert_eq!(last.is_online(), Some(false));
        assert_eq!(last.last_seen_at(), Some(t0() + Duration::seconds(20)));
        // their own interest is gone, the watcher's is untouched
        let s = store.lock().unwrap();
        assert!(!s.watches.contains(&(user, other)));
        assert!(s.watches.contains(&(watcher, user)));
    }

    #[tokio::test]
    async fn one_device_leaving_pushes_nothing() {
        let store = new_store();
        let (uc, publisher) = build_with_publisher(&store, Arc::new(TestClock::new(t0())));
        let (watcher, user) = (UserId::generate(), UserId::generate());
        watch(&store, watcher, user);
        let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
        uc.connect(user, phone).await.unwrap();
        uc.connect(user, tablet).await.unwrap();
        let before = pushed(&publisher).len();
        uc.disconnect(user, phone).await.unwrap();
        assert_eq!(pushed(&publisher).len(), before);
    }

    #[tokio::test]
    async fn a_watcher_who_lost_access_is_pushed_hidden_not_the_real_state() {
        let store = new_store();
        let (uc, publisher) = build_with_publisher(&store, Arc::new(TestClock::new(t0())));
        let (blocked, no_longer_connected, user) =
            (UserId::generate(), UserId::generate(), UserId::generate());
        watch(&store, blocked, user);
        store.lock().unwrap().blocks.insert((user, blocked));
        // watching, but the shared conversation is gone
        store
            .lock()
            .unwrap()
            .watches
            .insert((no_longer_connected, user));

        uc.connect(user, Uuid::new_v4()).await.unwrap();

        let sent = pushed(&publisher);
        assert_eq!(sent.len(), 2);
        for (_, snapshot) in sent {
            assert_eq!(snapshot.visibility(), PresenceVisibility::Hidden);
            assert_eq!(snapshot.is_online(), None);
            assert_eq!(snapshot.last_seen_at(), None);
        }
    }

    #[tokio::test]
    async fn a_user_with_no_watchers_publishes_nothing() {
        let store = new_store();
        let (uc, publisher) = build_with_publisher(&store, Arc::new(TestClock::new(t0())));
        uc.connect(UserId::generate(), Uuid::new_v4())
            .await
            .unwrap();
        assert!(pushed(&publisher).is_empty());
    }
}

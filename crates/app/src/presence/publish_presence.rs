//! [`PublishPresence`]: push a user's presence to everyone watching them.

use std::sync::Arc;

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::{PresenceChangeNotifier, PresenceSnapshot, PresenceWatchers};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::presence::view::PresenceView;

/// Pushes presence changes to watchers.
pub struct PublishPresence {
    view: Arc<PresenceView>,
    watchers: Arc<dyn PresenceWatchers>,
    publisher: Arc<dyn RealtimePublisher>,
}

impl PublishPresence {
    /// Builds the use case over its ports.
    pub fn new(
        view: Arc<PresenceView>,
        watchers: Arc<dyn PresenceWatchers>,
        publisher: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            view,
            watchers,
            publisher,
        }
    }

    /// Send every watcher of `user` a fresh snapshot of them.
    ///
    /// Each watcher is re-authorised at send time: the snapshot is built for
    /// that viewer, so one who has lost access (sharing turned off, a block, no
    /// shared conversation any more) receives a `hidden` snapshot and clears
    /// what it cached, without learning why. A viewer is never sent the real
    /// state it may not see.
    ///
    /// # Transaction boundary
    ///
    /// None. Reads, then one best-effort publish per watcher after the state
    /// change has already been stored, never inside a transaction. A failed
    /// publish is logged and the rest still go out.
    ///
    /// # Errors
    ///
    /// Only a failure to read the watcher list.
    pub async fn announce(&self, user: UserId) -> Result<(), DomainError> {
        for watcher in self.watchers.watchers_of(user).await? {
            if watcher != user {
                self.push(watcher, user).await;
            }
        }
        Ok(())
    }

    /// Build `viewer`'s snapshot of `target` and publish it to `viewer`. A
    /// viewer who may no longer ask at all gets a hidden snapshot, so they clear
    /// what they cached without learning why. Failures are logged and swallowed:
    /// one bad publish must not stop the rest.
    async fn push(&self, viewer: UserId, target: UserId) {
        let snapshot = match self.view.snapshot(viewer, target).await {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => PresenceSnapshot::hidden(target),
            Err(error) => {
                tracing::warn!(%viewer, %target, %error, "presence snapshot failed");
                return;
            }
        };
        if let Err(error) = self
            .publisher
            .publish(viewer, RealtimeEvent::PresenceChanged { snapshot })
            .await
        {
            tracing::warn!(%viewer, %target, %error, "presence publish failed");
        }
    }

    /// `user`'s last connection ended: tell their watchers, then drop the
    /// user's own watches, since they are no longer connected to receive pushes.
    ///
    /// # Errors
    ///
    /// Storage failures only.
    pub async fn went_offline(&self, user: UserId) -> Result<(), DomainError> {
        self.announce(user).await?;
        self.watchers.clear_viewer(user).await?;
        Ok(())
    }
}

#[async_trait]
impl PresenceChangeNotifier for PublishPresence {
    async fn visibility_changed(&self, user: UserId) -> Result<(), DomainError> {
        // Everyone watching the user sees them under the new setting...
        self.announce(user).await?;
        // ...and, since the setting is mutual, the user sees everyone they watch
        // under it too.
        for target in self.watchers.watching(user).await? {
            if target != user {
                self.push(user, target).await;
            }
        }
        Ok(())
    }

    async fn pair_changed(&self, a: UserId, b: UserId) -> Result<(), DomainError> {
        for (viewer, target) in [(a, b), (b, a)] {
            if self.watchers.watchers_of(target).await?.contains(&viewer) {
                self.push(viewer, target).await;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::presence::PresenceVisibility;
    use uuid::Uuid;

    use super::*;
    use crate::messaging::testing::FakeRealtimePublisher;
    use crate::presence::testing::{
        new_store, FakeLastSeenRepository, FakePresenceRelations, FakePresenceTracker,
        FakePresenceWatchers, SharedStore,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    struct Rig {
        store: SharedStore,
        publisher: Arc<FakeRealtimePublisher>,
        publish: PublishPresence,
    }

    fn rig() -> Rig {
        let store = new_store();
        let publisher = Arc::new(FakeRealtimePublisher::default());
        let view = Arc::new(PresenceView::new(
            Arc::new(FakePresenceRelations {
                store: store.clone(),
            }),
            Arc::new(FakePresenceTracker {
                store: store.clone(),
            }),
            Arc::new(FakeLastSeenRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        ));
        let publish = PublishPresence::new(
            view,
            Arc::new(FakePresenceWatchers {
                store: store.clone(),
            }),
            publisher.clone(),
        );
        Rig {
            store,
            publisher,
            publish,
        }
    }

    /// `viewer` watches `target` and the two share a conversation.
    fn watch(rig: &Rig, viewer: UserId, target: UserId) {
        let mut s = rig.store.lock().unwrap();
        s.share_conversation(viewer, target);
        s.watches.insert((viewer, target));
    }

    fn online(rig: &Rig, user: UserId) {
        rig.store
            .lock()
            .unwrap()
            .sessions
            .insert((user, Uuid::new_v4()), t0());
    }

    /// `(viewer, snapshot)` for every presence push, in order.
    fn pushed(rig: &Rig) -> Vec<(UserId, PresenceSnapshot)> {
        rig.publisher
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

    fn snapshot_for(
        sent: &[(UserId, PresenceSnapshot)],
        viewer: UserId,
        about: UserId,
    ) -> Option<&PresenceSnapshot> {
        sent.iter()
            .find(|(v, s)| *v == viewer && s.user_id() == about)
            .map(|(_, s)| s)
    }

    #[tokio::test]
    async fn turning_sharing_off_hides_the_user_from_watchers_and_hides_others_from_them() {
        let rig = rig();
        let (user, watcher, target) = (UserId::generate(), UserId::generate(), UserId::generate());
        watch(&rig, watcher, user);
        watch(&rig, user, target);
        online(&rig, user);
        online(&rig, target);
        rig.store.lock().unwrap().sharing_off.insert(user);

        rig.publish.visibility_changed(user).await.unwrap();

        let sent = pushed(&rig);
        assert_eq!(sent.len(), 2);
        // the watcher can no longer see the user...
        let about_user = snapshot_for(&sent, watcher, user).unwrap();
        assert_eq!(about_user.visibility(), PresenceVisibility::Hidden);
        assert_eq!(about_user.is_online(), None);
        // ...and, the setting being mutual, the user can no longer see the target
        let about_target = snapshot_for(&sent, user, target).unwrap();
        assert_eq!(about_target.visibility(), PresenceVisibility::Hidden);
        assert_eq!(about_target.is_online(), None);
    }

    #[tokio::test]
    async fn turning_sharing_back_on_pushes_the_real_state_again() {
        let rig = rig();
        let (user, watcher) = (UserId::generate(), UserId::generate());
        watch(&rig, watcher, user);
        online(&rig, user);

        rig.publish.visibility_changed(user).await.unwrap();

        let sent = pushed(&rig);
        let s = snapshot_for(&sent, watcher, user).unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Visible);
        assert_eq!(s.is_online(), Some(true));
    }

    #[tokio::test]
    async fn a_block_pushes_hidden_to_the_pair_and_to_nobody_else() {
        let rig = rig();
        let (a, b, bystander) = (UserId::generate(), UserId::generate(), UserId::generate());
        watch(&rig, b, a);
        watch(&rig, a, b);
        watch(&rig, bystander, a);
        online(&rig, a);
        online(&rig, b);
        rig.store.lock().unwrap().blocks.insert((a, b));

        rig.publish.pair_changed(a, b).await.unwrap();

        let sent = pushed(&rig);
        assert_eq!(sent.len(), 2, "the bystander's view did not change");
        for (viewer, about) in [(b, a), (a, b)] {
            let s = snapshot_for(&sent, viewer, about).unwrap();
            assert_eq!(s.visibility(), PresenceVisibility::Hidden);
            assert_eq!(s.is_online(), None);
        }
        assert!(sent.iter().all(|(v, _)| *v != bystander));
    }

    #[tokio::test]
    async fn only_the_side_that_is_watching_is_pushed_to() {
        let rig = rig();
        let (a, b) = (UserId::generate(), UserId::generate());
        watch(&rig, b, a);
        rig.store.lock().unwrap().blocks.insert((a, b));

        rig.publish.pair_changed(a, b).await.unwrap();

        let sent = pushed(&rig);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, b);
    }

    #[tokio::test]
    async fn an_unblock_pushes_the_real_state_unless_the_other_direction_still_blocks() {
        let rig = rig();
        let (a, b) = (UserId::generate(), UserId::generate());
        watch(&rig, b, a);
        online(&rig, a);

        // the block is gone and nothing else hides a: b sees the real state
        rig.publish.pair_changed(a, b).await.unwrap();
        let s = &pushed(&rig)[0].1;
        assert_eq!(s.visibility(), PresenceVisibility::Visible);
        assert_eq!(s.is_online(), Some(true));

        // b blocked a too, so removing a's block reveals nothing to b
        rig.store.lock().unwrap().blocks.insert((b, a));
        rig.publish.pair_changed(a, b).await.unwrap();
        let s = &pushed(&rig)[1].1;
        assert_eq!(s.visibility(), PresenceVisibility::Hidden);
        assert_eq!(s.is_online(), None);
    }

    #[tokio::test]
    async fn changes_with_nobody_watching_publish_nothing() {
        let rig = rig();
        let (a, b) = (UserId::generate(), UserId::generate());
        rig.publish.visibility_changed(a).await.unwrap();
        rig.publish.pair_changed(a, b).await.unwrap();
        assert!(pushed(&rig).is_empty());
    }
}

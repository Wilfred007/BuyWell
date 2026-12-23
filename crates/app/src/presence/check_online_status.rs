//! [`CheckOnlineStatus`]: a viewer asks whether another user is online and
//! when they were last seen.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::{PresenceSnapshot, PresenceWatchers};

use crate::error::UseCaseError;
use crate::presence::view::PresenceView;

/// Answers a presence lookup under the privacy rules.
pub struct CheckOnlineStatus {
    view: Arc<PresenceView>,
    watchers: Arc<dyn PresenceWatchers>,
}

impl CheckOnlineStatus {
    /// Builds the use case over the shared view and the watcher index.
    pub fn new(view: Arc<PresenceView>, watchers: Arc<dyn PresenceWatchers>) -> Self {
        Self { view, watchers }
    }

    /// What `viewer` may know about `target`'s activity.
    ///
    /// Always answers with a snapshot when the lookup is permitted, even if the
    /// target is offline and has never been seen, so the client does not have to
    /// wait for a future transition. A permitted lookup of another user also
    /// registers the viewer as a watcher of that user, hidden or not, so a later
    /// change is pushed to them.
    ///
    /// # Transaction boundary
    ///
    /// Reads, plus one idempotent soft-state write to the watcher index. The
    /// write is best effort: if it fails the answer is still returned, and the
    /// client's next lookup registers again.
    ///
    /// # Rules
    ///
    /// See [`PresenceView::snapshot`]: yourself always; otherwise a shared
    /// conversation is required, and sharing off or a block gives `hidden`.
    ///
    /// # Errors
    ///
    /// - [`DomainError::PresenceNotPermitted`] if the two share no conversation.
    pub async fn execute(
        &self,
        viewer: UserId,
        target: UserId,
    ) -> Result<PresenceSnapshot, UseCaseError> {
        let snapshot = self
            .view
            .snapshot(viewer, target)
            .await?
            .ok_or(DomainError::PresenceNotPermitted)?;
        if viewer != target {
            if let Err(error) = self.watchers.watch(viewer, target).await {
                tracing::warn!(%viewer, %target, %error, "could not register a presence watch");
            }
        }
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::presence::PresenceVisibility;
    use uuid::Uuid;

    use super::*;
    use crate::messaging::testing::FakeRealtimePublisher;
    use crate::presence::publish_presence::PublishPresence;
    use crate::presence::record_activity::RecordActivity;
    use crate::presence::testing::{
        new_store, FakeLastSeenRepository, FakePresenceRelations, FakePresenceTracker,
        FakePresenceWatchers, SharedStore,
    };
    use crate::presence::view::PresenceView;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    struct Rig {
        store: SharedStore,
        clock: Arc<TestClock>,
        check: CheckOnlineStatus,
        record: RecordActivity,
    }

    fn rig() -> Rig {
        let store = new_store();
        let clock = Arc::new(TestClock::new(t0()));
        let tracker = Arc::new(FakePresenceTracker {
            store: store.clone(),
        });
        let last_seen = Arc::new(FakeLastSeenRepository {
            store: store.clone(),
        });
        let watchers = Arc::new(FakePresenceWatchers {
            store: store.clone(),
        });
        let view = Arc::new(PresenceView::new(
            Arc::new(FakePresenceRelations {
                store: store.clone(),
            }),
            tracker.clone(),
            last_seen.clone(),
            clock.clone(),
        ));
        let publish = Arc::new(PublishPresence::new(
            view.clone(),
            watchers.clone(),
            Arc::new(FakeRealtimePublisher::default()),
        ));
        Rig {
            check: CheckOnlineStatus::new(view, watchers),
            record: RecordActivity::new(tracker, last_seen, publish, clock.clone()),
            store,
            clock,
        }
    }

    fn pair(rig: &Rig) -> (UserId, UserId) {
        let (viewer, target) = (UserId::generate(), UserId::generate());
        rig.store.lock().unwrap().share_conversation(viewer, target);
        (viewer, target)
    }

    #[tokio::test]
    async fn a_user_with_no_conversation_in_common_is_refused() {
        let rig = rig();
        let err = rig
            .check
            .execute(UserId::generate(), UserId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::PresenceNotPermitted)
        ));
    }

    #[tokio::test]
    async fn an_offline_target_still_gets_a_snapshot_with_last_seen() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        let conn = Uuid::new_v4();
        rig.record.connect(target, conn).await.unwrap();
        rig.clock.advance(Duration::seconds(20));
        rig.record.touch(target, conn).await.unwrap();
        rig.clock.advance(Duration::seconds(10));
        rig.record.disconnect(target, conn).await.unwrap();

        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Visible);
        assert_eq!(s.is_online(), Some(false));
        assert_eq!(s.last_seen_at(), Some(t0() + Duration::seconds(20)));
    }

    #[tokio::test]
    async fn an_online_target_is_online_and_a_never_seen_one_has_no_last_seen() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        let never = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(never.is_online(), Some(false));
        assert_eq!(never.last_seen_at(), None);

        rig.record.connect(target, Uuid::new_v4()).await.unwrap();
        let online = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(online.is_online(), Some(true));
    }

    #[tokio::test]
    async fn the_target_turning_sharing_off_hides_them_without_leaking_state() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        rig.record.connect(target, Uuid::new_v4()).await.unwrap();
        rig.store.lock().unwrap().sharing_off.insert(target);
        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Hidden);
        assert_eq!(s.is_online(), None);
        assert_eq!(s.last_seen_at(), None);
    }

    #[tokio::test]
    async fn the_viewer_turning_sharing_off_also_hides_others_from_them() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        rig.record.connect(target, Uuid::new_v4()).await.unwrap();
        rig.store.lock().unwrap().sharing_off.insert(viewer);
        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Hidden);
    }

    #[tokio::test]
    async fn a_block_in_either_direction_hides_the_target() {
        for blocker_is_viewer in [true, false] {
            let rig = rig();
            let (viewer, target) = pair(&rig);
            let block = if blocker_is_viewer {
                (viewer, target)
            } else {
                (target, viewer)
            };
            rig.store.lock().unwrap().blocks.insert(block);
            let s = rig.check.execute(viewer, target).await.unwrap();
            assert_eq!(s.visibility(), PresenceVisibility::Hidden);
            assert_eq!(s.is_online(), None);
        }
    }

    #[tokio::test]
    async fn looking_up_yourself_works_even_with_sharing_off_and_no_conversation() {
        let rig = rig();
        let me = UserId::generate();
        rig.store.lock().unwrap().sharing_off.insert(me);
        rig.record.connect(me, Uuid::new_v4()).await.unwrap();
        let s = rig.check.execute(me, me).await.unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Visible);
        assert_eq!(s.is_online(), Some(true));
    }

    #[tokio::test]
    async fn one_device_disconnecting_leaves_the_target_online() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
        rig.record.connect(target, phone).await.unwrap();
        rig.record.connect(target, tablet).await.unwrap();
        rig.record.disconnect(target, phone).await.unwrap();
        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.is_online(), Some(true));
    }

    #[tokio::test]
    async fn a_target_whose_connection_silently_died_goes_offline_after_the_window() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        rig.record.connect(target, Uuid::new_v4()).await.unwrap();
        rig.clock
            .advance(crate::presence::testing::LIVENESS_TTL + Duration::seconds(1));
        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.is_online(), Some(false));
        // last seen is the throttled write from when they were active
        assert_eq!(s.last_seen_at(), Some(t0()));
    }

    #[tokio::test]
    async fn a_permitted_lookup_registers_the_viewer_as_a_watcher() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        rig.check.execute(viewer, target).await.unwrap();
        assert!(rig
            .store
            .lock()
            .unwrap()
            .watches
            .contains(&(viewer, target)));
    }

    #[tokio::test]
    async fn a_hidden_lookup_still_registers_so_a_later_change_can_be_pushed() {
        let rig = rig();
        let (viewer, target) = pair(&rig);
        rig.store.lock().unwrap().sharing_off.insert(target);
        let s = rig.check.execute(viewer, target).await.unwrap();
        assert_eq!(s.visibility(), PresenceVisibility::Hidden);
        assert!(rig
            .store
            .lock()
            .unwrap()
            .watches
            .contains(&(viewer, target)));
    }

    #[tokio::test]
    async fn a_refused_lookup_and_a_self_lookup_register_nothing() {
        let rig = rig();
        let (a, b) = (UserId::generate(), UserId::generate());
        rig.check.execute(a, b).await.unwrap_err();
        rig.check.execute(a, a).await.unwrap();
        assert!(rig.store.lock().unwrap().watches.is_empty());
    }
}

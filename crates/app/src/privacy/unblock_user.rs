//! [`UnblockUser`]: remove a block.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::presence::PresenceChangeNotifier;
use kudicall_domain::privacy::BlockRepository;

use crate::error::UseCaseError;

/// Removes a block the caller created.
pub struct UnblockUser {
    blocks: Arc<dyn BlockRepository>,
    presence: Arc<dyn PresenceChangeNotifier>,
}

impl UnblockUser {
    /// Builds the use case.
    pub fn new(
        blocks: Arc<dyn BlockRepository>,
        presence: Arc<dyn PresenceChangeNotifier>,
    ) -> Self {
        Self { blocks, presence }
    }

    /// Removes the `blocker_id -> blocked_id` block.
    ///
    /// # Transaction boundary
    ///
    /// A single delete; no transaction. Presence watchers are told after it.
    ///
    /// # Idempotency
    ///
    /// Unblocking someone who is not blocked succeeds and changes nothing.
    /// Only the caller's own direction is removed, so a block the other user
    /// holds against the caller is untouched.
    pub async fn execute(
        &self,
        blocker_id: UserId,
        blocked_id: UserId,
    ) -> Result<(), UseCaseError> {
        self.blocks.unblock(blocker_id, blocked_id).await?;
        // Best effort, after the delete. If the other direction still blocks,
        // the snapshots built here stay hidden, so nothing is revealed early.
        if let Err(error) = self.presence.pair_changed(blocker_id, blocked_id).await {
            tracing::warn!(%blocker_id, %blocked_id, %error, "could not push presence after an unblock");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_domain::privacy::UserBlock;

    use super::*;
    use crate::privacy::testing::{
        FakeBlockRepository, FakePresenceChangeNotifier, RecordedChange, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn world(blocks: Vec<UserBlock>) -> (UnblockUser, SharedStore) {
        let (uc, store, _) = world_with(blocks, FakePresenceChangeNotifier::default());
        (uc, store)
    }

    fn world_with(
        blocks: Vec<UserBlock>,
        notifier: FakePresenceChangeNotifier,
    ) -> (UnblockUser, SharedStore, Arc<FakePresenceChangeNotifier>) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            blocks,
            ..Default::default()
        }));
        let notifier = Arc::new(notifier);
        let uc = UnblockUser::new(
            Arc::new(FakeBlockRepository {
                store: store.clone(),
            }),
            notifier.clone(),
        );
        (uc, store, notifier)
    }

    #[tokio::test]
    async fn unblocking_removes_my_block_but_not_the_one_against_me() {
        let (a, b) = (UserId::generate(), UserId::generate());
        let (uc, store) = world(vec![
            UserBlock::new(a, b, t0()).unwrap(),
            UserBlock::new(b, a, t0()).unwrap(),
        ]);

        uc.execute(a, b).await.unwrap();

        let stored = store.lock().unwrap();
        assert_eq!(stored.blocks.len(), 1);
        assert_eq!(stored.blocks[0].blocker_id, b);
    }

    #[tokio::test]
    async fn unblocking_someone_who_was_never_blocked_succeeds() {
        let (uc, store) = world(vec![]);

        uc.execute(UserId::generate(), UserId::generate())
            .await
            .unwrap();

        assert!(store.lock().unwrap().blocks.is_empty());
    }

    #[tokio::test]
    async fn an_unblock_tells_presence_which_pair_changed() {
        let (a, b) = (UserId::generate(), UserId::generate());
        let (uc, _, notifier) = world_with(
            vec![UserBlock::new(a, b, t0()).unwrap()],
            FakePresenceChangeNotifier::default(),
        );
        uc.execute(a, b).await.unwrap();
        assert_eq!(
            *notifier.calls.lock().unwrap(),
            vec![RecordedChange::Pair(a, b)]
        );
    }

    #[tokio::test]
    async fn a_failing_notifier_does_not_undo_the_unblock() {
        let (a, b) = (UserId::generate(), UserId::generate());
        let (uc, store, _) = world_with(
            vec![UserBlock::new(a, b, t0()).unwrap()],
            FakePresenceChangeNotifier {
                fail: true,
                ..Default::default()
            },
        );
        uc.execute(a, b).await.unwrap();
        assert!(store.lock().unwrap().blocks.is_empty());
    }
}

//! [`BlockUser`]: block another user.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::presence::PresenceChangeNotifier;
use kudicall_domain::privacy::{BlockRepository, UserBlock};

use crate::error::UseCaseError;

/// Blocks a user on behalf of the caller.
pub struct BlockUser {
    blocks: Arc<dyn BlockRepository>,
    users: Arc<dyn UserRepository>,
    presence: Arc<dyn PresenceChangeNotifier>,
    clock: Arc<dyn Clock>,
}

impl BlockUser {
    /// Builds the use case.
    pub fn new(
        blocks: Arc<dyn BlockRepository>,
        users: Arc<dyn UserRepository>,
        presence: Arc<dyn PresenceChangeNotifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            blocks,
            users,
            presence,
            clock,
        }
    }

    /// Records that `blocker_id` blocks `blocked_id`.
    ///
    /// # Transaction boundary
    ///
    /// One existence read and one idempotent insert; no transaction is needed
    /// because the insert is the only write. Presence watchers are told after
    /// the insert, outside any transaction.
    ///
    /// # Idempotency
    ///
    /// Blocking someone already blocked succeeds and returns the original
    /// block, keeping its first `created_at`.
    ///
    /// # Errors
    ///
    /// - [`kudicall_domain::DomainError::CannotBlockSelf`] if both ids match.
    ///   Checked before any lookup.
    /// - [`UseCaseError::TargetUserNotFound`] if `blocked_id` is not a user.
    pub async fn execute(
        &self,
        blocker_id: UserId,
        blocked_id: UserId,
    ) -> Result<UserBlock, UseCaseError> {
        // Validates the pair (rejecting a self-block) before any lookup.
        let block = UserBlock::new(blocker_id, blocked_id, self.clock.now())?;
        self.users
            .find_by_id(blocked_id)
            .await?
            .ok_or(UseCaseError::TargetUserNotFound {
                user_id: blocked_id,
            })?;
        let stored = self.blocks.block(&block).await?;
        // Best effort, after the block is stored: anyone who was watching
        // either side now gets a snapshot that no longer shows the other's
        // activity. A failure must not undo the block.
        if let Err(error) = self.presence.pair_changed(blocker_id, blocked_id).await {
            tracing::warn!(%blocker_id, %blocked_id, %error, "could not push presence after a block");
        }
        Ok(stored)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{DateTime, Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use kudicall_domain::DomainError;

    use super::*;
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use crate::privacy::testing::{
        FakeBlockRepository, FakePresenceChangeNotifier, RecordedChange, SharedStore, Store,
    };

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct World {
        uc: BlockUser,
        store: SharedStore,
        clock: Arc<TestClock>,
        notifier: Arc<FakePresenceChangeNotifier>,
        me: UserId,
        other: UserId,
    }

    fn world() -> World {
        world_with(FakePresenceChangeNotifier::default())
    }

    fn world_with(notifier: FakePresenceChangeNotifier) -> World {
        let notifier = Arc::new(notifier);
        let me = UserId::generate();
        let other = UserId::generate();
        let users = IdentityStore {
            users: vec![
                User::register(me, PhoneNumber::parse("+2348012345001").unwrap(), t0()),
                User::register(other, PhoneNumber::parse("+2348012345002").unwrap(), t0()),
            ],
            ..Default::default()
        };
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let clock = Arc::new(TestClock::new(t0()));
        let uc = BlockUser::new(
            Arc::new(FakeBlockRepository {
                store: store.clone(),
            }),
            Arc::new(FakeUserRepository {
                store: Arc::new(Mutex::new(users)),
            }),
            notifier.clone(),
            clock.clone(),
        );
        World {
            uc,
            store,
            clock,
            notifier,
            me,
            other,
        }
    }

    #[tokio::test]
    async fn blocking_an_existing_user_records_the_block_at_the_current_time() {
        let w = world();

        let block = w.uc.execute(w.me, w.other).await.unwrap();

        assert_eq!((block.blocker_id, block.blocked_id), (w.me, w.other));
        assert_eq!(block.created_at, t0());
        assert_eq!(w.store.lock().unwrap().blocks.len(), 1);
    }

    #[tokio::test]
    async fn blocking_yourself_is_refused_and_nothing_is_stored() {
        let w = world();

        let err = w.uc.execute(w.me, w.me).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::CannotBlockSelf)
        ));
        assert!(w.store.lock().unwrap().blocks.is_empty());
    }

    #[tokio::test]
    async fn blocking_a_user_that_does_not_exist_is_a_not_found_and_stores_nothing() {
        let w = world();
        let ghost = UserId::generate();

        let err = w.uc.execute(w.me, ghost).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::TargetUserNotFound { user_id } if user_id == ghost
        ));
        assert!(w.store.lock().unwrap().blocks.is_empty());
    }

    #[tokio::test]
    async fn blocking_twice_keeps_the_first_timestamp_and_one_row() {
        let w = world();
        w.uc.execute(w.me, w.other).await.unwrap();
        w.clock.advance(Duration::seconds(60));

        let again = w.uc.execute(w.me, w.other).await.unwrap();

        assert_eq!(again.created_at, t0());
        assert_eq!(w.store.lock().unwrap().blocks.len(), 1);
    }

    #[tokio::test]
    async fn a_block_tells_presence_which_pair_changed() {
        let w = world();
        w.uc.execute(w.me, w.other).await.unwrap();
        assert_eq!(
            *w.notifier.calls.lock().unwrap(),
            vec![RecordedChange::Pair(w.me, w.other)]
        );
    }

    #[tokio::test]
    async fn a_refused_block_tells_presence_nothing() {
        let w = world();
        w.uc.execute(w.me, w.me).await.unwrap_err();
        w.uc.execute(w.me, UserId::generate()).await.unwrap_err();
        assert!(w.notifier.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failing_notifier_does_not_undo_the_block() {
        let w = world_with(FakePresenceChangeNotifier {
            fail: true,
            ..Default::default()
        });
        w.uc.execute(w.me, w.other).await.unwrap();
        assert_eq!(w.store.lock().unwrap().blocks.len(), 1);
    }
}

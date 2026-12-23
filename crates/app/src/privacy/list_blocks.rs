//! [`ListBlocks`]: the caller's own blocks.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::privacy::{BlockRepository, UserBlock};

use crate::error::UseCaseError;

/// Lists the blocks the caller has created.
pub struct ListBlocks {
    blocks: Arc<dyn BlockRepository>,
}

impl ListBlocks {
    /// Builds the use case.
    pub fn new(blocks: Arc<dyn BlockRepository>) -> Self {
        Self { blocks }
    }

    /// The blocks `blocker_id` created, newest first. A single read; there is
    /// no way to ask who blocked the caller, so being blocked stays private.
    pub async fn execute(&self, blocker_id: UserId) -> Result<Vec<UserBlock>, UseCaseError> {
        Ok(self.blocks.list_for_blocker(blocker_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{Duration, TimeZone, Utc};

    use super::*;
    use crate::privacy::testing::{FakeBlockRepository, SharedStore, Store};

    #[tokio::test]
    async fn lists_only_my_blocks_newest_first_and_never_blocks_against_me() {
        let t0 = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let (me, b, c, d) = (
            UserId::generate(),
            UserId::generate(),
            UserId::generate(),
            UserId::generate(),
        );
        let store: SharedStore = Arc::new(Mutex::new(Store {
            blocks: vec![
                UserBlock::new(me, b, t0).unwrap(),
                UserBlock::new(me, c, t0 + Duration::seconds(5)).unwrap(),
                UserBlock::new(d, me, t0 + Duration::seconds(9)).unwrap(),
            ],
            ..Default::default()
        }));
        let uc = ListBlocks::new(Arc::new(FakeBlockRepository { store }));

        let mine = uc.execute(me).await.unwrap();

        let blocked: Vec<UserId> = mine.iter().map(|x| x.blocked_id).collect();
        assert_eq!(blocked, vec![c, b]);
    }

    #[tokio::test]
    async fn a_user_with_no_blocks_gets_an_empty_list() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = ListBlocks::new(Arc::new(FakeBlockRepository { store }));

        assert!(uc.execute(UserId::generate()).await.unwrap().is_empty());
    }
}

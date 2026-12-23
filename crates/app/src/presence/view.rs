//! [`PresenceView`]: what one viewer may know about one user's activity. The
//! single place the privacy rules live, shared by a viewer's own lookup and by
//! the push to watchers, so the two can never disagree.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::{
    LastSeenRepository, PresenceRelations, PresenceSnapshot, PresenceTracker,
};

/// Builds presence snapshots under the privacy rules.
pub struct PresenceView {
    relations: Arc<dyn PresenceRelations>,
    tracker: Arc<dyn PresenceTracker>,
    last_seen: Arc<dyn LastSeenRepository>,
    clock: Arc<dyn Clock>,
}

impl PresenceView {
    /// Builds the view over its ports.
    pub fn new(
        relations: Arc<dyn PresenceRelations>,
        tracker: Arc<dyn PresenceTracker>,
        last_seen: Arc<dyn LastSeenRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            relations,
            tracker,
            last_seen,
            clock,
        }
    }

    /// What `viewer` may know about `target`, or `None` if the two share no
    /// conversation and the viewer may not ask at all.
    ///
    /// Rules, in order:
    ///
    /// 1. A user always sees their own status.
    /// 2. Otherwise the two must share a conversation, else `None`.
    /// 3. If either side has presence sharing off (the setting is mutual) or
    ///    either has blocked the other, the snapshot is hidden: no online state
    ///    and no last seen.
    /// 4. Otherwise it is visible, with the real online state and last seen.
    ///
    /// # Errors
    ///
    /// Storage failures only.
    pub async fn snapshot(
        &self,
        viewer: UserId,
        target: UserId,
    ) -> Result<Option<PresenceSnapshot>, DomainError> {
        if viewer != target {
            if !self.relations.share_conversation(viewer, target).await? {
                return Ok(None);
            }
            let hidden = !self.relations.shares_presence(viewer).await?
                || !self.relations.shares_presence(target).await?
                || self.relations.blocked_either_way(viewer, target).await?;
            if hidden {
                return Ok(Some(PresenceSnapshot::hidden(target)));
            }
        }
        let now = self.clock.now();
        let is_online = self.tracker.is_online(target, now).await?;
        let last_seen_at = self.last_seen.get(target).await?;
        Ok(Some(PresenceSnapshot::visible(
            target,
            is_online,
            last_seen_at,
        )))
    }
}

//! The [`LocationSharingRepository`] port: persistence for location-sharing
//! sessions. The Postgres row holds session state only — coordinates
//! themselves live in Redis behind [`super::LocationUpdateStore`], never
//! here.

use chrono::{DateTime, Utc};
use kudicall_common::{LocationSharingSessionId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::LocationSharingSession;

/// Location-sharing session persistence.
#[async_trait::async_trait]
pub trait LocationSharingRepository: Send + Sync {
    /// Persist a freshly started session.
    async fn create(&self, session: &LocationSharingSession) -> Result<(), DomainError>;

    /// Scoped by both `id` and `sharer_id` — a non-sharer and a nonexistent
    /// id are indistinguishable. Used by the sharer-only mutations
    /// (pause/resume/end/post-update).
    async fn find_for_sharer(
        &self,
        id: LocationSharingSessionId,
        sharer_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError>;

    /// Scoped by both `id` and `user_id`, where `user_id` may be either the
    /// sharer or the recipient. Used by participant reads (history lookup).
    async fn find_for_participant(
        &self,
        id: LocationSharingSessionId,
        user_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError>;

    /// Persist a session's current mutable state (`status`/`ended_at`)
    /// after a lifecycle transition.
    async fn save(&self, session: &LocationSharingSession) -> Result<(), DomainError>;

    /// Every session where `user_id` is sharer or recipient, currently
    /// `Active` and not past `expires_at`, most-recently-started first.
    async fn list_active_for_user(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<LocationSharingSession>, DomainError>;
}

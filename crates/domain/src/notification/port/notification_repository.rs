//! The [`NotificationRepository`] port: the in-app notification feed.

use kudicall_common::{NotificationId, UserId};

use crate::error::DomainError;
use crate::notification::entity::{FeedPage, FeedPageRequest, Notification};

/// Whether a notification's owner wants this category, and whether an
/// optional `is_read` filter was applied to a list query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeedFilter {
    /// Restrict to read (`Some(true)`) or unread (`Some(false)`) rows, or
    /// return both (`None`).
    pub is_read: Option<bool>,
}

/// Reads and writes the notification feed. Ownership is enforced by every
/// method taking the caller's `user_id` and scoping the query to it — there
/// is no "get by id" without an owner, matching the codebase's established
/// BOLA-safe pattern (`geo::AddressRepository`).
#[async_trait::async_trait]
pub trait NotificationRepository: Send + Sync {
    /// Persist a new notification. The caller (an app-layer use case) has
    /// already checked the owner's preference gate and assigned the id and
    /// `created_at`; this method always persists what it is given.
    async fn create(&self, notification: &Notification) -> Result<Notification, DomainError>;

    /// List one page of a user's own notifications, newest first.
    async fn list_for_user(
        &self,
        user_id: UserId,
        filter: FeedFilter,
        page: FeedPageRequest,
    ) -> Result<FeedPage<Notification>, DomainError>;

    /// Mark one of the caller's own notifications read. Idempotent — marking
    /// an already-read notification succeeds and returns it unchanged.
    /// Returns [`DomainError::NotificationNotFound`] if no notification with
    /// that id belongs to the caller (never distinguishes "doesn't exist"
    /// from "belongs to someone else" — same BOLA-safe shape as
    /// `AddressRepository::delete`).
    async fn mark_read(
        &self,
        user_id: UserId,
        id: NotificationId,
    ) -> Result<Notification, DomainError>;
}

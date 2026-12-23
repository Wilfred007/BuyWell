//! Durable persistence and lifecycle correlation for offline-contact calls.

use crate::calls::OfflineContactCall;
use crate::error::DomainError;
use crate::identity::PhoneNumber;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;

/// Atomic persistence for offline-contact call attempts.
#[async_trait::async_trait]
pub trait OfflineContactCallRepository: Send + Sync {
    /// Whether this number belongs to an active KudiCall account.
    async fn belongs_to_active_user(&self, phone: &PhoneNumber) -> Result<bool, DomainError>;
    /// Persist an attempt before provider dial-out begins.
    async fn create(&self, call: &OfflineContactCall) -> Result<(), DomainError>;
    /// Find a tracked attempt by its durable LiveKit room correlation.
    async fn find_by_room(&self, room: &str) -> Result<Option<OfflineContactCall>, DomainError>;
    /// Transition ringing to accepted. Returns false for absent/already-moved rows.
    async fn mark_accepted(&self, room: &str, now: DateTime<Utc>) -> Result<bool, DomainError>;
    /// Claim the terminal transition exactly once.
    async fn mark_ended(
        &self,
        room: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<OfflineContactCall>, DomainError>;
    /// Resolve the caller's safe display name for the post-call invitation.
    async fn caller_display_name(&self, caller: UserId) -> Result<String, DomainError>;
}

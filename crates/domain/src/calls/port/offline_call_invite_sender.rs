//! SMS invitation delivery after an offline-contact call terminates.

use crate::error::DomainError;
use crate::identity::PhoneNumber;

/// Sends the one post-attempt app invitation to the offline contact.
#[async_trait::async_trait]
pub trait OfflineCallInviteSender: Send + Sync {
    /// Deliver the invitation using a display-safe caller name.
    async fn send_invite(&self, phone: &PhoneNumber, caller_name: &str) -> Result<(), DomainError>;
}

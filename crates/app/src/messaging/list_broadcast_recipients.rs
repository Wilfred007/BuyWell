//! List mutually engaged customers eligible for a store broadcast.

use crate::error::UseCaseError;
use kudicall_common::{StoreId, UserId};
use kudicall_domain::messaging::{BroadcastRecipient, ChatBroadcastRepository};
use std::sync::Arc;

/// Input for keyset-paginated eligible-recipient listing.
#[derive(Debug, Clone, Copy)]
pub struct ListBroadcastRecipientsCommand {
    /// Store whose eligible customers are requested.
    pub store_id: StoreId,
    /// Current owner or team member.
    pub actor_id: UserId,
    /// Last user id returned by the previous page.
    pub before: Option<UserId>,
    /// Requested page size.
    pub limit: u32,
}

/// Lists recipients while the repository enforces store authorization.
pub struct ListBroadcastRecipients {
    broadcasts: Arc<dyn ChatBroadcastRepository>,
}

impl ListBroadcastRecipients {
    /// Creates the recipient-listing use case.
    pub fn new(broadcasts: Arc<dyn ChatBroadcastRepository>) -> Self {
        Self { broadcasts }
    }

    /// Returns one bounded page of mutually engaged customers.
    pub async fn execute(
        &self,
        command: ListBroadcastRecipientsCommand,
    ) -> Result<Vec<BroadcastRecipient>, UseCaseError> {
        Ok(self
            .broadcasts
            .list_eligible(
                command.store_id,
                command.actor_id,
                command.before,
                command.limit.clamp(1, 100),
            )
            .await?)
    }
}

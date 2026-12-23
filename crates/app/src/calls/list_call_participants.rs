//! [`ListCallParticipants`]: participant-authorized live presence read.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::{CallParticipantRepository, CallRepository};
use kudicall_domain::calls::CallParticipant;

use super::participant_access::resolve_authorized_channel;
use crate::error::UseCaseError;

/// Request for a call's currently connected participants.
pub struct ListCallParticipantsQuery {
    /// Call UUID or signaling channel identifier.
    pub call_id: String,
    /// Authenticated requester.
    pub user_id: UserId,
}

/// Lists live presence without exposing a call to unrelated users.
pub struct ListCallParticipants {
    calls: Arc<dyn CallRepository>,
    participants: Arc<dyn CallParticipantRepository>,
}

impl ListCallParticipants {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        participants: Arc<dyn CallParticipantRepository>,
    ) -> Self {
        Self {
            calls,
            participants,
        }
    }

    /// List connected presences after verifying call participation.
    ///
    /// # Transaction boundary
    ///
    /// This is a read-only snapshot and opens no app-layer transaction.
    pub async fn execute(
        &self,
        query: ListCallParticipantsQuery,
    ) -> Result<Vec<CallParticipant>, UseCaseError> {
        let (channel_id, _) =
            resolve_authorized_channel(self.calls.as_ref(), &query.call_id, query.user_id).await?;
        Ok(self.participants.list_connected(&channel_id).await?)
    }
}

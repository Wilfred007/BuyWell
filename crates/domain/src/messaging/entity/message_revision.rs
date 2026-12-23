//! Immutable retained text from before a message edit.

use crate::messaging::MessageBody;
use chrono::{DateTime, Utc};
use kudicall_common::MessageId;

#[derive(Debug, Clone, PartialEq, Eq)]
/// One historical body retained before replacement.
pub struct MessageRevision {
    /// Edited message.
    pub message_id: MessageId,
    /// Body that was replaced.
    pub previous_body: MessageBody,
    /// Prior edit time, absent for the original body.
    pub previous_edited_at: Option<DateTime<Utc>>,
    /// Time this revision was captured.
    pub replaced_at: DateTime<Utc>,
}

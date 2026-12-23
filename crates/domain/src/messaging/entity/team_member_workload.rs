//! The [`TeamMemberWorkload`] read model: one row of the team dashboard.

use kudicall_common::UserId;

/// One team member's chat workload, for the team dashboard. Not a
/// persistence-backed entity in its own right — it is assembled by
/// [`super::super::port::TeamMemberStatusRepository::workload_for_store`]
/// by joining team membership, presence, and the user's display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMemberWorkload {
    /// The team member.
    pub user_id: UserId,
    /// Their display name, for the dashboard UI.
    pub user_name: String,
    /// How many conversations are currently assigned to them.
    pub active_chat_count: u32,
    /// Whether they are currently connected.
    pub is_online: bool,
    /// Whether they have opted in to receiving new chat assignments.
    pub is_available_for_chats: bool,
}

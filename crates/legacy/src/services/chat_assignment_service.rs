use crate::{config::Config, errors::AppError, services::permission_service::PermissionService};
use chrono::{DateTime, Utc};
use log::{error, info};
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, Clone, sqlx::FromRow)]
pub struct ChatAssignment {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub store_id: Uuid,
    pub assigned_to: Uuid,
    pub assigned_by: Option<Uuid>,
    pub assignment_type: String,
    pub status: String,
    pub assigned_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamMemberStatus {
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub is_online: bool,
    pub is_available_for_chats: bool,
    pub active_chat_count: i32,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub last_assignment_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AssignmentHistoryEntry {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub from_user_id: Option<Uuid>,
    pub to_user_id: Option<Uuid>,
    pub assigned_by: Option<Uuid>,
    pub assignment_type: String,
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AssignConversationRequest {
    pub assign_to_user_id: Uuid,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TransferConversationRequest {
    pub to_user_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateAvailabilityRequest {
    pub store_id: Uuid,
    pub is_available: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamWorkloadStats {
    pub store_id: Uuid,
    pub team_members: Vec<TeamMemberWorkload>,
    pub unassigned_count: i64,
    pub total_active_chats: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamMemberWorkload {
    pub user_id: Uuid,
    pub user_name: String,
    pub active_chat_count: i32,
    pub is_online: bool,
    pub is_available: bool,
}

#[derive(Clone)]
pub struct ChatAssignmentService {
    db: Pool<Postgres>,
    config: Config,
    permission_service: Arc<PermissionService>,
}

impl ChatAssignmentService {
    pub fn new(
        db: Pool<Postgres>,
        config: Config,
        permission_service: Arc<PermissionService>,
    ) -> Self {
        Self {
            db,
            config,
            permission_service,
        }
    }

    /// Auto-assign a conversation to the best available team member
    /// Algorithm: Prioritizes online + available members with lowest workload
    /// Note: Excludes store owner from auto-assignment if team members exist
    pub async fn auto_assign_conversation(
        &self,
        conversation_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<ChatAssignment>, AppError> {
        info!(
            "Auto-assigning conversation {} for store {}",
            conversation_id, store_id
        );

        // Get store owner ID to exclude from auto-assignment
        let store_owner_id: Option<Uuid> =
            sqlx::query_scalar("SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'")
                .bind(store_id)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    error!("Failed to fetch store owner: {}", e);
                    AppError::DatabaseError(format!("Failed to fetch store owner: {}", e))
                })?;

        // Add diagnostic logging to understand why no team members are found
        let total_team_members: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM store_team_members WHERE store_id = $1 AND (invitation_token IS NULL OR status = 'active')"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let with_reply_permission: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM store_team_members 
             WHERE store_id = $1 
             AND (invitation_token IS NULL OR status = 'active')
             AND permissions->'chat'->>'can_reply' = 'true'",
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let online_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM store_team_members stm
             LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
             WHERE stm.store_id = $1 
             AND (stm.invitation_token IS NULL OR stm.status = 'active')
             AND COALESCE(tms.is_online, false) = true"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let available_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM store_team_members stm
             LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
             WHERE stm.store_id = $1 
             AND (stm.invitation_token IS NULL OR stm.status = 'active')
             AND COALESCE(tms.is_available_for_chats, true) = true"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let total_with_tokens: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM store_team_members WHERE store_id = $1 AND invitation_token IS NOT NULL"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        info!(
            "[Auto-Assignment] [Diagnostics] Store {} team member stats: total_accepted={}, total_with_tokens={}, with_reply_permission={}, online={}, available={}",
            store_id, total_team_members, total_with_tokens, with_reply_permission, online_count, available_count
        );

        if let Some(owner_id) = store_owner_id {
            info!(
                "[Auto-Assignment] [Diagnostics] Excluding store owner {} from auto-assignment",
                owner_id
            );
        }

        // Find best candidate team member (excluding store owner)
        // Strategy: Prioritize online + available members, but fall back to available offline members
        let candidate = if let Some(owner_id) = store_owner_id {
            // First try to find online + available members
            let online_candidate = sqlx::query_as::<_, (Uuid, i32)>(
                "SELECT stm.user_id, COALESCE(tms.active_chat_count, 0) as workload
                 FROM store_team_members stm
                 LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
                 WHERE stm.store_id = $1 
                   AND stm.user_id != $2
                   AND (stm.invitation_token IS NULL OR stm.status = 'active')
                   AND stm.permissions->'chat'->>'can_reply' = 'true'
                   AND COALESCE(tms.is_online, false) = true
                   AND COALESCE(tms.is_available_for_chats, true) = true
                 ORDER BY COALESCE(tms.active_chat_count, 0) ASC, 
                          tms.last_activity_at DESC NULLS LAST
                 LIMIT 1"
            )
            .bind(store_id)
            .bind(owner_id)
            .fetch_optional(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to find online auto-assign candidate: {}", e);
                AppError::DatabaseError(format!("Failed to find assignee: {}", e))
            })?;

            // If no online members found, fall back to available offline members
            if online_candidate.is_some() {
                online_candidate
            } else {
                info!(
                    "[Auto-Assignment] No online team members found, falling back to available offline members"
                );
                sqlx::query_as::<_, (Uuid, i32)>(
                    "SELECT stm.user_id, COALESCE(tms.active_chat_count, 0) as workload
                     FROM store_team_members stm
                     LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
                     WHERE stm.store_id = $1 
                       AND stm.user_id != $2
                       AND (stm.invitation_token IS NULL OR stm.status = 'active')
                       AND stm.permissions->'chat'->>'can_reply' = 'true'
                       AND COALESCE(tms.is_available_for_chats, true) = true
                     ORDER BY COALESCE(tms.is_online, false) DESC,
                              COALESCE(tms.active_chat_count, 0) ASC, 
                              tms.last_activity_at DESC NULLS LAST
                     LIMIT 1"
                )
                .bind(store_id)
                .bind(owner_id)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    error!("Failed to find offline auto-assign candidate: {}", e);
                    AppError::DatabaseError(format!("Failed to find assignee: {}", e))
                })?
            }
        } else {
            // If no owner found, fall back to original query (shouldn't happen normally)
            // First try online members
            let online_candidate = sqlx::query_as::<_, (Uuid, i32)>(
                "SELECT stm.user_id, COALESCE(tms.active_chat_count, 0) as workload
                 FROM store_team_members stm
                 LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
                 WHERE stm.store_id = $1 
                   AND (stm.invitation_token IS NULL OR stm.status = 'active')
                   AND stm.permissions->'chat'->>'can_reply' = 'true'
                   AND COALESCE(tms.is_online, false) = true
                   AND COALESCE(tms.is_available_for_chats, true) = true
                 ORDER BY COALESCE(tms.active_chat_count, 0) ASC, 
                          tms.last_activity_at DESC NULLS LAST
                 LIMIT 1"
            )
            .bind(store_id)
            .fetch_optional(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to find online auto-assign candidate: {}", e);
                AppError::DatabaseError(format!("Failed to find assignee: {}", e))
            })?;

            // If no online members found, fall back to available offline members
            if online_candidate.is_some() {
                online_candidate
            } else {
                info!(
                    "[Auto-Assignment] No online team members found, falling back to available offline members"
                );
                sqlx::query_as::<_, (Uuid, i32)>(
                    "SELECT stm.user_id, COALESCE(tms.active_chat_count, 0) as workload
                     FROM store_team_members stm
                     LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
                     WHERE stm.store_id = $1 
                       AND (stm.invitation_token IS NULL OR stm.status = 'active')
                       AND stm.permissions->'chat'->>'can_reply' = 'true'
                       AND COALESCE(tms.is_available_for_chats, true) = true
                     ORDER BY COALESCE(tms.is_online, false) DESC,
                              COALESCE(tms.active_chat_count, 0) ASC, 
                              tms.last_activity_at DESC NULLS LAST
                     LIMIT 1"
                )
                .bind(store_id)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    error!("Failed to find offline auto-assign candidate: {}", e);
                    AppError::DatabaseError(format!("Failed to find assignee: {}", e))
                })?
            }
        };

        if let Some((user_id, _workload)) = candidate {
            // Create assignment
            let assignment = self
                .create_assignment(conversation_id, store_id, user_id, None, "auto")
                .await?;

            info!(
                "Auto-assigned conversation {} to user {} and set team_participant_id",
                conversation_id, user_id
            );

            // Fetch team member name for logging
            let team_member_name = sqlx::query_scalar::<_, String>(
                "SELECT COALESCE(first_name || ' ' || last_name, first_name, email, 'Unknown') 
                 FROM users WHERE id = $1",
            )
            .bind(user_id)
            .fetch_optional(&self.db)
            .await
            .unwrap_or_else(|_| None)
            .unwrap_or_else(|| "Unknown".to_string());

            info!(
                "[Auto-Assignment] ✅ Conversation {} assigned to team member: {} (ID: {}, assignment_id: {})",
                conversation_id, team_member_name, user_id, assignment.id
            );

            Ok(Some(assignment))
        } else {
            info!(
                "No available team members for auto-assignment of conversation {}",
                conversation_id
            );

            // Mark conversation as unassigned
            sqlx::query(
                "UPDATE conversations SET unassigned_at = NOW(), updated_at = NOW() WHERE id = $1",
            )
            .bind(conversation_id)
            .execute(&self.db)
            .await
            .map_err(|e| {
                AppError::DatabaseError(format!("Failed to mark conversation as unassigned: {}", e))
            })?;

            Ok(None)
        }
    }

    /// Manually assign a conversation to a specific team member
    pub async fn manually_assign_conversation(
        &self,
        conversation_id: Uuid,
        store_id: Uuid,
        assign_to_user_id: Uuid,
        assigned_by: Uuid,
        reason: Option<String>,
    ) -> Result<ChatAssignment, AppError> {
        // Validate assigner has permission
        let has_permission = self
            .permission_service
            .has_permission(assigned_by, store_id, "chat.can_assign")
            .await?;

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to assign chats".to_string(),
            ));
        }

        // Validate assignee has can_reply permission
        let assignee_can_reply = self
            .permission_service
            .has_permission(assign_to_user_id, store_id, "chat.can_reply")
            .await?;

        if !assignee_can_reply {
            return Err(AppError::BadRequestError(
                "Assignee does not have permission to reply to chats".to_string(),
            ));
        }

        // Create assignment
        let assignment = self
            .create_assignment(
                conversation_id,
                store_id,
                assign_to_user_id,
                Some(assigned_by),
                "manual",
            )
            .await?;

        // Clear unassigned_at
        sqlx::query(
            "UPDATE conversations SET unassigned_at = NULL, updated_at = NOW() WHERE id = $1",
        )
        .bind(conversation_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to clear unassigned timestamp: {}", e))
        })?;

        info!(
            "Manually assigned conversation {} to user {} by user {}",
            conversation_id, assign_to_user_id, assigned_by
        );

        Ok(assignment)
    }

    /// Transfer a conversation from one team member to another
    pub async fn transfer_conversation(
        &self,
        conversation_id: Uuid,
        to_user_id: Uuid,
        requested_by: Uuid,
        reason: String,
    ) -> Result<ChatAssignment, AppError> {
        // Get current assignment
        let current = self.get_current_assignment(conversation_id).await?;

        let current_assignment = current.ok_or_else(|| {
            AppError::NotFoundError("Conversation is not currently assigned".to_string())
        })?;

        // Check permission: either the current assignee or someone with can_assign
        let is_current_assignee = current_assignment.assigned_to == requested_by;
        let has_assign_permission = self
            .permission_service
            .has_permission(requested_by, current_assignment.store_id, "chat.can_assign")
            .await?;

        if !is_current_assignee && !has_assign_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to transfer this chat".to_string(),
            ));
        }

        // Validate new assignee has can_reply permission
        let new_assignee_can_reply = self
            .permission_service
            .has_permission(to_user_id, current_assignment.store_id, "chat.can_reply")
            .await?;

        if !new_assignee_can_reply {
            return Err(AppError::BadRequestError(
                "New assignee does not have permission to reply to chats".to_string(),
            ));
        }

        // Mark current assignment as transferred
        sqlx::query(
            "UPDATE chat_assignments SET status = 'transferred', updated_at = NOW() WHERE id = $1",
        )
        .bind(current_assignment.id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to mark assignment as transferred: {}", e))
        })?;

        // Create new assignment
        let new_assignment = sqlx::query_as::<_, ChatAssignment>(
            "INSERT INTO chat_assignments (conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, created_at, updated_at)
             VALUES ($1, $2, $3, $4, 'transfer', 'active', NOW(), NOW(), NOW())
             RETURNING *"
        )
        .bind(conversation_id)
        .bind(current_assignment.store_id)
        .bind(to_user_id)
        .bind(requested_by)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to create transfer assignment: {}", e)))?;

        // Record in history
        self.record_assignment_history(
            conversation_id,
            Some(current_assignment.assigned_to),
            Some(to_user_id),
            Some(requested_by),
            "transfer",
            Some(reason),
        )
        .await?;

        info!(
            "Transferred conversation {} from user {} to user {}",
            conversation_id, current_assignment.assigned_to, to_user_id
        );

        Ok(new_assignment)
    }

    /// Unassign a conversation (return to unassigned queue)
    pub async fn unassign_conversation(
        &self,
        conversation_id: Uuid,
        requested_by: Uuid,
    ) -> Result<(), AppError> {
        // Get current assignment
        let current = self.get_current_assignment(conversation_id).await?;

        let current_assignment = current.ok_or_else(|| {
            AppError::NotFoundError("Conversation is not currently assigned".to_string())
        })?;

        // Check permission
        let has_permission = self
            .permission_service
            .has_permission(requested_by, current_assignment.store_id, "chat.can_assign")
            .await?;

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to unassign chats".to_string(),
            ));
        }

        // Mark assignment as transferred (effectively unassigned)
        sqlx::query(
            "UPDATE chat_assignments SET status = 'transferred', updated_at = NOW() WHERE id = $1",
        )
        .bind(current_assignment.id)
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to unassign conversation: {}", e)))?;

        // Mark conversation as unassigned
        sqlx::query(
            "UPDATE conversations SET unassigned_at = NOW(), updated_at = NOW() WHERE id = $1",
        )
        .bind(conversation_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to mark conversation as unassigned: {}", e))
        })?;

        // Record in history
        self.record_assignment_history(
            conversation_id,
            Some(current_assignment.assigned_to),
            None,
            Some(requested_by),
            "unassign",
            None,
        )
        .await?;

        info!("Unassigned conversation {}", conversation_id);

        Ok(())
    }

    /// Mark a conversation as resolved
    pub async fn resolve_conversation(
        &self,
        conversation_id: Uuid,
        requested_by: Uuid,
    ) -> Result<(), AppError> {
        // Get current assignment
        let current = self.get_current_assignment(conversation_id).await?;

        let current_assignment = current.ok_or_else(|| {
            AppError::NotFoundError("Conversation is not currently assigned".to_string())
        })?;

        // Check permission: either the assignee or someone with can_assign
        let is_assignee = current_assignment.assigned_to == requested_by;
        let has_assign_permission = self
            .permission_service
            .has_permission(requested_by, current_assignment.store_id, "chat.can_assign")
            .await?;

        if !is_assignee && !has_assign_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to resolve this chat".to_string(),
            ));
        }

        // Mark assignment as resolved
        sqlx::query(
            "UPDATE chat_assignments SET status = 'resolved', resolved_at = NOW(), updated_at = NOW() WHERE id = $1"
        )
        .bind(current_assignment.id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to resolve conversation: {}", e))
        })?;

        // Record in history
        self.record_assignment_history(
            conversation_id,
            Some(current_assignment.assigned_to),
            None,
            Some(requested_by),
            "resolve",
            None,
        )
        .await?;

        info!("Resolved conversation {}", conversation_id);

        Ok(())
    }

    /// Get all unassigned chats for a store
    pub async fn get_unassigned_chats(
        &self,
        store_id: Uuid,
        requested_by: Uuid,
    ) -> Result<Vec<Uuid>, AppError> {
        // Check permission
        let has_permission = self
            .permission_service
            .has_permission(requested_by, store_id, "chat.can_view")
            .await?;

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to view chats".to_string(),
            ));
        }

        let conversation_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT c.id 
             FROM conversations c
             WHERE c.store_id = $1 
               AND c.unassigned_at IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM chat_assignments ca 
                   WHERE ca.conversation_id = c.id AND ca.status = 'active'
               )
             ORDER BY c.unassigned_at ASC",
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch unassigned chats: {}", e)))?;

        Ok(conversation_ids)
    }

    /// Get all chats assigned to a specific team member
    pub async fn get_my_assigned_chats(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Vec<Uuid>, AppError> {
        let conversation_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT conversation_id 
             FROM chat_assignments 
             WHERE assigned_to = $1 AND store_id = $2 AND status = 'active'
             ORDER BY assigned_at DESC",
        )
        .bind(user_id)
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch assigned chats: {}", e)))?;

        Ok(conversation_ids)
    }

    /// Get team workload statistics for dashboard
    pub async fn get_team_workload(
        &self,
        store_id: Uuid,
        requested_by: Uuid,
    ) -> Result<TeamWorkloadStats, AppError> {
        // Check permission
        let has_permission = self
            .permission_service
            .has_permission(requested_by, store_id, "chat.can_assign")
            .await
            .unwrap_or(false)
            || self
                .permission_service
                .has_permission(requested_by, store_id, "team.can_view_members")
                .await
                .unwrap_or(false);

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to view team workload".to_string(),
            ));
        }

        // Get team member workloads
        let members = sqlx::query_as::<_, (Uuid, String, i32, bool, bool)>(
            "SELECT stm.user_id, 
                    COALESCE(u.first_name || ' ' || u.last_name, u.first_name, 'Unknown') as name,
                    COALESCE(tms.active_chat_count, 0) as active_chats,
                    COALESCE(tms.is_online, false) as is_online,
                    COALESCE(tms.is_available_for_chats, true) as is_available
             FROM store_team_members stm
             JOIN users u ON u.id = stm.user_id
             LEFT JOIN team_member_status tms ON tms.user_id = stm.user_id AND tms.store_id = stm.store_id
             WHERE stm.store_id = $1 AND stm.invitation_token IS NULL
             ORDER BY COALESCE(tms.active_chat_count, 0) DESC"
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to fetch team workload: {}", e))
        })?;

        let team_members: Vec<TeamMemberWorkload> = members
            .into_iter()
            .map(
                |(user_id, user_name, active_chat_count, is_online, is_available)| {
                    TeamMemberWorkload {
                        user_id,
                        user_name,
                        active_chat_count,
                        is_online,
                        is_available,
                    }
                },
            )
            .collect();

        let total_active_chats: i64 = team_members
            .iter()
            .map(|m| m.active_chat_count as i64)
            .sum();

        // Get unassigned count
        let unassigned_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) 
             FROM conversations c
             WHERE c.store_id = $1 
               AND c.unassigned_at IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM chat_assignments ca 
                   WHERE ca.conversation_id = c.id AND ca.status = 'active'
               )",
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to count unassigned chats: {}", e)))?;

        Ok(TeamWorkloadStats {
            store_id,
            team_members,
            unassigned_count,
            total_active_chats,
        })
    }

    /// Update team member availability for auto-assignment
    pub async fn update_team_member_availability(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        is_available: bool,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO team_member_status (user_id, store_id, is_available_for_chats, updated_at)
             VALUES ($1, $2, $3, NOW())
             ON CONFLICT (user_id, store_id) 
             DO UPDATE SET is_available_for_chats = $3, updated_at = NOW()",
        )
        .bind(user_id)
        .bind(store_id)
        .bind(is_available)
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to update availability: {}", e)))?;

        info!(
            "Updated availability for user {} in store {} to {}",
            user_id, store_id, is_available
        );

        Ok(())
    }

    /// Update team member online status
    pub async fn update_team_member_online_status(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        is_online: bool,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO team_member_status (user_id, store_id, is_online, last_activity_at, updated_at)
             VALUES ($1, $2, $3, NOW(), NOW())
             ON CONFLICT (user_id, store_id) 
             DO UPDATE SET is_online = $3, last_activity_at = NOW(), updated_at = NOW()"
        )
        .bind(user_id)
        .bind(store_id)
        .bind(is_online)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to update online status: {}", e))
        })?;

        Ok(())
    }

    /// Get all stores where a user is a team member (excluding stores they own)
    pub async fn get_user_team_stores(&self, user_id: Uuid) -> Result<Vec<Uuid>, AppError> {
        let stores = sqlx::query_scalar::<_, Uuid>(
            "SELECT DISTINCT stm.store_id
             FROM store_team_members stm
             LEFT JOIN stores s ON s.id = stm.store_id
             WHERE stm.user_id = $1
               AND (stm.invitation_token IS NULL OR stm.status = 'active')
               AND (s.owner_id IS NULL OR s.owner_id != $1)",
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch user team stores: {}", e)))?;

        Ok(stores)
    }

    /// Update online status for all stores where user is a team member
    pub async fn update_online_status_for_all_stores(
        &self,
        user_id: Uuid,
        is_online: bool,
    ) -> Result<(), AppError> {
        let stores = self.get_user_team_stores(user_id).await?;

        if stores.is_empty() {
            info!(
                "[Online Status] User {} is not a team member of any stores, skipping status update",
                user_id
            );
            return Ok(());
        }

        info!(
            "[Online Status] Updating online status for user {} in {} stores: {}",
            user_id,
            stores.len(),
            if is_online { "ONLINE" } else { "OFFLINE" }
        );

        // Batch all updates into a single query for better performance
        // This reduces lock contention and improves query speed significantly
        sqlx::query(
            "INSERT INTO team_member_status (user_id, store_id, is_online, last_activity_at, updated_at)
             SELECT $1, unnest($2::uuid[]), $3, NOW(), NOW()
             ON CONFLICT (user_id, store_id) 
             DO UPDATE SET 
                 is_online = EXCLUDED.is_online, 
                 last_activity_at = NOW(), 
                 updated_at = NOW()"
        )
        .bind(user_id)
        .bind(&stores[..] as &[Uuid])
        .bind(is_online)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!(
                "Failed to batch update online status for user {}: {}",
                user_id, e
            ))
        })?;

        info!(
            "[Online Status] ✅ Updated user {} status to {} for {} stores",
            user_id,
            if is_online { "ONLINE" } else { "OFFLINE" },
            stores.len()
        );

        Ok(())
    }

    // ========== Helper Methods ==========

    /// Create a new assignment record
    async fn create_assignment(
        &self,
        conversation_id: Uuid,
        store_id: Uuid,
        assigned_to: Uuid,
        assigned_by: Option<Uuid>,
        assignment_type: &str,
    ) -> Result<ChatAssignment, AppError> {
        let assignment = sqlx::query_as::<_, ChatAssignment>(
            "INSERT INTO chat_assignments (conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, 'active', NOW(), NOW(), NOW())
             RETURNING *"
        )
        .bind(conversation_id)
        .bind(store_id)
        .bind(assigned_to)
        .bind(assigned_by)
        .bind(assignment_type)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to create assignment: {}", e)))?;

        // Record in history
        self.record_assignment_history(
            conversation_id,
            None,
            Some(assigned_to),
            assigned_by,
            assignment_type,
            None,
        )
        .await?;

        Ok(assignment)
    }

    /// Get the current active assignment for a conversation
    async fn get_current_assignment(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<ChatAssignment>, AppError> {
        let assignment = sqlx::query_as::<_, ChatAssignment>(
            "SELECT * FROM chat_assignments WHERE conversation_id = $1 AND status = 'active' LIMIT 1"
        )
        .bind(conversation_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to fetch current assignment: {}", e))
        })?;

        Ok(assignment)
    }

    /// Record an assignment change in history
    async fn record_assignment_history(
        &self,
        conversation_id: Uuid,
        from_user_id: Option<Uuid>,
        to_user_id: Option<Uuid>,
        assigned_by: Option<Uuid>,
        assignment_type: &str,
        reason: Option<String>,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO chat_assignment_history (conversation_id, from_user_id, to_user_id, assigned_by, assignment_type, reason, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, NOW())"
        )
        .bind(conversation_id)
        .bind(from_user_id)
        .bind(to_user_id)
        .bind(assigned_by)
        .bind(assignment_type)
        .bind(reason)
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to record assignment history: {}", e))
        })?;

        Ok(())
    }
}

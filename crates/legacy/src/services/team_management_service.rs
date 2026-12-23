use crate::{
    config::Config,
    errors::AppError,
    services::permission_service::{GranularPermissions, PermissionService, SimplePermissions},
};
use chrono::{DateTime, Utc};
use log::info;
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamMember {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub permissions: GranularPermissions,
    pub joined_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // User details
    pub user_name: String,
    pub user_email: Option<String>,
    pub user_phone: Option<String>,
    pub user_image: Option<String>,
    pub location: Option<String>,
    pub is_owner: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamMemberResponse {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub permissions: SimplePermissions,
    pub joined_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // User details
    pub user_name: String,
    pub user_email: Option<String>,
    pub user_phone: Option<String>,
    pub user_image: Option<String>,
    pub location: Option<String>,
    pub is_owner: bool,
}

impl From<TeamMember> for TeamMemberResponse {
    fn from(member: TeamMember) -> Self {
        TeamMemberResponse {
            id: member.id,
            user_id: member.user_id,
            store_id: member.store_id,
            permissions: member.permissions.collapse(),
            joined_at: member.joined_at,
            updated_at: member.updated_at,
            user_name: member.user_name,
            user_email: member.user_email,
            user_phone: member.user_phone,
            user_image: member.user_image,
            location: member.location,
            is_owner: member.is_owner,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamMemberSummary {
    pub total_members: i64,
    pub active_members: i64,
    pub pending_invitations: i64,
    pub members_by_permission_level: std::collections::HashMap<String, i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AddTeamMemberRequest {
    pub store_id: Uuid,
    pub user_id: Uuid,
    pub location: Option<String>,
    pub permissions: SimplePermissions,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UpdatePermissionsRequest {
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub location: Option<String>,
    pub permissions: SimplePermissions,
}

#[derive(Clone)]
pub struct TeamManagementService {
    db: Pool<Postgres>,
    config: Config,
    permission_service: PermissionService,
}

impl TeamManagementService {
    pub fn new(db: Pool<Postgres>, config: Config, permission_service: PermissionService) -> Self {
        Self {
            db,
            config,
            permission_service,
        }
    }

    /// Helper function to construct Cloudflare image URL from image ID
    fn get_image_url(&self, image_id: &str) -> String {
        format!(
            "{}/{}/public",
            self.config.cloudflare.delivery_url, image_id
        )
    }

    /// Get all team members for a store
    pub async fn get_team_members(
        &self,
        store_id: Uuid,
        requested_by: Uuid,
    ) -> Result<Vec<TeamMember>, AppError> {
        // Check if user has permission to view team members
        if !self
            .permission_service
            .has_permission(requested_by, store_id, "team.can_view_members")
            .await?
        {
            return Err(AppError::AuthorizationError(
                "You don't have permission to view team members".to_string(),
            ));
        }

        // Get team members with user details
        let members = sqlx::query_as::<_, (
            Uuid, Uuid, Uuid, serde_json::Value, DateTime<Utc>, DateTime<Utc>,
            String, Option<String>, Option<String>, Option<String>, Option<String>
        )>(
            "SELECT stm.id, stm.user_id, stm.store_id, stm.permissions, stm.created_at, stm.updated_at,
                    COALESCE(u.first_name || ' ' || u.last_name, u.first_name, 'Unknown') as user_name,
                    u.email, u.phone_number, u.profile_image_id, stm.location
             FROM store_team_members stm
             JOIN users u ON stm.user_id = u.id
             WHERE stm.store_id = $1 AND stm.status = 'active'
             ORDER BY stm.created_at ASC"
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch team members: {}", e)))?;

        // Get store owner
        let store_owner_id =
            sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM stores WHERE id = $1")
                .bind(store_id)
                .fetch_one(&self.db)
                .await
                .map_err(|e| {
                    AppError::DatabaseError(format!("Failed to fetch store owner: {}", e))
                })?;

        let mut result = Vec::new();

        // Add store owner first
        let owner_details = sqlx::query_as::<
            _,
            (String, Option<String>, Option<String>, Option<String>),
        >(
            "SELECT COALESCE(first_name || ' ' || last_name, first_name, 'Unknown') as user_name,
                    email, phone_number, profile_image_id
             FROM users WHERE id = $1",
        )
        .bind(store_owner_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch owner details: {}", e)))?;

        result.push(TeamMember {
            id: store_owner_id,
            user_id: store_owner_id,
            store_id,
            permissions: self.permission_service.get_owner_permissions(),
            joined_at: Utc::now(),
            updated_at: Utc::now(),
            user_name: owner_details.0,
            user_email: owner_details.1,
            user_phone: owner_details.2,
            user_image: owner_details.3.map(|id| self.get_image_url(&id)),
            location: None, // Store owner doesn't have location in team_members table
            is_owner: true,
        });

        // Add team members
        for (
            id,
            user_id,
            store_id,
            permissions_json,
            joined_at,
            updated_at,
            user_name,
            user_email,
            user_phone,
            user_image,
            location,
        ) in members
        {
            let permissions = serde_json::from_value::<GranularPermissions>(permissions_json)
                .map_err(|e| {
                    AppError::SerializationError(format!("Invalid permission format: {}", e))
                })?;

            result.push(TeamMember {
                id,
                user_id,
                store_id,
                permissions,
                joined_at,
                updated_at,
                user_name,
                user_email,
                user_phone,
                user_image: user_image.map(|id| self.get_image_url(&id)),
                location,
                is_owner: false,
            });
        }

        Ok(result)
    }

    /// Add a new team member (immediately added, no invitation flow)
    pub async fn add_team_member(
        &self,
        request: AddTeamMemberRequest,
        added_by: Uuid,
    ) -> Result<TeamMember, AppError> {
        // Check if the user has permission to invite/add members
        let has_permission = self
            .permission_service
            .has_permission(added_by, request.store_id, "team.can_invite_members")
            .await?;

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to add team members".to_string(),
            ));
        }

        let user_id = request.user_id;

        // Check if user is already a team member
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2)",
        )
        .bind(request.store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check existing member: {}", e)))?;

        if exists {
            return Err(AppError::ConflictError(
                "User is already a team member".to_string(),
            ));
        }

        // Prevent adding store owner as team member
        let is_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
        )
        .bind(request.store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check store ownership: {}", e)))?;

        if is_owner {
            return Err(AppError::BadRequestError(
                "Cannot add store owner as team member".to_string(),
            ));
        }

        // Expand simple permissions to granular
        let permissions = request.permissions.expand();

        // Validate permissions (ensure they don't exceed adder's permissions)
        // Get adder's permissions
        let adder_permissions = self
            .permission_service
            .get_user_permissions(added_by, request.store_id)
            .await?
            .ok_or_else(|| {
                AppError::AuthorizationError(
                    "You don't have permission to add team members".to_string(),
                )
            })?;

        // Simple validation: check if adder has all the permissions they're trying to grant
        if permissions.store_profile.is_some() && adder_permissions.store_profile.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant store_profile permission you don't have".to_string(),
            ));
        }
        if permissions.products.is_some() && adder_permissions.products.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant products permission you don't have".to_string(),
            ));
        }
        if permissions.orders.is_some() && adder_permissions.orders.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant orders permission you don't have".to_string(),
            ));
        }
        if permissions.requests.is_some() && adder_permissions.requests.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant requests permission you don't have".to_string(),
            ));
        }
        if permissions.team.is_some() && adder_permissions.team.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant team permission you don't have".to_string(),
            ));
        }
        if permissions.admin.is_some() && adder_permissions.admin.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant admin permission you don't have".to_string(),
            ));
        }
        if permissions.chat.is_some() && adder_permissions.chat.is_none() {
            return Err(AppError::AuthorizationError(
                "Cannot grant chat permission you don't have".to_string(),
            ));
        }

        // Serialize granular permissions for DB
        let permissions_json = serde_json::to_value(&permissions).map_err(|e| {
            AppError::SerializationError(format!("Failed to serialize permissions: {}", e))
        })?;

        // Insert team member immediately (status="active", no invitation token)
        sqlx::query(
            "INSERT INTO store_team_members 
             (store_id, user_id, location, permissions, status, invited_by, invited_at, created_at, updated_at) 
             VALUES ($1, $2, $3, $4, 'active', $5, NOW(), NOW(), NOW())"
        )
        .bind(request.store_id)
        .bind(user_id)
        .bind(&request.location)
        .bind(permissions_json)
        .bind(added_by)
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to add team member: {}", e)))?;

        // Clear cached permissions
        self.permission_service.clear_permission_cache().await;

        // Log the team member addition
        self.log_team_action(request.store_id, added_by, "member_added", Some(user_id))
            .await?;

        // Fetch the added team member
        let member_data = sqlx::query_as::<_, (
            Uuid, Uuid, Uuid, serde_json::Value, DateTime<Utc>, DateTime<Utc>,
            String, Option<String>, Option<String>, Option<String>, Option<String>
        )>(
            "SELECT stm.id, stm.user_id, stm.store_id, stm.permissions, stm.created_at, stm.updated_at,
                    COALESCE(u.first_name || ' ' || u.last_name, u.first_name, 'Unknown') as user_name,
                    u.email, u.phone_number, u.profile_image_id, stm.location
             FROM store_team_members stm
             JOIN users u ON stm.user_id = u.id
             WHERE stm.store_id = $1 AND stm.user_id = $2"
        )
        .bind(request.store_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch added team member: {}", e)))?;

        let (
            id,
            user_id,
            store_id,
            permissions_json,
            created_at,
            updated_at,
            user_name,
            user_email,
            user_phone,
            user_image,
            location,
        ) = member_data.ok_or_else(|| {
            AppError::NotFoundError("Team member not found after addition".to_string())
        })?;

        let permissions =
            serde_json::from_value::<GranularPermissions>(permissions_json).map_err(|e| {
                AppError::SerializationError(format!("Invalid permission format: {}", e))
            })?;

        info!(
            "User {} added user {} to store {}",
            added_by, user_id, request.store_id
        );

        Ok(TeamMember {
            id,
            user_id,
            store_id,
            permissions,
            joined_at: created_at,
            updated_at,
            user_name,
            user_email,
            user_phone,
            user_image: user_image.map(|id| self.get_image_url(&id)),
            location,
            is_owner: false,
        })
    }

    /// Remove a team member
    pub async fn remove_team_member(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        removed_by: Uuid,
    ) -> Result<(), AppError> {
        // Check if user has permission to remove team members
        if !self
            .permission_service
            .has_permission(removed_by, store_id, "team.can_remove_members")
            .await?
        {
            return Err(AppError::AuthorizationError(
                "You don't have permission to remove team members".to_string(),
            ));
        }

        // Prevent removing store owner
        let is_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check store ownership: {}", e)))?;

        if is_owner {
            return Err(AppError::BadRequestError(
                "Cannot remove store owner from team".to_string(),
            ));
        }

        // Prevent self-removal (unless they're the owner)
        if user_id == removed_by {
            return Err(AppError::BadRequestError(
                "Cannot remove yourself from the team".to_string(),
            ));
        }

        // Remove team member
        let rows_affected =
            sqlx::query("DELETE FROM store_team_members WHERE store_id = $1 AND user_id = $2")
                .bind(store_id)
                .bind(user_id)
                .execute(&self.db)
                .await
                .map_err(|e| {
                    AppError::DatabaseError(format!("Failed to remove team member: {}", e))
                })?
                .rows_affected();

        if rows_affected == 0 {
            return Err(AppError::NotFoundError("Team member not found".to_string()));
        }

        // Clear cached permissions
        self.permission_service.clear_permission_cache().await;

        // Log the removal
        self.log_team_action(store_id, removed_by, "member_removed", Some(user_id))
            .await?;

        info!(
            "User {} removed user {} from store {}",
            removed_by, user_id, store_id
        );
        Ok(())
    }

    /// Update team member permissions
    pub async fn update_member_permissions(
        &self,
        request: UpdatePermissionsRequest,
        updated_by: Uuid,
    ) -> Result<TeamMember, AppError> {
        // Check if user has permission to edit permissions
        if !self
            .permission_service
            .has_permission(updated_by, request.store_id, "team.can_edit_permissions")
            .await?
        {
            return Err(AppError::AuthorizationError(
                "You don't have permission to edit team member permissions".to_string(),
            ));
        }

        // Prevent editing store owner permissions
        let is_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
        )
        .bind(request.store_id)
        .bind(request.user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check store ownership: {}", e)))?;

        if is_owner {
            return Err(AppError::BadRequestError(
                "Cannot modify store owner permissions".to_string(),
            ));
        }

        // Expand simple permissions to granular
        let granular_permissions = request.permissions.expand();

        // Update permissions using the permission service
        self.permission_service
            .update_user_permissions(
                request.user_id,
                request.store_id,
                &granular_permissions,
                updated_by,
            )
            .await?;

        // Update location if provided
        if request.location.is_some() {
            sqlx::query(
                "UPDATE store_team_members SET location = $1, updated_at = NOW() 
                 WHERE store_id = $2 AND user_id = $3",
            )
            .bind(&request.location)
            .bind(request.store_id)
            .bind(request.user_id)
            .execute(&self.db)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to update location: {}", e)))?;
        }

        // Log the permission update
        self.log_team_action(
            request.store_id,
            updated_by,
            "permissions_updated",
            Some(request.user_id),
        )
        .await?;

        // Fetch the updated team member
        let member_data = sqlx::query_as::<_, (
            Uuid, Uuid, Uuid, serde_json::Value, DateTime<Utc>, DateTime<Utc>,
            String, Option<String>, Option<String>, Option<String>, Option<String>
        )>(
            "SELECT stm.id, stm.user_id, stm.store_id, stm.permissions, stm.created_at, stm.updated_at,
                    COALESCE(u.first_name || ' ' || u.last_name, u.first_name, 'Unknown') as user_name,
                    u.email, u.phone_number, u.profile_image_id, stm.location
             FROM store_team_members stm
             JOIN users u ON stm.user_id = u.id
             WHERE stm.store_id = $1 AND stm.user_id = $2"
        )
        .bind(request.store_id)
        .bind(request.user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch updated team member: {}", e)))?;

        let (
            id,
            user_id,
            store_id,
            permissions_json,
            created_at,
            updated_at,
            user_name,
            user_email,
            user_phone,
            user_image,
            location,
        ) = member_data
            .ok_or_else(|| AppError::NotFoundError("Team member not found".to_string()))?;

        let permissions =
            serde_json::from_value::<GranularPermissions>(permissions_json).map_err(|e| {
                AppError::SerializationError(format!("Invalid permission format: {}", e))
            })?;

        Ok(TeamMember {
            id,
            user_id,
            store_id,
            permissions,
            joined_at: created_at,
            updated_at,
            user_name,
            user_email,
            user_phone,
            user_image: user_image.map(|id| self.get_image_url(&id)),
            location,
            is_owner: false,
        })
    }

    /// Get team summary statistics
    pub async fn get_team_summary(
        &self,
        store_id: Uuid,
        requested_by: Uuid,
    ) -> Result<TeamMemberSummary, AppError> {
        // Check if user has permission to view team members
        if !self
            .permission_service
            .has_permission(requested_by, store_id, "team.can_view_members")
            .await?
        {
            return Err(AppError::AuthorizationError(
                "You don't have permission to view team statistics".to_string(),
            ));
        }

        // Get active members count (including owner)
        let active_members = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) + 1 FROM store_team_members WHERE store_id = $1 AND status = 'active'",
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to count active members: {}", e)))?;

        // Get pending invitations count
        let pending_invitations = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM store_team_members 
             WHERE store_id = $1 AND invitation_token IS NOT NULL AND invitation_expires_at > NOW()"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to count pending invitations: {}", e)))?;

        // TODO: Implement permission level categorization
        let mut members_by_permission_level = std::collections::HashMap::new();
        members_by_permission_level.insert("owner".to_string(), 1);
        members_by_permission_level.insert("manager".to_string(), 0);
        members_by_permission_level.insert("staff".to_string(), active_members - 1);

        Ok(TeamMemberSummary {
            total_members: active_members + pending_invitations,
            active_members,
            pending_invitations,
            members_by_permission_level,
        })
    }

    /// Check if user is a team member of any store
    pub async fn get_user_stores(&self, user_id: Uuid) -> Result<Vec<Uuid>, AppError> {
        let store_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT DISTINCT store_id FROM (
                SELECT id as store_id FROM stores WHERE user_id = $1
                UNION
                SELECT store_id FROM store_team_members WHERE user_id = $1 AND status = 'active'
            ) combined_stores",
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch user stores: {}", e)))?;

        Ok(store_ids)
    }

    /// Transfer store ownership (advanced feature)
    pub async fn transfer_ownership(
        &self,
        store_id: Uuid,
        new_owner_id: Uuid,
        current_owner_id: Uuid,
    ) -> Result<(), AppError> {
        // Verify current ownership
        let is_current_owner = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND user_id = $2)",
        )
        .bind(store_id)
        .bind(current_owner_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to verify ownership: {}", e)))?;

        if !is_current_owner {
            return Err(AppError::AuthorizationError(
                "Only store owner can transfer ownership".to_string(),
            ));
        }

        // Verify new owner is a team member
        let is_team_member = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2)",
        )
        .bind(store_id)
        .bind(new_owner_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to verify team membership: {}", e)))?;

        if !is_team_member {
            return Err(AppError::BadRequestError(
                "New owner must be a team member".to_string(),
            ));
        }

        // Start transaction for ownership transfer
        let mut tx =
            self.db.begin().await.map_err(|e| {
                AppError::DatabaseError(format!("Failed to start transaction: {}", e))
            })?;

        // Update store ownership
        sqlx::query("UPDATE stores SET user_id = $1, updated_at = NOW() WHERE id = $2")
            .bind(new_owner_id)
            .bind(store_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                AppError::DatabaseError(format!("Failed to update store ownership: {}", e))
            })?;

        // Remove new owner from team members (they're now the owner)
        sqlx::query("DELETE FROM store_team_members WHERE store_id = $1 AND user_id = $2")
            .bind(store_id)
            .bind(new_owner_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                AppError::DatabaseError(format!("Failed to remove new owner from team: {}", e))
            })?;

        // Add previous owner as team member with manager permissions
        let manager_permissions = self.permission_service.get_default_permissions("manager");
        let permissions_json = serde_json::to_value(&manager_permissions).map_err(|e| {
            AppError::SerializationError(format!("Failed to serialize permissions: {}", e))
        })?;

        sqlx::query(
            "INSERT INTO store_team_members (store_id, user_id, permissions, created_at, updated_at) 
             VALUES ($1, $2, $3, NOW(), NOW())"
        )
        .bind(store_id)
        .bind(current_owner_id)
        .bind(permissions_json)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to add previous owner to team: {}", e)))?;

        // Commit transaction
        tx.commit().await.map_err(|e| {
            AppError::DatabaseError(format!("Failed to commit ownership transfer: {}", e))
        })?;

        // Clear all cached permissions
        self.permission_service.clear_permission_cache().await;

        // Log the ownership transfer
        self.log_team_action(
            store_id,
            current_owner_id,
            "ownership_transferred",
            Some(new_owner_id),
        )
        .await?;

        info!(
            "Ownership of store {} transferred from {} to {}",
            store_id, current_owner_id, new_owner_id
        );
        Ok(())
    }

    /// Log team management actions for audit trail
    async fn log_team_action(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        action: &str,
        target_user_id: Option<Uuid>,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO store_audit_logs (store_id, user_id, action, entity_type, entity_id, metadata, created_at) 
             VALUES ($1, $2, $3, $4, $5, $6, NOW())",
        )
        .bind(store_id)
        .bind(user_id)
        .bind(action)
        .bind("team_member")
        .bind(target_user_id)
        .bind(serde_json::json!({
            "action": action,
            "target_user_id": target_user_id
        }))
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to log team action: {}", e)))?;

        Ok(())
    }
}

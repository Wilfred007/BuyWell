use crate::{
    config::Config,
    errors::AppError,
    models::auth::otp::TermiiSmsRequest,
    services::permission_service::{GranularPermissions, PermissionService, SimplePermissions},
};
use chrono::{DateTime, Duration, Utc};
use log::{error, info};
use rand::{distributions::Alphanumeric, Rng};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct TeamInvitation {
    pub id: Uuid,
    pub store_id: Uuid,
    pub user_id: Option<Uuid>,
    pub email: Option<String>,
    pub phone_number: Option<String>,
    pub location: Option<String>,
    pub permissions: GranularPermissions,
    pub invitation_token: String,
    pub invitation_expires_at: DateTime<Utc>,
    pub invited_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InvitationRequest {
    pub store_id: Uuid,
    pub user_id: Option<Uuid>,
    pub email: Option<String>,
    pub phone_number: Option<String>,
    pub location: Option<String>,
    pub permissions: SimplePermissions,
    pub expires_in_hours: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InvitationResponse {
    pub invitation_token: String,
    pub expires_at: DateTime<Utc>,
    pub invitation_link: String,
}

pub struct TeamInvitationService {
    db: Pool<Postgres>,
    config: Config,
    permission_service: Arc<PermissionService>,
    http_client: Client,
}

impl TeamInvitationService {
    pub fn new(
        db: Pool<Postgres>,
        config: Config,
        permission_service: Arc<PermissionService>,
    ) -> Self {
        Self {
            db,
            config,
            permission_service,
            http_client: Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("Failed to create HTTP client"),
        }
    }

    /// Create a new team invitation
    pub async fn create_invitation(
        &self,
        request: InvitationRequest,
        invited_by: Uuid,
    ) -> Result<InvitationResponse, AppError> {
        // Check if the inviter has permission to invite members
        let has_permission = self
            .permission_service
            .has_permission(invited_by, request.store_id, "team.can_invite_members")
            .await?;

        if !has_permission {
            return Err(AppError::AuthorizationError(
                "You don't have permission to invite team members".to_string(),
            ));
        }

        // Expand simple permissions to granular
        let permissions = request.permissions.expand();

        // Validate permissions (ensure they don't exceed inviter's permissions)
        self.validate_invitation_permissions(&permissions, invited_by, request.store_id)
            .await?;

        // Validate input
        if request.user_id.is_none() && request.email.is_none() && request.phone_number.is_none() {
            return Err(AppError::ValidationError(
                "Either user_id, email, or phone number must be provided".to_string(),
            ));
        }

        // Check if user is already a team member (if identifying info is provided)
        if let Some(user_id) = request.user_id {
            let exists = self
                .check_existing_member_by_id(request.store_id, user_id)
                .await?;
            if exists {
                return Err(AppError::ConflictError(
                    "User is already a team member".to_string(),
                ));
            }
        } else if let Some(email) = &request.email {
            let exists = self
                .check_existing_member_by_email(request.store_id, email)
                .await?;
            if exists {
                return Err(AppError::ConflictError(
                    "User is already a team member".to_string(),
                ));
            }
        }

        // Generate secure invitation token
        let invitation_token = self.generate_secure_token();

        // Set expiration (default 72 hours)
        let expires_in_hours = request.expires_in_hours.unwrap_or(72);
        let expires_at = Utc::now() + Duration::hours(expires_in_hours as i64);

        // Resolve user_id
        // 1. If user_id provided, use it
        // 2. If email provided, look up user
        // 3. If phone provided, look up user
        let user_id = if let Some(uid) = request.user_id {
            Some(uid)
        } else if let Some(email) = &request.email {
            self.find_user_by_email(email).await?
        } else if let Some(phone) = &request.phone_number {
            self.find_user_by_phone(phone).await?
        } else {
            None
        };

        // Check if user is already a team member (after resolving user_id from phone/email)
        if let Some(uid) = user_id {
            let exists = self
                .check_existing_member_by_id(request.store_id, uid)
                .await?;
            if exists {
                return Err(AppError::ConflictError(
                    "User is already a team member".to_string(),
                ));
            }
        }

        // Serialize granular permissions for DB
        let permissions_json = serde_json::to_value(&permissions).map_err(|e| {
            AppError::SerializationError(format!("Failed to serialize permissions: {}", e))
        })?;

        // Set appropriate status based on whether user exists/is identified
        // If user_id is known, they're immediately active and don't need invitation token
        let status = if user_id.is_some() {
            "active"
        } else {
            "pending"
        };

        // If user is immediately active (user_id known), clear invitation token
        // Otherwise, keep token for them to accept later
        let final_token = if user_id.is_some() {
            None // No token needed if user is immediately active
        } else {
            Some(invitation_token.clone()) // Keep token for pending invitations
        };
        let final_expires_at = if user_id.is_some() {
            None // No expiration if user is immediately active
        } else {
            Some(expires_at)
        };

        sqlx::query(
            "INSERT INTO store_team_members 
             (store_id, user_id, email, phone_number, location, permissions, invitation_token, invitation_expires_at, status, invited_by, invited_at, created_at, updated_at) 
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NOW(), NOW(), NOW())"
        )
        .bind(request.store_id)
        .bind(user_id)
        .bind(&request.email)
        .bind(&request.phone_number)
        .bind(&request.location)
        .bind(permissions_json)
        .bind(&final_token)
        .bind(&final_expires_at)
        .bind(status)
        .bind(invited_by)
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to create invitation: {}", e)))?;

        // Log the invitation creation
        self.log_invitation_action(
            request.store_id,
            invited_by,
            "invitation_created",
            &invitation_token,
        )
        .await?;

        // Generate invitation link
        let invitation_link = format!(
            "{}/accept-invitation?token={}",
            self.config.frontend.frontend_url, invitation_token
        );

        // Send invitation notification (but not if only user_id is provided logic? - simplified to try sending anyway if fields exist)
        self.send_invitation_notification(&request, &invitation_link)
            .await?;

        Ok(InvitationResponse {
            invitation_token,
            expires_at,
            invitation_link,
        })
    }

    /// Accept an invitation
    pub async fn accept_invitation(
        &self,
        invitation_token: &str,
        user_id: Uuid,
    ) -> Result<(), AppError> {
        // Find and validate invitation
        let invitation = sqlx::query_as::<_, (Uuid, Uuid, DateTime<Utc>, Option<Uuid>)>(
            "SELECT store_id, COALESCE(user_id, $1), invitation_expires_at, user_id 
             FROM store_team_members 
             WHERE invitation_token = $2 AND invitation_expires_at > NOW()",
        )
        .bind(user_id)
        .bind(invitation_token)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch invitation: {}", e)))?;

        let (store_id, _target_user_id, expires_at, existing_user_id) = invitation
            .ok_or_else(|| AppError::NotFoundError("Invalid or expired invitation".to_string()))?;

        // Check if invitation is expired
        if expires_at < Utc::now() {
            return Err(AppError::BadRequestError(
                "Invitation has expired".to_string(),
            ));
        }

        // Update the invitation record
        let update_result = if existing_user_id.is_some() {
            // User was pre-identified, just clear the invitation token
            sqlx::query(
                "UPDATE store_team_members 
                 SET invitation_token = NULL, invitation_expires_at = NULL, updated_at = NOW() 
                 WHERE invitation_token = $1",
            )
            .bind(invitation_token)
            .execute(&self.db)
            .await
        } else {
            // Associate the invitation with the accepting user
            sqlx::query(
                "UPDATE store_team_members 
                 SET user_id = $1, invitation_token = NULL, invitation_expires_at = NULL, updated_at = NOW() 
                 WHERE invitation_token = $2"
            )
            .bind(user_id)
            .bind(invitation_token)
            .execute(&self.db)
            .await
        };

        update_result
            .map_err(|e| AppError::DatabaseError(format!("Failed to accept invitation: {}", e)))?;

        // Log the acceptance
        self.log_invitation_action(store_id, user_id, "invitation_accepted", invitation_token)
            .await?;

        info!(
            "User {} accepted invitation for store {}",
            user_id, store_id
        );
        Ok(())
    }

    /// Revoke an invitation
    pub async fn revoke_invitation(
        &self,
        invitation_token: &str,
        revoked_by: Uuid,
    ) -> Result<(), AppError> {
        // Get invitation details for authorization check
        let invitation = sqlx::query_as::<_, (Uuid,)>(
            "SELECT store_id FROM store_team_members WHERE invitation_token = $1",
        )
        .bind(invitation_token)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch invitation: {}", e)))?;

        let (store_id,) = invitation
            .ok_or_else(|| AppError::NotFoundError("Invitation not found".to_string()))?;

        // Check if user has permission to revoke invitations
        if !self
            .permission_service
            .has_permission(revoked_by, store_id, "team.can_invite_members")
            .await?
        {
            return Err(AppError::AuthorizationError(
                "You don't have permission to revoke invitations".to_string(),
            ));
        }

        // Delete the invitation
        sqlx::query("DELETE FROM store_team_members WHERE invitation_token = $1")
            .bind(invitation_token)
            .execute(&self.db)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to revoke invitation: {}", e)))?;

        // Log the revocation
        self.log_invitation_action(store_id, revoked_by, "invitation_revoked", invitation_token)
            .await?;

        Ok(())
    }

    /// Get pending invitations for a store
    pub async fn get_pending_invitations(
        &self,
        store_id: Uuid,
        requested_by: Uuid,
    ) -> Result<Vec<TeamInvitation>, AppError> {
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

        let invitations = sqlx::query_as::<_, (
            Uuid, Uuid, Option<Uuid>, serde_json::Value, String, DateTime<Utc>, Uuid, DateTime<Utc>, Option<String>, Option<String>, Option<String>
        )>(
            "SELECT stm.id, stm.store_id, stm.user_id, stm.permissions, stm.invitation_token, stm.invitation_expires_at,
             stm.invited_by, stm.created_at, 
             COALESCE(stm.email, u.email) as email, 
             COALESCE(stm.phone_number, u.phone_number) as phone_number,
             stm.location
             FROM store_team_members stm
             LEFT JOIN users u ON stm.user_id = u.id
             WHERE stm.store_id = $1 AND stm.invitation_token IS NOT NULL AND stm.invitation_expires_at > NOW() 
             ORDER BY stm.created_at DESC"
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch pending invitations: {}", e)))?;

        let mut result = Vec::new();
        for (
            id,
            store_id,
            user_id,
            permissions_json,
            token,
            expires_at,
            invited_by,
            created_at,
            email,
            phone_number,
            location,
        ) in invitations
        {
            let permissions = serde_json::from_value::<GranularPermissions>(permissions_json)
                .map_err(|e| {
                    AppError::SerializationError(format!("Invalid permission format: {}", e))
                })?;

            result.push(TeamInvitation {
                id,
                store_id,
                user_id,
                email,
                phone_number,
                location,
                permissions,
                invitation_token: token,
                invitation_expires_at: expires_at,
                invited_by,
                created_at,
                accepted_at: None,
            });
        }

        Ok(result)
    }

    /// Clean up expired invitations (background job)
    pub async fn cleanup_expired_invitations(&self) -> Result<i64, AppError> {
        let deleted_count = sqlx::query(
            "DELETE FROM store_team_members 
             WHERE invitation_token IS NOT NULL AND invitation_expires_at < NOW()",
        )
        .execute(&self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to cleanup expired invitations: {}", e))
        })?
        .rows_affected();

        if deleted_count > 0 {
            info!("Cleaned up {} expired invitations", deleted_count);
        }

        Ok(deleted_count as i64)
    }

    /// Generate cryptographically secure invitation token
    fn generate_secure_token(&self) -> String {
        rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(64)
            .map(char::from)
            .collect()
    }

    /// Check if user is already a team member by email
    async fn check_existing_member_by_email(
        &self,
        store_id: Uuid,
        email: &str,
    ) -> Result<bool, AppError> {
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
                SELECT 1 FROM store_team_members stm 
                JOIN users u ON stm.user_id = u.id 
                WHERE stm.store_id = $1 AND u.email = $2
            )",
        )
        .bind(store_id)
        .bind(email)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check existing member: {}", e)))?;

        Ok(exists)
    }

    /// Check if user is already a team member by id
    async fn check_existing_member_by_id(
        &self,
        store_id: Uuid,
        user_id: Uuid,
    ) -> Result<bool, AppError> {
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
                SELECT 1 FROM store_team_members 
                WHERE store_id = $1 AND user_id = $2
            )",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to check existing member: {}", e)))?;

        Ok(exists)
    }

    /// Find user by email
    async fn find_user_by_email(&self, email: &str) -> Result<Option<Uuid>, AppError> {
        let user_id =
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT id FROM users WHERE email = $1")
                .bind(email)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    AppError::DatabaseError(format!("Failed to find user by email: {}", e))
                })?
                .flatten();

        Ok(user_id)
    }

    /// Find user by phone number
    async fn find_user_by_phone(&self, phone: &str) -> Result<Option<Uuid>, AppError> {
        let user_id =
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT id FROM users WHERE phone_number = $1")
                .bind(phone)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    AppError::DatabaseError(format!("Failed to find user by phone: {}", e))
                })?
                .flatten();

        Ok(user_id)
    }

    /// Log invitation actions for audit trail
    async fn log_invitation_action(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        action: &str,
        invitation_token: &str,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO store_audit_logs (store_id, user_id, action, entity_type, metadata, created_at) \
             VALUES ($1, $2, $3, $4, $5, NOW())"
        )
        .bind(store_id)
        .bind(user_id)
        .bind(action)
        .bind("team_invitation")
        .bind(serde_json::json!({
            "invitation_token": invitation_token,
            "action": action
        }))
        .execute(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to log invitation action: {}", e)))?;

        Ok(())
    }

    /// Send invitation notification via SMS using Termii
    async fn send_invitation_notification(
        &self,
        request: &InvitationRequest,
        invitation_link: &str,
    ) -> Result<(), AppError> {
        // Only send SMS if phone number is provided
        if let Some(phone_number) = &request.phone_number {
            self.send_sms_invitation(phone_number, invitation_link)
                .await?;
        }

        // TODO: Add email invitation logic here if needed
        // if let Some(email) = &request.email {
        //     self.send_email_invitation(email, invitation_link).await?;
        // }

        Ok(())
    }

    /// Send SMS invitation using Termii API
    async fn send_sms_invitation(
        &self,
        phone_number: &str,
        invitation_link: &str,
    ) -> Result<(), AppError> {
        let message = format!(
            "You have been invited to join a team on KudiCall! Click here to accept: {}",
            invitation_link
        );

        let formatted_number = if phone_number.starts_with('+') {
            phone_number[1..].to_string()
        } else {
            phone_number.to_string()
        };

        info!("Sending team invitation SMS to: {}", formatted_number);
        info!("Using sender ID: {}", self.config.termii.from); // Add this line
        info!("Message content: {}", message); // Add this line

        let request = TermiiSmsRequest {
            api_key: self.config.termii.api_key.clone(),
            to: formatted_number,
            from: self.config.termii.from.clone(),
            sms: message,
            channel: "dnd".to_string(),
        };

        let url = format!("{}/api/sms/send", self.config.termii.base_url);
        info!("Termii URL: {}", url); // Add this line

        let response = self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    AppError::ExternalServiceError("Termii API request timed out".to_string())
                } else if e.is_connect() {
                    AppError::ExternalServiceError("Failed to connect to Termii API".to_string())
                } else {
                    AppError::ExternalServiceError(format!("Failed to send invitation SMS: {}", e))
                }
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Termii API error for invitation SMS: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Termii API error: {}",
                error_text
            )));
        }

        let sms_response: crate::models::auth::otp::TermiiSmsResponse =
            response.json().await.map_err(|e| {
                AppError::SerializationError(format!("Failed to parse Termii response: {}", e))
            })?;

        // Add this logging
        info!("Termii API response: {:?}", sms_response);

        if let Some(code) = &sms_response.code {
            if code != "ok" {
                return Err(AppError::ExternalServiceError(format!(
                    "Termii API error: {}",
                    sms_response.message
                )));
            }
        }

        info!("Team invitation SMS sent successfully to {}", phone_number);
        Ok(())
    }

    async fn validate_invitation_permissions(
        &self,
        requested_permissions: &GranularPermissions,
        inviter_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        let inviter_permissions = self
            .permission_service
            .get_user_permissions(inviter_id, store_id)
            .await?
            .ok_or_else(|| {
                AppError::AuthorizationError("Inviter has no permissions in this store".to_string())
            })?;

        // Check each permission category
        if requested_permissions
            .store_profile
            .as_ref()
            .map_or(false, |p| p.can_edit)
            && !inviter_permissions
                .store_profile
                .as_ref()
                .map_or(false, |p| p.can_edit)
        {
            return Err(AppError::AuthorizationError(
                "Cannot grant store profile edit permission you don't have".to_string(),
            ));
        }

        if requested_permissions
            .products
            .as_ref()
            .map_or(false, |p| p.can_create)
            && !inviter_permissions
                .products
                .as_ref()
                .map_or(false, |p| p.can_create)
        {
            return Err(AppError::AuthorizationError(
                "Cannot grant product creation permission you don't have".to_string(),
            ));
        }

        if requested_permissions
            .chat
            .as_ref()
            .map_or(false, |p| p.can_view)
            && !inviter_permissions
                .chat
                .as_ref()
                .map_or(false, |p| p.can_view)
        {
            return Err(AppError::AuthorizationError(
                "Cannot grant chat view permission you don't have".to_string(),
            ));
        }

        // Add similar checks for other permissions...

        Ok(())
    }
}

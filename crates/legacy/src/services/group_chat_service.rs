use crate::{
    config::Config,
    errors::AppError,
    models::group_chat::*,
    services::encryption_service::EncryptionService,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::{DateTime, Utc};
use log::{error, info};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct GroupChatService {
    db: PgPool,
    config: Config,
}

impl GroupChatService {
    pub fn new(db: PgPool, config: Config) -> Self {
        Self { db, config }
    }

    /// Create a new group conversation
    pub async fn create_group(
        &self,
        creator_id: Uuid,
        req: CreateGroupRequest,
    ) -> Result<GroupConversationDto, AppError> {
        // Validation
        if req.name.trim().is_empty() || req.name.len() > 60 {
            return Err(AppError::ValidationError(
                "Name must be 1-60 characters".into(),
            ));
        }

        if let Some(desc) = &req.description {
            if desc.len() > 100 {
                return Err(AppError::ValidationError(
                    "Description max 100 characters".into(),
                ));
            }
        }

        if req.member_ids.is_empty() {
            return Err(AppError::ValidationError(
                "At least one member required".into(),
            ));
        }

        info!(
            "Creating group '{}' by user {} with {} members",
            req.name,
            creator_id,
            req.member_ids.len()
        );

        // Start transaction
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // 1. Create conversation
        let conversation_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO conversations (
                conversation_type,
                name,
                description,
                image_url,
                store_id,
                room_name
            ) VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id
            "#,
        )
        .bind("group")
        .bind(&req.name)
        .bind(&req.description)
        .bind(&req.image_url)
        .bind(&req.store_id)
        .bind(format!("chat-{}", Uuid::new_v4()))
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to create group conversation: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Created group conversation: {}", conversation_id);

        // 1b. Create a shared symmetric encryption key for the group.
        // Mirrors the 1:1 scheme: the base64 symmetric key is stored directly in
        // key_encrypted_for_user1 and read back by ChatService::get_conversation_key_bytes.
        // All group members share this single conversation key (the encryption model is
        // per-conversation, not per-participant — see the group chat spec).
        let group_key_bytes = EncryptionService::generate_key();
        let group_key_b64 = general_purpose::STANDARD.encode(&group_key_bytes);

        let key_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO conversation_encryption_keys (
                conversation_id,
                key_encrypted_for_user1,
                key_encrypted_for_user2
            )
            VALUES ($1, $2, $2)
            RETURNING id
            "#,
        )
        .bind(conversation_id)
        .bind(&group_key_b64)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to create group encryption key: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        sqlx::query(
            r#"
            UPDATE conversations
            SET encryption_key_id = $1, updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(key_id)
        .bind(conversation_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to link group encryption key: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // 2. Add creator as owner
        sqlx::query(
            r#"
            INSERT INTO conversation_participants (conversation_id, user_id, role)
            VALUES ($1, $2, 'owner')
            "#,
        )
        .bind(conversation_id)
        .bind(creator_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to add creator as owner: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // 3. Add other members
        for member_id in &req.member_ids {
            if *member_id == creator_id {
                continue; // Skip creator (already added)
            }

            sqlx::query(
                r#"
                INSERT INTO conversation_participants (conversation_id, user_id, role)
                VALUES ($1, $2, 'member')
                ON CONFLICT (conversation_id, user_id) DO NOTHING
                "#,
            )
            .bind(conversation_id)
            .bind(member_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to add member {}: {}", member_id, e);
                AppError::DatabaseError(e.to_string())
            })?;
        }

        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Successfully created group: {}", conversation_id);

        // 4. Fetch and return full DTO
        self.get_group_conversation(conversation_id, creator_id)
            .await
    }

    /// Get group conversation with participants
    pub async fn get_group_conversation(
        &self,
        conversation_id: Uuid,
        viewer_id: Uuid,
    ) -> Result<GroupConversationDto, AppError> {
        // Verify viewer is a participant
        self.verify_participant(conversation_id, viewer_id).await?;

        // Get conversation
        let conv: (
            String,
            Option<String>,
            Option<String>,
            Option<Uuid>,
            Option<DateTime<Utc>>,
            DateTime<Utc>,
        ) = sqlx::query_as(
            r#"
            SELECT name, description, image_url, store_id, last_message_at, created_at
            FROM conversations
            WHERE id = $1 AND conversation_type = 'group'
            "#,
        )
        .bind(conversation_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get group conversation: {}", e);
            AppError::NotFoundError("Group conversation not found".into())
        })?;

        // Get participants
        let participants = self.get_participants_info(conversation_id).await?;

        // Get unread count for this viewer
        let unread_count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(DISTINCT m.id)
            FROM messages m
            WHERE m.conversation_id = $1
            AND m.sender_id != $2
            AND NOT EXISTS (
                SELECT 1 FROM message_reads mr
                WHERE mr.message_id = m.id AND mr.user_id = $2
            )
            "#,
        )
        .bind(conversation_id)
        .bind(viewer_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        Ok(GroupConversationDto {
            id: conversation_id.to_string(),
            conversation_type: "group".to_string(),
            name: conv.0,
            description: conv.1,
            image_url: conv.2,
            store_id: conv.3.map(|id| id.to_string()),
            participants,
            last_message_at: conv.4,
            unread_count,
            created_at: conv.5,
        })
    }

    /// Get participant info with user details
    async fn get_participants_info(
        &self,
        conversation_id: Uuid,
    ) -> Result<Vec<ParticipantInfo>, AppError> {
        let rows = sqlx::query(
            r#"
            SELECT
                cp.user_id,
                cp.role,
                COALESCE(u.first_name || ' ' || u.last_name, u.first_name, u.email, 'Unknown') AS name,
                u.profile_image_id
            FROM conversation_participants cp
            JOIN users u ON u.id = cp.user_id
            WHERE cp.conversation_id = $1 AND cp.left_at IS NULL
            ORDER BY cp.role DESC, cp.joined_at ASC
            "#,
        )
        .bind(conversation_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get participants: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let delivery_url = &self.config.cloudflare.delivery_url;

        let participants = rows
            .into_iter()
            .map(|row| ParticipantInfo {
                user_id: row.get::<Uuid, _>("user_id").to_string(),
                name: row.get("name"),
                // Build the Cloudflare delivery URL from the stored image id, matching
                // the convention used elsewhere (e.g. auth/user, wallet handlers).
                profile_image_url: row
                    .get::<Option<String>, _>("profile_image_id")
                    .map(|id| format!("{}/{}/public", delivery_url, id)),
                role: row.get("role"),
            })
            .collect();

        Ok(participants)
    }

    /// Verify user is an active participant
    pub async fn verify_participant(
        &self,
        conversation_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), AppError> {
        let exists: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM conversation_participants
                WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL
            )
            "#,
        )
        .bind(conversation_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to verify participant: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if !exists {
            return Err(AppError::AuthorizationError(
                "Not a member of this group".into(),
            ));
        }

        Ok(())
    }

    /// Mark messages as read for a user
    pub async fn mark_messages_read(
        &self,
        conversation_id: Uuid,
        user_id: Uuid,
        message_ids: Vec<Uuid>,
    ) -> Result<(), AppError> {
        self.verify_participant(conversation_id, user_id).await?;

        for message_id in message_ids {
            sqlx::query(
                r#"
                INSERT INTO message_reads (message_id, user_id)
                VALUES ($1, $2)
                ON CONFLICT (message_id, user_id) DO NOTHING
                "#,
            )
            .bind(message_id)
            .bind(user_id)
            .execute(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to mark message as read: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;
        }

        Ok(())
    }

    /// Check if message is read by all participants (except sender)
    pub async fn is_read_by_all(
        &self,
        message_id: Uuid,
        conversation_id: Uuid,
    ) -> Result<bool, AppError> {
        let result: (i64, i64) = sqlx::query_as(
            r#"
            WITH active_members AS (
                SELECT COUNT(*) as total
                FROM conversation_participants
                WHERE conversation_id = $2 AND left_at IS NULL
            ),
            read_count AS (
                SELECT COUNT(DISTINCT user_id) as read_by
                FROM message_reads
                WHERE message_id = $1
            )
            SELECT 
                (SELECT total FROM active_members) - 1 as expected,  -- Minus sender
                (SELECT read_by FROM read_count) as actual
            "#,
        )
        .bind(message_id)
        .bind(conversation_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to check read_by_all status: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(result.1 >= result.0 && result.0 > 0)
    }

    /// Get active participant IDs
    pub async fn get_active_participants(
        &self,
        conversation_id: Uuid,
    ) -> Result<Vec<Uuid>, AppError> {
        let ids = sqlx::query_scalar(
            r#"
            SELECT user_id FROM conversation_participants
            WHERE conversation_id = $1 AND left_at IS NULL
            "#,
        )
        .bind(conversation_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get active participants: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(ids)
    }

    /// Check if a conversation is a group
    pub async fn is_group_conversation(&self, conversation_id: Uuid) -> Result<bool, AppError> {
        let conv_type: Option<String> = sqlx::query_scalar(
            "SELECT conversation_type FROM conversations WHERE id = $1",
        )
        .bind(conversation_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to check conversation type: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(conv_type == Some("group".to_string()))
    }

    /// Get all unread message IDs for a user in a conversation
    pub async fn get_unread_message_ids(
        &self,
        conversation_id: Uuid,
        user_id: Uuid,
    ) -> Result<Vec<Uuid>, AppError> {
        let message_ids: Vec<Uuid> = sqlx::query_scalar(
            r#"
            SELECT m.id FROM messages m
            WHERE m.conversation_id = $1
            AND m.sender_id != $2
            AND NOT EXISTS (
                SELECT 1 FROM message_reads mr
                WHERE mr.message_id = m.id AND mr.user_id = $2
            )
            "#,
        )
        .bind(conversation_id)
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get unread message IDs: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(message_ids)
    }
}

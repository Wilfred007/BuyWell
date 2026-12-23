use crate::{
    config::Config,
    errors::AppError,
    models::broadcast_channel::*,
};
use chrono::{DateTime, Utc};
use log::{error, info};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct BroadcastChannelService {
    db: PgPool,
    config: Config,
}

impl BroadcastChannelService {
    pub fn new(db: PgPool, config: Config) -> Self {
        Self { db, config }
    }

    /// Create a new broadcast channel
    pub async fn create_channel(
        &self,
        owner_id: Uuid,
        req: CreateBroadcastChannelRequest,
    ) -> Result<BroadcastChannelDto, AppError> {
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
            "Creating broadcast channel '{}' by user {} with {} members",
            req.name,
            owner_id,
            req.member_ids.len()
        );

        // Start transaction
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Create channel
        let channel_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO broadcast_channels (owner_id, name, description, image_url, store_id)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id
            "#,
        )
        .bind(owner_id)
        .bind(&req.name)
        .bind(&req.description)
        .bind(&req.image_url)
        .bind(&req.store_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to create broadcast channel: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Created broadcast channel: {}", channel_id);

        // Add members
        for member_id in &req.member_ids {
            // Fetch member info. users.name is NULL for most users, so build a
            // display name from first_name/last_name (matching the rest of the app),
            // falling back to the name column. Snapshot may still be NULL if a user
            // has no name fields at all, so reads downstream must tolerate NULL.
            let member_info: Option<(Option<String>, Option<String>)> = sqlx::query_as(
                r#"
                SELECT
                    COALESCE(
                        NULLIF(TRIM(COALESCE(first_name, '') || ' ' || COALESCE(last_name, '')), ''),
                        name
                    ) AS name,
                    profile_image_id
                FROM users WHERE id = $1
                "#,
            )
            .bind(member_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to fetch member info: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            if let Some((name, profile_image_id)) = member_info {
                // Store the full Cloudflare delivery URL, not the raw image id
                // (matches the convention used elsewhere in the app).
                let profile_image_url = profile_image_id
                    .map(|id| format!("{}/{}/public", self.config.cloudflare.delivery_url, id));
                sqlx::query(
                    r#"
                    INSERT INTO broadcast_channel_members (channel_id, user_id, name, profile_image_url)
                    VALUES ($1, $2, $3, $4)
                    ON CONFLICT (channel_id, user_id) DO NOTHING
                    "#,
                )
                .bind(channel_id)
                .bind(member_id)
                .bind(&name)
                .bind(&profile_image_url)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Failed to add member {}: {}", member_id, e);
                    AppError::DatabaseError(e.to_string())
                })?;
            }
        }

        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Successfully created broadcast channel: {}", channel_id);

        // Fetch and return full DTO
        self.get_channel(channel_id, owner_id, true).await
    }

    /// Get a broadcast channel with optional message history
    pub async fn get_channel(
        &self,
        channel_id: Uuid,
        user_id: Uuid,
        include_messages: bool,
    ) -> Result<BroadcastChannelDto, AppError> {
        // Verify ownership
        self.verify_ownership(channel_id, user_id).await?;

        // Get channel
        let channel: (
            String,
            Option<String>,
            Option<String>,
            Option<Uuid>,
            DateTime<Utc>,
            DateTime<Utc>,
        ) = sqlx::query_as(
            r#"
            SELECT name, description, image_url, store_id, created_at, updated_at
            FROM broadcast_channels
            WHERE id = $1 AND deleted_at IS NULL
            "#,
        )
        .bind(channel_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get broadcast channel: {}", e);
            AppError::NotFoundError("Broadcast channel not found".into())
        })?;

        // Get store name if present
        let store_name = if let Some(store_id) = channel.3 {
            sqlx::query_scalar::<_, String>("SELECT name FROM stores WHERE id = $1")
                .bind(store_id)
                .fetch_optional(&self.db)
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        // Get members
        let members = self.get_channel_members(channel_id).await?;

        // Get messages if requested
        let messages = if include_messages {
            Some(self.get_channel_messages(channel_id).await?)
        } else {
            None
        };

        Ok(BroadcastChannelDto {
            id: channel_id.to_string(),
            name: channel.0,
            description: channel.1,
            image_url: channel.2,
            store_id: channel.3.map(|id| id.to_string()),
            store_name,
            created_at: channel.4,
            updated_at: channel.5,
            members,
            messages,
        })
    }

    /// List all channels for a user
    pub async fn list_channels(
        &self,
        owner_id: Uuid,
    ) -> Result<Vec<BroadcastChannelListItemDto>, AppError> {
        let rows = sqlx::query(
            r#"
            SELECT 
                bc.id, bc.name, bc.description, bc.image_url, bc.store_id, 
                bc.created_at, bc.updated_at,
                s.name as store_name,
                COUNT(DISTINCT bcm.id) as member_count
            FROM broadcast_channels bc
            LEFT JOIN stores s ON bc.store_id = s.id
            LEFT JOIN broadcast_channel_members bcm ON bc.id = bcm.channel_id AND bcm.removed_at IS NULL
            WHERE bc.owner_id = $1 AND bc.deleted_at IS NULL
            GROUP BY bc.id, s.name
            ORDER BY bc.updated_at DESC
            "#,
        )
        .bind(owner_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to list channels: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let mut channels = Vec::new();
        for row in rows {
            channels.push(BroadcastChannelListItemDto {
                id: row.get::<Uuid, _>("id").to_string(),
                name: row.get("name"),
                description: row.get("description"),
                image_url: row.get("image_url"),
                store_id: row.get::<Option<Uuid>, _>("store_id").map(|id| id.to_string()),
                store_name: row.get("store_name"),
                created_at: row.get("created_at"),
                updated_at: row.get("updated_at"),
                member_count: row.get("member_count"),
            });
        }

        Ok(channels)
    }

    /// Add members to a channel
    pub async fn add_members(
        &self,
        channel_id: Uuid,
        owner_id: Uuid,
        req: AddMembersRequest,
    ) -> Result<(), AppError> {
        // Verify ownership
        self.verify_ownership(channel_id, owner_id).await?;

        for member_id in &req.member_ids {
            // Fetch member info (see create_channel for why name is built this way)
            let member_info: Option<(Option<String>, Option<String>)> = sqlx::query_as(
                r#"
                SELECT
                    COALESCE(
                        NULLIF(TRIM(COALESCE(first_name, '') || ' ' || COALESCE(last_name, '')), ''),
                        name
                    ) AS name,
                    profile_image_id
                FROM users WHERE id = $1
                "#,
            )
            .bind(member_id)
            .fetch_optional(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to fetch member info: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            if let Some((name, profile_image_id)) = member_info {
                // Store the full Cloudflare delivery URL, not the raw image id
                // (matches the convention used elsewhere in the app).
                let profile_image_url = profile_image_id
                    .map(|id| format!("{}/{}/public", self.config.cloudflare.delivery_url, id));
                sqlx::query(
                    r#"
                    INSERT INTO broadcast_channel_members (channel_id, user_id, name, profile_image_url)
                    VALUES ($1, $2, $3, $4)
                    ON CONFLICT (channel_id, user_id) DO UPDATE
                    SET removed_at = NULL, name = EXCLUDED.name, profile_image_url = EXCLUDED.profile_image_url
                    "#,
                )
                .bind(channel_id)
                .bind(member_id)
                .bind(&name)
                .bind(&profile_image_url)
                .execute(&self.db)
                .await
                .map_err(|e| {
                    error!("Failed to add member {}: {}", member_id, e);
                    AppError::DatabaseError(e.to_string())
                })?;
            }
        }

        Ok(())
    }

    /// Record a broadcast message
    pub async fn record_broadcast(
        &self,
        channel_id: Uuid,
        owner_id: Uuid,
        req: RecordBroadcastRequest,
    ) -> Result<BroadcastMessageDto, AppError> {
        // Verify ownership
        self.verify_ownership(channel_id, owner_id).await?;

        // Start transaction
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Verify all DMs belong to the sender
        for delivery in &req.deliveries {
            let sender_check: Option<Uuid> = sqlx::query_scalar(
                "SELECT sender_id FROM messages WHERE id = $1",
            )
            .bind(delivery.dm_message_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to verify message sender: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            if sender_check != Some(owner_id) {
                return Err(AppError::AuthorizationError(
                    "Cannot claim messages sent by others".into(),
                ));
            }
        }

        // Create broadcast message
        let broadcast_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO broadcast_messages (channel_id, text)
            VALUES ($1, $2)
            RETURNING id
            "#,
        )
        .bind(channel_id)
        .bind(&req.text)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to create broadcast message: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Create deliveries
        for delivery in &req.deliveries {
            sqlx::query(
                r#"
                INSERT INTO broadcast_message_deliveries (broadcast_message_id, member_user_id, dm_message_id)
                VALUES ($1, $2, $3)
                "#,
            )
            .bind(broadcast_id)
            .bind(delivery.member_user_id)
            .bind(delivery.dm_message_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to create delivery: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;
        }

        // Update channel's updated_at
        sqlx::query("UPDATE broadcast_channels SET updated_at = NOW() WHERE id = $1")
            .bind(channel_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to update channel timestamp: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Fetch and return the broadcast message DTO
        self.get_broadcast_message(&self.db, broadcast_id).await
    }

    /// Delete a channel (soft delete)
    pub async fn delete_channel(
        &self,
        channel_id: Uuid,
        owner_id: Uuid,
    ) -> Result<(), AppError> {
        // Verify ownership
        self.verify_ownership(channel_id, owner_id).await?;

        sqlx::query("UPDATE broadcast_channels SET deleted_at = NOW() WHERE id = $1")
            .bind(channel_id)
            .execute(&self.db)
            .await
            .map_err(|e| {
                error!("Failed to delete channel: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

        Ok(())
    }

    // Helper methods

    async fn verify_ownership(&self, channel_id: Uuid, user_id: Uuid) -> Result<(), AppError> {
        let is_owner: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM broadcast_channels WHERE id = $1 AND owner_id = $2 AND deleted_at IS NULL)",
        )
        .bind(channel_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to verify ownership: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if !is_owner {
            return Err(AppError::AuthorizationError(
                "Not the owner of this channel".into(),
            ));
        }

        Ok(())
    }

    async fn get_channel_members(&self, channel_id: Uuid) -> Result<Vec<BroadcastMemberDto>, AppError> {
        let rows = sqlx::query(
            r#"
            SELECT user_id, name, profile_image_url
            FROM broadcast_channel_members
            WHERE channel_id = $1 AND removed_at IS NULL
            ORDER BY added_at ASC
            "#,
        )
        .bind(channel_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get channel members: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let members = rows
            .into_iter()
            .map(|row| BroadcastMemberDto {
                user_id: row.get::<Uuid, _>("user_id").to_string(),
                // name is nullable in the DB; NULL would panic a plain get, so default it
                name: row.get::<Option<String>, _>("name").unwrap_or_default(),
                profile_image_url: row.get("profile_image_url"),
            })
            .collect();

        Ok(members)
    }

    async fn get_channel_messages(&self, channel_id: Uuid) -> Result<Vec<BroadcastMessageDto>, AppError> {
        let broadcast_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM broadcast_messages WHERE channel_id = $1 ORDER BY created_at DESC",
        )
        .bind(channel_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get broadcast messages: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let mut messages = Vec::new();
        for broadcast_id in broadcast_ids {
            if let Ok(msg) = self.get_broadcast_message(&self.db, broadcast_id).await {
                messages.push(msg);
            }
        }

        Ok(messages)
    }

    async fn get_broadcast_message(
        &self,
        db: &PgPool,
        broadcast_id: Uuid,
    ) -> Result<BroadcastMessageDto, AppError> {
        let (text, created_at): (String, DateTime<Utc>) = sqlx::query_as(
            "SELECT text, created_at FROM broadcast_messages WHERE id = $1",
        )
        .bind(broadcast_id)
        .fetch_one(db)
        .await
        .map_err(|e| {
            error!("Failed to get broadcast message: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Get deliveries with read status
        let delivery_rows = sqlx::query(
            r#"
            SELECT 
                d.member_user_id, 
                bcm.name, 
                d.dm_message_id,
                m.read_at
            FROM broadcast_message_deliveries d
            JOIN broadcast_channel_members bcm ON d.member_user_id = bcm.user_id
            JOIN messages m ON d.dm_message_id = m.id
            WHERE d.broadcast_message_id = $1
            "#,
        )
        .bind(broadcast_id)
        .fetch_all(db)
        .await
        .map_err(|e| {
            error!("Failed to get deliveries: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let mut delivery = Vec::new();
        let mut total_count = 0;
        let mut read_count = 0;

        for row in delivery_rows {
            total_count += 1;
            let read_at: Option<DateTime<Utc>> = row.get("read_at");
            if read_at.is_some() {
                read_count += 1;
            }

            delivery.push(BroadcastDeliveryDto {
                member_user_id: row.get::<Uuid, _>("member_user_id").to_string(),
                // name is nullable in the DB; NULL would panic a plain get, so default it
                name: row.get::<Option<String>, _>("name").unwrap_or_default(),
                dm_message_id: row.get::<Uuid, _>("dm_message_id").to_string(),
                read_at,
            });
        }

        let read_by_all = total_count > 0 && read_count == total_count;

        Ok(BroadcastMessageDto {
            id: broadcast_id.to_string(),
            text,
            created_at,
            read_by_all,
            delivery,
        })
    }
}

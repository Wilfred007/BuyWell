use crate::config::Config;
use crate::errors::AppError;
use crate::models::chat::{
    Conversation, ConversationDto, ConversationEncryptionKey, ConversationListResponse,
    CustomMessagePayload, GroupConversation, Message, MessageDto, MessageReaction, MessageType,
    MoneyMessagePayload, ReactionDto, ReactionSummary, SendAudioMessageRequest,
    SendFileMessageRequest, SendMessageRequest, SendReplyMessageRequest,
};
use crate::models::wallet::PaymentRequest;
use crate::services::conversation_consolidation_service::{
    ConversationConsolidationService, ConversationSource, SourceMetadata,
};
use crate::services::encryption_service::EncryptionService;
use crate::services::instant_product_service::InstantProductService;
use aes_gcm::{
    aead::{AeadCore, OsRng},
    Aes256Gcm,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::{DateTime, Utc};
use futures::future;
use log::{error, info};
use serde_json;
use sqlx::{Pool, Postgres, Row};
use std::collections::HashMap;
use uuid::Uuid;

/// Service responsible for chat conversations and messages.
///
/// This service is intentionally focused on:
/// - Creating/fetching conversations between two users (optionally scoped to a store)
/// - Encrypting/decrypting message content using a per‑conversation symmetric key
/// - Persisting and loading messages
/// - Preparing DTOs for the HTTP handlers
///
/// NOTE: Conversation keys are currently stored symmetrically in
/// `conversation_encryption_keys.key_encrypted_for_user1/2` as base64.
/// This keeps the encryption logic centralized and can be upgraded later
/// to use real per‑user RSA keys without changing the rest of the code.
pub struct ChatService {
    db: Pool<Postgres>,
}

impl ChatService {
    pub fn new(db: Pool<Postgres>) -> Self {
        Self { db }
    }

    /// Helper function to construct Cloudflare image URL
    fn get_image_url(image_id: &str) -> String {
        let config = Config::from_env();
        format!("{}/{}/public", config.cloudflare.delivery_url, image_id)
    }

    /// Ensure participants are stored in a stable order (smallest UUID first)
    fn order_participants(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    /// Get or create a conversation between two users (optionally scoped to a store).
    ///
    /// For store conversations, this now uses consolidation logic to ensure
    /// one user has at most one active conversation with a store.
    pub async fn get_or_create_conversation(
        &self,
        user_id: Uuid,
        recipient_id: Uuid,
        store_id: Option<Uuid>,
    ) -> Result<Conversation, AppError> {
        // If this is a store conversation, use consolidation service
        if let Some(sid) = store_id {
            return self
                .get_or_create_store_conversation(
                    user_id,
                    sid,
                    ConversationSource::StoreDirect,
                    None,
                )
                .await;
        }

        // For non-store conversations, use original logic
        let (p1, p2) = Self::order_participants(user_id, recipient_id);
        let conversation_type = "user_to_user";

        // Try to find an existing conversation
        let existing = sqlx::query_as::<_, Conversation>(
            r#"
            SELECT *
            FROM conversations
            WHERE participant1_id = $1
              AND participant2_id = $2
              AND store_id IS NULL
            LIMIT 1
            "#,
        )
        .bind(p1)
        .bind(p2)
        .fetch_optional(&self.db)
        .await?;

        if let Some(conv) = existing {
            return Ok(conv);
        }

        // No existing conversation – create one.
        // 1) Insert conversation with no encryption_key_id / room_name yet
        let mut conversation = sqlx::query_as::<_, Conversation>(
            r#"
            INSERT INTO conversations (
                participant1_id,
                participant2_id,
                conversation_type,
                store_id
            )
            VALUES ($1, $2, $3, $4)
            RETURNING *
            "#,
        )
        .bind(p1)
        .bind(p2)
        .bind(conversation_type)
        .bind(store_id)
        .fetch_one(&self.db)
        .await?;

        // 2) Generate symmetric key for this conversation
        let key_bytes = EncryptionService::generate_key();
        let key_b64 = general_purpose::STANDARD.encode(&key_bytes);

        let enc_key = sqlx::query_as::<_, ConversationEncryptionKey>(
            r#"
            INSERT INTO conversation_encryption_keys (
                conversation_id,
                group_conversation_id,
                key_encrypted_for_user1,
                key_encrypted_for_user2
            )
            VALUES ($1, $2, $2)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(&key_b64)
        .fetch_one(&self.db)
        .await?;

        // 3) Set encryption_key_id and room_name on the conversation
        let room_name = format!("chat-{}", conversation.id);
        conversation = sqlx::query_as::<_, Conversation>(
            r#"
            UPDATE conversations
            SET encryption_key_id = $1,
                room_name = $2,
                updated_at = NOW()
            WHERE id = $3
            RETURNING *
            "#,
        )
        .bind(enc_key.id)
        .bind(&room_name)
        .bind(conversation.id)
        .fetch_one(&self.db)
        .await?;

        Ok(conversation)
    }

    /// Get or create a store conversation with consolidation logic
    ///
    /// This ensures one user has at most one active conversation with a store.
    /// If an active conversation exists, it's reused. Otherwise, a new one is created.
    pub async fn get_or_create_store_conversation(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        source: ConversationSource,
        source_metadata: Option<SourceMetadata>,
    ) -> Result<Conversation, AppError> {
        let config = Config::from_env();
        let consolidation_service = ConversationConsolidationService::new(self.db.clone(), config);

        // Use consolidation service to get or create conversation
        let conversation_id = consolidation_service
            .get_or_create_conversation(user_id, store_id, source, source_metadata)
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Failed to get/create conversation: {}", e))
            })?;

        // Fetch the conversation
        // Explicitly list columns to match Conversation struct and avoid decoding issues
        // with extra columns (initial_source, source_metadata, last_activity_at)
        let conversation = sqlx::query_as::<_, Conversation>(
            r#"
            SELECT 
                id,
                participant1_id,
                participant2_id,
                conversation_type,
                store_id,
                team_participant_id,
                room_name,
                encryption_key_id,
                last_message_at,
                created_at,
                updated_at
            FROM conversations 
            WHERE id = $1
            "#,
        )
        .bind(conversation_id)
        .fetch_one(&self.db)
        .await?;

        Ok(conversation)
    }

    /// Send a message with explicit source tracking for analytics
    ///
    /// This is useful when accepting keyword/product requests where we want
    /// to track how the conversation was initiated.
    pub async fn send_text_message_with_source(
        &self,
        sender_id: Uuid,
        req: &SendMessageRequest,
        source: ConversationSource,
        source_metadata: Option<SourceMetadata>,
    ) -> Result<MessageDto, AppError> {
        let recipient_id = req.recipient_id.ok_or_else(|| {
            AppError::BadRequestError("recipient_id is required after resolution".to_string())
        })?;
        let store_id = req.store_id;

        // Determine or create conversation (with source tracking for store conversations)
        // For store conversations: participant1 = customer (recipient), participant2 = store owner.
        // Use recipient_id as the "user" whose conversation with the store we're managing.
        let conversation = if let Some(conv_id) = req.conversation_id {
            self.assert_conversation_participant(conv_id, sender_id)
                .await?
        } else if let Some(sid) = store_id {
            // Use consolidation service for store conversations (customer <-> store)
            self.get_or_create_store_conversation(recipient_id, sid, source, source_metadata)
                .await?
        } else {
            self.get_or_create_conversation(sender_id, recipient_id, store_id)
                .await?
        };

        // Load conversation key
        let key_bytes = self.get_conversation_key_bytes(conversation.id).await?;

        // Determine message type (default to "text" when not provided)
        let message_type = req
            .message_type
            .as_deref()
            .unwrap_or(MessageType::Text.as_str());

        // Encrypt message text (may be empty for structured types like "cart")
        let (cipher_text_b64, nonce_b64) =
            EncryptionService::encrypt_message(&req.message_text, &key_bytes)?;

        // Insert message
        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                encrypted_message,
                message_type,
                nonce
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(Option::<Uuid>::None) // group_conversation_id
        .bind(sender_id)
        .bind(cipher_text_b64)
        .bind(message_type)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await?;

        // Update conversation's last_message_at
        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation.id)
        .execute(&self.db)
        .await;

        // Build DTO with sender info and decrypted text
        let mut dto = MessageDto::from(message.clone());
        dto.message_text = if message_type == MessageType::Text.as_str() {
            Some(req.message_text.clone())
        } else {
            None
        };

        // For store-to-user messages: show store name (not store owner's name) to the recipient
        if let Some(sid) = store_id {
            if let Ok(Some(row)) = sqlx::query(
                "SELECT name, logo_image_id FROM stores WHERE id = $1 AND status = 'active'",
            )
            .bind(sid)
            .fetch_optional(&self.db)
            .await
            {
                let store_name: String = row.get("name");
                dto.sender_name = Some(store_name.clone());
                dto.sender_full_name = Some(store_name);
                if let Some(logo_id) = row
                    .try_get::<Option<String>, _>("logo_image_id")
                    .ok()
                    .flatten()
                {
                    dto.sender_profile_image_url = Some(Self::get_image_url(&logo_id));
                }
            }
        }

        // Fallback: use user profile if not a store message or store lookup failed
        if dto.sender_name.is_none() {
            if let Ok(row) = sqlx::query(
                r#"
                SELECT first_name, last_name, profile_image_id
                FROM users
                WHERE id = $1
                "#,
            )
            .bind(sender_id)
            .fetch_one(&self.db)
            .await
            {
                dto.sender_name = row.get("first_name");
                dto.sender_full_name = {
                    let first: Option<String> = row.get("first_name");
                    let last: Option<String> = row.get("last_name");
                    match (first.as_ref(), last.as_ref()) {
                        (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                        (Some(f), None) => Some(f.clone()),
                        (None, Some(l)) => Some(l.clone()),
                        _ => None,
                    }
                };
                if let Some(img_id) = row.get::<Option<String>, _>("profile_image_id") {
                    dto.sender_profile_image_url = Some(Self::get_image_url(&img_id));
                }
            }
        }

        Ok(dto)
    }

    /// Load the symmetric conversation key (currently stored as base64 in either user1/2 field).
    async fn get_conversation_key_bytes(&self, conversation_id: Uuid) -> Result<Vec<u8>, AppError> {
        let row = sqlx::query_as::<_, ConversationEncryptionKey>(
            r#"
            SELECT *
            FROM conversation_encryption_keys
            WHERE conversation_id = $1
            ORDER BY key_version DESC
            LIMIT 1
            "#,
        )
        .bind(conversation_id)
        .fetch_optional(&self.db)
        .await?;

        let enc_key = if let Some(enc_key) = row {
            enc_key
        } else {
            // Self-heal for legacy/broken conversations that were created without key rows.
            // This prevents runtime 500s and aligns with current conversation creation behavior.
            info!(
                "Missing encryption key for conversation {}, creating fallback key",
                conversation_id
            );

            let key_bytes = EncryptionService::generate_key();
            let key_b64 = general_purpose::STANDARD.encode(&key_bytes);

            let created_key = sqlx::query_as::<_, ConversationEncryptionKey>(
                r#"
                INSERT INTO conversation_encryption_keys (
                    conversation_id,
                    key_encrypted_for_user1,
                    key_encrypted_for_user2
                )
                VALUES ($1, $2, $2)
                RETURNING *
                "#,
            )
            .bind(conversation_id)
            .bind(&key_b64)
            .fetch_one(&self.db)
            .await?;

            let room_name = format!("chat-{}", conversation_id);
            let _ = sqlx::query(
                r#"
                UPDATE conversations
                SET encryption_key_id = $1,
                    room_name = COALESCE(room_name, $2),
                    updated_at = NOW()
                WHERE id = $3
                "#,
            )
            .bind(created_key.id)
            .bind(&room_name)
            .bind(conversation_id)
            .execute(&self.db)
            .await;

            created_key
        };

        // For now, key_encrypted_for_user1 holds the symmetric key in base64 directly.
        let key_bytes = general_purpose::STANDARD
            .decode(enc_key.key_encrypted_for_user1)
            .map_err(|e| {
                AppError::MessageEncryptionError(format!(
                    "Failed to decode conversation key: {}",
                    e
                ))
            })?;

        if key_bytes.len() != 32 {
            return Err(AppError::MessageEncryptionError(format!(
                "Invalid conversation key length: expected 32 bytes, got {} bytes",
                key_bytes.len()
            )));
        }

        Ok(key_bytes)
    }

    /// Batch load encryption keys for multiple conversations (optimized version).
    async fn get_conversation_keys_batch(
        &self,
        conversation_ids: &[Uuid],
    ) -> Result<std::collections::HashMap<Uuid, Vec<u8>>, AppError> {
        if conversation_ids.is_empty() {
            return Ok(HashMap::new());
        }

        // Get the latest key for each conversation in a single query
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (conversation_id)
                conversation_id,
                group_conversation_id,
                key_encrypted_for_user1
            FROM conversation_encryption_keys
            WHERE conversation_id = ANY($1)
            ORDER BY conversation_id,
                group_conversation_id, key_version DESC
            "#,
        )
        .bind(conversation_ids)
        .fetch_all(&self.db)
        .await?;

        let mut key_map = HashMap::new();

        for row in rows {
            if let Ok(conv_id) = row.try_get::<Uuid, _>("conversation_id") {
                if let Ok(key_b64) = row.try_get::<String, _>("key_encrypted_for_user1") {
                    match general_purpose::STANDARD.decode(&key_b64) {
                        Ok(key_bytes) => {
                            if key_bytes.len() == 32 {
                                key_map.insert(conv_id, key_bytes);
                            } else {
                                error!(
                                    "Invalid key length for conversation {}: expected 32, got {}",
                                    conv_id,
                                    key_bytes.len()
                                );
                            }
                        }
                        Err(e) => {
                            error!("Failed to decode key for conversation {}: {}", conv_id, e);
                        }
                    }
                }
            }
        }

        Ok(key_map)
    }

    /// Verifies that a user is a participant in a conversation
    /// Returns the conversation if valid, otherwise returns an error
    pub async fn assert_conversation_participant(
        &self,
        conversation_id: Uuid,
        user_id: Uuid,
    ) -> Result<Conversation, AppError> {
        let conversation = sqlx::query_as::<_, Conversation>(
            r#"
            SELECT *
            FROM conversations
            WHERE id = $1
              AND (participant1_id = $2 OR participant2_id = $2)
            "#,
        )
        .bind(conversation_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;

        conversation.ok_or_else(|| {
            AppError::InvalidConversationParticipant(
                "User is not a participant in this conversation".to_string(),
            )
        })
    }

    /// Returns true if the conversation is a group (conversation_type = 'group').
    /// Group rows have NULL participant1_id/participant2_id, so they cannot be loaded
    /// into the `Conversation` struct — callers must branch on this before doing so.
    pub async fn is_group_conversation(&self, conversation_id: Uuid) -> Result<bool, AppError> {
        let conv_type: Option<String> = sqlx::query_scalar(
            "SELECT conversation_type FROM conversations WHERE id = $1",
        )
        .bind(conversation_id)
        .fetch_optional(&self.db)
        .await?;

        Ok(conv_type.as_deref() == Some("group"))
    }

    /// Assert the user is an active member (left_at IS NULL) of a group conversation.
    pub async fn assert_group_conversation_participant(
        &self,
        conversation_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), AppError> {
        let is_member: bool = sqlx::query_scalar(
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
        .await?;

        if !is_member {
            return Err(AppError::InvalidConversationParticipant(
                "User is not a participant in this conversation".to_string(),
            ));
        }

        Ok(())
    }

    /// Persist a custom WebSocket message as a chat message and return the DTO and recipient ID.
    /// Used when the client sends a `Custom` message with `conversation_id` (chat context).
    pub async fn save_custom_message(
        &self,
        conversation_id: Uuid,
        sender_id: Uuid,
        event_type: String,
        payload: serde_json::Value,
    ) -> Result<(MessageDto, Uuid), AppError> {
        let conversation = self
            .assert_conversation_participant(conversation_id, sender_id)
            .await?;

        let recipient_id = if conversation.participant1_id == sender_id {
            conversation.participant2_id
        } else {
            conversation.participant1_id
        };

        let custom_json = serde_json::json!({
            "event_type": event_type,
            "payload": payload
        });
        let metadata_json = custom_json.to_string();

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                message_type,
                encrypted_file_data,
                nonce
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(conversation_id)
        .bind(Option::<Uuid>::None) // group_conversation_id
        .bind(sender_id)
        .bind(MessageType::Custom.as_str())
        .bind(&metadata_json)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await?;

        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation_id)
        .execute(&self.db)
        .await;

        let mut dto = MessageDto::from(message.clone());
        dto.custom_payload = Some(CustomMessagePayload {
            event_type,
            payload,
        });

        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_one(&self.db)
        .await
        {
            dto.sender_name = row.get("first_name");
            dto.sender_full_name = {
                let first: Option<String> = row.get("first_name");
                let last: Option<String> = row.get("last_name");
                match (first.as_ref(), last.as_ref()) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    _ => None,
                }
            };
            if let Ok(img_id) = row.try_get::<Option<String>, _>("profile_image_id") {
                if let Some(id) = img_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(&id));
                }
            }
        }

        Ok((dto, recipient_id))
    }

    /// Send a text message. If `conversation_id` is None, a new conversation is created.
    pub async fn send_text_message(
        &self,
        sender_id: Uuid,
        req: &SendMessageRequest,
    ) -> Result<MessageDto, AppError> {
        // Determine or create context (1-on-1 or group)
        let (conversation_id, group_conversation_id, key_bytes) = if let Some(gc_id) = req.group_conversation_id {
            self.assert_group_participant(gc_id, sender_id).await?;
            let key = self.get_group_key_bytes(gc_id, sender_id).await?;
            (None, Some(gc_id), key)
        } else if let Some(conv_id) = req.conversation_id {
            // Group conversations store membership in conversation_participants, not
            // participant1_id/participant2_id, so they need a different participation check.
            if self.is_group_conversation(conv_id).await? {
                self.assert_group_conversation_participant(conv_id, sender_id)
                    .await?;
            } else {
                self.assert_conversation_participant(conv_id, sender_id).await?;
            }
            let key = self.get_conversation_key_bytes(conv_id).await?;
            (Some(conv_id), None, key)
        } else {
            let recipient_id = req.recipient_id.ok_or_else(|| {
                AppError::BadRequestError("recipient_id is required for new chats".to_string())
            })?;
            let conversation = self.get_or_create_conversation(sender_id, recipient_id, req.store_id)
                .await?;
            let key = self.get_conversation_key_bytes(conversation.id).await?;
            (Some(conversation.id), None, key)
        };

        // Determine message type (default to "text" when not provided)
        let message_type = req
            .message_type
            .as_deref()
            .unwrap_or(MessageType::Text.as_str());

        // Encrypt message text (may be empty for structured types like "cart")
        let (cipher_text_b64, nonce_b64) =
            EncryptionService::encrypt_message(&req.message_text, &key_bytes)?;

        // Insert message
        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                encrypted_message,
                message_type,
                nonce
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(conversation_id)
        .bind(group_conversation_id)
        .bind(sender_id)
        .bind(cipher_text_b64)
        .bind(message_type)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await?;

        // Update last_message_at
        if let Some(cid) = conversation_id {
            let _ = sqlx::query(
                r#"
                UPDATE conversations SET last_message_at = $1, updated_at = NOW() WHERE id = $2
                "#,
            )
            .bind(message.created_at)
            .bind(cid)
            .execute(&self.db)
            .await;
        } else if let Some(gcid) = group_conversation_id {
            let _ = sqlx::query(
                r#"
                UPDATE group_conversations SET last_message_at = $1, updated_at = NOW() WHERE id = $2
                "#,
            )
            .bind(message.created_at)
            .bind(gcid)
            .execute(&self.db)
            .await;
        }

        // Build DTO with sender info and decrypted text (only for plain text messages)
        let mut dto = MessageDto::from(message.clone());
        dto.message_text = if message_type == MessageType::Text.as_str() {
            Some(req.message_text.clone())
        } else {
            None
        };

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sender_name = first_name.or_else(|| last_name.clone());
            dto.sender_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
            }
        }

        Ok(dto)
    }

    /// Get paginated messages for a group conversation, decrypting text messages and
    /// computing the `read_by_all` flag from the message_reads table.
    pub async fn get_group_messages(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<MessageDto>, AppError> {
        // Only active members may read group messages.
        self.assert_group_conversation_participant(conversation_id, user_id)
            .await?;

        let key_bytes = self.get_conversation_key_bytes(conversation_id).await?;

        // Newest first for pagination, then reversed for chronological display.
        let mut messages = sqlx::query_as::<_, Message>(
            r#"
            SELECT *
            FROM messages
            WHERE conversation_id = $1
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(conversation_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.db)
        .await?;

        messages.reverse();

        if messages.is_empty() {
            return Ok(Vec::new());
        }

        // Preload sender profiles.
        let sender_ids: Vec<Uuid> = messages.iter().map(|m| m.sender_id).collect();
        let rows = sqlx::query(
            r#"
            SELECT id, first_name, last_name, profile_image_id
            FROM users
            WHERE id = ANY($1)
            "#,
        )
        .bind(&sender_ids)
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();

        use std::collections::HashMap;
        let mut sender_map: HashMap<Uuid, (Option<String>, Option<String>, Option<String>)> =
            HashMap::new();
        for row in rows {
            if let Ok(id) = row.try_get::<Uuid, _>("id") {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
                let profile_image_id: Option<String> =
                    row.try_get("profile_image_id").unwrap_or(None);
                sender_map.insert(id, (first_name, last_name, profile_image_id));
            }
        }

        // Active member count drives read_by_all: a message is read by all when the
        // number of distinct readers (other than the sender) >= active members - 1.
        let active_count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*) FROM conversation_participants
            WHERE conversation_id = $1 AND left_at IS NULL
            "#,
        )
        .bind(conversation_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        let instant_product_service = InstantProductService::new(Config::from_env());

        let mut result = Vec::with_capacity(messages.len());
        for msg in messages {
            let mut dto = MessageDto::from(msg.clone());

            // Decrypt text messages.
            if msg.message_type == MessageType::Text.as_str() {
                if let Some(cipher) = msg.encrypted_message.as_ref() {
                    match EncryptionService::decrypt_message(cipher, &msg.nonce, &key_bytes) {
                        Ok(plain) => dto.message_text = Some(plain),
                        Err(e) => {
                            error!("Failed to decrypt group message {}: {}", msg.id, e);
                            dto.message_text = None;
                        }
                    }
                }
            }

            // Location sharing metadata.
            if msg.message_type == MessageType::LocationSharing.as_str() {
                if let Some(metadata_json) = msg.encrypted_file_data.as_ref() {
                    dto.message_text = Some(metadata_json.clone());
                }
            }

            // Custom payload hydration.
            if msg.message_type == MessageType::Custom.as_str() {
                if let Some(ref json_str) = msg.encrypted_file_data {
                    if let Ok(custom) = serde_json::from_str::<CustomMessagePayload>(json_str) {
                        dto.custom_payload = Some(custom);
                    }
                }
            }

            // Money payload hydration.
            if msg.message_type == MessageType::MoneyRequest.as_str()
                || msg.message_type == MessageType::MoneySent.as_str()
            {
                if let Ok(Some(pr)) = sqlx::query_as::<_, PaymentRequest>(
                    "SELECT * FROM payment_requests WHERE message_id = $1 LIMIT 1",
                )
                .bind(msg.id)
                .fetch_optional(&self.db)
                .await
                {
                    let note = pr
                        .metadata
                        .as_ref()
                        .and_then(|m| m.get("note"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    dto.money = Some(MoneyMessagePayload {
                        payment_request_id: pr.id,
                        amount: pr.amount,
                        status: pr.status.clone(),
                        note,
                    });
                }
            }

            // Instant product / product hydration.
            if msg.message_type == MessageType::InstantProduct.as_str()
                || msg.message_type == MessageType::Product.as_str()
            {
                if let Ok(instant_product) = instant_product_service
                    .get_instant_product_details(&self.db, msg.id)
                    .await
                {
                    dto.instant_product = Some(instant_product);
                }
            }

            // read_by_all: count distinct readers (senders never read their own message).
            if active_count > 1 {
                let read_count: i64 = sqlx::query_scalar(
                    "SELECT COUNT(DISTINCT user_id) FROM message_reads WHERE message_id = $1",
                )
                .bind(msg.id)
                .fetch_one(&self.db)
                .await
                .unwrap_or(0);
                dto.read_by_all = Some(read_count >= active_count - 1);
            } else {
                dto.read_by_all = Some(false);
            }

            // Attach sender info.
            if let Some((first_name, last_name, profile_image_id)) = sender_map.get(&msg.sender_id) {
                let full_name = match (first_name, last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };
                dto.sender_name = first_name.clone().or_else(|| last_name.clone());
                dto.sender_full_name = full_name;
                if let Some(image_id) = profile_image_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(image_id));
                }
            }

            result.push(dto);
        }

        Ok(result)
    }

    /// Get paginated messages for a conversation, decrypting text messages for the caller.
    pub async fn get_messages(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<MessageDto>, AppError> {
        // Group conversations have NULL participant columns and per-user read receipts,
        // so they take a dedicated path that never touches the 1:1 logic below.
        if self.is_group_conversation(conversation_id).await? {
            return self
                .get_group_messages(user_id, conversation_id, limit, offset)
                .await;
        }

        // Check participation
        self.assert_conversation_participant(conversation_id, user_id)
            .await?;

        // Load conversation for store context (to show store name instead of owner name for store messages)
        let conv = sqlx::query_as::<_, Conversation>("SELECT * FROM conversations WHERE id = $1")
            .bind(conversation_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("Conversation not found".to_string()))?;

        // Load key
        let key_bytes = self.get_conversation_key_bytes(conversation_id).await?;

        // Fetch messages newest first, then reverse for chronological display
        // This ensures we get the most recent messages (offset=0 gets newest messages)
        // With DESC order: offset=0 = newest messages, offset=50 = next 50 older messages, etc.
        let mut messages = sqlx::query_as::<_, Message>(
            r#"
            SELECT *
            FROM messages
            WHERE conversation_id = $1
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(conversation_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.db)
        .await?;

        // Reverse to display in chronological order (oldest first, newest last)
        messages.reverse();

        if messages.is_empty() {
            return Ok(Vec::new());
        }

        // Preload sender profiles for all senders in this page
        let sender_ids: Vec<Uuid> = messages.iter().map(|m| m.sender_id).collect();

        let rows = sqlx::query(
            r#"
            SELECT id, first_name, last_name, profile_image_id
            FROM users
            WHERE id = ANY($1)
            "#,
        )
        .bind(&sender_ids)
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();

        use std::collections::HashMap;
        let mut sender_map: HashMap<Uuid, (Option<String>, Option<String>, Option<String>)> =
            HashMap::new();
        for row in rows {
            if let Ok(id) = row.try_get::<Uuid, _>("id") {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
                let profile_image_id: Option<String> =
                    row.try_get("profile_image_id").unwrap_or(None);
                sender_map.insert(id, (first_name, last_name, profile_image_id));
            }
        }

        // For store conversations: load store name/logo to show instead of store owner name
        let (store_name_opt, store_logo_id): (Option<String>, Option<String>) =
            if let Some(sid) = conv.store_id {
                if let Ok(Some(row)) = sqlx::query(
                    "SELECT name, logo_image_id FROM stores WHERE id = $1 AND status = 'active'",
                )
                .bind(sid)
                .fetch_optional(&self.db)
                .await
                {
                    let name: String = row.get("name");
                    let logo: Option<String> = row.try_get("logo_image_id").ok().flatten();
                    (Some(name), logo)
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

        let store_side_sender_ids: Vec<Uuid> =
            [Some(conv.participant2_id), conv.team_participant_id]
                .into_iter()
                .flatten()
                .collect();

        let mut result = Vec::with_capacity(messages.len());

        // Service for hydrating instant_product / product messages
        let instant_product_service = InstantProductService::new(Config::from_env());

        for msg in messages {
            let mut dto = MessageDto::from(msg.clone());

            // Decrypt text messages
            if msg.message_type == MessageType::Text.as_str() {
                if let Some(cipher) = msg.encrypted_message.as_ref() {
                    match EncryptionService::decrypt_message(cipher, &msg.nonce, &key_bytes) {
                        Ok(plain) => {
                            dto.message_text = Some(plain);
                        }
                        Err(e) => {
                            error!("Failed to decrypt message {}: {}", msg.id, e);
                            dto.message_text = None;
                        }
                    }
                }
            }

            // Extract location sharing metadata from encrypted_file_data
            if msg.message_type == MessageType::LocationSharing.as_str() {
                if let Some(metadata_json) = msg.encrypted_file_data.as_ref() {
                    // For location sharing, encrypted_file_data contains JSON metadata
                    // Store it in message_text for easy frontend access
                    dto.message_text = Some(metadata_json.clone());
                }
            }

            // Hydrate custom message payload from encrypted_file_data
            if msg.message_type == MessageType::Custom.as_str() {
                if let Some(ref json_str) = msg.encrypted_file_data {
                    if let Ok(custom) = serde_json::from_str::<CustomMessagePayload>(json_str) {
                        dto.custom_payload = Some(custom);
                    }
                }
            }

            // Hydrate money payload for money_request / money_sent
            if msg.message_type == MessageType::MoneyRequest.as_str()
                || msg.message_type == MessageType::MoneySent.as_str()
            {
                if let Ok(Some(pr)) = sqlx::query_as::<_, PaymentRequest>(
                    "SELECT * FROM payment_requests WHERE message_id = $1 LIMIT 1",
                )
                .bind(msg.id)
                .fetch_optional(&self.db)
                .await
                {
                    let note = pr
                        .metadata
                        .as_ref()
                        .and_then(|m| m.get("note"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    dto.money = Some(MoneyMessagePayload {
                        payment_request_id: pr.id,
                        amount: pr.amount,
                        status: pr.status.clone(),
                        note,
                    });
                }
            }

            // Hydrate instant product payload for instant_product / product
            if msg.message_type == MessageType::InstantProduct.as_str()
                || msg.message_type == MessageType::Product.as_str()
            {
                match instant_product_service
                    .get_instant_product_details(&self.db, msg.id)
                    .await
                {
                    Ok(instant_product) => {
                        dto.instant_product = Some(instant_product);
                    }
                    Err(e) => {
                        error!(
                            "Failed to hydrate instant product details for message {}: {}",
                            msg.id, e
                        );
                    }
                }
            }

            // Attach sender info
            // For store conversations: use store name (not owner name) when sender is store-side
            let is_store_side = store_side_sender_ids.contains(&msg.sender_id);
            if is_store_side && store_name_opt.is_some() {
                let name = store_name_opt.clone().unwrap();
                dto.sender_name = Some(name.clone());
                dto.sender_full_name = Some(name);
                if let Some(ref logo_id) = store_logo_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(logo_id));
                }
            } else if let Some((first_name, last_name, profile_image_id)) =
                sender_map.get(&msg.sender_id)
            {
                let full_name = match (first_name, last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                dto.sender_name = first_name.clone().or_else(|| last_name.clone());
                dto.sender_full_name = full_name;
                if let Some(image_id) = profile_image_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
                }
            }

            result.push(dto);
        }

        Ok(result)
    }

    /// Get all conversations for a user (basic info; last message preview and unread counts are
    /// left as defaults for now).
    pub async fn get_user_conversations(
        &self,
        user_id: Uuid,
    ) -> Result<ConversationListResponse, AppError> {
        // Get conversations where user is a participant, team_participant, or store owner
        // 1. Get 1-on-1 conversations
        let standard_conversations = sqlx::query_as::<_, Conversation>(
            r#"
            SELECT DISTINCT c.*
            FROM conversations c
            LEFT JOIN chat_assignments ca ON ca.conversation_id = c.id AND ca.assigned_to = $1 AND ca.status = 'active'
            LEFT JOIN stores s ON s.id = c.store_id AND s.owner_id = $1
            WHERE (c.participant1_id = $1 OR c.participant2_id = $1 OR c.team_participant_id = $1)
               OR ca.id IS NOT NULL
               OR s.id IS NOT NULL
            ORDER BY c.last_message_at DESC NULLS LAST, c.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        // 2. Get group conversations where user is a member
        let group_conversations = sqlx::query(
            r#"
            SELECT gc.*, cg.group_name, cg.group_image_id
            FROM group_conversations gc
            JOIN contact_groups cg ON cg.id = gc.contact_group_id
            JOIN contact_group_members cgm ON cgm.group_id = cg.id
            WHERE cgm.member_id = $1
            ORDER BY gc.last_message_at DESC NULLS LAST, gc.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        if standard_conversations.is_empty() && group_conversations.is_empty() {
            return Ok(ConversationListResponse {
                conversations: Vec::new(),
                total_count: 0,
            });
        }

        // 3. Process standard conversations
        
        let conversation_ids: Vec<Uuid> = standard_conversations.iter().map(|c| c.id).collect();
        let group_conv_ids: Vec<Uuid> = group_conversations.iter().map(|g| g.get::<Uuid, _>("id")).collect();
        let all_conv_ids: Vec<Uuid> = conversation_ids.iter().chain(group_conv_ids.iter()).cloned().collect();

        // Preload participant profiles for standard conversations
        let mut other_ids = Vec::new();
        for conv in &standard_conversations {
            let other = if conv.participant1_id == user_id {
                conv.participant2_id
            } else if conv.participant2_id == user_id {
                conv.participant1_id
            } else if conv.team_participant_id == Some(user_id) {
                conv.participant1_id
            } else {
                conv.participant1_id
            };
            other_ids.push(other);
        }

        // Preload store information for conversations with store_id
        let store_ids: Vec<Uuid> = standard_conversations.iter().filter_map(|c| c.store_id).collect();

        // Parallelize independent queries for better performance
        let (user_rows, store_rows, last_messages, unread_counts) = future::join4(
            // Query 1: User profiles
            async {
                if other_ids.is_empty() {
                    return Vec::new();
                }
                sqlx::query(
                    r#"
                    SELECT id, first_name, last_name, profile_image_id
                    FROM users
                    WHERE id = ANY($1)
                    "#,
                )
                .bind(&other_ids)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default()
            },
            // Query 2: Store information
            async {
                if store_ids.is_empty() {
                    return Vec::new();
                }
                sqlx::query(
                    r#"
                    SELECT id, name, logo_image_id, owner_id
                    FROM stores
                    WHERE id = ANY($1) AND status = 'active'
                    "#,
                )
                .bind(&store_ids)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default()
            },
            // Query 3: Last messages
            async {
                if all_conv_ids.is_empty() {
                    return Vec::new();
                }
                sqlx::query(
                    r#"
                    SELECT DISTINCT ON (COALESCE(conversation_id, group_conversation_id))
                        conversation_id,
                        group_conversation_id,
                        id as message_id,
                        sender_id,
                        encrypted_message,
                        message_type,
                        nonce,
                        created_at as message_created_at
                    FROM messages
                    WHERE conversation_id = ANY($1) OR group_conversation_id = ANY($1)
                    ORDER BY COALESCE(conversation_id, group_conversation_id), created_at DESC
                    "#,
                )
                .bind(&all_conv_ids)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default()
            },
            // Query 4: Unread counts
            async {
                if all_conv_ids.is_empty() {
                    return Vec::new();
                }
                sqlx::query(
                    r#"
                    SELECT
                        COALESCE(conversation_id, group_conversation_id) as conversation_id,
                        COUNT(*) as unread_count
                    FROM messages
                    WHERE (conversation_id = ANY($1) OR group_conversation_id = ANY($1))
                      AND sender_id != $2
                      AND read_at IS NULL
                    GROUP BY conversation_id, group_conversation_id
                    "#,
                )
                .bind(&all_conv_ids)
                .bind(user_id)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default()
            },
        )
        .await;

        // Build user map
        let mut user_map: HashMap<Uuid, (Option<String>, Option<String>, Option<String>)> =
            HashMap::new();
        for row in user_rows {
            if let Ok(id) = row.try_get::<Uuid, _>("id") {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
                let profile_image_id: Option<String> =
                    row.try_get("profile_image_id").unwrap_or(None);
                user_map.insert(id, (first_name, last_name, profile_image_id));
            }
        }

        // Build store maps
        let mut store_map: HashMap<Uuid, (String, Option<String>)> = HashMap::new();
        let mut store_ownership_map: HashMap<Uuid, bool> = HashMap::new();
        for row in store_rows {
            if let Ok(id) = row.try_get::<Uuid, _>("id") {
                let name: String = row.try_get("name").unwrap_or_default();
                let logo_image_id: Option<String> = row.try_get("logo_image_id").unwrap_or(None);
                let owner_id: Option<Uuid> = row.try_get("owner_id").unwrap_or(None);

                store_map.insert(id, (name, logo_image_id));
                // Check if current user owns this store
                store_ownership_map.insert(id, owner_id.map(|oid| oid == user_id).unwrap_or(false));
            }
        }

        // Build maps for quick lookup
        let mut last_message_map: HashMap<
            Uuid,
            (
                Option<String>,
                String,
                Option<String>,
                chrono::DateTime<Utc>,
            ),
        > = HashMap::new();
        let mut unread_count_map: HashMap<Uuid, i64> = HashMap::new();

        for row in last_messages {
            let conv_id = row.try_get::<Option<Uuid>, _>("conversation_id")
                .ok().flatten()
                .or_else(|| row.try_get::<Option<Uuid>, _>("group_conversation_id").ok().flatten());
                
            if let Some(id) = conv_id {
                let encrypted_message: Option<String> =
                    row.try_get("encrypted_message").unwrap_or(None);
                let message_type: String = row.try_get("message_type").unwrap_or_default();
                let nonce: Option<String> = row.try_get("nonce").unwrap_or(None);
                let message_created_at: chrono::DateTime<Utc> =
                    row.try_get("message_created_at").unwrap_or_default();

                last_message_map.insert(
                    id,
                    (encrypted_message, message_type, nonce, message_created_at),
                );
            }
        }

        for row in unread_counts {
            if let Ok(conv_id) = row.try_get::<Uuid, _>("conversation_id") {
                let count: i64 = row.try_get("unread_count").unwrap_or(0);
                unread_count_map.insert(conv_id, count);
            }
        }

        // Batch load encryption keys for all conversations that have text messages
        let text_conv_ids: Vec<Uuid> = last_message_map
            .iter()
            .filter(|(_, (_, message_type, _, _))| message_type == "text")
            .map(|(conv_id, _)| *conv_id)
            .collect();

        let encryption_key_map = if !text_conv_ids.is_empty() {
            self.get_conversation_keys_batch(&text_conv_ids)
                .await
                .unwrap_or_else(|e| {
                    error!("Failed to batch load encryption keys: {}", e);
                    HashMap::new()
                })
        } else {
            HashMap::new()
        };

        let mut dto_list: Vec<ConversationDto> = Vec::with_capacity(standard_conversations.len() + group_conversations.len());

        for conv in standard_conversations {
            let mut dto = ConversationDto::from(conv.clone());
            let other_id = if conv.participant1_id == user_id {
                conv.participant2_id
            } else if conv.participant2_id == user_id {
                conv.participant1_id
            } else if conv.team_participant_id == Some(user_id) {
                conv.participant1_id
            } else {
                conv.participant1_id
            };
            dto.other_participant_id = other_id;

            // Set unread count
            dto.unread_count = unread_count_map.get(&conv.id).copied().unwrap_or(0);

            // Get and decrypt last message preview
            if let Some((encrypted_message, message_type, nonce, message_created_at)) =
                last_message_map.get(&conv.id)
            {
                dto.last_message_created_at = Some(*message_created_at);
                dto.last_message_type = Some(message_type.clone());

                // Decrypt text messages
                if message_type == "text" {
                    if let (Some(encrypted), Some(nonce_str)) = (encrypted_message, nonce) {
                        if let Some(key_bytes) = encryption_key_map.get(&conv.id) {
                            match EncryptionService::decrypt_message(
                                encrypted, nonce_str, key_bytes,
                            ) {
                                Ok(decrypted_text) => {
                                    dto.last_message_preview = Some(decrypted_text);
                                }
                                Err(e) => {
                                    error!(
                                        "Failed to decrypt last message for conversation {}: {}",
                                        conv.id, e
                                    );
                                    dto.last_message_preview = Some("[Message]".to_string());
                                }
                            }
                        } else {
                            error!("Encryption key not found for conversation {}", conv.id);
                            dto.last_message_preview = Some("[Message]".to_string());
                        }
                    } else {
                        dto.last_message_preview = Some("[Message]".to_string());
                    }
                } else {
                    // Non-text messages
                    match message_type.as_str() {
                        "image" => dto.last_message_preview = Some("[Image]".to_string()),
                        "audio" => dto.last_message_preview = Some("[Audio]".to_string()),
                        "video" => dto.last_message_preview = Some("[Video]".to_string()),
                        "file" | "document" => {
                            dto.last_message_preview = Some("[File]".to_string())
                        }
                        "instant_product" => {
                            dto.last_message_preview = Some("[Product]".to_string())
                        }
                        "money_request" => {
                            dto.last_message_preview = Some("[Money request]".to_string())
                        }
                        "money_sent" => dto.last_message_preview = Some("[Payment]".to_string()),
                        _ => dto.last_message_preview = Some("[Media]".to_string()),
                    }
                }
            }

            // If conversation has a store_id, check if current user owns the store or is a team member
            if let Some(store_id) = conv.store_id {
                let is_store_owner = store_ownership_map.get(&store_id).copied().unwrap_or(false);
                let is_team_member = conv.team_participant_id == Some(user_id);

                if is_store_owner || is_team_member {
                    if let Some((first_name, last_name, profile_image_id)) = user_map.get(&other_id)
                    {
                        let full_name = match (first_name, last_name) {
                            (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                            (Some(f), None) => Some(f.clone()),
                            (None, Some(l)) => Some(l.clone()),
                            (None, None) => None,
                        };
                        dto.other_participant_name =
                            first_name.clone().or_else(|| last_name.clone());
                        dto.other_participant_full_name = full_name;
                        if let Some(image_id) = profile_image_id {
                            dto.other_participant_profile_image_url =
                                Some(Self::get_image_url(&image_id));
                        }
                    }
                    if let Some((store_name, logo_image_id)) = store_map.get(&store_id) {
                        dto.store_name = Some(store_name.clone());
                        if let Some(image_id) = logo_image_id {
                            dto.store_logo_url = Some(Self::get_image_url(&image_id));
                        }
                    }
                } else {
                    if let Some((store_name, logo_image_id)) = store_map.get(&store_id) {
                        dto.store_name = Some(store_name.clone());
                        dto.other_participant_name = Some(store_name.clone());
                        dto.other_participant_full_name = Some(store_name.clone());

                        if let Some(image_id) = logo_image_id {
                            let logo_url = Self::get_image_url(&image_id);
                            dto.store_logo_url = Some(logo_url.clone());
                            dto.other_participant_profile_image_url = Some(logo_url);
                        }
                    }
                }
            } else {
                if let Some((first_name, last_name, profile_image_id)) = user_map.get(&other_id) {
                    let full_name = match (first_name, last_name) {
                        (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                        (Some(f), None) => Some(f.clone()),
                        (None, Some(l)) => Some(l.clone()),
                        (None, None) => None,
                    };
                    dto.other_participant_name = first_name.clone().or_else(|| last_name.clone());
                    dto.other_participant_full_name = full_name;
                    if let Some(image_id) = profile_image_id {
                        dto.other_participant_profile_image_url =
                            Some(Self::get_image_url(&image_id));
                    }
                }
            }

            dto_list.push(dto);
        }

        for row in group_conversations {
            let group_id: Uuid = row.try_get::<Uuid, _>("contact_group_id")?;
            let group_name: String = row.try_get::<String, _>("group_name")?;
            let group_image_id: Option<String> = row.try_get::<Option<String>, _>("group_image_id")?;
            let group_conv_id: Uuid = row.try_get::<Uuid, _>("id")?;
            let room_name: Option<String> = row.try_get::<Option<String>, _>("room_name")?;
            let last_message_at: Option<DateTime<Utc>> = row.try_get::<Option<DateTime<Utc>>, _>("last_message_at")?;
            let created_at: DateTime<Utc> = row.try_get::<DateTime<Utc>, _>("created_at")?;
            let updated_at: DateTime<Utc> = row.try_get::<DateTime<Utc>, _>("updated_at")?;

            let mut dto = ConversationDto {
                id: group_conv_id,
                participant1_id: user_id, // Not strictly correct for groups but required for DTO
                participant2_id: user_id,
                conversation_type: "group".to_string(),
                store_id: None,
                room_name: room_name,
                last_message_at: last_message_at,
                created_at: created_at,
                updated_at: updated_at,
                other_participant_id: Uuid::nil(), // No single 'other' participant
                other_participant_name: Some(group_name.clone()),
                other_participant_full_name: Some(group_name.clone()),
                other_participant_profile_image_url: group_image_id.as_ref().map(|id| Self::get_image_url(id)),
                store_name: None,
                store_logo_url: None,
                last_message_preview: None,
                last_message_type: None,
                last_message_created_at: None,
                unread_count: unread_count_map.get(&group_conv_id).copied().unwrap_or(0),
                is_assigned_to_me: None,
                assignment_type: None,
                assigned_at: None,
                is_group: true,
                group_id: Some(group_id),
                group_name: Some(group_name),
                group_image_url: group_image_id.as_ref().map(|id| Self::get_image_url(id)),
            };

            if let Some((encrypted_message, message_type, nonce, message_created_at)) =
                last_message_map.get(&group_conv_id)
            {
                dto.last_message_created_at = Some(*message_created_at);
                dto.last_message_type = Some(message_type.clone());

                // Note: Group encryption key decryption would happen here if we used the same batch logic
                // For now, set a generic preview if text
                if message_type == "text" {
                    dto.last_message_preview = Some("[Group Message]".to_string());
                } else {
                    match message_type.as_str() {
                        "image" => dto.last_message_preview = Some("[Image]".to_string()),
                        "audio" => dto.last_message_preview = Some("[Audio]".to_string()),
                        "video" => dto.last_message_preview = Some("[Video]".to_string()),
                        "file" | "document" => dto.last_message_preview = Some("[File]".to_string()),
                        _ => dto.last_message_preview = Some("[Media]".to_string()),
                    }
                }
            }

            dto_list.push(dto);
        }

        // 3b. Unified group conversations (spec system: conversations.type='group' +
        // conversation_participants). These are distinct from the legacy group_conversations
        // handled above, so they are loaded and appended here without touching that logic.
        let new_group_rows = sqlx::query(
            r#"
            SELECT c.id, c.name, c.image_url, c.room_name,
                   c.last_message_at, c.created_at, c.updated_at
            FROM conversations c
            JOIN conversation_participants cp
              ON cp.conversation_id = c.id AND cp.user_id = $1 AND cp.left_at IS NULL
            WHERE c.conversation_type = 'group'
            ORDER BY c.last_message_at DESC NULLS LAST, c.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        for row in new_group_rows {
            let group_conv_id: Uuid = row.try_get("id")?;
            let group_name: Option<String> = row.try_get("name").unwrap_or(None);
            let group_image_url: Option<String> = row.try_get("image_url").unwrap_or(None);
            let room_name: Option<String> = row.try_get("room_name").unwrap_or(None);
            let last_message_at: Option<DateTime<Utc>> =
                row.try_get("last_message_at").unwrap_or(None);
            let created_at: DateTime<Utc> = row.try_get("created_at").unwrap_or_default();
            let updated_at: DateTime<Utc> = row.try_get("updated_at").unwrap_or_default();

            // Unread count: distinct messages not sent by the viewer and not yet in message_reads.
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
            .bind(group_conv_id)
            .bind(user_id)
            .fetch_one(&self.db)
            .await
            .unwrap_or(0);

            let mut dto = ConversationDto {
                id: group_conv_id,
                participant1_id: user_id,
                participant2_id: user_id,
                conversation_type: "group".to_string(),
                store_id: None,
                room_name,
                last_message_at,
                created_at,
                updated_at,
                other_participant_id: Uuid::nil(),
                other_participant_name: group_name.clone(),
                other_participant_full_name: group_name.clone(),
                other_participant_profile_image_url: group_image_url.clone(),
                store_name: None,
                store_logo_url: None,
                last_message_preview: None,
                last_message_type: None,
                last_message_created_at: None,
                unread_count,
                is_assigned_to_me: None,
                assignment_type: None,
                assigned_at: None,
                is_group: true,
                group_id: Some(group_conv_id),
                group_name: group_name.clone(),
                group_image_url,
            };

            // Last-message preview: decrypt text using the group's shared key.
            if let Ok(Some(last_msg)) = sqlx::query_as::<_, Message>(
                r#"
                SELECT * FROM messages
                WHERE conversation_id = $1
                ORDER BY created_at DESC
                LIMIT 1
                "#,
            )
            .bind(group_conv_id)
            .fetch_optional(&self.db)
            .await
            {
                dto.last_message_created_at = Some(last_msg.created_at);
                dto.last_message_type = Some(last_msg.message_type.clone());

                if last_msg.message_type == "text" {
                    let preview = match self.get_conversation_key_bytes(group_conv_id).await {
                        Ok(key_bytes) => last_msg
                            .encrypted_message
                            .as_ref()
                            .and_then(|cipher| {
                                EncryptionService::decrypt_message(
                                    cipher,
                                    &last_msg.nonce,
                                    &key_bytes,
                                )
                                .ok()
                            })
                            .unwrap_or_else(|| "[Message]".to_string()),
                        Err(_) => "[Message]".to_string(),
                    };
                    dto.last_message_preview = Some(preview);
                } else {
                    dto.last_message_preview = Some(match last_msg.message_type.as_str() {
                        "image" => "[Image]".to_string(),
                        "audio" => "[Audio]".to_string(),
                        "video" => "[Video]".to_string(),
                        "file" | "document" => "[File]".to_string(),
                        "instant_product" | "product" => "[Product]".to_string(),
                        "money_request" => "[Money request]".to_string(),
                        "money_sent" => "[Payment]".to_string(),
                        _ => "[Media]".to_string(),
                    });
                }
            }

            dto_list.push(dto);
        }

        // 4. Sort finally by last_message_at
        dto_list.sort_by(|a, b| {
            let a_time = a.last_message_at.unwrap_or(a.created_at);
            let b_time = b.last_message_at.unwrap_or(b.created_at);
            b_time.cmp(&a_time)
        });

        let total_count = dto_list.len() as i64;
        Ok(ConversationListResponse {
            conversations: dto_list,
            total_count,
        })
    }

    /// Mark group messages as read for the given user by inserting message_reads rows.
    /// When `message_ids` is empty, all of the user's unread messages in the group are marked.
    /// Returns (message_id, sender_id) tuples for the messages newly marked as read.
    async fn mark_group_messages_as_read(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        message_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid)>, AppError> {
        self.assert_group_conversation_participant(conversation_id, user_id)
            .await?;

        // Resolve the set of messages to mark: either the explicit ids (restricted to this
        // conversation, not sent by the reader, not already read) or every unread message.
        let affected_messages = if message_ids.is_empty() {
            sqlx::query_as::<_, (Uuid, Uuid)>(
                r#"
                SELECT m.id, m.sender_id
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
            .bind(user_id)
            .fetch_all(&self.db)
            .await?
        } else {
            sqlx::query_as::<_, (Uuid, Uuid)>(
                r#"
                SELECT m.id, m.sender_id
                FROM messages m
                WHERE m.conversation_id = $1
                  AND m.id = ANY($2)
                  AND m.sender_id != $3
                  AND NOT EXISTS (
                      SELECT 1 FROM message_reads mr
                      WHERE mr.message_id = m.id AND mr.user_id = $3
                  )
                "#,
            )
            .bind(conversation_id)
            .bind(message_ids)
            .bind(user_id)
            .fetch_all(&self.db)
            .await?
        };

        if affected_messages.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = affected_messages.iter().map(|(id, _)| *id).collect();
        sqlx::query(
            r#"
            INSERT INTO message_reads (message_id, user_id)
            SELECT unnest($1::uuid[]), $2
            ON CONFLICT (message_id, user_id) DO NOTHING
            "#,
        )
        .bind(&ids)
        .bind(user_id)
        .execute(&self.db)
        .await?;

        Ok(affected_messages)
    }

    /// Mark specific messages as read for the given user.
    /// Returns a list of (message_id, sender_id) tuples for messages that were actually marked as read.
    pub async fn mark_messages_as_read(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        message_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid)>, AppError> {
        // Group conversations track reads per-user in message_reads, never via the
        // singular messages.read_at column used by 1:1 chats.
        if self.is_group_conversation(conversation_id).await? {
            return self
                .mark_group_messages_as_read(user_id, conversation_id, message_ids)
                .await;
        }

        // Ensure user is participant
        self.assert_conversation_participant(conversation_id, user_id)
            .await?;

        if message_ids.is_empty() {
            return Ok(Vec::new());
        }

        // First, get the messages that will be updated (currently unread, not sent by the current user)
        let affected_messages = sqlx::query_as::<_, (Uuid, Uuid)>(
            r#"
            SELECT id, sender_id
            FROM messages
            WHERE conversation_id = $1
              AND id = ANY($2)
              AND read_at IS NULL
              AND sender_id != $3
            "#,
        )
        .bind(conversation_id)
        .bind(message_ids)
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        if affected_messages.is_empty() {
            return Ok(Vec::new());
        }

        // Now update the messages
        sqlx::query(
            r#"
            UPDATE messages
            SET read_at = NOW()
            WHERE conversation_id = $1
              AND id = ANY($2)
              AND read_at IS NULL
            "#,
        )
        .bind(conversation_id)
        .bind(message_ids)
        .execute(&self.db)
        .await?;

        Ok(affected_messages)
    }

    /// Get a conversation for a user and ensure it has a LiveKit room name.
    pub async fn get_conversation_with_room_for_user(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
    ) -> Result<Conversation, AppError> {
        let mut conv = self
            .assert_conversation_participant(conversation_id, user_id)
            .await?;

        if conv.room_name.is_none() {
            let room_name = format!("chat-{}", conv.id);
            conv = sqlx::query_as::<_, Conversation>(
                r#"
                UPDATE conversations
                SET room_name = $1,
                    updated_at = NOW()
                WHERE id = $2
                RETURNING *
                "#,
            )
            .bind(&room_name)
            .bind(conv.id)
            .fetch_one(&self.db)
            .await?;
        }

        Ok(conv)
    }

    /// Send an audio message. If `conversation_id` is None, a new conversation is created.
    pub async fn send_audio_message(
        &self,
        sender_id: Uuid,
        req: &SendAudioMessageRequest,
    ) -> Result<MessageDto, AppError> {
        let recipient_id = req.recipient_id.ok_or_else(|| {
            AppError::BadRequestError("recipient_id is required after resolution".to_string())
        })?;
        let store_id = req.store_id;

        // Determine or create conversation
        let conversation = if let Some(conv_id) = req.conversation_id {
            self.assert_conversation_participant(conv_id, sender_id)
                .await?
        } else {
            self.get_or_create_conversation(sender_id, recipient_id, store_id)
                .await?
        };

        // Generate nonce for audio message (file messages still need nonce for consistency)
        // Note: File URLs are not encrypted, but we store a nonce for consistency with the schema
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        // Insert audio message (no encryption for file URL, but store metadata)
        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                message_type,
                file_url,
                file_name,
                file_size,
                mime_type,
                file_duration,
                nonce
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(Option::<Uuid>::None) // group_conversation_id
        .bind(sender_id)
        .bind(MessageType::Audio.as_str())
        .bind(&req.audio_url)
        .bind(Option::<String>::None) // file_name not provided in audio request
        .bind(req.file_size as i64)
        .bind(&req.mime_type)
        .bind(req.duration_seconds)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await?;

        // Update conversation's last_message_at
        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation.id)
        .execute(&self.db)
        .await;

        // Build DTO with sender info
        let mut dto = MessageDto::from(message.clone());
        dto.file_url = Some(req.audio_url.clone());
        dto.file_size = Some(req.file_size as i64);
        dto.mime_type = Some(req.mime_type.clone());
        dto.file_duration = req.duration_seconds;

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sender_name = first_name.or_else(|| last_name.clone());
            dto.sender_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
            }
        }

        Ok(dto)
    }

    /// Send a file message (image, video, document, etc.). If `conversation_id` is None, a new conversation is created.
    pub async fn send_file_message(
        &self,
        sender_id: Uuid,
        req: &SendFileMessageRequest,
    ) -> Result<MessageDto, AppError> {
        let recipient_id = req.recipient_id.ok_or_else(|| {
            AppError::BadRequestError("recipient_id is required after resolution".to_string())
        })?;
        let store_id = req.store_id;

        // Determine or create conversation
        let conversation = if let Some(conv_id) = req.conversation_id {
            self.assert_conversation_participant(conv_id, sender_id)
                .await?
        } else {
            self.get_or_create_conversation(sender_id, recipient_id, store_id)
                .await?
        };

        // Determine message type based on mime type
        let message_type = if req.mime_type.starts_with("image/") {
            MessageType::Image.as_str()
        } else if req.mime_type.starts_with("video/") {
            MessageType::Video.as_str()
        } else if req.mime_type.contains("pdf") || req.mime_type.contains("document") {
            MessageType::Document.as_str()
        } else {
            MessageType::File.as_str()
        };

        // Generate nonce for file message
        // Note: File URLs are not encrypted, but we store a nonce for consistency with the schema
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        // Insert file message
        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                message_type,
                file_url,
                file_name,
                file_size,
                mime_type,
                thumbnail_url,
                nonce
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(Option::<Uuid>::None) // group_conversation_id
        .bind(sender_id)
        .bind(message_type)
        .bind(&req.file_url)
        .bind(&req.file_name)
        .bind(req.file_size as i64)
        .bind(&req.mime_type)
        .bind(req.thumbnail_url.as_ref())
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await?;

        // Update conversation's last_message_at
        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation.id)
        .execute(&self.db)
        .await;

        // Build DTO with sender info
        let mut dto = MessageDto::from(message.clone());
        dto.file_url = Some(req.file_url.clone());
        dto.file_name = Some(req.file_name.clone());
        dto.file_size = Some(req.file_size as i64);
        dto.mime_type = Some(req.mime_type.clone());
        dto.thumbnail_url = req.thumbnail_url.clone();

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sender_name = first_name.or_else(|| last_name.clone());
            dto.sender_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
            }
        }

        Ok(dto)
    }

    /// Send a reply to an existing message. If `conversation_id` is None, a new conversation is created.
    pub async fn send_reply_message(
        &self,
        sender_id: Uuid,
        req: &SendReplyMessageRequest,
    ) -> Result<MessageDto, AppError> {
        let recipient_id = req.recipient_id.ok_or_else(|| {
            AppError::BadRequestError("recipient_id is required after resolution".to_string())
        })?;
        let store_id = req.store_id;

        // Determine or create conversation
        let conversation = if let Some(conv_id) = req.conversation_id {
            self.assert_conversation_participant(conv_id, sender_id)
                .await?
        } else {
            self.get_or_create_conversation(sender_id, recipient_id, store_id)
                .await?
        };

        // Fetch the original message being replied to
        let original_message = sqlx::query_as::<_, Message>(
            r#"
            SELECT *
            FROM messages
            WHERE id = $1 AND conversation_id = $2
            LIMIT 1
            "#,
        )
        .bind(req.reply_to_message_id)
        .bind(conversation.id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError(
                "Reply target message not found in this conversation".to_string(),
            )
        })?;

        // Fetch original sender info
        let original_sender_name: Option<String> = sqlx::query(
            r#"
            SELECT first_name, last_name
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(original_message.sender_id)
        .fetch_optional(&self.db)
        .await?
        .and_then(|row| {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            first_name.or(last_name)
        });

        // Generate reply preview text
        let key_bytes = self.get_conversation_key_bytes(conversation.id).await?;
        let reply_preview_text = if original_message.message_type == MessageType::Text.as_str() {
            // Decrypt and truncate text messages
            if let Some(encrypted) = &original_message.encrypted_message {
                match EncryptionService::decrypt_message(
                    encrypted,
                    &original_message.nonce,
                    &key_bytes,
                ) {
                    Ok(plain_text) => {
                        // Truncate to 100 characters
                        if plain_text.len() > 100 {
                            Some(format!("{}...", &plain_text[..100]))
                        } else {
                            Some(plain_text)
                        }
                    }
                    Err(e) => {
                        error!("Failed to decrypt reply target message: {}", e);
                        Some("[Message]".to_string())
                    }
                }
            } else {
                Some("[Message]".to_string())
            }
        } else {
            // For non-text messages, use message type indicator
            match original_message.message_type.as_str() {
                "image" => Some("📷 Image".to_string()),
                "audio" => Some("🎵 Audio".to_string()),
                "video" => Some("🎥 Video".to_string()),
                "file" | "document" => Some("📎 File".to_string()),
                _ => Some("[Media]".to_string()),
            }
        };

        // Encrypt the new reply message
        let (cipher_text_b64, nonce_b64) =
            EncryptionService::encrypt_message(&req.message_text, &key_bytes)?;

        // Insert message with reply metadata
        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (
                conversation_id,
                group_conversation_id,
                sender_id,
                encrypted_message,
                message_type,
                nonce,
                reply_to_message_id,
                reply_preview_text,
                reply_preview_type,
                reply_sender_id,
                reply_sender_name
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(Option::<Uuid>::None) // group_conversation_id
        .bind(sender_id)
        .bind(cipher_text_b64)
        .bind(MessageType::Text.as_str())
        .bind(nonce_b64)
        .bind(req.reply_to_message_id)
        .bind(&reply_preview_text)
        .bind(&original_message.message_type)
        .bind(original_message.sender_id)
        .bind(&original_sender_name)
        .fetch_one(&self.db)
        .await?;

        // Update conversation's last_message_at
        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation.id)
        .execute(&self.db)
        .await;

        // Build DTO with sender info and decrypted text
        let mut dto = MessageDto::from(message.clone());
        dto.message_text = Some(req.message_text.clone());

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sender_name = first_name.or_else(|| last_name.clone());
            dto.sender_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
            }
        }

        Ok(dto)
    }

    /// Forward a message to one or more recipients
    /// Creates conversations if they don't exist
    pub async fn forward_message(
        &self,
        sender_id: Uuid,
        message_id: Uuid,
        recipients: Vec<(Uuid, Option<Uuid>)>, // (recipient_id, store_id) pairs
    ) -> Result<Vec<MessageDto>, AppError> {
        if recipients.is_empty() {
            return Err(AppError::BadRequestError(
                "At least one recipient is required".to_string(),
            ));
        }

        // Fetch the original message
        let original_message = sqlx::query_as::<_, Message>(
            r#"
            SELECT m.*
            FROM messages m
            INNER JOIN conversations c ON c.id = m.conversation_id
            WHERE m.id = $1
              AND (c.participant1_id = $2 OR c.participant2_id = $2)
            LIMIT 1
            "#,
        )
        .bind(message_id)
        .bind(sender_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError(
                "Message not found or you don't have access to it".to_string(),
            )
        })?;

        let mut forwarded_messages = Vec::new();

        // Forward to each recipient (get or create conversation for each)
        for (recipient_id, store_id) in recipients {
            // Get or create conversation with this recipient
            let target_conversation = self
                .get_or_create_conversation(sender_id, recipient_id, store_id)
                .await?;

            let target_conv_id = target_conversation.id;

            // Get encryption key for target conversation
            let target_key_bytes = self.get_conversation_key_bytes(target_conv_id).await?;

            // Prepare message content based on type
            let (encrypted_message, encrypted_file_data, nonce_b64) =
                if original_message.message_type == MessageType::Text.as_str() {
                    // Decrypt from original conversation and re-encrypt for target conversation
                    let original_key_bytes = if let Some(cid) = original_message.conversation_id {
                        self.get_conversation_key_bytes(cid).await?
                    } else if let Some(gcid) = original_message.group_conversation_id {
                        self.get_group_key_bytes(gcid, sender_id).await?
                    } else {
                        return Err(AppError::BadRequestError("Message has no conversation context".to_string()));
                    };

                    if let Some(encrypted) = &original_message.encrypted_message {
                        let plain_text = EncryptionService::decrypt_message(
                            encrypted,
                            &original_message.nonce,
                            &original_key_bytes,
                        )?;

                        let (cipher_text_b64, new_nonce_b64) =
                            EncryptionService::encrypt_message(&plain_text, &target_key_bytes)?;

                        (Some(cipher_text_b64), None, new_nonce_b64)
                    } else {
                        // Generate fresh nonce for empty message
                        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
                        let nonce_b64 = general_purpose::STANDARD.encode(nonce);
                        (None, None, nonce_b64)
                    }
                } else {
                    // For media/files, just copy file data and metadata
                    // Generate a new nonce even though we're not encrypting anything
                    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
                    let nonce_b64 = general_purpose::STANDARD.encode(nonce);
                    (
                        None,
                        original_message.encrypted_file_data.clone(),
                        nonce_b64,
                    )
                };

            // Insert forwarded message
            let forwarded_message = sqlx::query_as::<_, Message>(
                r#"
                INSERT INTO messages (
                    conversation_id,
                    group_conversation_id,
                    sender_id,
                    encrypted_message,
                    encrypted_file_data,
                    message_type,
                    file_name,
                    file_size,
                    mime_type,
                    file_url,
                    file_duration,
                    thumbnail_url,
                    nonce,
                    is_forwarded,
                    original_message_id
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                RETURNING *
                "#,
            )
            .bind(target_conv_id)
            .bind(Option::<Uuid>::None) // group_conversation_id
            .bind(sender_id) // Current user is the sender
            .bind(encrypted_message)
            .bind(encrypted_file_data)
            .bind(&original_message.message_type)
            .bind(&original_message.file_name)
            .bind(original_message.file_size)
            .bind(&original_message.mime_type)
            .bind(&original_message.file_url) // Reuse file URL
            .bind(original_message.file_duration)
            .bind(&original_message.thumbnail_url)
            .bind(&nonce_b64)
            .bind(true) // is_forwarded
            .bind(message_id) // original_message_id
            .fetch_one(&self.db)
            .await?;

            // Update target conversation's last_message_at
            let _ = sqlx::query(
                r#"
                UPDATE conversations
                SET last_message_at = $1,
                    updated_at = NOW()
                WHERE id = $2
                "#,
            )
            .bind(forwarded_message.created_at)
            .bind(target_conv_id)
            .execute(&self.db)
            .await;

            // Build DTO
            let mut dto = MessageDto::from(forwarded_message.clone());

            // Populate message_text for text messages
            if forwarded_message.message_type == MessageType::Text.as_str() {
                if let Some(encrypted) = &forwarded_message.encrypted_message {
                    match EncryptionService::decrypt_message(
                        encrypted,
                        &forwarded_message.nonce,
                        &target_key_bytes,
                    ) {
                        Ok(plain) => dto.message_text = Some(plain),
                        Err(_) => dto.message_text = None,
                    }
                }
            }

            // Fetch sender profile info
            if let Ok(row) = sqlx::query(
                r#"
                SELECT first_name, last_name, profile_image_id
                FROM users
                WHERE id = $1
                "#,
            )
            .bind(sender_id)
            .fetch_one(&self.db)
            .await
            {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
                let profile_image_id: Option<String> =
                    row.try_get("profile_image_id").unwrap_or(None);

                let full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                dto.sender_name = first_name.or_else(|| last_name.clone());
                dto.sender_full_name = full_name;

                if let Some(image_id) = profile_image_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
                }
            }

            forwarded_messages.push(dto);
        }

        Ok(forwarded_messages)
    }

    /// Add a reaction to a message
    pub async fn add_reaction(
        &self,
        user_id: Uuid,
        message_id: Uuid,
        reaction: String,
    ) -> Result<ReactionDto, AppError> {
        // Verify message exists and user has access
        let message = sqlx::query_as::<_, Message>(
            r#"
            SELECT m.*
            FROM messages m
            INNER JOIN conversations c ON c.id = m.conversation_id
            WHERE m.id = $1
              AND (c.participant1_id = $2 OR c.participant2_id = $2)
            LIMIT 1
            "#,
        )
        .bind(message_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Message not found or access denied".to_string())
        })?;

        // Insert or update reaction (upsert)
        let reaction_record = sqlx::query_as::<_, MessageReaction>(
            r#"
            INSERT INTO message_reactions (message_id, user_id, reaction)
            VALUES ($1, $2, $3)
            ON CONFLICT (message_id, user_id, reaction) DO UPDATE
            SET created_at = NOW()
            RETURNING *
            "#,
        )
        .bind(message_id)
        .bind(user_id)
        .bind(&reaction)
        .fetch_one(&self.db)
        .await?;

        // Fetch user name
        let user_name: Option<String> = sqlx::query_scalar(
            r#"
            SELECT COALESCE(first_name, last_name)
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .flatten();

        Ok(ReactionDto {
            id: reaction_record.id,
            reaction: reaction_record.reaction,
            user_id: reaction_record.user_id,
            user_name,
            created_at: reaction_record.created_at,
        })
    }

    /// Remove a reaction from a message
    pub async fn remove_reaction(
        &self,
        user_id: Uuid,
        message_id: Uuid,
        reaction: String,
    ) -> Result<(), AppError> {
        // Verify message exists and user has access
        let _ = sqlx::query_as::<_, Message>(
            r#"
            SELECT m.*
            FROM messages m
            INNER JOIN conversations c ON c.id = m.conversation_id
            WHERE m.id = $1
              AND (c.participant1_id = $2 OR c.participant2_id = $2)
            LIMIT 1
            "#,
        )
        .bind(message_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Message not found or access denied".to_string())
        })?;

        // Delete the reaction
        let result = sqlx::query(
            r#"
            DELETE FROM message_reactions
            WHERE message_id = $1 AND user_id = $2 AND reaction = $3
            "#,
        )
        .bind(message_id)
        .bind(user_id)
        .bind(&reaction)
        .execute(&self.db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::BadRequestError("Reaction not found".to_string()));
        }

        Ok(())
    }

    /// Get all reactions for a message
    pub async fn get_reactions_for_message(
        &self,
        message_id: Uuid,
        requesting_user_id: Uuid,
    ) -> Result<Vec<ReactionSummary>, AppError> {
        // Verify user has access to this message
        let _ = sqlx::query_as::<_, Message>(
            r#"
            SELECT m.*
            FROM messages m
            INNER JOIN conversations c ON c.id = m.conversation_id
            WHERE m.id = $1
              AND (c.participant1_id = $2 OR c.participant2_id = $2)
            LIMIT 1
            "#,
        )
        .bind(message_id)
        .bind(requesting_user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Message not found or access denied".to_string())
        })?;

        // Get all reactions grouped by emoji
        let reactions = sqlx::query_as::<_, MessageReaction>(
            r#"
            SELECT *
            FROM message_reactions
            WHERE message_id = $1
            ORDER BY created_at ASC
            "#,
        )
        .bind(message_id)
        .fetch_all(&self.db)
        .await?;

        // Group by reaction type
        use std::collections::HashMap;
        let mut grouped: HashMap<String, Vec<Uuid>> = HashMap::new();

        for reaction in reactions {
            grouped
                .entry(reaction.reaction.clone())
                .or_insert_with(Vec::new)
                .push(reaction.user_id);
        }

        // Convert to ReactionSummary
        let summaries: Vec<ReactionSummary> = grouped
            .into_iter()
            .map(|(reaction, user_ids)| ReactionSummary {
                reaction,
                count: user_ids.len() as i32,
                user_ids,
            })
            .collect();

        Ok(summaries)
    }

    /// Get a single message by ID (for edit/delete operations)
    async fn get_message_by_id(
        &self,
        message_id: Uuid,
        user_id: Uuid,
    ) -> Result<Message, AppError> {
        let message = sqlx::query_as::<_, Message>(
            r#"
            SELECT m.*
            FROM messages m
            INNER JOIN conversations c ON c.id = m.conversation_id
            WHERE m.id = $1
              AND (c.participant1_id = $2 OR c.participant2_id = $2 OR c.team_participant_id = $2)
              AND m.sender_id = $2
            "#,
        )
        .bind(message_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Message not found or you don't have permission".to_string())
        })?;

        Ok(message)
    }

    /// Edit a message's encrypted payload.
    /// Only the sender can edit, and only within 15 minutes of creation.
    /// Supports plain text, cart, and custom messages.
    pub async fn edit_message(
        &self,
        user_id: Uuid,
        message_id: Uuid,
        new_payload: &str,
        is_cart: bool,
        is_custom: bool,
    ) -> Result<MessageDto, AppError> {
        // Get the message and verify ownership
        let message = self.get_message_by_id(message_id, user_id).await?;

        // Check if message is deleted
        if message.is_deleted {
            return Err(AppError::BadRequestError(
                "Cannot edit a deleted message".to_string(),
            ));
        }

        // Check if message type is allowed to be edited
        if message.message_type != MessageType::Text.as_str()
            && !(is_cart && message.message_type == MessageType::Cart.as_str())
            && !(is_custom && message.message_type == MessageType::Custom.as_str())
        {
            return Err(AppError::BadRequestError(
                "Only text, cart, and custom messages can be edited".to_string(),
            ));
        }

        // Check time limit (15 minutes = 900 seconds)
        let time_since_creation = Utc::now()
            .signed_duration_since(message.created_at)
            .num_seconds();
        if time_since_creation > 900 {
            return Err(AppError::BadRequestError(
                "Messages can only be edited within 15 minutes of sending".to_string(),
            ));
        }

        let updated_message = if is_custom {
            // Custom messages: store new payload in encrypted_file_data (plain JSON, same format as send)
            sqlx::query_as::<_, Message>(
                r#"
                UPDATE messages
                SET encrypted_file_data = $1,
                    edited_at = NOW()
                WHERE id = $2
                RETURNING *
                "#,
            )
            .bind(new_payload)
            .bind(message_id)
            .fetch_one(&self.db)
            .await?
        } else {
            // Text/cart: encrypt and store in encrypted_message
            let key_bytes = if let Some(cid) = message.conversation_id {
                self.get_conversation_key_bytes(cid).await?
            } else if let Some(gcid) = message.group_conversation_id {
                self.get_group_key_bytes(gcid, user_id).await?
            } else {
                return Err(AppError::BadRequestError("Message has no conversation context".to_string()));
            };
            let (cipher_text_b64, nonce_b64) =
                EncryptionService::encrypt_message(new_payload, &key_bytes)?;

            sqlx::query_as::<_, Message>(
                r#"
                UPDATE messages
                SET encrypted_message = $1,
                    nonce = $2,
                    edited_at = NOW()
                WHERE id = $3
                RETURNING *
                "#,
            )
            .bind(cipher_text_b64)
            .bind(nonce_b64)
            .bind(message_id)
            .fetch_one(&self.db)
            .await?
        };

        // Build DTO with decrypted text (only for plain text) or custom_payload (for custom)
        let mut dto = MessageDto::from(updated_message.clone());
        if is_custom {
            if let Ok(custom) = serde_json::from_str::<CustomMessagePayload>(new_payload) {
                dto.custom_payload = Some(custom);
            }
        } else {
            dto.message_text = if !is_cart {
                Some(new_payload.to_string())
            } else {
                None
            };
        }

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sender_name = first_name.or_else(|| last_name.clone());
            dto.sender_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(&image_id));
            }
        }

        Ok(dto)
    }

    /// Delete a message (soft delete)
    /// Only the sender can delete
    pub async fn delete_message(&self, user_id: Uuid, message_id: Uuid) -> Result<(), AppError> {
        // Get the message and verify ownership
        let message = self.get_message_by_id(message_id, user_id).await?;

        // Check if already deleted
        if message.is_deleted {
            return Err(AppError::BadRequestError(
                "Message is already deleted".to_string(),
            ));
        }

        // Soft delete the message
        sqlx::query(
            r#"
            UPDATE messages
            SET is_deleted = TRUE,
                deleted_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(message_id)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    /// Create or update a location sharing message
    /// If message_id is provided, updates existing message; otherwise creates new one
    pub async fn create_or_update_location_sharing_message(
        &self,
        conversation_id: Uuid,
        sender_id: Uuid,
        session_id: Uuid,
        status: &str, // "active" or "ended"
        final_latitude: Option<f64>,
        final_longitude: Option<f64>,
        started_at: chrono::DateTime<chrono::Utc>,
        ended_at: Option<chrono::DateTime<chrono::Utc>>,
        message_id: Option<Uuid>, // If provided, update existing message
    ) -> Result<MessageDto, AppError> {
        // Build location sharing metadata JSON
        let metadata = serde_json::json!({
            "session_id": session_id.to_string(),
            "status": status,
            "started_at": started_at.to_rfc3339(),
            "ended_at": ended_at.map(|dt| dt.to_rfc3339()),
            "final_latitude": final_latitude,
            "final_longitude": final_longitude,
        });
        let metadata_json = serde_json::to_string(&metadata)?;

        // Generate nonce (required for message schema)
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        let message = if let Some(msg_id) = message_id {
            // Update existing message
            sqlx::query_as::<_, Message>(
                r#"
                UPDATE messages
                SET encrypted_file_data = $1,
                    updated_at = NOW()
                WHERE id = $2
                RETURNING *
                "#,
            )
            .bind(&metadata_json)
            .bind(msg_id)
            .fetch_one(&self.db)
            .await?
        } else {
            // Create new message
            sqlx::query_as::<_, Message>(
                r#"
                INSERT INTO messages (
                    conversation_id,
                    group_conversation_id,
                    sender_id,
                    message_type,
                    encrypted_file_data,
                    nonce
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                RETURNING *
                "#,
            )
            .bind(conversation_id)
            .bind(Option::<Uuid>::None)
            .bind(sender_id)
            .bind(MessageType::LocationSharing.as_str())
            .bind(&metadata_json)
            .bind(nonce_b64)
            .fetch_one(&self.db)
            .await?
        };

        // Update conversation's last_message_at
        let _ = sqlx::query(
            r#"
            UPDATE conversations
            SET last_message_at = $1,
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation_id)
        .execute(&self.db)
        .await;

        // Build DTO
        let mut dto = MessageDto::from(message.clone());

        // Store metadata in message_text for easy access (it's not encrypted for location sharing)
        dto.message_text = Some(metadata_json.clone());

        // Fetch sender profile info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT
                u.name as sender_name,
                u.full_name as sender_full_name,
                u.profile_image_url as sender_profile_image_url
            FROM users u
            WHERE u.id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_optional(&self.db)
        .await
        {
            if let Some(r) = row {
                dto.sender_name = r.try_get("sender_name").ok();
                dto.sender_full_name = r.try_get("sender_full_name").ok();
                dto.sender_profile_image_url = r.try_get("sender_profile_image_url").ok();
            }
        }

        Ok(dto)
    }

    /// Get location sharing message by session_id
    pub async fn get_location_sharing_message_by_session(
        &self,
        session_id: Uuid,
    ) -> Result<Option<Message>, AppError> {
        let message = sqlx::query_as::<_, Message>(
            r#"
            SELECT * FROM messages
            WHERE message_type = 'location_sharing'
              AND encrypted_file_data::jsonb->>'session_id' = $1
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(session_id.to_string())
        .fetch_optional(&self.db)
        .await?;

        Ok(message)
    }

    /// Create a money request message and linked payment_request. Requester (sender) requests
    /// amount from recipient (buyer). Both must have wallets (caller should check first).
    pub async fn create_money_request_message(
        &self,
        sender_id: Uuid,
        recipient_id: Uuid,
        amount: f64,
        note: Option<String>,
    ) -> Result<(MessageDto, PaymentRequest), AppError> {
        let conversation = self
            .get_or_create_conversation(sender_id, recipient_id, None)
            .await?;

        let metadata = note.as_ref().map(|n| serde_json::json!({ "note": n }));

        let pr = sqlx::query_as::<_, PaymentRequest>(
            r#"
            INSERT INTO payment_requests (seller_id, buyer_id, amount, metadata, conversation_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(sender_id)
        .bind(recipient_id)
        .bind(amount)
        .bind(&metadata)
        .bind(conversation.id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (conversation_id, group_conversation_id, sender_id, message_type, encrypted_message, nonce)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(conversation.id)
        .bind(Option::<Uuid>::None)
        .bind(sender_id)
        .bind(MessageType::MoneyRequest.as_str())
        .bind::<Option<String>>(None)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        sqlx::query("UPDATE payment_requests SET message_id = $1 WHERE id = $2")
            .bind(message.id)
            .bind(pr.id)
            .execute(&self.db)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let _ = sqlx::query(
            r#"
            UPDATE conversations SET last_message_at = $1, updated_at = NOW() WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation.id)
        .execute(&self.db)
        .await;

        let mut dto = MessageDto::from(message.clone());
        dto.money = Some(MoneyMessagePayload {
            payment_request_id: pr.id,
            amount: pr.amount,
            status: pr.status.clone(),
            note: note.or_else(|| {
                pr.metadata
                    .as_ref()
                    .and_then(|m| m.get("note"))
                    .and_then(|v| v.as_str())
                    .map(String::from)
            }),
        });
        Self::attach_sender_info_to_dto(&self.db, &mut dto, sender_id, None, None).await;
        Ok((dto, pr))
    }

    /// Create a money_sent message and link it to an existing payment_request (already approved).
    pub async fn create_money_sent_message(
        &self,
        conversation_id: Uuid,
        sender_id: Uuid,
        amount: f64,
        payment_request_id: Uuid,
        note: Option<String>,
    ) -> Result<MessageDto, AppError> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let nonce_b64 = general_purpose::STANDARD.encode(&nonce);

        let message = sqlx::query_as::<_, Message>(
            r#"
            INSERT INTO messages (conversation_id, group_conversation_id, sender_id, message_type, encrypted_message, nonce)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING *
            "#,
        )
        .bind(conversation_id)
        .bind(Option::<Uuid>::None)
        .bind(sender_id)
        .bind(MessageType::MoneySent.as_str())
        .bind::<Option<String>>(None)
        .bind(nonce_b64)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        sqlx::query("UPDATE payment_requests SET message_id = $1 WHERE id = $2")
            .bind(message.id)
            .bind(payment_request_id)
            .execute(&self.db)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let _ = sqlx::query(
            r#"
            UPDATE conversations SET last_message_at = $1, updated_at = NOW() WHERE id = $2
            "#,
        )
        .bind(message.created_at)
        .bind(conversation_id)
        .execute(&self.db)
        .await;

        let mut dto = MessageDto::from(message.clone());
        dto.money = Some(MoneyMessagePayload {
            payment_request_id,
            amount,
            status: "approved".to_string(),
            note,
        });
        Self::attach_sender_info_to_dto(&self.db, &mut dto, sender_id, None, None).await;
        Ok(dto)
    }

    /// Attach sender first_name, last_name, profile_image_id to a MessageDto.
    async fn attach_sender_info_to_dto(
        db: &Pool<Postgres>,
        dto: &mut MessageDto,
        sender_id: Uuid,
        store_name_opt: Option<&str>,
        store_logo_id: Option<&str>,
    ) {
        if let Some(name) = store_name_opt {
            dto.sender_name = Some(name.to_string());
            dto.sender_full_name = Some(name.to_string());
            if let Some(logo_id) = store_logo_id {
                dto.sender_profile_image_url = Some(Self::get_image_url(logo_id));
            }
            return;
        }
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users WHERE id = $1
            "#,
        )
        .bind(sender_id)
        .fetch_optional(db)
        .await
        {
            if let Some(r) = row {
                let first_name: Option<String> = r.try_get("first_name").ok();
                let last_name: Option<String> = r.try_get("last_name").ok();
                let profile_image_id: Option<String> = r.try_get("profile_image_id").ok();
                dto.sender_name = first_name.clone().or_else(|| last_name.clone());
                dto.sender_full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    _ => None,
                };
                if let Some(ref img_id) = profile_image_id {
                    dto.sender_profile_image_url = Some(Self::get_image_url(img_id));
                }
            }
        }
    }

    /// Get all member IDs of a contact group
    pub async fn get_group_member_ids(&self, group_id: Uuid) -> Result<Vec<Uuid>, AppError> {
        let member_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT member_id FROM contact_group_members WHERE group_id = $1",
        )
        .bind(group_id)
        .fetch_all(&self.db)
        .await?;

        Ok(member_ids)
    }

    /// Assert a user is a participant of a group conversation
    pub async fn assert_group_participant(
        &self,
        group_conv_id: Uuid,
        user_id: Uuid,
    ) -> Result<GroupConversation, AppError> {
        let group_conv = sqlx::query_as::<_, GroupConversation>(
            r#"
            SELECT gc.*
            FROM group_conversations gc
            JOIN contact_group_members cgm ON cgm.group_id = gc.contact_group_id
            WHERE gc.id = $1 AND cgm.member_id = $2
            "#,
        )
        .bind(group_conv_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::ForbiddenError("Not a member of this group chat".to_string()))?;

        Ok(group_conv)
    }

    /// Load the symmetric group key encrypted for a specific user
    pub async fn get_group_key_bytes(
        &self,
        group_conv_id: Uuid,
        user_id: Uuid,
    ) -> Result<Vec<u8>, AppError> {
        let enc_key = sqlx::query_scalar::<_, String>(
            r#"
            SELECT encrypted_key
            FROM group_conversation_member_keys
            WHERE group_conversation_id = $1 AND user_id = $2
            ORDER BY key_version DESC
            LIMIT 1
            "#,
        )
        .bind(group_conv_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::MessageEncryptionError("Group encryption key not found for you".to_string())
        })?;

        let key_bytes = general_purpose::STANDARD.decode(enc_key).map_err(|e| {
            AppError::MessageEncryptionError(format!("Failed to decode group key: {}", e))
        })?;

        Ok(key_bytes)
    }
}

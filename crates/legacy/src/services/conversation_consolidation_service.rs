use crate::config::Config;
use log::info;
use serde_json::{json, Value};
use sqlx::{Pool, Postgres};
use std::sync::Arc;
use uuid::Uuid;

/// Source type for how a conversation was initiated
#[derive(Debug, Clone, PartialEq)]
pub enum ConversationSource {
    StoreDirect,
    Keyword,
    Product,
    Category,
    Profile,
}

impl ConversationSource {
    pub fn as_str(&self) -> &str {
        match self {
            ConversationSource::StoreDirect => "store_direct",
            ConversationSource::Keyword => "keyword",
            ConversationSource::Product => "product",
            ConversationSource::Category => "category",
            ConversationSource::Profile => "profile",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "store_direct" => Some(ConversationSource::StoreDirect),
            "keyword" => Some(ConversationSource::Keyword),
            "product" => Some(ConversationSource::Product),
            "category" => Some(ConversationSource::Category),
            "profile" => Some(ConversationSource::Profile),
            _ => None,
        }
    }
}

/// Metadata for conversation source
#[derive(Debug, Clone)]
pub struct SourceMetadata {
    pub keyword_id: Option<Uuid>,
    pub keyword_name: Option<String>,
    pub product_id: Option<i32>,
    pub product_name: Option<String>,
    pub category_id: Option<i32>,
    pub category_name: Option<String>,
}

impl SourceMetadata {
    pub fn new() -> Self {
        Self {
            keyword_id: None,
            keyword_name: None,
            product_id: None,
            product_name: None,
            category_id: None,
            category_name: None,
        }
    }

    pub fn with_keyword(mut self, id: Uuid, name: String) -> Self {
        self.keyword_id = Some(id);
        self.keyword_name = Some(name);
        self
    }

    pub fn with_product(mut self, id: i32, name: String) -> Self {
        self.product_id = Some(id);
        self.product_name = Some(name);
        self
    }

    pub fn with_category(mut self, id: i32, name: String) -> Self {
        self.category_id = Some(id);
        self.category_name = Some(name);
        self
    }

    pub fn to_json(&self) -> Value {
        json!({
            "keyword_id": self.keyword_id,
            "keyword_name": self.keyword_name,
            "product_id": self.product_id,
            "product_name": self.product_name,
            "category_id": self.category_id,
            "category_name": self.category_name,
        })
    }
}

/// Service for managing conversation consolidation
/// Ensures one user has at most one active conversation with a store
pub struct ConversationConsolidationService {
    db: Pool<Postgres>,
    config: Arc<Config>,
}

impl ConversationConsolidationService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self {
            db,
            config: Arc::new(config),
        }
    }

    /// Get or create a conversation, ensuring consolidation
    /// Returns the conversation_id
    pub async fn get_or_create_conversation(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        source: ConversationSource,
        source_metadata: Option<SourceMetadata>,
    ) -> Result<Uuid, Box<dyn std::error::Error + Send + Sync>> {
        // Step 1: Check for existing active conversation
        let existing = self.find_active_conversation(user_id, store_id).await?;

        if let Some(conversation_id) = existing {
            info!(
                "Found existing active conversation {} for user {} and store {}",
                conversation_id, user_id, store_id
            );

            // Step 2: Check if source has changed
            let current_source = self.get_conversation_source(conversation_id).await?;

            if current_source.as_deref() != Some(source.as_str()) {
                // Source changed - add context message
                info!(
                    "Conversation source changed from {:?} to {:?} for conversation {}",
                    current_source,
                    source.as_str(),
                    conversation_id
                );

                self.add_context_message(conversation_id, &source, &source_metadata)
                    .await?;
            }

            // Update last_activity_at
            self.update_last_activity(conversation_id).await?;

            return Ok(conversation_id);
        }

        // Step 4: Check for ANY existing conversation (even without active assignment)
        // This avoids duplicate key violation when conversation exists but assignment was resolved
        if let Some(conversation_id) = self.find_any_conversation(user_id, store_id).await? {
            info!(
                "Found existing (inactive) conversation {} for user {} and store {}, reusing",
                conversation_id, user_id, store_id
            );
            self.update_last_activity(conversation_id).await?;
            return Ok(conversation_id);
        }

        // Step 5: No conversation exists, create new one
        info!(
            "No conversation found for user {} and store {}, creating new one with source {:?}",
            user_id,
            store_id,
            source.as_str()
        );

        let conversation_id = self
            .create_conversation(user_id, store_id, source, source_metadata)
            .await?;

        Ok(conversation_id)
    }

    /// Find any conversation for user-store pair (active or inactive)
    async fn find_any_conversation(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<Uuid>, Box<dyn std::error::Error + Send + Sync>> {
        let store_owner_id: Uuid =
            sqlx::query_scalar("SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'")
                .bind(store_id)
                .fetch_one(&self.db)
                .await?;

        let result: Option<Uuid> = sqlx::query_scalar(
            r#"
            SELECT id FROM conversations
            WHERE store_id = $1
              AND (
                  (participant1_id = $2 AND participant2_id = $3)
                  OR (participant1_id = $3 AND participant2_id = $2)
              )
            LIMIT 1
            "#,
        )
        .bind(store_id)
        .bind(user_id)
        .bind(store_owner_id)
        .fetch_optional(&self.db)
        .await?;

        Ok(result)
    }

    /// Find active conversation for user-store pair (has active chat_assignment)
    async fn find_active_conversation(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<Uuid>, Box<dyn std::error::Error + Send + Sync>> {
        // Use the database function we created in migration.
        //
        // NOTE:
        // - The function can legitimately return NULL when there is no active conversation.
        // - To avoid "unexpected null; try decoding as an `Option`" errors, we must decode the
        //   returned scalar as `Option<Uuid>`, not plain `Uuid`.
        //
        // Therefore we:
        // - Use `query_scalar::<_, Option<Uuid>>` so column 0 is decoded as `Option<Uuid>`
        // - Use `fetch_one` (the function always returns exactly one row)
        let result: Option<Uuid> = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT get_active_conversation_for_user_store($1, $2)",
        )
        .bind(user_id)
        .bind(store_id)
        .fetch_one(&self.db)
        .await?;

        Ok(result)
    }

    /// Get conversation's initial source
    async fn get_conversation_source(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        let source: Option<String> =
            sqlx::query_scalar("SELECT initial_source FROM conversations WHERE id = $1")
                .bind(conversation_id)
                .fetch_optional(&self.db)
                .await?;

        Ok(source)
    }

    /// Create a new conversation
    async fn create_conversation(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        source: ConversationSource,
        source_metadata: Option<SourceMetadata>,
    ) -> Result<Uuid, Box<dyn std::error::Error + Send + Sync>> {
        // Get store owner (participant2)
        let store_owner_id: Uuid =
            sqlx::query_scalar("SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'")
                .bind(store_id)
                .fetch_one(&self.db)
                .await?;

        let metadata_json = source_metadata
            .as_ref()
            .map(|m| m.to_json())
            .unwrap_or_else(|| json!({}));

        // Create conversation
        let conversation_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO conversations (
                participant1_id,
                participant2_id,
                conversation_type,
                store_id,
                initial_source,
                source_metadata,
                last_activity_at
            ) VALUES ($1, $2, $3, $4, $5, $6, NOW())
            RETURNING id
            "#,
        )
        .bind(user_id)
        .bind(store_owner_id)
        .bind("store")
        .bind(store_id)
        .bind(source.as_str())
        .bind(&metadata_json)
        .fetch_one(&self.db)
        .await?;

        info!(
            "Created new conversation {} for user {} and store {} with source {:?}",
            conversation_id,
            user_id,
            store_id,
            source.as_str()
        );

        // Create encryption keys for conversation
        self.create_encryption_keys(conversation_id).await?;

        Ok(conversation_id)
    }

    /// Create encryption keys for a conversation
    async fn create_encryption_keys(
        &self,
        conversation_id: Uuid,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use aes_gcm::{aead::OsRng, Aes256Gcm, KeyInit};
        use base64::{engine::general_purpose, Engine as _};

        // Generate a random 256-bit key
        let key = Aes256Gcm::generate_key(&mut OsRng);
        let key_base64 = general_purpose::STANDARD.encode(key.as_slice());

        // For simplicity, store the same key for both users
        // In production, you might encrypt this key with each user's public key
        sqlx::query(
            r#"
            INSERT INTO conversation_encryption_keys (
                conversation_id,
                key_encrypted_for_user1,
                key_encrypted_for_user2
            ) VALUES ($1, $2, $3)
            "#,
        )
        .bind(conversation_id)
        .bind(&key_base64)
        .bind(&key_base64)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    /// Add context message when conversation source changes
    async fn add_context_message(
        &self,
        conversation_id: Uuid,
        new_source: &ConversationSource,
        source_metadata: &Option<SourceMetadata>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let context_text = match new_source {
            ConversationSource::Keyword => {
                if let Some(ref meta) = source_metadata {
                    if let Some(ref keyword_name) = meta.keyword_name {
                        format!("User found you through keyword search: '{}'", keyword_name)
                    } else {
                        "User found you through keyword search".to_string()
                    }
                } else {
                    "User found you through keyword search".to_string()
                }
            }
            ConversationSource::Product => {
                if let Some(ref meta) = source_metadata {
                    if let Some(ref product_name) = meta.product_name {
                        format!("User found you through product: '{}'", product_name)
                    } else {
                        "User found you through product search".to_string()
                    }
                } else {
                    "User found you through product search".to_string()
                }
            }
            ConversationSource::Category => {
                if let Some(ref meta) = source_metadata {
                    if let Some(ref category_name) = meta.category_name {
                        format!("User found you through category: '{}'", category_name)
                    } else {
                        "User found you through category".to_string()
                    }
                } else {
                    "User found you through category".to_string()
                }
            }
            ConversationSource::Profile => "User visited your profile".to_string(),
            ConversationSource::StoreDirect => "User messaged you directly".to_string(),
        };

        // Insert system message
        sqlx::query(
            r#"
            INSERT INTO messages (
                conversation_id,
                sender_id,
                message_type,
                message_text,
                is_system_message
            )
            SELECT $1, participant2_id, 'text', $2, true
            FROM conversations
            WHERE id = $1
            "#,
        )
        .bind(conversation_id)
        .bind(&context_text)
        .execute(&self.db)
        .await?;

        info!(
            "Added context message to conversation {}: {}",
            conversation_id, context_text
        );

        Ok(())
    }

    /// Update last_activity_at for a conversation
    async fn update_last_activity(
        &self,
        conversation_id: Uuid,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        sqlx::query("UPDATE conversations SET last_activity_at = NOW() WHERE id = $1")
            .bind(conversation_id)
            .execute(&self.db)
            .await?;

        Ok(())
    }

    /// Auto-resolve inactive conversations (for cron job)
    /// Marks conversations as resolved if last activity was more than X days ago
    pub async fn auto_resolve_inactive_conversations(
        &self,
        days_inactive: i32,
    ) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
        let resolved_count = sqlx::query(
            r#"
            UPDATE chat_assignments ca
            SET status = 'resolved',
                resolved_at = NOW()
            FROM conversations c
            WHERE ca.conversation_id = c.id
              AND ca.status = 'active'
              AND c.last_activity_at < NOW() - INTERVAL '1 day' * $1
            "#,
        )
        .bind(days_inactive)
        .execute(&self.db)
        .await?
        .rows_affected();

        info!(
            "Auto-resolved {} inactive conversations (>= {} days old)",
            resolved_count, days_inactive
        );

        Ok(resolved_count as usize)
    }

    /// Get conversation statistics by source
    pub async fn get_conversation_stats_by_source(
        &self,
    ) -> Result<Vec<(String, i64)>, Box<dyn std::error::Error + Send + Sync>> {
        let stats: Vec<(String, i64)> = sqlx::query_as(
            r#"
            SELECT initial_source, COUNT(*) as count
            FROM conversations
            WHERE initial_source IS NOT NULL
            GROUP BY initial_source
            ORDER BY count DESC
            "#,
        )
        .fetch_all(&self.db)
        .await?;

        Ok(stats)
    }

    /// Check if user has any active conversation with a store
    pub async fn has_active_conversation_with_store(
        &self,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let exists = self.find_active_conversation(user_id, store_id).await?;
        Ok(exists.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_conversation_source_conversion() {
        assert_eq!(ConversationSource::Keyword.as_str(), "keyword");
        assert_eq!(ConversationSource::Product.as_str(), "product");
        assert_eq!(
            ConversationSource::from_str("keyword"),
            Some(ConversationSource::Keyword)
        );
        assert_eq!(ConversationSource::from_str("invalid"), None);
    }

    #[test]
    fn test_source_metadata_json() {
        let metadata = SourceMetadata::new()
            .with_keyword(Uuid::nil(), "test".to_string())
            .with_product(123, "Product Name".to_string());

        let json = metadata.to_json();
        assert_eq!(json["keyword_name"], "test");
        assert_eq!(json["product_id"], 123);
    }
}

use crate::config::Config;
use crate::errors::AppError;
use crate::models::chat::{
    InstantProductComplimentaryGroupDto, InstantProductExtrasGroupDto, InstantProductItemDto,
    InstantProductItemRequest, InstantProductMessageDto, MarkInstantProductConvertedRequest,
    MessageDto, RespondToInstantProductRequest, SendInstantProductRequest,
};
use crate::services::cloudflare_service::CloudflareService;
use aes_gcm::{
    aead::{rand_core::RngCore, OsRng},
    Aes256Gcm,
};
use base64::{engine::general_purpose, Engine as _};
use bigdecimal::BigDecimal;
use chrono::Utc;
use sqlx::{PgPool, Postgres, Transaction};
use std::str::FromStr;
use uuid::Uuid;

pub struct InstantProductService {
    config: Config,
}

impl InstantProductService {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Send an instant product message
    pub async fn send_instant_product(
        &self,
        db: &PgPool,
        sender_id: Uuid,
        mut req: SendInstantProductRequest,
    ) -> Result<(MessageDto, InstantProductMessageDto), AppError> {
        // Start transaction
        let mut tx = db.begin().await?;

        // Determine source context
        let source_context = if req.call_id.is_some() {
            "call"
        } else {
            "chat"
        };

        // If this references an existing catalog product, hydrate request fields from DB
        // and derive store_id from the product itself.
        let store_id = if let Some(existing_product_id) = req.existing_product_id {
            // Fetch product core info (store, name, price, description, category)
            let product_row = sqlx::query!(
                r#"
                SELECT
                    p.id,
                    p.store_id,
                    p.product_name,
                    p.price::TEXT AS price_str,
                    p.description,
                    COALESCE(c.name, 'Uncategorized') AS category_name
                FROM products p
                LEFT JOIN user_categories c ON p.category_id = c.id
                WHERE p.id = $1
                "#,
                existing_product_id
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| {
                AppError::NotFoundError(format!("Product {} not found", existing_product_id))
            })?;

            // Hydrate request product fields from existing product
            req.product_name = product_row.product_name;
            let price_str = product_row.price_str.ok_or_else(|| {
                AppError::InternalServerError("Product price is NULL".to_string())
            })?;
            let price_bd = BigDecimal::from_str(&price_str).map_err(|e| {
                AppError::InternalServerError(format!("Failed to parse product price: {e}"))
            })?;
            req.price = price_bd;
            if product_row.description.is_some() {
                req.product_description = product_row.description;
            }
            // category_name may already be Option<String>; assign directly
            req.category_name = product_row.category_name;

            // Try to fetch a primary image for the product
            let image_row = sqlx::query!(
                r#"
                SELECT image_id
                FROM product_images
                WHERE product_id = $1
                ORDER BY display_order ASC
                LIMIT 1
                "#,
                existing_product_id
            )
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(img) = image_row {
                req.product_image_id = Some(img.image_id);
            }

            product_row.store_id
        } else {
            // Chat vs call behavior:
            // - For chat, we require an explicit store_id so that the offer is always
            //   tied to a specific store conversation.
            // - For calls, we can fall back to the user's active store.
            if source_context == "chat" && req.store_id.is_none() {
                return Err(AppError::BadRequestError(
                    "Product offers are only available in store chats. Please switch to a store conversation."
                        .to_string(),
                ));
            }

            // Resolve store_id from request or active store (for call context)
            if let Some(sid) = req.store_id {
                sid
            } else {
                // Get user's active store
                self.get_user_active_store(&mut tx, sender_id).await?
            }
        };

        // Check if user is team member
        let team_member_id = self
            .get_team_member_id(&mut tx, sender_id, store_id)
            .await?;

        // Determine conversation_id and recipient
        let (conversation_id, recipient_id) = self
            .resolve_conversation(&mut tx, req.conversation_id, req.recipient_id, sender_id)
            .await?;

        // Create message record
        let message_id = Uuid::new_v4();
        let nonce = uuid::Uuid::new_v4().to_string();

        // Use different message_type for catalog products vs ad‑hoc instant products
        let message_type = if req.existing_product_id.is_some() {
            "product"
        } else {
            "instant_product"
        };

        sqlx::query!(
            r#"
            INSERT INTO messages (
                id, conversation_id, sender_id, message_type,
                encrypted_message, nonce, created_at
            )
            VALUES ($1, $2, $3, $4, '', $5, NOW())
            "#,
            message_id,
            conversation_id,
            sender_id,
            message_type,
            nonce
        )
        .execute(&mut *tx)
        .await?;

        // Create instant product record
        let instant_product_id = Uuid::new_v4();
        let category_name = req
            .category_name
            .clone()
            .unwrap_or_else(|| "instant product".to_string());

        // For ad‑hoc instant products (no existing_product_id), always create a
        // permanent catalog product. For snapshots of existing catalog products,
        // we only link back to the original product and never create a duplicate.
        let save_to_db = req.existing_product_id.is_none();

        sqlx::query!(
            r#"
            INSERT INTO instant_product_messages (
                id, message_id, conversation_id, store_id,
                product_name, price, product_image_id, product_description, category_name,
                source_context, call_id, created_by_user_id, handled_by_team_member_id,
                save_to_db, status, expires_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, 'pending', NOW() + INTERVAL '24 hours', NOW(), NOW())
            "#,
            instant_product_id,
            message_id,
            conversation_id,
            store_id,
            req.product_name,
            req.price,
            req.product_image_id,
            req.product_description,
            category_name,
            source_context,
            req.call_id,
            sender_id,
            team_member_id,
            save_to_db
        )
        .execute(&mut *tx)
        .await?;

        // Handle complimentary groups
        if let Some(ref complimentary_groups) = req.complimentary {
            for comp_group in complimentary_groups {
                let group_id = self
                    .create_group_with_items(
                        &mut tx,
                        store_id,
                        &comp_group.group_name,
                        &comp_group.items,
                    )
                    .await?;

                sqlx::query!(
                    r#"
                    INSERT INTO instant_product_complimentary_groups (
                        instant_product_message_id, group_id, min_selections, max_selections
                    )
                    VALUES ($1, $2, $3, $4)
                    "#,
                    instant_product_id,
                    group_id,
                    comp_group.min_selections,
                    comp_group.max_selections
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Handle complimentary group references
        if let Some(ref comp_group_refs) = req.complimentary_group_ids {
            for comp_ref in comp_group_refs {
                sqlx::query!(
                    r#"
                    INSERT INTO instant_product_complimentary_groups (
                        instant_product_message_id, group_id, min_selections, max_selections
                    )
                    VALUES ($1, $2, $3, $4)
                    "#,
                    instant_product_id,
                    comp_ref.group_id,
                    comp_ref.min_selections,
                    comp_ref.max_selections
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Handle extras groups
        if let Some(ref extras_groups) = req.extras {
            for extra_group in extras_groups {
                let group_id = self
                    .create_group_with_items(
                        &mut tx,
                        store_id,
                        &extra_group.group_name,
                        &extra_group.items,
                    )
                    .await?;

                sqlx::query!(
                    r#"
                    INSERT INTO instant_product_extras_groups (
                        instant_product_message_id, group_id
                    )
                    VALUES ($1, $2)
                    "#,
                    instant_product_id,
                    group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Handle extras group references
        if let Some(ref extras_group_ids) = req.extras_group_ids {
            for group_id in extras_group_ids {
                sqlx::query!(
                    r#"
                    INSERT INTO instant_product_extras_groups (
                        instant_product_message_id, group_id
                    )
                    VALUES ($1, $2)
                    "#,
                    instant_product_id,
                    group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // If save_to_db is true, create permanent product
        let saved_product_id = if save_to_db {
            let product_id = self
                .create_permanent_product(&mut tx, sender_id, store_id, &req, instant_product_id)
                .await?;

            // Update instant product with saved_product_id
            sqlx::query!(
                r#"
                UPDATE instant_product_messages
                SET saved_product_id = $1
                WHERE id = $2
                "#,
                product_id,
                instant_product_id
            )
            .execute(&mut *tx)
            .await?;

            Some(product_id)
        } else if let Some(existing_product_id) = req.existing_product_id {
            // Link this instant product directly to an existing catalog product
            sqlx::query!(
                r#"
                UPDATE instant_product_messages
                SET saved_product_id = $1
                WHERE id = $2
                "#,
                existing_product_id,
                instant_product_id
            )
            .execute(&mut *tx)
            .await?;

            Some(existing_product_id)
        } else {
            None
        };

        // Commit transaction
        tx.commit().await?;

        // Build response DTOs
        let instant_product_dto = self.get_instant_product_details(db, message_id).await?;

        // Build a simple message DTO
        let message_dto = self.build_message_dto(db, message_id, sender_id).await?;

        Ok((message_dto, instant_product_dto))
    }

    /// Get instant product details with groups and items
    pub async fn get_instant_product_details(
        &self,
        db: &PgPool,
        message_id: Uuid,
    ) -> Result<InstantProductMessageDto, AppError> {
        // Get instant product - use explicit column selection to control types
        let instant_product = sqlx::query!(
            r#"
            SELECT
                id, message_id, conversation_id, store_id,
                product_name, price, product_image_id, product_description, category_name,
                source_context, call_id, created_by_user_id, handled_by_team_member_id,
                save_to_db, saved_product_id, status, responded_at, response_note,
                order_id, conversion_value, converted_at, expires_at,
                created_at, updated_at
            FROM instant_product_messages
            WHERE message_id = $1
            "#,
            message_id
        )
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Instant product not found".to_string()))?;

        // Get complimentary groups
        let complimentary_groups = self
            .get_complimentary_groups(db, instant_product.id)
            .await?;

        // Get extras groups
        let extras_groups = self.get_extras_groups(db, instant_product.id).await?;

        // Build image URL
        let cloudflare_service = CloudflareService::new(self.config.clone());
        let image_url = instant_product
            .product_image_id
            .as_ref()
            .map(|id| cloudflare_service.get_image_url(id));

        // Convert BigDecimal to f64 for DTO
        let conversion_value = instant_product
            .conversion_value
            .and_then(|bd| bd.to_string().parse::<f64>().ok());

        Ok(InstantProductMessageDto {
            id: instant_product.id,
            message_id: instant_product.message_id,
            conversation_id: instant_product.conversation_id,
            store_id: instant_product.store_id,
            product_name: instant_product.product_name,
            price: instant_product.price,
            product_image_id: instant_product.product_image_id,
            image_url,
            product_description: instant_product.product_description,
            category_name: instant_product
                .category_name
                .unwrap_or_else(|| "instant product".to_string()),
            source_context: instant_product.source_context,
            call_id: instant_product.call_id,
            created_by_user_id: instant_product.created_by_user_id,
            handled_by_team_member_id: instant_product.handled_by_team_member_id,
            complimentary_groups,
            extras_groups,
            status: instant_product.status,
            responded_at: instant_product.responded_at,
            response_note: instant_product.response_note,
            expires_at: instant_product.expires_at.unwrap_or_else(|| Utc::now()),
            order_id: instant_product.order_id,
            conversion_value,
            converted_at: instant_product.converted_at,
            save_to_db: instant_product.save_to_db,
            saved_product_id: instant_product.saved_product_id,
            created_at: instant_product.created_at.unwrap_or_else(|| Utc::now()),
            updated_at: instant_product.updated_at.unwrap_or_else(|| Utc::now()),
        })
    }

    /// Respond to instant product (accept or reject)
    pub async fn respond_to_instant_product(
        &self,
        db: &PgPool,
        message_id: Uuid,
        user_id: Uuid,
        req: RespondToInstantProductRequest,
    ) -> Result<InstantProductMessageDto, AppError> {
        // Validate user is recipient
        self.validate_recipient(db, message_id, user_id).await?;

        // Validate action
        let status = match req.action.as_str() {
            "accept" => "accepted",
            "reject" => "rejected",
            _ => return Err(AppError::BadRequestError("Invalid action".to_string())),
        };

        // Update status
        sqlx::query!(
            r#"
            UPDATE instant_product_messages
            SET status = $1, responded_at = NOW(), response_note = $2, updated_at = NOW()
            WHERE message_id = $3 AND status = 'pending'
            "#,
            status,
            req.note,
            message_id
        )
        .execute(db)
        .await?;

        // Get updated instant product
        self.get_instant_product_details(db, message_id).await
    }

    /// Mark instant product as converted to sale
    pub async fn mark_as_converted(
        &self,
        db: &PgPool,
        instant_product_id: Uuid,
        req: MarkInstantProductConvertedRequest,
    ) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            UPDATE instant_product_messages
            SET
                order_id = $1,
                conversion_value = $2,
                converted_at = NOW(),
                updated_at = NOW()
            WHERE id = $3
            "#,
            req.order_id,
            req.conversion_value,
            instant_product_id
        )
        .execute(db)
        .await?;

        Ok(())
    }

    /// Convert instant product to permanent product (if not already saved)
    pub async fn convert_to_permanent_product(
        &self,
        db: &PgPool,
        message_id: Uuid,
        user_id: Uuid,
    ) -> Result<i32, AppError> {
        // Get instant product
        let instant_product = sqlx::query!(
            r#"
            SELECT
                id, message_id, conversation_id, store_id,
                product_name, price, product_image_id, product_description, category_name,
                source_context, call_id, created_by_user_id, handled_by_team_member_id,
                save_to_db, saved_product_id, status, responded_at, response_note,
                order_id, conversion_value, converted_at, expires_at,
                created_at, updated_at
            FROM instant_product_messages
            WHERE message_id = $1
            "#,
            message_id
        )
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Instant product not found".to_string()))?;

        // Check if already saved
        if let Some(product_id) = instant_product.saved_product_id {
            return Ok(product_id);
        }

        // Check permission
        self.check_store_permission(db, user_id, instant_product.store_id)
            .await?;

        // Start transaction
        let mut tx = db.begin().await?;

        // Create product
        // First get or create category for this user
        let category_name = instant_product
            .category_name
            .as_deref()
            .unwrap_or("instant product");
        let category_id = self
            .get_or_create_category(&mut tx, category_name, user_id)
            .await?;

        let product_id = sqlx::query_scalar!(
            r#"
            INSERT INTO products (
                store_id, product_name, price, category_id, status, description,
                created_at, updated_at, needs_typesense_sync, approval_status
            )
            VALUES ($1, $2, $3::numeric, $4, 'Available', NULL, NOW(), NOW(), true, 'approved')
            RETURNING id
            "#,
            instant_product.store_id,
            instant_product.product_name,
            instant_product.price,
            category_id
        )
        .fetch_one(&mut *tx)
        .await?;

        // Copy product image if exists
        if let Some(image_id) = instant_product.product_image_id {
            sqlx::query!(
                r#"
                INSERT INTO product_images (product_id, image_id, display_order, created_at, updated_at)
                VALUES ($1, $2, 0, NOW(), NOW())
                "#,
                product_id,
                image_id
            )
            .execute(&mut *tx)
            .await?;
        }

        // Copy complimentary groups
        let comp_groups = sqlx::query!(
            r#"
            SELECT group_id, min_selections, max_selections
            FROM instant_product_complimentary_groups
            WHERE instant_product_message_id = $1
            "#,
            instant_product.id
        )
        .fetch_all(&mut *tx)
        .await?;

        for comp_group in comp_groups {
            sqlx::query!(
                r#"
                INSERT INTO product_complimentary_groups (product_id, group_id, min_selections, max_selections)
                VALUES ($1, $2, $3, $4)
                "#,
                product_id,
                comp_group.group_id,
                comp_group.min_selections,
                comp_group.max_selections
            )
            .execute(&mut *tx)
            .await?;
        }

        // Copy extras groups
        let extra_groups = sqlx::query!(
            r#"
            SELECT group_id
            FROM instant_product_extras_groups
            WHERE instant_product_message_id = $1
            "#,
            instant_product.id
        )
        .fetch_all(&mut *tx)
        .await?;

        for extra_group in extra_groups {
            sqlx::query!(
                r#"
                INSERT INTO product_extras_groups (product_id, group_id)
                VALUES ($1, $2)
                "#,
                product_id,
                extra_group.group_id
            )
            .execute(&mut *tx)
            .await?;
        }

        // Update instant product with saved_product_id
        sqlx::query!(
            r#"
            UPDATE instant_product_messages
            SET saved_product_id = $1, updated_at = NOW()
            WHERE id = $2
            "#,
            product_id,
            instant_product.id
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(product_id)
    }

    /// Expire old pending instant products (background job)
    pub async fn expire_old_instant_products(&self, db: &PgPool) -> Result<u64, AppError> {
        let result = sqlx::query!(
            r#"
            UPDATE instant_product_messages
            SET status = 'expired', updated_at = NOW()
            WHERE status = 'pending' AND expires_at < NOW()
            "#
        )
        .execute(db)
        .await?;

        Ok(result.rows_affected())
    }

    // ========== Helper Methods ==========

    async fn get_user_active_store(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        user_id: Uuid,
    ) -> Result<Uuid, AppError> {
        let store_id = sqlx::query_scalar!(
            r#"
            SELECT id FROM stores
            WHERE owner_id = $1 AND status = 'active'
            ORDER BY created_at DESC
            LIMIT 1
            "#,
            user_id
        )
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("No active store found".to_string()))?;

        Ok(store_id)
    }

    async fn get_team_member_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<Option<Uuid>, AppError> {
        let team_member_id = sqlx::query_scalar!(
            r#"
            SELECT id FROM store_team_members
            WHERE user_id = $1 AND store_id = $2 AND status = 'active'
            "#,
            user_id,
            store_id
        )
        .fetch_optional(&mut **tx)
        .await?;

        Ok(team_member_id)
    }

    async fn resolve_conversation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        conversation_id: Option<Uuid>,
        recipient_id: Option<Uuid>,
        sender_id: Uuid,
    ) -> Result<(Uuid, Uuid), AppError> {
        if let Some(conv_id) = conversation_id {
            // Get recipient from existing conversation
            let recipient = sqlx::query_scalar!(
                r#"
                SELECT CASE
                    WHEN participant1_id = $1 THEN participant2_id
                    ELSE participant1_id
                END as "recipient_id!"
                FROM conversations
                WHERE id = $2
                "#,
                sender_id,
                conv_id
            )
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| AppError::NotFoundError("Conversation not found".to_string()))?;

            Ok((conv_id, recipient))
        } else if let Some(recip_id) = recipient_id {
            // Find or create conversation
            let conv_id = self
                .find_or_create_conversation(tx, sender_id, recip_id)
                .await?;
            Ok((conv_id, recip_id))
        } else {
            Err(AppError::BadRequestError(
                "Either conversation_id or recipient_id is required".to_string(),
            ))
        }
    }

    async fn find_or_create_conversation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        user1_id: Uuid,
        user2_id: Uuid,
    ) -> Result<Uuid, AppError> {
        // Try to find existing conversation
        let existing = sqlx::query_scalar!(
            r#"
            SELECT id FROM conversations
            WHERE (participant1_id = $1 AND participant2_id = $2)
               OR (participant1_id = $2 AND participant2_id = $1)
            LIMIT 1
            "#,
            user1_id,
            user2_id
        )
        .fetch_optional(&mut **tx)
        .await?;

        if let Some(conv_id) = existing {
            return Ok(conv_id);
        }

        // Create new conversation
        let conv_id = sqlx::query_scalar!(
            r#"
            INSERT INTO conversations (participant1_id, participant2_id, conversation_type, created_at, updated_at)
            VALUES ($1, $2, 'user_to_user', NOW(), NOW())
            RETURNING id
            "#,
            user1_id,
            user2_id
        )
        .fetch_one(&mut **tx)
        .await?;

        // Create encryption key for this new conversation.
        // This keeps U2U conversation creation consistent with ChatService and avoids
        // "Conversation encryption key not found" for newly created conversations.

        let mut key_bytes = [0u8; 32];
        OsRng.fill_bytes(&mut key_bytes);
        let key_b64 = general_purpose::STANDARD.encode(key_bytes);
        let room_name = format!("chat-{}", conv_id);

        let encryption_key_id = sqlx::query_scalar!(
            r#"
            INSERT INTO conversation_encryption_keys (
                conversation_id,
                key_encrypted_for_user1,
                key_encrypted_for_user2
            )
            VALUES ($1, $2, $2)
            RETURNING id
            "#,
            conv_id,
            key_b64
        )
        .fetch_one(&mut **tx)
        .await?;

        // Link the key and set room_name for parity with other conversation creation flows.
        sqlx::query!(
            r#"
            UPDATE conversations
            SET encryption_key_id = $1,
                room_name = $2,
                updated_at = NOW()
            WHERE id = $3
            "#,
            encryption_key_id,
            room_name,
            conv_id
        )
        .execute(&mut **tx)
        .await?;

        Ok(conv_id)
    }

    async fn create_group_with_items(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        store_id: Uuid,
        group_name: &str,
        items: &[InstantProductItemRequest],
    ) -> Result<i32, AppError> {
        // Resolve store owner so we use their "Instant products" user category
        let owner_id: Uuid =
            sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM stores WHERE id = $1")
                .bind(store_id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

        let category_id = self
            .get_or_create_category(tx, "Instant products", owner_id)
            .await?;

        // Create group
        let group_id = sqlx::query_scalar!(
            r#"
            INSERT INTO groups (name, created_at, updated_at)
            VALUES ($1, NOW(), NOW())
            RETURNING id
            "#,
            group_name
        )
        .fetch_one(&mut **tx)
        .await?;

        // Create products and link to group
        // These are catalog products scoped to the same store as the instant product
        for item in items {
            let product_id = sqlx::query_scalar!(
                r#"
                INSERT INTO products (
                    store_id, product_name, price, category_id, status,
                    created_at, updated_at, needs_typesense_sync, approval_status
                )
                VALUES (
                    $1,
                    $2, $3::numeric, $4, 'Available', NOW(), NOW(), false, 'approved'
                )
                RETURNING id
                "#,
                store_id,
                item.name,
                item.price,
                category_id
            )
            .fetch_one(&mut **tx)
            .await?;

            sqlx::query!(
                r#"
                INSERT INTO group_products (group_id, product_id, created_at)
                VALUES ($1, $2, NOW())
                "#,
                group_id,
                product_id
            )
            .execute(&mut **tx)
            .await?;
        }

        Ok(group_id)
    }

    async fn create_permanent_product(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        user_id: Uuid,
        store_id: Uuid,
        req: &SendInstantProductRequest,
        instant_product_id: Uuid,
    ) -> Result<i32, AppError> {
        // Get or create category for this user
        let category_name = req.category_name.as_deref().unwrap_or("instant product");
        let category_id = self
            .get_or_create_category(tx, category_name, user_id)
            .await?;

        // Create product
        let product_id = sqlx::query_scalar!(
            r#"
            INSERT INTO products (
                store_id, product_name, price, category_id, status,
                created_at, updated_at, needs_typesense_sync, approval_status
            )
            VALUES ($1, $2, $3::numeric, $4, 'Available', NOW(), NOW(), true, 'approved')
            RETURNING id
            "#,
            store_id,
            req.product_name,
            req.price,
            category_id
        )
        .fetch_one(&mut **tx)
        .await?;

        // Add product image if exists
        if let Some(image_id) = &req.product_image_id {
            sqlx::query!(
                r#"
                INSERT INTO product_images (product_id, image_id, display_order, created_at, updated_at)
                VALUES ($1, $2, 0, NOW(), NOW())
                "#,
                product_id,
                image_id
            )
            .execute(&mut **tx)
            .await?;
        }

        // Copy complimentary groups from instant product
        let comp_groups = sqlx::query!(
            r#"
            SELECT group_id, min_selections, max_selections
            FROM instant_product_complimentary_groups
            WHERE instant_product_message_id = $1
            "#,
            instant_product_id
        )
        .fetch_all(&mut **tx)
        .await?;

        for comp_group in comp_groups {
            sqlx::query!(
                r#"
                INSERT INTO product_complimentary_groups (product_id, group_id, min_selections, max_selections)
                VALUES ($1, $2, $3, $4)
                "#,
                product_id,
                comp_group.group_id,
                comp_group.min_selections,
                comp_group.max_selections
            )
            .execute(&mut **tx)
            .await?;
        }

        // Copy extras groups
        let extra_groups = sqlx::query!(
            r#"
            SELECT group_id
            FROM instant_product_extras_groups
            WHERE instant_product_message_id = $1
            "#,
            instant_product_id
        )
        .fetch_all(&mut **tx)
        .await?;

        for extra_group in extra_groups {
            sqlx::query!(
                r#"
                INSERT INTO product_extras_groups (product_id, group_id)
                VALUES ($1, $2)
                "#,
                product_id,
                extra_group.group_id
            )
            .execute(&mut **tx)
            .await?;
        }

        Ok(product_id)
    }

    async fn get_or_create_category(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        category_name: &str,
        user_id: Uuid,
    ) -> Result<i32, AppError> {
        // Try to find existing category for this user
        let existing = sqlx::query_scalar!(
            r#"
            SELECT id FROM user_categories
            WHERE name = $1 AND user_id = $2
            LIMIT 1
            "#,
            category_name,
            user_id
        )
        .fetch_optional(&mut **tx)
        .await?;

        if let Some(cat_id) = existing {
            return Ok(cat_id);
        }

        // Create new category scoped to this user
        let cat_id = sqlx::query_scalar!(
            r#"
            INSERT INTO user_categories (name, user_id, created_at, updated_at)
            VALUES ($1, $2, NOW(), NOW())
            RETURNING id
            "#,
            category_name,
            user_id
        )
        .fetch_one(&mut **tx)
        .await?;

        Ok(cat_id)
    }

    async fn get_complimentary_groups(
        &self,
        db: &PgPool,
        instant_product_id: Uuid,
    ) -> Result<Vec<InstantProductComplimentaryGroupDto>, AppError> {
        let groups = sqlx::query!(
            r#"
            SELECT
                g.id as group_id,
                g.name as group_name,
                ipcg.min_selections,
                ipcg.max_selections
            FROM instant_product_complimentary_groups ipcg
            JOIN groups g ON ipcg.group_id = g.id
            WHERE ipcg.instant_product_message_id = $1
            "#,
            instant_product_id
        )
        .fetch_all(db)
        .await?;

        let mut result = Vec::new();
        let cloudflare_service = CloudflareService::new(self.config.clone());

        for group in groups {
            let items = self
                .get_group_items(db, group.group_id, &cloudflare_service)
                .await?;

            result.push(InstantProductComplimentaryGroupDto {
                group_id: group.group_id,
                group_name: group.group_name,
                min_selections: group.min_selections,
                max_selections: group.max_selections,
                items,
            });
        }

        Ok(result)
    }

    async fn get_extras_groups(
        &self,
        db: &PgPool,
        instant_product_id: Uuid,
    ) -> Result<Vec<InstantProductExtrasGroupDto>, AppError> {
        let groups = sqlx::query!(
            r#"
            SELECT
                g.id as group_id,
                g.name as group_name
            FROM instant_product_extras_groups ipeg
            JOIN groups g ON ipeg.group_id = g.id
            WHERE ipeg.instant_product_message_id = $1
            "#,
            instant_product_id
        )
        .fetch_all(db)
        .await?;

        let mut result = Vec::new();
        let cloudflare_service = CloudflareService::new(self.config.clone());

        for group in groups {
            let items = self
                .get_group_items(db, group.group_id, &cloudflare_service)
                .await?;

            result.push(InstantProductExtrasGroupDto {
                group_id: group.group_id,
                group_name: group.group_name,
                items,
            });
        }

        Ok(result)
    }

    async fn get_group_items(
        &self,
        db: &PgPool,
        group_id: i32,
        cloudflare_service: &CloudflareService,
    ) -> Result<Vec<InstantProductItemDto>, AppError> {
        let products = sqlx::query!(
            r#"
            SELECT p.id, p.product_name, p.price as "price: BigDecimal"
            FROM products p
            JOIN group_products gp ON p.id = gp.product_id
            WHERE gp.group_id = $1
            "#,
            group_id
        )
        .fetch_all(db)
        .await?;

        // Get images for products
        let mut result = Vec::new();
        for product in products {
            let image = sqlx::query_scalar!(
                r#"
                SELECT image_id
                FROM product_images
                WHERE product_id = $1
                ORDER BY display_order
                LIMIT 1
                "#,
                product.id
            )
            .fetch_optional(db)
            .await?;

            result.push(InstantProductItemDto {
                id: product.id,
                name: product.product_name,
                price: product.price,
                image_url: image.map(|id| cloudflare_service.get_image_url(&id)),
            });
        }

        Ok(result)
    }

    async fn validate_recipient(
        &self,
        db: &PgPool,
        message_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), AppError> {
        let is_recipient = sqlx::query_scalar!(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM instant_product_messages ipm
                JOIN messages m ON ipm.message_id = m.id
                JOIN conversations c ON m.conversation_id = c.id
                WHERE ipm.message_id = $1
                  AND (c.participant1_id = $2 OR c.participant2_id = $2)
                  AND m.sender_id != $2
            ) as "exists!"
            "#,
            message_id,
            user_id
        )
        .fetch_one(db)
        .await?;

        if !is_recipient {
            return Err(AppError::ForbiddenError(
                "Not authorized to respond to this instant product".to_string(),
            ));
        }

        Ok(())
    }

    async fn check_store_permission(
        &self,
        db: &PgPool,
        user_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        let has_permission = sqlx::query_scalar!(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
                UNION
                SELECT 1 FROM store_team_members
                WHERE store_id = $1 AND user_id = $2 AND status = 'active'
            ) as "exists!"
            "#,
            store_id,
            user_id
        )
        .fetch_one(db)
        .await?;

        if !has_permission {
            return Err(AppError::ForbiddenError(
                "Not authorized to manage this store's products".to_string(),
            ));
        }

        Ok(())
    }

    async fn build_message_dto(
        &self,
        db: &PgPool,
        message_id: Uuid,
        user_id: Uuid,
    ) -> Result<MessageDto, AppError> {
        use crate::models::chat::MessageDto;

        let message = sqlx::query!(
            r#"
            SELECT
                m.id,
                m.conversation_id,
                m.sender_id,
                m.message_type,
                m.created_at,
                m.read_at,
                m.edited_at,
                m.is_deleted,
                m.deleted_at,
                m.is_forwarded
            FROM messages m
            WHERE m.id = $1
            "#,
            message_id
        )
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Message not found".to_string()))?;

        Ok(MessageDto {
            id: message.id,
            conversation_id: message.conversation_id,
            group_conversation_id: None,
            sender_id: message.sender_id,
            message_text: None,
            message_type: message.message_type.unwrap_or_default(),
            file_name: None,
            file_url: None,
            file_size: None,
            mime_type: None,
            file_duration: None,
            thumbnail_url: None,
            livekit_stream_id: None,
            reply_to: None,
            is_forwarded: message.is_forwarded,
            edited_at: message.edited_at,
            is_deleted: message.is_deleted,
            deleted_at: message.deleted_at,
            read_at: message.read_at,
            created_at: message.created_at.unwrap_or_else(|| Utc::now()),
            sender_name: None,
            sender_full_name: None,
            sender_profile_image_url: None,
            read_by_all: None,
            money: None,
            instant_product: None,
            instant_service: None,
            custom_payload: None,
        })
    }
}

use crate::config::Config;
use crate::errors::AppError;
use crate::models::chat::{
    InstantServiceComplimentaryGroupDto, InstantServiceExtrasGroupDto, InstantServiceItemDto,
    InstantServiceMessageDto, InstantServiceItemRequest, MessageDto,
    RespondToInstantServiceRequest, SendInstantServiceRequest,
};
use crate::services::cloudflare_service::CloudflareService;
use aes_gcm::{
    aead::{rand_core::RngCore, OsRng},
    Aes256Gcm,
};
use base64::{engine::general_purpose, Engine as _};
use bigdecimal::{BigDecimal, ToPrimitive};
use chrono::Utc;
use sqlx::{PgPool, Postgres, Transaction};
use std::str::FromStr;
use uuid::Uuid;
use tracing::info;

pub struct InstantServiceService {
    config: Config,
}

impl InstantServiceService {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Send an instant service message
    pub async fn send_instant_service(
        &self,
        db: &PgPool,
        sender_id: Uuid,
        mut req: SendInstantServiceRequest,
    ) -> Result<(MessageDto, InstantServiceMessageDto), AppError> {
        // Start transaction
        let mut tx = db.begin().await?;

        // Determine source context
        let source_context = if req.call_id.is_some() {
            "call"
        } else {
            "chat"
        };

        // If this references an existing catalog service, hydrate request fields from DB
        let store_id = if let Some(existing_service_id) = req.existing_service_id {
            let service_row = sqlx::query!(
                r#"
                SELECT
                    s.id,
                    s.store_id,
                    s.service_name,
                    s.pricing_type,
                    s.base_price,
                    s.min_price,
                    s.max_price,
                    s.description,
                    COALESCE(c.name, 'Uncategorized') AS category_name
                FROM services s
                LEFT JOIN user_categories c ON s.category_id = c.id
                WHERE s.id = $1
                "#,
                existing_service_id
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| {
                AppError::NotFoundError(format!("Service {} not found", existing_service_id))
            })?;

            // Hydrate request fields
            req.service_name = service_row.service_name;
            req.pricing_type = service_row.pricing_type;
            req.base_price = service_row.base_price;
            req.min_price = service_row.min_price;
            req.max_price = service_row.max_price;
            req.service_description = service_row.description;
            req.category_name = Some(service_row.category_name.unwrap_or_else(|| "Uncategorized".to_string()));

            // Fetch primary image
            let image_row = sqlx::query!(
                r#"
                SELECT image_id
                FROM service_images
                WHERE service_id = $1
                ORDER BY image_order ASC
                LIMIT 1
                "#,
                existing_service_id
            )
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(img) = image_row {
                req.service_image_id = Some(img.image_id);
            }

            service_row.store_id
        } else {
            if source_context == "chat" && req.store_id.is_none() {
                return Err(AppError::BadRequestError(
                    "Service offers are only available in store chats.".to_string(),
                ));
            }

            if let Some(sid) = req.store_id {
                sid
            } else {
                self.get_user_active_store(&mut tx, sender_id).await?
            }
        };

        // Check if user is team member
        let team_member_id = self
            .get_team_member_id(&mut tx, sender_id, store_id)
            .await?;

        // Resolve conversation
        let (conversation_id, _recipient_id) = self
            .resolve_conversation(&mut tx, req.conversation_id, req.recipient_id, sender_id)
            .await?;

        // Create message record
        let message_id = Uuid::new_v4();
        let nonce = Uuid::new_v4().to_string();
        let message_type = if req.existing_service_id.is_some() {
            "service"
        } else {
            "instant_service"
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

        // Create instant service record
        let instant_service_id = Uuid::new_v4();
        let category_name = req
            .category_name
            .clone()
            .unwrap_or_else(|| "instant service".to_string());

        sqlx::query!(
            r#"
            INSERT INTO instant_service_messages (
                id, message_id, conversation_id, store_id,
                service_name, description, pricing_type, base_price, min_price, max_price,
                service_image_id, category_name,
                source_context, call_id, created_by_user_id, handled_by_team_member_id,
                saved_service_id, status, expires_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, 'pending', NOW() + INTERVAL '24 hours', NOW(), NOW())
            "#,
            instant_service_id,
            message_id,
            conversation_id,
            store_id,
            req.service_name,
            req.service_description,
            req.pricing_type,
            req.base_price.clone().unwrap_or_default(),
            req.min_price.clone().unwrap_or_default(),
            req.max_price,
            req.service_image_id,
            category_name,
            source_context,
            req.call_id,
            sender_id,
            team_member_id,
            req.existing_service_id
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
                    INSERT INTO instant_service_complimentary_groups (
                        instant_service_message_id, group_id, min_selections, max_selections
                    )
                    VALUES ($1, $2, $3, $4)
                    "#,
                    instant_service_id,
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
                    INSERT INTO instant_service_complimentary_groups (
                        instant_service_message_id, group_id, min_selections, max_selections
                    )
                    VALUES ($1, $2, $3, $4)
                    "#,
                    instant_service_id,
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
                    INSERT INTO instant_service_extras_groups (
                        instant_service_message_id, group_id
                    )
                    VALUES ($1, $2)
                    "#,
                    instant_service_id,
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
                    INSERT INTO instant_service_extras_groups (
                        instant_service_message_id, group_id
                    )
                    VALUES ($1, $2)
                    "#,
                    instant_service_id,
                    group_id
                )
                .execute(&mut *tx)
                .await?;
            }
        }

        // Commit transaction
        tx.commit().await?;

        // Build response DTOs
        let instant_service_dto = self.get_instant_service_details(db, message_id).await?;
        let message_dto = self.build_message_dto(db, message_id, sender_id).await?;

        Ok((message_dto, instant_service_dto))
    }

    pub async fn get_instant_service_details(
        &self,
        db: &PgPool,
        message_id: Uuid,
    ) -> Result<InstantServiceMessageDto, AppError> {
        let row = sqlx::query!(
            r#"
            SELECT
                id, message_id, conversation_id, store_id,
                service_name, description, pricing_type, base_price, min_price, max_price,
                service_image_id, category_name,
                source_context, call_id, created_by_user_id, handled_by_team_member_id,
                saved_service_id, status, responded_at, response_note,
                order_id, conversion_value, converted_at, expires_at,
                created_at, updated_at
            FROM instant_service_messages
            WHERE message_id = $1
            "#,
            message_id
        )
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Instant service not found".to_string()))?;

        // Get groups
        let complimentary_groups = self.get_complimentary_groups(db, row.id).await?;
        let extras_groups = self.get_extras_groups(db, row.id).await?;

        let cloudflare_service = CloudflareService::new(self.config.clone());
        let image_url = row.service_image_id.as_ref().map(|id| cloudflare_service.get_image_url(id));

        Ok(InstantServiceMessageDto {
            id: row.id,
            message_id: row.message_id,
            conversation_id: row.conversation_id,
            store_id: row.store_id,
            service_name: row.service_name,
            description: row.description,
            pricing_type: row.pricing_type,
            base_price: row.base_price.unwrap_or_default(),
            min_price: row.min_price.unwrap_or_default(),
            max_price: row.max_price,
            service_image_id: row.service_image_id,
            image_url,
            category_name: row.category_name.unwrap_or_else(|| "instant service".to_string()),
            source_context: row.source_context,
            call_id: row.call_id,
            created_by_user_id: row.created_by_user_id,
            handled_by_team_member_id: row.handled_by_team_member_id,
            complimentary_groups,
            extras_groups,
            status: row.status.unwrap_or_else(|| "pending".to_string()),
            responded_at: row.responded_at,
            response_note: row.response_note,
            expires_at: row.expires_at.unwrap_or_else(|| Utc::now()),
            order_id: row.order_id,
            conversion_value: row.conversion_value.as_ref().and_then(|v| v.to_f64()),
            converted_at: row.converted_at,
            saved_service_id: row.saved_service_id,
            created_at: row.created_at.unwrap_or_else(|| Utc::now()),
            updated_at: row.updated_at.unwrap_or_else(|| Utc::now()),
        })
    }

    pub async fn respond_to_instant_service(
        &self,
        db: &PgPool,
        message_id: Uuid,
        user_id: Uuid,
        req: RespondToInstantServiceRequest,
    ) -> Result<InstantServiceMessageDto, AppError> {
        let status = match req.action.as_str() {
            "accept" => "accepted",
            "reject" => "rejected",
            _ => return Err(AppError::BadRequestError("Invalid action".to_string())),
        };

        sqlx::query!(
            r#"
            UPDATE instant_service_messages
            SET status = $1, responded_at = NOW(), response_note = $2, updated_at = NOW()
            WHERE message_id = $3 AND status = 'pending'
            "#,
            status,
            req.note,
            message_id
        )
        .execute(db)
        .await?;

        self.get_instant_service_details(db, message_id).await
    }

    // ========== Helpers ==========

    async fn create_group_with_items(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        _store_id: Uuid,
        group_name: &str,
        items: &[InstantServiceItemRequest],
    ) -> Result<i32, AppError> {
        let group_id = sqlx::query_scalar!(
            "INSERT INTO groups (name) VALUES ($1) RETURNING id",
            group_name
        )
        .fetch_one(&mut **tx)
        .await?;

        for item in items {
            let price_bd = BigDecimal::from_str(&item.price.to_string()).unwrap_or_default();
            let item_id = sqlx::query_scalar!(
                r#"
                INSERT INTO instant_service_snapshot_items (name, price, image_id, description)
                VALUES ($1, $2, $3, $4)
                RETURNING id
                "#,
                item.name,
                price_bd,
                item.image_id,
                item.description
            )
            .fetch_one(&mut **tx)
            .await?;

            sqlx::query!(
                "INSERT INTO instant_service_snapshot_group_items (group_id, item_id) VALUES ($1, $2)",
                group_id,
                item_id
            )
            .execute(&mut **tx)
            .await?;
        }

        Ok(group_id)
    }

    async fn get_complimentary_groups(
        &self,
        db: &PgPool,
        instant_service_id: Uuid,
    ) -> Result<Vec<InstantServiceComplimentaryGroupDto>, AppError> {
        let groups = sqlx::query!(
            r#"
            SELECT g.id, g.name, scg.min_selections, scg.max_selections
            FROM instant_service_complimentary_groups scg
            JOIN groups g ON scg.group_id = g.id
            WHERE scg.instant_service_message_id = $1
            "#,
            instant_service_id
        )
        .fetch_all(db)
        .await?;

        let mut result = Vec::new();
        for g in groups {
            let items = self.get_group_items(db, g.id).await?;
            result.push(InstantServiceComplimentaryGroupDto {
                group_id: g.id,
                group_name: g.name,
                min_selections: g.min_selections,
                max_selections: g.max_selections,
                items,
            });
        }
        Ok(result)
    }

    async fn get_extras_groups(
        &self,
        db: &PgPool,
        instant_service_id: Uuid,
    ) -> Result<Vec<InstantServiceExtrasGroupDto>, AppError> {
        let groups = sqlx::query!(
            r#"
            SELECT g.id, g.name
            FROM instant_service_extras_groups seg
            JOIN groups g ON seg.group_id = g.id
            WHERE seg.instant_service_message_id = $1
            "#,
            instant_service_id
        )
        .fetch_all(db)
        .await?;

        let mut result = Vec::new();
        for g in groups {
            let items = self.get_group_items(db, g.id).await?;
            result.push(InstantServiceExtrasGroupDto {
                group_id: g.id,
                group_name: g.name,
                items,
            });
        }
        Ok(result)
    }

    async fn get_group_items(&self, db: &PgPool, group_id: i32) -> Result<Vec<InstantServiceItemDto>, AppError> {
        let cloudflare_service = CloudflareService::new(self.config.clone());
        let items = sqlx::query!(
            r#"
            SELECT i.id, i.name, i.price::TEXT as price_str, i.image_id, i.description
            FROM instant_service_snapshot_group_items gi
            JOIN instant_service_snapshot_items i ON gi.item_id = i.id
            WHERE gi.group_id = $1
            "#,
            group_id
        )
        .fetch_all(db)
        .await?;

        let mut result = Vec::new();
        for i in items {
            let price = i.price_str.unwrap_or_else(|| "0".to_string()).parse().unwrap_or(0.0);
            result.push(InstantServiceItemDto {
                id: i.id,
                name: i.name,
                price,
                image_url: i.image_id.as_ref().map(|id| cloudflare_service.get_image_url(id)),
                description: i.description,
            });
        }
        Ok(result)
    }

    // Generic helpers (reused from pattern)
    async fn get_user_active_store(&self, tx: &mut Transaction<'_, Postgres>, user_id: Uuid) -> Result<Uuid, AppError> {
        let sid = sqlx::query_scalar!("SELECT id FROM stores WHERE owner_id = $1 AND status = 'active' LIMIT 1", user_id)
            .fetch_optional(&mut **tx).await?
            .ok_or_else(|| AppError::NotFoundError("No active store found".to_string()))?;
        Ok(sid)
    }

    async fn get_team_member_id(&self, tx: &mut Transaction<'_, Postgres>, user_id: Uuid, store_id: Uuid) -> Result<Option<Uuid>, AppError> {
        let tid = sqlx::query_scalar!("SELECT id FROM store_team_members WHERE user_id = $1 AND store_id = $2 AND status = 'active'", user_id, store_id)
            .fetch_optional(&mut **tx).await?;
        Ok(tid)
    }

    async fn resolve_conversation(&self, tx: &mut Transaction<'_, Postgres>, conversation_id: Option<Uuid>, recipient_id: Option<Uuid>, sender_id: Uuid) -> Result<(Uuid, Uuid), AppError> {
        if let Some(cid) = conversation_id {
            let rid = sqlx::query_scalar!(r#"SELECT CASE WHEN participant1_id = $1 THEN participant2_id ELSE participant1_id END FROM conversations WHERE id = $2"#, sender_id, cid)
                .fetch_optional(&mut **tx).await?
                .flatten()
                .ok_or_else(|| AppError::NotFoundError("Conversation not found".to_string()))?;
            Ok((cid, rid))
        } else if let Some(rid) = recipient_id {
            let cid = sqlx::query_scalar!("SELECT id FROM conversations WHERE (participant1_id = $1 AND participant2_id = $2) OR (participant1_id = $2 AND participant2_id = $1) LIMIT 1", sender_id, rid)
                .fetch_optional(&mut **tx).await?;
            if let Some(id) = cid { Ok((id, rid)) } else { Err(AppError::BadRequestError("Conversation creation required".to_string())) }
        } else {
            Err(AppError::BadRequestError("Conversation/Recipient required".to_string()))
        }
    }

    async fn build_message_dto(&self, db: &PgPool, message_id: Uuid, _sender_id: Uuid) -> Result<MessageDto, AppError> {
        let m = sqlx::query!(r#"SELECT id, conversation_id, sender_id, message_type, created_at FROM messages WHERE id = $1"#, message_id)
            .fetch_one(db).await?;
        
        Ok(MessageDto {
            id: m.id,
            conversation_id: m.conversation_id,
            group_conversation_id: None,
            sender_id: m.sender_id,
            message_text: None,
            message_type: m.message_type.unwrap_or_else(|| "text".to_string()),
            file_name: None,
            file_url: None,
            file_size: None,
            mime_type: None,
            file_duration: None,
            thumbnail_url: None,
            livekit_stream_id: None,
            reply_to: None,
            is_forwarded: false,
            edited_at: None,
            is_deleted: false,
            deleted_at: None,
            read_at: None,
            created_at: m.created_at.unwrap_or_else(|| Utc::now()),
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

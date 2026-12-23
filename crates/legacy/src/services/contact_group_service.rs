use crate::{
    config::Config,
    errors::AppError,
    models::chat::{
        AddMemberRequest, ContactGroup, CreateGroupRequest, GroupConversation, GroupRole, Message,
        MessageDto,
    },
    services::encryption_service::EncryptionService,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::{Duration, Utc};
use log::info;
use reqwest::Client;
use sqlx::{Pool, Postgres, Row};
use uuid::Uuid;

pub struct ContactGroupService {
    db: Pool<Postgres>,
    config: Config,
    http_client: Client,
}

impl ContactGroupService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self {
            db,
            config,
            http_client: Client::new(),
        }
    }

    /// Create a new contact group and its associated group conversation
    pub async fn create_group(
        &self,
        creator_id: Uuid,
        req: CreateGroupRequest,
    ) -> Result<(ContactGroup, GroupConversation), AppError> {
        let mut tx = self.db.begin().await?;

        // 1. Create the contact group
        let group = sqlx::query_as::<_, ContactGroup>(
            r#"
            INSERT INTO contact_groups (
                creator_id, group_name, description, group_type, is_private, group_image_id, max_members, store_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING *
            "#,
        )
        .bind(creator_id)
        .bind(&req.group_name)
        .bind(&req.description)
        .bind(req.group_type)
        .bind(req.is_private)
        .bind(&req.group_image_id)
        .bind(req.max_members.unwrap_or(1000))
        .bind(req.store_id)
        .fetch_one(&mut *tx)
        .await?;

        // 2. Add creator as Admin
        sqlx::query(
            r#"
            INSERT INTO contact_group_members (group_id, member_id, role, added_by)
            VALUES ($1, $2, $3, $4)
            "#,
        )
        .bind(group.id)
        .bind(creator_id)
        .bind(GroupRole::Admin)
        .bind(creator_id)
        .execute(&mut *tx)
        .await?;

        // 3. Create the group conversation
        let conversation = sqlx::query_as::<_, GroupConversation>(
            r#"
            INSERT INTO group_conversations (contact_group_id, room_name)
            VALUES ($1, $2)
            RETURNING *
            "#,
        )
        .bind(group.id)
        .bind(format!("group_{}", group.id))
        .fetch_one(&mut *tx)
        .await?;

        // 4. Add initial members if provided
        if let Some(members) = req.initial_members {
            // Generate a symmetric key for the group
            let key_bytes = EncryptionService::generate_key();
            let key_b64 = general_purpose::STANDARD.encode(&key_bytes);

            // Store key for creator
            sqlx::query(
                r#"
                INSERT INTO group_conversation_member_keys (group_conversation_id, user_id, encrypted_key)
                VALUES ($1, $2, $3)
                "#,
            )
            .bind(conversation.id)
            .bind(creator_id)
            .bind(&key_b64)
            .execute(&mut *tx)
            .await?;

            for member_id in members {
                // Skip if it's the creator (already added)
                if member_id == creator_id {
                    continue;
                }

                sqlx::query(
                    r#"
                    INSERT INTO contact_group_members (group_id, member_id, role, added_by)
                    VALUES ($1, $2, $3, $4)
                    ON CONFLICT DO NOTHING
                    "#,
                )
                .bind(group.id)
                .bind(member_id)
                .bind(GroupRole::Member)
                .bind(creator_id)
                .execute(&mut *tx)
                .await?;

                // Store key for member
                sqlx::query(
                    r#"
                    INSERT INTO group_conversation_member_keys (group_conversation_id, user_id, encrypted_key)
                    VALUES ($1, $2, $3)
                    ON CONFLICT DO NOTHING
                    "#,
                )
                .bind(conversation.id)
                .bind(member_id)
                .bind(&key_b64)
                .execute(&mut *tx)
                .await?;
            }
        } else {
            // Even if no initial members, store key for creator
            let key_bytes = EncryptionService::generate_key();
            let key_b64 = general_purpose::STANDARD.encode(&key_bytes);

            sqlx::query(
                r#"
                INSERT INTO group_conversation_member_keys (group_conversation_id, user_id, encrypted_key)
                VALUES ($1, $2, $3)
                "#,
            )
            .bind(conversation.id)
            .bind(creator_id)
            .bind(&key_b64)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;

        Ok((group, conversation))
    }

    /// List groups for a user with store metadata
    pub async fn list_user_groups(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<crate::models::chat::contact_group::ContactGroupResponse>, AppError> {
        let groups = sqlx::query_as::<_, crate::models::chat::contact_group::ContactGroupResponse>(
            r#"
            SELECT 
                cg.*,
                s.name as store_name,
                s.logo_image_id as store_logo_id,
                gc.id as conversation_id,
                (SELECT COUNT(*) FROM messages m WHERE m.group_conversation_id = gc.id AND m.read_at IS NULL AND m.sender_id != $1) as unread_count,
                (SELECT encrypted_message FROM messages m WHERE m.group_conversation_id = gc.id ORDER BY created_at DESC LIMIT 1) as last_message
            FROM contact_groups cg
            JOIN contact_group_members cgm ON cgm.group_id = cg.id
            JOIN group_conversations gc ON gc.contact_group_id = cg.id
            LEFT JOIN stores s ON s.id = cg.store_id
            WHERE cgm.member_id = $1
            ORDER BY cg.updated_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        Ok(groups)
    }

    /// Get frequent contacts and alphabetical contact list
    pub async fn get_grouped_contacts(
        &self,
        user_id: Uuid,
        store_id: Option<Uuid>,
        search: Option<String>,
    ) -> Result<crate::models::chat::contact_group::GroupedContacts, AppError> {
        // 1. Fetch frequent contacts (most messaged/called recently)
        let frequent_rows = sqlx::query_as::<_, crate::models::chat::contact_group::ContactInfo>(
            r#"
            SELECT DISTINCT 
                u.id, u.first_name, u.last_name, u.phone_number, u.profile_image_id,
                false as is_online,
                EXISTS(SELECT 1 FROM orders o WHERE o.user_id = u.id AND o.store_id = $2) as is_customer
            FROM users u
            JOIN messages m ON (m.sender_id = u.id AND m.responder_id = $1) 
                            OR (m.sender_id = $1 AND m.responder_id = u.id)
            WHERE u.id != $1
            ORDER BY u.first_name ASC
            LIMIT 10
            "#,
        )
        .bind(user_id)
        .bind(store_id)
        .fetch_all(&self.db)
        .await?;

        // 2. Fetch searching/alphabetical list
        let mut query_str = String::from(
            r#"
            SELECT 
                u.id, u.first_name, u.last_name, u.phone_number, u.profile_image_id,
                false as is_online,
                EXISTS(SELECT 1 FROM orders o WHERE o.user_id = u.id AND o.store_id = $2) as is_customer
            FROM users u
            WHERE u.id != $1
            "#
        );

        if let Some(ref s) = search {
            if !s.is_empty() {
                query_str.push_str(" AND (u.first_name ILIKE $3 OR u.last_name ILIKE $3 OR u.phone_number ILIKE $3)");
            }
        }

        query_str.push_str(" ORDER BY u.first_name ASC LIMIT 100");

        let mut query = sqlx::query_as::<_, crate::models::chat::contact_group::ContactInfo>(&query_str)
            .bind(user_id)
            .bind(store_id);

        if let Some(s) = search {
            if !s.is_empty() {
                query = query.bind(format!("%{}%", s));
            }
        }

        let all_contacts = query.fetch_all(&self.db).await?;

        // Group alphabetically
        let mut alphabetical = std::collections::BTreeMap::new();
        for contact in all_contacts {
            let initial = contact.first_name.as_ref()
                .and_then(|n: &String| n.chars().next())
                .unwrap_or('#')
                .to_uppercase()
                .to_string();
            
            alphabetical.entry(initial).or_insert_with(Vec::new).push(contact);
        }

        Ok(crate::models::chat::contact_group::GroupedContacts {
            frequent: frequent_rows,
            alphabetical,
        })
    }

    /// Add members to an existing group by ID or phone number
    pub async fn add_members(
        &self,
        group_id: Uuid,
        actor_id: Uuid,
        req: AddMemberRequest,
    ) -> Result<(), AppError> {
        // Verify actor is Admin or Moderator
        let role = sqlx::query_scalar::<_, GroupRole>(
            "SELECT role FROM contact_group_members WHERE group_id = $1 AND member_id = $2",
        )
        .bind(group_id)
        .bind(actor_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::ForbiddenError("Not a member of this group".to_string()))?;

        if role == GroupRole::Member {
            return Err(AppError::ForbiddenError(
                "Only Admins and Moderators can add members".to_string(),
            ));
        }

        // Retrieve the group conversation and its existing encryption key
        let (group_conv_id, existing_key) = sqlx::query_as::<_, (Uuid, String)>(
            r#"
            SELECT gc.id, k.encrypted_key 
            FROM group_conversations gc
            JOIN group_conversation_member_keys k ON k.group_conversation_id = gc.id
            WHERE gc.contact_group_id = $1
            LIMIT 1
            "#,
        )
        .bind(group_id)
        .fetch_one(&self.db)
        .await
        .map_err(|_| AppError::NotFoundError("Group conversation or key not found".to_string()))?;

        // Add by User ID
        for member_id in req.member_ids {
            let mut tx = self.db.begin().await?;

            sqlx::query(
                r#"
                INSERT INTO contact_group_members (group_id, member_id, role, added_by)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT DO NOTHING
                "#,
            )
            .bind(group_id)
            .bind(member_id)
            .bind(GroupRole::Member)
            .bind(actor_id)
            .execute(&mut *tx)
            .await?;

            // Store existing key for new member
            sqlx::query(
                r#"
                INSERT INTO group_conversation_member_keys (group_conversation_id, user_id, encrypted_key)
                VALUES ($1, $2, $3)
                ON CONFLICT DO NOTHING
                "#,
            )
            .bind(group_conv_id)
            .bind(member_id)
            .bind(&existing_key)
            .execute(&mut *tx)
            .await?;

            tx.commit().await?;
        }

        // Add by Phone Number (SMS Invitations)
        for phone in req.phone_numbers {
            // Check if user already exists
            let existing_user_id =
                sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE phone_number = $1")
                    .bind(&phone)
                    .fetch_optional(&self.db)
                    .await?;

            if let Some(user_id) = existing_user_id {
                // Just add directly
                sqlx::query(
                    r#"
                    INSERT INTO contact_group_members (group_id, member_id, role, added_by)
                    VALUES ($1, $2, $3, $4)
                    ON CONFLICT DO NOTHING
                    "#,
                )
                .bind(group_id)
                .bind(user_id)
                .bind(GroupRole::Member)
                .bind(actor_id)
                .execute(&self.db)
                .await?;
            } else {
                // Create invitation
                self.invite_by_phone(group_id, actor_id, &phone, req.message.as_deref())
                    .await?;
            }
        }

        Ok(())
    }

    async fn invite_by_phone(
        &self,
        group_id: Uuid,
        inviter_id: Uuid,
        phone: &str,
        message: Option<&str>,
    ) -> Result<(), AppError> {
        let token = Uuid::new_v4().to_string();
        let expires_at = Utc::now() + Duration::days(7);

        sqlx::query(
            r#"
            INSERT INTO contact_group_invitations (
                group_id, inviter_id, invitee_phone, invitation_token, expires_at, message
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(group_id)
        .bind(inviter_id)
        .bind(phone)
        .bind(&token)
        .bind(expires_at)
        .bind(message)
        .execute(&self.db)
        .await?;

        // Send SMS via Termii (Implementation dummy for now, mirroring AuthService)
        info!("Sending group invitation SMS to {}: token={}", phone, &token);
        // TODO: Actually call Termii API here if production

        Ok(())
    }

    /// Get messages for a group conversation
    pub async fn get_group_messages(
        &self,
        user_id: Uuid,
        group_conversation_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<MessageDto>, AppError> {
        // 2. Fetch the group conversation key for this user
        let enc_key = sqlx::query_scalar::<_, String>(
            r#"
            SELECT encrypted_key
            FROM group_conversation_member_keys
            WHERE group_conversation_id = $1 AND user_id = $2
            ORDER BY key_version DESC
            LIMIT 1
            "#,
        )
        .bind(group_conversation_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::MessageEncryptionError("Group encryption key not found for you".to_string())
        })?;

        let key_bytes = general_purpose::STANDARD.decode(enc_key).map_err(|e| {
            AppError::MessageEncryptionError(format!("Failed to decode group key: {}", e))
        })?;

        // 3. Fetch messages
        let messages = sqlx::query_as::<_, Message>(
            r#"
            SELECT * FROM messages
            WHERE group_conversation_id = $1
            ORDER BY created_at ASC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(group_conversation_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.db)
        .await?;

        // 4. Batch load sender profiles
        let sender_ids: Vec<Uuid> = messages.iter().map(|m: &Message| m.sender_id).collect();
        let sender_rows = if !sender_ids.is_empty() {
            sqlx::query(
                "SELECT id, first_name, last_name, profile_image_id FROM users WHERE id = ANY($1)"
            )
            .bind(&sender_ids)
            .fetch_all(&self.db)
            .await?
        } else {
            Vec::new()
        };

        let mut sender_map = std::collections::HashMap::new();
        for row in sender_rows {
            let id: Uuid = row.try_get::<Uuid, _>("id")?;
            let first_name: Option<String> = row.try_get::<Option<String>, _>("first_name")?;
            let last_name: Option<String> = row.try_get::<Option<String>, _>("last_name")?;
            let profile_image_id: Option<String> = row.try_get::<Option<String>, _>("profile_image_id")?;
            
            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };
            let name = first_name.or_else(|| last_name.clone());
            sender_map.insert(id, (name, full_name, profile_image_id));
        }

        // 5. Convert to DTOs and decrypt
        let mut dtos = Vec::with_capacity(messages.len());
        for msg in messages {
            let mut dto = MessageDto::from(msg.clone());
            
            // Decrypt text if applicable
            if msg.message_type == "text" {
                if let Some(ref encrypted) = msg.encrypted_message {
                    if let Ok(decrypted) = EncryptionService::decrypt_message(
                        encrypted,
                        &msg.nonce,
                        &key_bytes,
                    ) {
                        dto.message_text = Some(decrypted);
                    }
                }
            }

            if let Some((name, full_name, profile_image_id)) = sender_map.get(&msg.sender_id) {
                dto.sender_name = name.clone();
                dto.sender_full_name = full_name.clone();
                if let Some(image_id) = profile_image_id {
                    dto.sender_profile_image_url = Some(format!("/v1/files/{}", image_id));
                }
            }
            dtos.push(dto);
        }

        Ok(dtos)
    }
}

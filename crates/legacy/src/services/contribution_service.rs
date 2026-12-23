use crate::{
    errors::AppError,
    handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage},
    models::chat::{
        Contribution, ContributionDto, ContributorDto,
        CreateContributionRequest, UpdateContributionRequest,
    },
};
use rust_decimal::Decimal;
use sqlx::{Pool, Postgres, Row};
use uuid::Uuid;

pub struct ContributionService {
    db: Pool<Postgres>,
    user_connections: UserConnMap,
}

impl ContributionService {
    pub fn new(db: Pool<Postgres>, user_connections: UserConnMap) -> Self {
        Self { db, user_connections }
    }

    pub async fn create_contribution(
        &self,  
        creator_id: Uuid,
        req: CreateContributionRequest,
    ) -> Result<Contribution, AppError> {
        // Verify group exists and user is a member
        let is_member = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM contact_group_members 
                WHERE group_id = $1 AND member_id = $2
            )
            "#,
        )
        .bind(req.group_id)
        .bind(creator_id)
        .fetch_one(&self.db)
        .await?;

        if !is_member {
            return Err(AppError::AuthorizationError("Not a member of this group".to_string()));
        }

        let contribution = sqlx::query_as::<_, Contribution>(
            r#"
            INSERT INTO group_contributions (
                group_id, creator_id, recipient_id, admin_id, name, description, 
                target_amount, min_amount_per_donation, max_amount_per_person, 
                release_approval_needed, shareable_by_link, end_date
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12
            ) RETURNING *
            "#,
        )
        .bind(req.group_id)
        .bind(creator_id)
        .bind(req.recipient_id)
        .bind(req.admin_id)
        .bind(&req.name)
        .bind(&req.description)
        .bind(req.target_amount)
        .bind(req.min_amount_per_donation)
        .bind(req.max_amount_per_person)
        .bind(req.release_approval_needed)
        .bind(req.shareable_by_link)
        .bind(req.end_date)
        .fetch_one(&self.db)
        .await?;

        // Broadcast event
        let _ = self.broadcast_to_group(req.group_id, "CONTRIBUTION_STARTED", serde_json::to_value(&contribution).unwrap_or_default()).await;

        Ok(contribution)
    }

    pub async fn get_contribution_details(&self, id: Uuid) -> Result<ContributionDto, AppError> {
        let row = sqlx::query(
            r#"
            SELECT 
                c.*,
                u_creator.first_name || ' ' || u_creator.last_name as creator_name,
                u_creator.profile_image_id as creator_avatar,
                u_recipient.first_name || ' ' || u_recipient.last_name as recipient_name,
                u_recipient.profile_image_id as recipient_avatar
            FROM group_contributions c
            JOIN users u_creator ON c.creator_id = u_creator.id
            JOIN users u_recipient ON c.recipient_id = u_recipient.id
            WHERE c.id = $1
            "#,
        )
        .bind(id)
        .fetch_one(&self.db)
        .await?;

        let contribution_id: Uuid = row.get("id");
        let top_contributors = self.get_top_3(contribution_id).await?;

        Ok(ContributionDto {
            id: contribution_id,
            group_id: row.get("group_id"),
            name: row.get("name"),
            description: row.get("description"),
            status: row.get("status"),
            target_amount: row.get("target_amount"),
            balance: row.get("balance"),
            creator_name: row.get("creator_name"),
            creator_avatar: row.get("creator_avatar"),
            recipient_name: row.get("recipient_name"),
            recipient_avatar: row.get("recipient_avatar"),
            min_amount_per_donation: row.get("min_amount_per_donation"),
            max_amount_per_person: row.get("max_amount_per_person"),
            end_date: row.get("end_date"),
            created_at: row.get("created_at"),
            top_contributors,
        })
    }

    pub async fn get_group_contributions(&self, group_id: Uuid) -> Result<Vec<ContributionDto>, AppError> {
        let rows = sqlx::query(
            r#"
            SELECT 
                c.*,
                u_creator.first_name || ' ' || u_creator.last_name as creator_name,
                u_creator.profile_image_id as creator_avatar,
                u_recipient.first_name || ' ' || u_recipient.last_name as recipient_name,
                u_recipient.profile_image_id as recipient_avatar
            FROM group_contributions c
            JOIN users u_creator ON c.creator_id = u_creator.id
            JOIN users u_recipient ON c.recipient_id = u_recipient.id
            WHERE c.group_id = $1
            ORDER BY c.created_at DESC
            "#,
        )
        .bind(group_id)
        .fetch_all(&self.db)
        .await?;

        let mut dtos = Vec::new();
        for row in rows {
            let contribution_id: Uuid = row.get("id");
            let top_contributors = self.get_top_3(contribution_id).await?;

            dtos.push(ContributionDto {
                id: contribution_id,
                group_id: row.get("group_id"),
                name: row.get("name"),
                description: row.get("description"),
                status: row.get("status"),
                target_amount: row.get("target_amount"),
                balance: row.get("balance"),
                creator_name: row.get("creator_name"),
                creator_avatar: row.get("creator_avatar"),
                recipient_name: row.get("recipient_name"),
                recipient_avatar: row.get("recipient_avatar"),
                min_amount_per_donation: row.get("min_amount_per_donation"),
                max_amount_per_person: row.get("max_amount_per_person"),
                end_date: row.get("end_date"),
                created_at: row.get("created_at"),
                top_contributors,
            });
        }

        Ok(dtos)
    }

    pub async fn process_donation(
        &self,
        user_id: Uuid,
        cont_id: Uuid,
        amount: Decimal,
        is_anonymous: bool,
    ) -> Result<(), AppError> {
        let mut tx = self.db.begin().await?;

        // 1. Lock wallet row (prevent race conditions)
        let wallet_balance = sqlx::query_scalar::<_, Decimal>(
            "SELECT balance FROM wallets WHERE user_id = $1 FOR UPDATE",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;

        // 2. Validate balance
        if wallet_balance < amount {
            return Err(AppError::ValidationError("Insufficient wallet balance".to_string()));
        }

        // 3. Check contribution status and limits
        let cont = sqlx::query_as::<_, Contribution>(
            "SELECT * FROM group_contributions WHERE id = $1 FOR UPDATE",
        )
        .bind(cont_id)
        .fetch_one(&mut *tx)
        .await?;

        if cont.status != "ongoing" {
            return Err(AppError::ValidationError("Contribution is no longer active".to_string()));
        }

        if let Some(min) = cont.min_amount_per_donation {
            if amount < min {
                return Err(AppError::ValidationError(format!("Minimum donation is {}", min)));
            }
        }

        // 4. DEBIT wallet
        sqlx::query("UPDATE wallets SET balance = balance - $1 WHERE user_id = $2")
            .bind(amount)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;

        // 5. CREDIT contribution
        sqlx::query("UPDATE group_contributions SET balance = balance + $1, updated_at = NOW() WHERE id = $2")
            .bind(amount)
            .bind(cont_id)
            .execute(&mut *tx)
            .await?;

        // 6. LEDGER entry
        sqlx::query(
            r#"
            INSERT INTO contribution_donations (id, contribution_id, user_id, amount, is_anonymous)
            VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(cont_id)
        .bind(user_id)
        .bind(amount)
        .bind(is_anonymous)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        // 7. Broadcast Updates
        let _ = self.broadcast_to_group(cont.group_id, "CONTRIBUTION_PROGRESS", serde_json::json!({
            "contribution_id": cont_id,
            "new_balance": cont.balance + amount,
            "last_donor": if is_anonymous { "Anonymous".to_string() } else { "A member".to_string() }
        })).await;

        Ok(())
    }

    pub async fn process_external_donation(
        &self,
        user_id: Uuid,
        cont_id: Uuid,
        amount: Decimal,
        is_anonymous: bool,
    ) -> Result<(), AppError> {
        let mut tx = self.db.begin().await?;

        // 1. Lock contribution row and check status
        let cont = sqlx::query_as::<_, Contribution>(
            "SELECT * FROM group_contributions WHERE id = $1 FOR UPDATE",
        )
        .bind(cont_id)
        .fetch_one(&mut *tx)
        .await?;

        if cont.status != "ongoing" {
            return Err(AppError::ValidationError("Contribution is no longer active".to_string()));
        }

        // 2. CREDIT contribution
        sqlx::query("UPDATE group_contributions SET balance = balance + $1, updated_at = NOW() WHERE id = $2")
            .bind(amount)
            .bind(cont_id)
            .execute(&mut *tx)
            .await?;

        // 3. LEDGER entry
        sqlx::query(
            r#"
            INSERT INTO contribution_donations (id, contribution_id, user_id, amount, is_anonymous)
            VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(cont_id)
        .bind(user_id)
        .bind(amount)
        .bind(is_anonymous)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        // 4. Broadcast Updates
        let _ = self.broadcast_to_group(cont.group_id, "CONTRIBUTION_PROGRESS", serde_json::json!({
            "contribution_id": cont_id,
            "new_balance": cont.balance + amount,
            "last_donor": if is_anonymous { "Anonymous".to_string() } else { "A member".to_string() }
        })).await;

        Ok(())
    }

    pub async fn release_funds(&self, admin_id: Uuid, cont_id: Uuid) -> Result<(), AppError> {
        let mut tx = self.db.begin().await?;

        let cont = sqlx::query_as::<_, Contribution>(
            "SELECT * FROM group_contributions WHERE id = $1 FOR UPDATE",
        )
        .bind(cont_id)
        .fetch_one(&mut *tx)
        .await?;

        if cont.admin_id != admin_id {
            return Err(AppError::AuthorizationError("Only the admin can release funds".to_string()));
        }

        if cont.status != "ongoing" {
            return Err(AppError::ValidationError("Funds already released or contribution canceled".to_string()));
        }

        let payout_amount = cont.balance;

        // 1. DEBIT contribution balance
        sqlx::query("UPDATE group_contributions SET balance = 0, status = 'completed', updated_at = NOW() WHERE id = $1")
            .bind(cont_id)
            .execute(&mut *tx)
            .await?;

        // 2. CREDIT recipient wallet
        sqlx::query("UPDATE wallets SET balance = balance + $1 WHERE user_id = $2")
            .bind(payout_amount)
            .bind(cont.recipient_id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;

        let _ = self.broadcast_to_group(cont.group_id, "CONTRIBUTION_COMPLETED", serde_json::json!({
            "contribution_id": cont_id,
            "payout_amount": payout_amount
        })).await;

        Ok(())
    }

    pub async fn update_contribution(
        &self,
        creator_id: Uuid,
        cont_id: Uuid,
        req: UpdateContributionRequest,
    ) -> Result<Contribution, AppError> {
        let cont = sqlx::query_as::<_, Contribution>(
            "SELECT * FROM group_contributions WHERE id = $1",
        )
        .bind(cont_id)
        .fetch_one(&self.db)
        .await?;

        if cont.creator_id != creator_id {
            return Err(AppError::AuthorizationError("Only the creator can update this contribution".to_string()));
        }

        if let Some(target) = req.target_amount {
            if target < cont.balance {
                return Err(AppError::ValidationError("Target cannot be lower than current balance".to_string()));
            }
        }

        let updated = sqlx::query_as::<_, Contribution>(
            r#"
            UPDATE group_contributions
            SET 
                name = COALESCE($1, name),
                description = COALESCE($2, description),
                target_amount = COALESCE($3, target_amount),
                min_amount_per_donation = COALESCE($4, min_amount_per_donation),
                max_amount_per_person = COALESCE($5, max_amount_per_person),
                end_date = COALESCE($6, end_date),
                updated_at = NOW()
            WHERE id = $7
            RETURNING *
            "#,
        )
        .bind(req.name)
        .bind(req.description)
        .bind(req.target_amount)
        .bind(req.min_amount_per_donation)
        .bind(req.max_amount_per_person)
        .bind(req.end_date)
        .bind(cont_id)
        .fetch_one(&self.db)
        .await?;

        Ok(updated)
    }

    pub async fn get_top_3(&self, cont_id: Uuid) -> Result<Vec<ContributorDto>, AppError> {
        let rows = sqlx::query(
            r#"
            SELECT 
                d.user_id,
                u.first_name || ' ' || u.last_name as name,
                u.profile_image_id as avatar_url,
                SUM(d.amount) as total_donated
            FROM contribution_donations d
            JOIN users u ON d.user_id = u.id
            WHERE d.contribution_id = $1 AND d.is_anonymous = false
            GROUP BY d.user_id, u.first_name, u.last_name, u.profile_image_id
            ORDER BY total_donated DESC
            LIMIT 3
            "#,
        )
        .bind(cont_id)
        .fetch_all(&self.db)
        .await?;

        Ok(rows.into_iter().map(|row| ContributorDto {
            user_id: row.get("user_id"),
            name: row.get("name"),
            avatar_url: row.get("avatar_url"),
            total_donated: row.get("total_donated"),
        }).collect())
    }

    pub async fn get_recommendations(&self, cont_id: Uuid) -> Result<Vec<ContributionDto>, AppError> {
        let group_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT group_id FROM group_contributions WHERE id = $1",
        )
        .bind(cont_id)
        .fetch_one(&self.db)
        .await?;

        let rows = sqlx::query(
            r#"
            SELECT 
                c.*,
                u_creator.first_name || ' ' || u_creator.last_name as creator_name,
                u_creator.profile_image_id as creator_avatar,
                u_recipient.first_name || ' ' || u_recipient.last_name as recipient_name,
                u_recipient.profile_image_id as recipient_avatar
            FROM group_contributions c
            JOIN users u_creator ON c.creator_id = u_creator.id
            JOIN users u_recipient ON c.recipient_id = u_recipient.id
            WHERE c.group_id = $1 AND c.id != $2 AND c.status = 'ongoing'
            ORDER BY (c.balance / NULLIF(c.target_amount, 0)) DESC
            LIMIT 3
            "#,
        )
        .bind(group_id)
        .bind(cont_id)
        .fetch_all(&self.db)
        .await?;

        let mut dtos = Vec::new();
        for row in rows {
            let cid: Uuid = row.get("id");
            let top_contributors = self.get_top_3(cid).await?;

            dtos.push(ContributionDto {
                id: cid,
                group_id: row.get("group_id"),
                name: row.get("name"),
                description: row.get("description"),
                status: row.get("status"),
                target_amount: row.get("target_amount"),
                balance: row.get("balance"),
                creator_name: row.get("creator_name"),
                creator_avatar: row.get("creator_avatar"),
                recipient_name: row.get("recipient_name"),
                recipient_avatar: row.get("recipient_avatar"),
                min_amount_per_donation: row.get("min_amount_per_donation"),
                max_amount_per_person: row.get("max_amount_per_person"),
                end_date: row.get("end_date"),
                created_at: row.get("created_at"),
                top_contributors,
            });
        }

        Ok(dtos)
    }

    pub async fn get_active_group_contribution(&self, group_id: Uuid) -> Result<ContributionDto, AppError> {
        let row = sqlx::query(
            r#"
            SELECT 
                c.*,
                u_creator.first_name || ' ' || u_creator.last_name as creator_name,
                u_creator.profile_image_id as creator_avatar,
                u_recipient.first_name || ' ' || u_recipient.last_name as recipient_name,
                u_recipient.profile_image_id as recipient_avatar
            FROM group_contributions c
            JOIN users u_creator ON c.creator_id = u_creator.id
            JOIN users u_recipient ON c.recipient_id = u_recipient.id
            WHERE c.group_id = $1 AND c.status = 'ongoing'
            ORDER BY c.created_at DESC
            LIMIT 1
            "#,
        )
        .bind(group_id)
        .fetch_optional(&self.db)
        .await?;

        match row {
            Some(row) => {
                let contribution_id: Uuid = row.get("id");
                let top_contributors = self.get_top_3(contribution_id).await?;

                Ok(ContributionDto {
                    id: contribution_id,
                    group_id: row.get("group_id"),
                    name: row.get("name"),
                    description: row.get("description"),
                    status: row.get("status"),
                    target_amount: row.get("target_amount"),
                    balance: row.get("balance"),
                    creator_name: row.get("creator_name"),
                    creator_avatar: row.get("creator_avatar"),
                    recipient_name: row.get("recipient_name"),
                    recipient_avatar: row.get("recipient_avatar"),
                    min_amount_per_donation: row.get("min_amount_per_donation"),
                    max_amount_per_person: row.get("max_amount_per_person"),
                    end_date: row.get("end_date"),
                    created_at: row.get("created_at"),
                    top_contributors,
                })
            }
            None => Err(AppError::NotFoundError("No active contribution found for this group".to_string())),
        }
    }

    pub async fn cancel_contribution(&self, user_id: Uuid, cont_id: Uuid) -> Result<(), AppError> {
        let cont = sqlx::query_as::<_, Contribution>(
            "SELECT * FROM group_contributions WHERE id = $1",
        )
        .bind(cont_id)
        .fetch_one(&self.db)
        .await?;

        if cont.creator_id != user_id && cont.admin_id != user_id {
            return Err(AppError::AuthorizationError("Only the creator or admin can cancel this contribution".to_string()));
        }

        if cont.status != "ongoing" {
            return Err(AppError::ValidationError("Only ongoing contributions can be canceled".to_string()));
        }

        sqlx::query("UPDATE group_contributions SET status = 'canceled', updated_at = NOW() WHERE id = $1")
            .bind(cont_id)
            .execute(&self.db)
            .await?;

        let _ = self.broadcast_to_group(cont.group_id, "CONTRIBUTION_CANCELED", serde_json::json!({
            "contribution_id": cont_id
        })).await;

        Ok(())
    }

    async fn broadcast_to_group(&self, group_id: Uuid, event_type: &str, payload: serde_json::Value) -> Result<(), AppError> {
        let members = sqlx::query_scalar::<_, Uuid>(
            "SELECT member_id FROM contact_group_members WHERE group_id = $1",
        )
        .bind(group_id)
        .fetch_all(&self.db)
        .await?;

        let message = WsOutgoingMessage::CustomEvent {
            event_type: event_type.to_string(),
            payload,
        };

        if let Ok(json) = serde_json::to_string(&message) {
            for member_id in members {
                let id_str = member_id.to_string().to_lowercase().trim().to_string();
                if let Some(sessions) = self.user_connections.get(&id_str) {
                    for addr in sessions.iter() {
                        addr.do_send(SendText(json.clone()));
                    }
                }
            }
        }

        Ok(())
    }
}


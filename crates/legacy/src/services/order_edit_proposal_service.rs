use crate::errors::AppError;
use crate::models::order::order::{Order, OrderItem};
use crate::models::order::order_edit_proposal::{
    ApproveProposalRequest, ChangeType, CreateProposalRequest, DeliveryAddressChange,
    OrderEditProposal, OrderEditProposalItem, ProposalChanges, ProposalItemResponse,
    ProposalListResponse, ProposalResponse, ProposalStatus, ProposalSummaryResponse,
    RejectProposalRequest,
};
use crate::services::escrow_service::EscrowHolding;
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashMap;
use uuid::Uuid;

pub struct OrderEditProposalService;

impl OrderEditProposalService {
    /// Create a new order edit proposal
    /// Validates the order status, calculates changes, and creates proposal
    pub async fn create_proposal(
        pool: &PgPool,
        order_id: Uuid,
        store_id: Uuid,
        proposed_by_user_id: Uuid,
        request: CreateProposalRequest,
    ) -> Result<ProposalResponse, AppError> {
        let mut tx = pool.begin().await?;

        // 1. Validate order exists and belongs to store
        let order = sqlx::query_as::<_, Order>(
            r#"
            SELECT * FROM orders
            WHERE id = $1 AND store_id = $2
            "#,
        )
        .bind(order_id)
        .bind(store_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Order not found".to_string()))?;

        // 2. Validate order status allows editing
        let editable_statuses = ["payment_confirmed", "packaged", "service_in_progress"];
        if !editable_statuses.contains(&order.status.as_str()) {
            return Err(AppError::BadRequestError(format!(
                "Order status '{}' does not allow editing. Only orders with status: {} can be edited.",
                order.status,
                editable_statuses.join(", ")
            )));
        }

        // 3. Check for existing pending proposal
        let existing_proposal = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(*) FROM order_edit_proposals
            WHERE order_id = $1 AND status = 'pending'
            "#,
        )
        .bind(order_id)
        .fetch_one(&mut *tx)
        .await?;

        if existing_proposal > 0 {
            return Err(AppError::BadRequestError(
                "There is already a pending edit proposal for this order".to_string(),
            ));
        }

        // 4. Fetch current order items
        let current_items = sqlx::query_as::<_, OrderItem>(
            r#"
            SELECT * FROM order_items
            WHERE order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;

        // 5. Calculate new total amount
        let new_total = Self::calculate_new_total(&current_items, &request.changes)?;
        let old_total = order.total_amount;
        let amount_difference = new_total - old_total;

        // 6. Validate product IDs exist
        Self::validate_product_ids(&mut tx, &request.changes).await?;

        // 7. Create proposal
        let proposal_id = Uuid::new_v4();
        let expires_at = Utc::now() + Duration::hours(48); // 48 hour expiration
        let proposed_changes_json = serde_json::to_value(&request.changes)?;

        let proposal = sqlx::query_as::<_, OrderEditProposal>(
            r#"
            INSERT INTO order_edit_proposals (
                id, order_id, store_id, proposed_by_user_id, status, proposed_changes,
                reason, old_total_amount, new_total_amount, amount_difference, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING *
            "#,
        )
        .bind(proposal_id)
        .bind(order_id)
        .bind(store_id)
        .bind(proposed_by_user_id)
        .bind(ProposalStatus::Pending.as_str())
        .bind(&proposed_changes_json)
        .bind(&request.reason)
        .bind(old_total)
        .bind(new_total)
        .bind(amount_difference)
        .bind(expires_at)
        .fetch_one(&mut *tx)
        .await?;

        // 8. Create proposal items
        let mut item_changes: Vec<ProposalItemResponse> = Vec::new();

        // Handle added items
        for item in &request.changes.items_to_add {
            let product = Self::get_product_info(&mut tx, item.product_id).await?;
            let quantity = item.quantity.unwrap_or(1);
            let price = item.price.ok_or_else(|| {
                AppError::BadRequestError("Price required for added items".to_string())
            })?;
            let new_line_total = price * quantity as f64;

            sqlx::query(
                r#"
                INSERT INTO order_edit_proposal_items (
                    proposal_id, change_type, product_id, product_name,
                    new_quantity, new_price, new_line_total
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(proposal_id)
            .bind(ChangeType::Added.as_str())
            .bind(item.product_id)
            .bind(&product.name)
            .bind(quantity)
            .bind(price)
            .bind(new_line_total)
            .execute(&mut *tx)
            .await?;

            item_changes.push(ProposalItemResponse {
                change_type: ChangeType::Added.as_str().to_string(),
                product_id: item.product_id,
                product_name: product.name,
                old_quantity: None,
                new_quantity: Some(quantity),
                old_price: None,
                new_price: Some(price),
                old_line_total: None,
                new_line_total: Some(new_line_total),
            });
        }

        // Handle removed items
        for item in &request.changes.items_to_remove {
            let existing_item = current_items
                .iter()
                .find(|i| i.product_id == Some(item.product_id))
                .ok_or_else(|| {
                    AppError::BadRequestError(format!(
                        "Product {} not found in order",
                        item.product_id
                    ))
                })?;

            sqlx::query(
                r#"
                INSERT INTO order_edit_proposal_items (
                    proposal_id, change_type, product_id, product_name,
                    old_quantity, old_price, old_line_total
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(proposal_id)
            .bind(ChangeType::Removed.as_str())
            .bind(item.product_id)
            .bind(&existing_item.product_name)
            .bind(existing_item.quantity)
            .bind(existing_item.price)
            .bind(existing_item.line_total)
            .execute(&mut *tx)
            .await?;

            item_changes.push(ProposalItemResponse {
                change_type: ChangeType::Removed.as_str().to_string(),
                product_id: item.product_id,
                product_name: existing_item.product_name.clone(),
                old_quantity: Some(existing_item.quantity),
                new_quantity: None,
                old_price: Some(existing_item.price),
                new_price: None,
                old_line_total: Some(existing_item.line_total),
                new_line_total: None,
            });
        }

        // Handle modified items
        for item in &request.changes.items_to_modify {
            let existing_item = current_items
                .iter()
                .find(|i| i.product_id == Some(item.product_id))
                .ok_or_else(|| {
                    AppError::BadRequestError(format!(
                        "Product {} not found in order",
                        item.product_id
                    ))
                })?;

            let new_quantity = item.new_quantity.unwrap_or(existing_item.quantity);
            let new_price = item.new_price.unwrap_or(existing_item.price);
            let new_line_total = new_price * new_quantity as f64;

            sqlx::query(
                r#"
                INSERT INTO order_edit_proposal_items (
                    proposal_id, change_type, product_id, product_name,
                    old_quantity, new_quantity, old_price, new_price,
                    old_line_total, new_line_total
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                "#,
            )
            .bind(proposal_id)
            .bind(ChangeType::Modified.as_str())
            .bind(item.product_id)
            .bind(&existing_item.product_name)
            .bind(existing_item.quantity)
            .bind(new_quantity)
            .bind(existing_item.price)
            .bind(new_price)
            .bind(existing_item.line_total)
            .bind(new_line_total)
            .execute(&mut *tx)
            .await?;

            item_changes.push(ProposalItemResponse {
                change_type: ChangeType::Modified.as_str().to_string(),
                product_id: item.product_id,
                product_name: existing_item.product_name.clone(),
                old_quantity: Some(existing_item.quantity),
                new_quantity: Some(new_quantity),
                old_price: Some(existing_item.price),
                new_price: Some(new_price),
                old_line_total: Some(existing_item.line_total),
                new_line_total: Some(new_line_total),
            });
        }

        tx.commit().await?;

        // Build response
        let delivery_address_change =
            request
                .changes
                .delivery_address_change
                .as_ref()
                .map(|new_addr| DeliveryAddressChange {
                    old_address: order.delivery_address.clone(),
                    new_address: new_addr.clone(),
                });

        Ok(ProposalResponse {
            id: proposal.id,
            order_id: proposal.order_id,
            store_id: proposal.store_id,
            store_name: order.store_name,
            status: proposal.status,
            reason: proposal.reason,
            rejection_reason: None,
            old_total_amount: old_total,
            new_total_amount: new_total,
            amount_difference,
            item_changes,
            delivery_address_change,
            additional_notes_change: request.changes.additional_notes_change,
            created_at: proposal.created_at,
            expires_at: proposal.expires_at,
            responded_at: None,
        })
    }

    /// Approve a proposal and apply changes to the order
    /// CRITICAL: Handles escrow adjustments for orders with escrow
    pub async fn approve_proposal(
        pool: &PgPool,
        proposal_id: Uuid,
        user_id: Uuid,
        _request: ApproveProposalRequest,
    ) -> Result<Order, AppError> {
        let mut tx = pool.begin().await?;

        // 1. Fetch and validate proposal
        let proposal = sqlx::query_as::<_, OrderEditProposal>(
            r#"
            SELECT * FROM order_edit_proposals
            WHERE id = $1
            FOR UPDATE
            "#,
        )
        .bind(proposal_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Proposal not found".to_string()))?;

        // 2. Validate proposal status
        if proposal.status != ProposalStatus::Pending.as_str() {
            return Err(AppError::BadRequestError(format!(
                "Proposal status is '{}', cannot approve",
                proposal.status
            )));
        }

        // 3. Check expiration
        if proposal.expires_at < Utc::now() {
            return Err(AppError::BadRequestError(
                "Proposal has expired".to_string(),
            ));
        }

        // 4. Fetch order and validate ownership
        let order = sqlx::query_as::<_, Order>(
            r#"
            SELECT * FROM orders
            WHERE id = $1 AND user_id = $2
            FOR UPDATE
            "#,
        )
        .bind(proposal.order_id)
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Order not found or unauthorized".to_string()))?;

        // 5. Parse proposed changes
        let changes: ProposalChanges = serde_json::from_value(proposal.proposed_changes.clone())?;

        // 6. Apply changes to order items
        // Remove items
        for item in &changes.items_to_remove {
            sqlx::query(
                r#"
                DELETE FROM order_items
                WHERE order_id = $1 AND product_id = $2
                "#,
            )
            .bind(proposal.order_id)
            .bind(item.product_id)
            .execute(&mut *tx)
            .await?;
        }

        // Add items
        for item in &changes.items_to_add {
            let product = Self::get_product_info(&mut tx, item.product_id).await?;
            let quantity = item.quantity.unwrap_or(1);
            let price = item.price.unwrap_or(0.0);
            let line_total = price * quantity as f64;

            sqlx::query(
                r#"
                INSERT INTO order_items (
                    order_id, product_id, product_name, price, quantity, line_total
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
            )
            .bind(proposal.order_id)
            .bind(item.product_id)
            .bind(&product.name)
            .bind(price)
            .bind(quantity)
            .bind(line_total)
            .execute(&mut *tx)
            .await?;
        }

        // Modify items
        for item in &changes.items_to_modify {
            let current_item = sqlx::query_as::<_, OrderItem>(
                r#"
                SELECT * FROM order_items
                WHERE order_id = $1 AND product_id = $2
                "#,
            )
            .bind(proposal.order_id)
            .bind(item.product_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| {
                AppError::BadRequestError(format!("Product {} not found in order", item.product_id))
            })?;

            let new_quantity = item.new_quantity.unwrap_or(current_item.quantity);
            let new_price = item.new_price.unwrap_or(current_item.price);
            let new_line_total = new_price * new_quantity as f64;

            sqlx::query(
                r#"
                UPDATE order_items
                SET quantity = $1, price = $2, line_total = $3
                WHERE order_id = $4 AND product_id = $5
                "#,
            )
            .bind(new_quantity)
            .bind(new_price)
            .bind(new_line_total)
            .bind(proposal.order_id)
            .bind(item.product_id)
            .execute(&mut *tx)
            .await?;
        }

        // 7. Update order total and other fields
        let mut update_query =
            String::from("UPDATE orders SET total_amount = $1, updated_at = NOW()");
        let mut param_count = 2;

        if changes.delivery_address_change.is_some() {
            update_query.push_str(&format!(", delivery_address = ${}", param_count));
            param_count += 1;
        }

        if changes.additional_notes_change.is_some() {
            update_query.push_str(&format!(", additional_notes = ${}", param_count));
            param_count += 1;
        }

        update_query.push_str(&format!(" WHERE id = ${} RETURNING *", param_count));

        let mut query = sqlx::query_as::<_, Order>(&update_query).bind(proposal.new_total_amount);

        if let Some(ref new_address) = changes.delivery_address_change {
            query = query.bind(new_address);
        }

        if let Some(ref new_notes) = changes.additional_notes_change {
            query = query.bind(new_notes);
        }

        query = query.bind(proposal.order_id);

        let updated_order = query.fetch_one(&mut *tx).await?;

        // 8. CRITICAL: Handle escrow adjustments
        Self::adjust_escrow_for_order_edit(
            &mut tx,
            proposal.order_id,
            proposal.old_total_amount,
            proposal.new_total_amount,
        )
        .await?;

        // 9. Update proposal status
        sqlx::query(
            r#"
            UPDATE order_edit_proposals
            SET status = $1, responded_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(ProposalStatus::Approved.as_str())
        .bind(proposal_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(updated_order)
    }

    /// Reject a proposal
    pub async fn reject_proposal(
        pool: &PgPool,
        proposal_id: Uuid,
        user_id: Uuid,
        request: RejectProposalRequest,
    ) -> Result<(), AppError> {
        let mut tx = pool.begin().await?;

        // 1. Fetch and validate proposal
        let proposal = sqlx::query_as::<_, OrderEditProposal>(
            r#"
            SELECT * FROM order_edit_proposals
            WHERE id = $1
            FOR UPDATE
            "#,
        )
        .bind(proposal_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Proposal not found".to_string()))?;

        // 2. Validate proposal status
        if proposal.status != ProposalStatus::Pending.as_str() {
            return Err(AppError::BadRequestError(format!(
                "Proposal status is '{}', cannot reject",
                proposal.status
            )));
        }

        // 3. Validate ownership
        let order = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT user_id FROM orders
            WHERE id = $1
            "#,
        )
        .bind(proposal.order_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Order not found".to_string()))?;

        if order != user_id {
            return Err(AppError::AuthorizationError(
                "You don't have permission to reject this proposal".to_string(),
            ));
        }

        // 4. Update proposal status
        sqlx::query(
            r#"
            UPDATE order_edit_proposals
            SET status = $1, rejection_reason = $2, responded_at = NOW()
            WHERE id = $3
            "#,
        )
        .bind(ProposalStatus::Rejected.as_str())
        .bind(&request.reason)
        .bind(proposal_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Get proposal details
    pub async fn get_proposal(
        pool: &PgPool,
        proposal_id: Uuid,
    ) -> Result<ProposalResponse, AppError> {
        let proposal = sqlx::query_as::<_, OrderEditProposal>(
            r#"
            SELECT * FROM order_edit_proposals
            WHERE id = $1
            "#,
        )
        .bind(proposal_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Proposal not found".to_string()))?;

        let order = sqlx::query_as::<_, Order>(
            r#"
            SELECT * FROM orders WHERE id = $1
            "#,
        )
        .bind(proposal.order_id)
        .fetch_one(pool)
        .await?;

        let items = sqlx::query_as::<_, OrderEditProposalItem>(
            r#"
            SELECT * FROM order_edit_proposal_items
            WHERE proposal_id = $1
            ORDER BY created_at
            "#,
        )
        .bind(proposal_id)
        .fetch_all(pool)
        .await?;

        let item_changes: Vec<ProposalItemResponse> = items
            .into_iter()
            .map(|item| ProposalItemResponse {
                change_type: item.change_type,
                product_id: item.product_id,
                product_name: item.product_name,
                old_quantity: item.old_quantity,
                new_quantity: item.new_quantity,
                old_price: item.old_price,
                new_price: item.new_price,
                old_line_total: item.old_line_total,
                new_line_total: item.new_line_total,
            })
            .collect();

        let changes: ProposalChanges = serde_json::from_value(proposal.proposed_changes.clone())?;
        let delivery_address_change =
            changes
                .delivery_address_change
                .as_ref()
                .map(|new_addr| DeliveryAddressChange {
                    old_address: order.delivery_address.clone(),
                    new_address: new_addr.clone(),
                });

        Ok(ProposalResponse {
            id: proposal.id,
            order_id: proposal.order_id,
            store_id: proposal.store_id,
            store_name: order.store_name,
            status: proposal.status,
            reason: proposal.reason,
            rejection_reason: proposal.rejection_reason,
            old_total_amount: proposal.old_total_amount,
            new_total_amount: proposal.new_total_amount,
            amount_difference: proposal.amount_difference,
            item_changes,
            delivery_address_change,
            additional_notes_change: changes.additional_notes_change,
            created_at: proposal.created_at,
            expires_at: proposal.expires_at,
            responded_at: proposal.responded_at,
        })
    }

    /// List pending proposals for a user
    pub async fn list_user_proposals(
        pool: &PgPool,
        user_id: Uuid,
    ) -> Result<ProposalListResponse, AppError> {
        let proposals = sqlx::query_as::<
            _,
            (
                Uuid,
                Uuid,
                Uuid,
                String,
                Option<String>,
                String,
                f64,
                DateTime<Utc>,
                DateTime<Utc>,
            ),
        >(
            r#"
            SELECT 
                oep.id, oep.order_id, oep.store_id, oep.status, s.store_image,
                s.name as store_name, oep.amount_difference, oep.created_at, oep.expires_at
            FROM order_edit_proposals oep
            JOIN orders o ON oep.order_id = o.id
            JOIN stores s ON oep.store_id = s.id
            WHERE o.user_id = $1 AND oep.status = 'pending'
            ORDER BY oep.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;

        let mut summary_list = Vec::new();

        for (
            id,
            order_id,
            store_id,
            status,
            store_image,
            store_name,
            amount_difference,
            created_at,
            expires_at,
        ) in proposals
        {
            // Calculate items count change
            let items_count: i32 = sqlx::query_scalar(
                r#"
                SELECT 
                    COALESCE(SUM(CASE WHEN change_type = 'added' THEN 1 WHEN change_type = 'removed' THEN -1 ELSE 0 END), 0)
                FROM order_edit_proposal_items
                WHERE proposal_id = $1
                "#,
            )
            .bind(id)
            .fetch_one(pool)
            .await?;

            summary_list.push(ProposalSummaryResponse {
                id,
                order_id,
                store_id,
                store_name,
                store_image,
                status,
                amount_difference,
                items_count_change: items_count,
                created_at,
                expires_at,
            });
        }

        Ok(ProposalListResponse {
            total_count: summary_list.len() as i64,
            proposals: summary_list,
        })
    }

    /// Expire old proposals (called by background job)
    pub async fn expire_old_proposals(pool: &PgPool) -> Result<Vec<OrderEditProposal>, AppError> {
        let expired = sqlx::query_as::<_, OrderEditProposal>(
            r#"
            UPDATE order_edit_proposals
            SET status = 'expired'
            WHERE status = 'pending' AND expires_at < NOW()
            RETURNING *
            "#,
        )
        .fetch_all(pool)
        .await?;

        Ok(expired)
    }

    // ========== PRIVATE HELPER METHODS ==========

    /// CRITICAL: Adjust escrow when order total changes
    /// This ensures funds held in escrow are updated to reflect the new order total
    async fn adjust_escrow_for_order_edit(
        tx: &mut Transaction<'_, Postgres>,
        order_id: Uuid,
        old_total: f64,
        new_total: f64,
    ) -> Result<(), AppError> {
        // Check if order has escrow
        let escrow = sqlx::query_as::<_, EscrowHolding>(
            "SELECT * FROM escrow_holdings WHERE order_id = $1 AND status = 'pending'",
        )
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await?;

        if let Some(escrow_holding) = escrow {
            // Only adjust if escrow is still pending
            if escrow_holding.status == "pending" {
                let amount_difference = new_total - old_total;

                // Update escrow amount
                sqlx::query(
                    r#"
                    UPDATE escrow_holdings
                    SET amount = amount + $1, updated_at = NOW()
                    WHERE id = $2 AND status = 'pending'
                    "#,
                )
                .bind(amount_difference)
                .bind(escrow_holding.id)
                .execute(&mut **tx)
                .await?;

                log::info!(
                    "Adjusted escrow {} for order {}. Old amount: {}, New amount: {}, Difference: {}",
                    escrow_holding.id,
                    order_id,
                    old_total,
                    new_total,
                    amount_difference
                );
            }
        }

        Ok(())
    }

    /// Calculate new total from proposed changes
    fn calculate_new_total(
        current_items: &[OrderItem],
        changes: &ProposalChanges,
    ) -> Result<f64, AppError> {
        // Start with total from items with no product ID (deleted products)
        let mut total = current_items.iter()
            .filter(|i| i.product_id.is_none())
            .map(|i| i.price * i.quantity as f64)
            .sum::<f64>();

        // Map items with product IDs
        let mut items_map: HashMap<i32, (f64, i32)> = current_items
            .iter()
            .filter_map(|item| item.product_id.map(|id| (id, (item.price, item.quantity))))
            .collect();

        // Apply removals
        for item in &changes.items_to_remove {
            items_map.remove(&item.product_id);
        }

        // Apply modifications
        for item in &changes.items_to_modify {
            if let Some((price, quantity)) = items_map.get_mut(&item.product_id) {
                if let Some(new_qty) = item.new_quantity {
                    *quantity = new_qty;
                }
                if let Some(new_price) = item.new_price {
                    *price = new_price;
                }
            }
        }

        // Calculate total from remaining/modified items
        for (price, quantity) in items_map.values() {
            total += price * (*quantity as f64);
        }

        // Add new items
        for item in &changes.items_to_add {
            let price = item.price.ok_or_else(|| {
                AppError::BadRequestError("Price required for new items".to_string())
            })?;
            let quantity = item.quantity.unwrap_or(1);
            total += price * (quantity as f64);
        }

        Ok(total)
    }

    /// Validate that all products exist
    async fn validate_product_ids(
        tx: &mut Transaction<'_, Postgres>,
        changes: &ProposalChanges,
    ) -> Result<(), AppError> {
        let mut product_ids = Vec::new();

        for item in &changes.items_to_add {
            product_ids.push(item.product_id);
        }

        for item in &changes.items_to_modify {
            product_ids.push(item.product_id);
        }

        if !product_ids.is_empty() {
            let count: i64 = sqlx::query_scalar(
                r#"
                SELECT COUNT(*) FROM products
                WHERE id = ANY($1)
                "#,
            )
            .bind(&product_ids)
            .fetch_one(&mut **tx)
            .await?;

            if count != product_ids.len() as i64 {
                return Err(AppError::BadRequestError(
                    "One or more products not found".to_string(),
                ));
            }
        }

        Ok(())
    }

    /// Get product info
    async fn get_product_info(
        tx: &mut Transaction<'_, Postgres>,
        product_id: i32,
    ) -> Result<ProductInfo, AppError> {
        let product = sqlx::query_as::<_, ProductInfo>(
            r#"
            SELECT id, product_name as name FROM products
            WHERE id = $1
            "#,
        )
        .bind(product_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| AppError::NotFoundError(format!("Product {} not found", product_id)))?;

        Ok(product)
    }
}

#[derive(sqlx::FromRow)]
struct ProductInfo {
    id: i32,
    name: String,
}

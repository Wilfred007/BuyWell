use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::call::CallIntentType;
use crate::models::call::ResolvedRecipients;
use crate::services::call_routing_service::CallRoutingService;
use crate::utils::ws::get_product_store_id_and_owner_id;
use log::{error, info, warn};
use std::sync::Arc;
use uuid::Uuid;

/// Service for resolving product/store IDs to recipient user IDs
pub struct RecipientResolverService {
    db_pool: DbPool,
    config: Arc<Config>,
}

impl RecipientResolverService {
    pub fn new(db_pool: DbPool, config: Arc<Config>) -> Self {
        Self { db_pool, config }
    }

    /// Resolve product_id to store owner or routed team members
    pub async fn resolve_product_id(
        &self,
        product_id: i32,
        intent_type: Option<&str>,
    ) -> Result<ResolvedRecipients, Box<dyn std::error::Error + Send + Sync>> {
        let (store_id, owner_id) = get_product_store_id_and_owner_id(
            actix_web::web::Data::new(self.db_pool.clone()),
            product_id,
        )
        .await?;

        // Normalize owner_id to lowercase to match user_map keys
        let normalized_owner_id = owner_id.to_lowercase().trim().to_string();

        info!(
            "Resolved product_id {} to store_id {} and owner_id {} (normalized: {})",
            product_id, store_id, owner_id, normalized_owner_id
        );

        let mut recipients = ResolvedRecipients::new();

        // Check for routing settings if intent_type is provided
        if let Some(intent_str) = intent_type {
            if let Some(routed_ids) = self.get_routed_recipients(&store_id, intent_str).await {
                for user_id in routed_ids {
                    recipients.add_store_callee(user_id, store_id.clone());
                }
                return Ok(recipients);
            }
        }

        // Default: fan out to the store owner + all active team members.
        for user_id in self.get_owner_and_active_team_member_ids(&store_id).await? {
            recipients.add_store_callee(user_id, store_id.clone());
        }
        Ok(recipients)
    }

    /// Resolve store_id to routed team members, or — if no routing rule
    /// matches — the store owner plus every active team member.
    pub async fn resolve_store_id(
        &self,
        store_id: &str,
        intent_type: Option<&str>,
    ) -> Result<ResolvedRecipients, Box<dyn std::error::Error + Send + Sync>> {
        let mut recipients = ResolvedRecipients::new();

        // Check for routing settings if intent_type is provided
        if let Some(intent_str) = intent_type {
            if let Some(routed_ids) = self.get_routed_recipients(store_id, intent_str).await {
                for user_id in routed_ids {
                    recipients.add_store_callee(user_id, store_id.to_string());
                }
                return Ok(recipients);
            }
        }

        // Default: ring the owner and every active team member simultaneously
        // (first to accept wins — see CallAcceptanceService::accept_call).
        for user_id in self.get_owner_and_active_team_member_ids(store_id).await? {
            recipients.add_store_callee(user_id, store_id.to_string());
        }
        Ok(recipients)
    }

    /// Resolve a store's default call recipients: the owner plus every
    /// `store_team_members` row with `status = 'active'`. Deduplicated and
    /// normalized to lowercase to match `user_map` keys.
    async fn get_owner_and_active_team_member_ids(
        &self,
        store_id: &str,
    ) -> Result<Vec<String>, Box<dyn std::error::Error + Send + Sync>> {
        let store_id_uuid =
            Uuid::parse_str(store_id).map_err(|e| format!("Invalid store_id format: {}", e))?;

        let owner_id =
            crate::utils::ws::get_store_owner_id_from_uuid(&self.db_pool, store_id_uuid).await?;
        
        info!("🏪 Store {} owner: {}", store_id, owner_id);

        let team_member_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT user_id FROM store_team_members WHERE store_id = $1 AND status = 'active'",
        )
        .bind(store_id_uuid)
        .fetch_all(&self.db_pool)
        .await
        .unwrap_or_else(|e| {
            warn!(
                "Failed to fetch active team members for store {}: {} — falling back to owner only",
                store_id, e
            );
            Vec::new()
        });
        
        info!("👥 Store {} has {} active team member(s) in database: {:?}", 
            store_id, team_member_ids.len(), team_member_ids);

        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        for id in std::iter::once(owner_id).chain(team_member_ids.into_iter()) {
            let normalized = id.to_string().to_lowercase().trim().to_string();
            if seen.insert(normalized.clone()) {
                ids.push(normalized);
            }
        }

        info!(
            "Resolved store_id {} to {} recipient(s) (owner + active team members): {:?}",
            store_id,
            ids.len(),
            ids
        );
        
        // Log device tokens for each recipient
        for id in &ids {
            if let Ok(uuid) = Uuid::parse_str(id) {
                let token_info: Result<(Option<String>, Option<String>), _> = sqlx::query_as(
                    "SELECT voip_token, fcm_token FROM user_devices WHERE user_id = $1"
                )
                .bind(uuid)
                .fetch_optional(&self.db_pool)
                .await
                .map(|opt| opt.unwrap_or((None, None)));
                
                match token_info {
                    Ok((voip, fcm)) => {
                        info!(
                            "📱 User {} tokens: VoIP={}, FCM={}",
                            id,
                            if voip.is_some() { "✓" } else { "✗" },
                            if fcm.is_some() { "✓" } else { "✗" }
                        );
                    }
                    Err(e) => {
                        warn!("Failed to fetch tokens for user {}: {}", id, e);
                    }
                }
            }
        }

        Ok(ids)
    }

    /// Get routed team members for a store and intent type
    async fn get_routed_recipients(
        &self,
        store_id: &str,
        intent_type: &str,
    ) -> Option<Vec<String>> {
        let intent_enum = match intent_type {
            "browsing_inquiry" => CallIntentType::BrowsingInquiry,
            "ready_to_buy" => CallIntentType::ReadyToBuy,
            "enquiry" => CallIntentType::Enquiry,
            _ => {
                warn!("Invalid intent_type: {}", intent_type);
                return None;
            }
        };

        let store_id_uuid = match Uuid::parse_str(store_id) {
            Ok(uuid) => uuid,
            Err(e) => {
                error!("Invalid store_id format {}: {}", store_id, e);
                return None;
            }
        };

        let routing_service = CallRoutingService::new(self.db_pool.clone(), (*self.config).clone());

        match routing_service
            .get_routed_team_member_user_ids(store_id_uuid, intent_enum)
            .await
        {
            Ok(user_ids) if !user_ids.is_empty() => {
                info!(
                    "Found routing settings for store_id {} and intent_type {:?}: {} team members",
                    store_id,
                    intent_enum,
                    user_ids.len()
                );
                // Normalize UUID strings to lowercase to match user_map keys
                Some(
                    user_ids
                        .into_iter()
                        .map(|id| id.to_string().to_lowercase().trim().to_string())
                        .collect(),
                )
            }
            Ok(_) => {
                info!(
                    "No routing settings found for store_id {} and intent_type {:?}",
                    store_id, intent_enum
                );
                None
            }
            Err(e) => {
                warn!(
                    "Error checking routing settings for store_id {}: {}",
                    store_id, e
                );
                None
            }
        }
    }

    /// Resolve all callees (initial + product/store resolution)
    pub async fn resolve_all_recipients(
        &self,
        initial_callees: Vec<String>,
        product_id: Option<i32>,
        store_id: Option<&str>,
        intent_type: Option<&str>,
    ) -> Result<ResolvedRecipients, Box<dyn std::error::Error + Send + Sync>> {
        let mut all_recipients = ResolvedRecipients::new();

        // Add initial callees (direct calls)
        for callee_id in initial_callees {
            all_recipients.add_callee(callee_id);
        }

        // Resolve product_id if provided
        if let Some(pid) = product_id {
            let product_recipients = self.resolve_product_id(pid, intent_type).await?;
            for callee_id in &product_recipients.callee_ids {
                if let Some(store_id) = product_recipients.get_store_id(callee_id) {
                    all_recipients.add_store_callee(callee_id.clone(), store_id.clone());
                } else {
                    all_recipients.add_callee(callee_id.clone());
                }
            }
        }

        // Resolve store_id if provided
        if let Some(sid) = store_id {
            let store_recipients = self.resolve_store_id(sid, intent_type).await?;
            for callee_id in &store_recipients.callee_ids {
                if let Some(store_id) = store_recipients.get_store_id(callee_id) {
                    all_recipients.add_store_callee(callee_id.clone(), store_id.clone());
                } else {
                    all_recipients.add_callee(callee_id.clone());
                }
            }
        }

        if all_recipients.is_empty() {
            return Err("No valid callees found after resolution".into());
        }

        Ok(all_recipients)
    }
}

use crate::{
    config::Config,
    errors::AppError,
    models::call::{
        call::CallIntentType,
        call_routing::{
            AddCallRoutingRuleRequest, CallRoutingSetting, CallRoutingSettingsDto,
            DeleteCallRoutingRuleRequest, RoutingRule, UpdateCallRoutingSettingsRequest,
        },
    },
};
use log::{error, info};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Clone)]
pub struct CallRoutingService {
    db: Pool<Postgres>,
    config: Config,
}

impl CallRoutingService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Get all routing rules for a store
    pub async fn get_routing_settings(
        &self,
        store_id: Uuid,
    ) -> Result<CallRoutingSettingsDto, AppError> {
        info!("Getting call routing settings for store_id: {}", store_id);

        // Get store owner_id
        let owner_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'",
        )
        .bind(store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting store owner: {}", e);
            AppError::DatabaseError(e.to_string())
        })?
        .ok_or_else(|| AppError::NotFoundError("Store not found or inactive".to_string()))?;

        let routing_settings = sqlx::query_as::<_, CallRoutingSetting>(
            "SELECT * FROM call_routing_settings WHERE store_id = $1 ORDER BY intent_type, created_at",
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting call routing settings: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Get owner preferences from database
        #[derive(sqlx::FromRow)]
        struct OwnerPreference {
            intent_type: CallIntentType,
            owner_included: bool,
        }

        let owner_preferences: Vec<OwnerPreference> = sqlx::query_as::<_, OwnerPreference>(
            "SELECT intent_type, owner_included FROM call_routing_owner_preferences WHERE store_id = $1",
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting owner preferences: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Create a map of intent_type -> owner_included
        let mut owner_prefs_map: std::collections::HashMap<String, bool> =
            std::collections::HashMap::new();
        for pref in owner_preferences {
            let intent_type_str = match pref.intent_type {
                CallIntentType::BrowsingInquiry => "browsing_inquiry",
                CallIntentType::ReadyToBuy => "ready_to_buy",
                CallIntentType::Enquiry => "enquiry",
            };
            owner_prefs_map.insert(intent_type_str.to_string(), pref.owner_included);
        }

        // Group by intent_type
        let mut routing_rules: std::collections::HashMap<String, RoutingRule> =
            std::collections::HashMap::new();

        for setting in routing_settings {
            let intent_type_str = match setting.intent_type {
                CallIntentType::BrowsingInquiry => "browsing_inquiry",
                CallIntentType::ReadyToBuy => "ready_to_buy",
                CallIntentType::Enquiry => "enquiry",
            };

            routing_rules
                .entry(intent_type_str.to_string())
                .or_insert_with(|| RoutingRule {
                    owner: *owner_prefs_map.get(intent_type_str).unwrap_or(&true), // Default: true if not set
                    team_member_ids: Vec::new(),
                })
                .team_member_ids
                .push(setting.team_member_id);
        }

        // For each intent type, if no routing is set, default to owner: true with empty team_member_ids
        let intent_types = vec!["browsing_inquiry", "ready_to_buy", "enquiry"];
        for intent_type in intent_types {
            if !routing_rules.contains_key(intent_type) {
                // No routing set, get owner preference or default to true
                let owner = *owner_prefs_map.get(intent_type).unwrap_or(&true);
                routing_rules.insert(
                    intent_type.to_string(),
                    RoutingRule {
                        owner,
                        team_member_ids: Vec::new(),
                    },
                );
            } else {
                // Update owner from preferences if exists
                if let Some(owner) = owner_prefs_map.get(intent_type) {
                    routing_rules.get_mut(intent_type).unwrap().owner = *owner;
                }
            }
        }

        Ok(CallRoutingSettingsDto {
            store_id,
            owner_id,
            routing_rules,
        })
    }

    /// Update routing settings (full replace strategy)
    pub async fn update_routing_settings(
        &self,
        user_id: Uuid,
        request: UpdateCallRoutingSettingsRequest,
    ) -> Result<CallRoutingSettingsDto, AppError> {
        info!(
            "Updating call routing settings for store_id: {} by user_id: {}",
            request.store_id, user_id
        );

        // Verify user owns the store
        let store_owner = sqlx::query_scalar::<_, Uuid>(
            "SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'",
        )
        .bind(request.store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking store ownership: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let store_owner_id = store_owner
            .ok_or_else(|| AppError::NotFoundError("Store not found or inactive".to_string()))?;

        if store_owner_id != user_id {
            return Err(AppError::AuthorizationError(
                "You do not own this store".to_string(),
            ));
        }

        // Start transaction for atomic full replace
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Delete all existing routing rules for this store
        sqlx::query("DELETE FROM call_routing_settings WHERE store_id = $1")
            .bind(request.store_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Database error deleting existing routing settings: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

        // Insert new routing rules
        for (intent_type_str, routing_rule) in &request.routing_rules {
            // Validate intent_type
            let intent_type = match intent_type_str.as_str() {
                "browsing" | "browsing_inquiry" => CallIntentType::BrowsingInquiry,
                "ready_to_buy" => CallIntentType::ReadyToBuy,
                "enquiry" => CallIntentType::Enquiry,
                _ => {
                    return Err(AppError::ValidationError(format!(
                        "Invalid intent_type: {}",
                        intent_type_str
                    )));
                }
            };

            // Store owner preference (upsert)
            sqlx::query(
                "INSERT INTO call_routing_owner_preferences (store_id, intent_type, owner_included)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (store_id, intent_type) 
                 DO UPDATE SET owner_included = $3, updated_at = NOW()",
            )
            .bind(request.store_id)
            .bind(intent_type as CallIntentType)
            .bind(routing_rule.owner)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Database error storing owner preference: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            // Store team_member_ids (accept both team_member_id and user_id)
            let mut actual_team_member_ids = Vec::new();
            for member_id in &routing_rule.team_member_ids {
                // Try to find team member - first by id (team_member_id), then by user_id
                let resolved_id: Option<Uuid> = sqlx::query_scalar(
                    "SELECT id FROM store_team_members 
                     WHERE ((id = $1 AND store_id = $2) OR (user_id = $1 AND store_id = $2))
                     AND status = 'active' 
                     AND user_id IS NOT NULL
                     LIMIT 1",
                )
                .bind(member_id)
                .bind(request.store_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Database error resolving team member ID: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;

                match resolved_id {
                    Some(team_member_id) => {
                        actual_team_member_ids.push(team_member_id);
                    }
                    None => {
                        // Check what went wrong for better error message
                        let (exists_by_id, exists_by_user_id, is_for_store, is_active_check): (bool, bool, bool, bool) = 
                            sqlx::query_as(
                                "SELECT 
                                    EXISTS(SELECT 1 FROM store_team_members WHERE id = $1) as exists_by_id,
                                    EXISTS(SELECT 1 FROM store_team_members WHERE user_id = $1) as exists_by_user_id,
                                    EXISTS(SELECT 1 FROM store_team_members WHERE (id = $1 OR user_id = $1) AND store_id = $2) as is_for_store,
                                    EXISTS(SELECT 1 FROM store_team_members WHERE (id = $1 OR user_id = $1) AND status = 'active') as is_active_check
                                "
                            )
                            .bind(member_id)
                            .bind(request.store_id)
                            .fetch_one(&mut *tx)
                            .await
                            .map_err(|e| {
                                error!("Database error checking team member: {}", e);
                                AppError::DatabaseError(e.to_string())
                            })?;

                        let error_msg = if !exists_by_id && !exists_by_user_id {
                            format!("Team member ID or user ID {} does not exist", member_id)
                        } else if !is_for_store {
                            format!(
                                "Team member {} exists but does not belong to store {}",
                                member_id, request.store_id
                            )
                        } else if !is_active_check {
                            format!(
                                "Team member {} exists but is not active (status is not 'active')",
                                member_id
                            )
                        } else {
                            format!("Team member {} does not meet routing requirements (may be a pending invitation without user_id)", member_id)
                        };

                        return Err(AppError::ValidationError(error_msg));
                    }
                }
            }

            // Insert routing rules with resolved team_member_ids
            for actual_member_id in &actual_team_member_ids {
                // Insert routing rule
                sqlx::query(
                    "INSERT INTO call_routing_settings (store_id, intent_type, team_member_id) VALUES ($1, $2, $3)",
                )
                .bind(request.store_id)
                .bind(intent_type as CallIntentType)
                .bind(actual_member_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Database error inserting routing setting: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;
            }
        }

        // Commit transaction
        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!(
            "Successfully updated call routing settings for store_id: {}",
            request.store_id
        );

        // Return updated settings
        self.get_routing_settings(request.store_id).await
    }

    /// Add a single routing rule
    pub async fn add_routing_rule(
        &self,
        user_id: Uuid,
        request: AddCallRoutingRuleRequest,
    ) -> Result<CallRoutingSetting, AppError> {
        info!(
            "Adding call routing rule for store_id: {} by user_id: {}",
            request.store_id, user_id
        );

        // Verify user owns the store
        let store_owner = sqlx::query_scalar::<_, Uuid>(
            "SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'",
        )
        .bind(request.store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking store ownership: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let store_owner_id = store_owner
            .ok_or_else(|| AppError::NotFoundError("Store not found or inactive".to_string()))?;

        if store_owner_id != user_id {
            return Err(AppError::AuthorizationError(
                "You do not own this store".to_string(),
            ));
        }

        // Validate intent_type
        let intent_type = match request.intent_type.as_str() {
            "browsing" | "browsing_inquiry" => CallIntentType::BrowsingInquiry,
            "ready_to_buy" => CallIntentType::ReadyToBuy,
            "enquiry" => CallIntentType::Enquiry,
            _ => {
                return Err(AppError::ValidationError(format!(
                    "Invalid intent_type: {}",
                    request.intent_type
                )));
            }
        };

        // Check if this is the owner - if so, owner is always available, no need to store
        if request.team_member_id == store_owner_id {
            // Owner is always available for routing, return a mock response
            // The actual routing will include owner automatically
            return Ok(CallRoutingSetting {
                id: Uuid::new_v4(),
                store_id: request.store_id,
                intent_type,
                team_member_id: store_owner_id,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            });
        }

        // Verify team member belongs to the store and is active (with user_id for routing)
        // Check for more specific conditions to provide better error messages
        let (exists, store_id_match, is_active, has_user_id): (bool, bool, bool, bool) = 
            sqlx::query_as(
                "SELECT 
                    EXISTS(SELECT 1 FROM store_team_members WHERE id = $1) as exists,
                    EXISTS(SELECT 1 FROM store_team_members WHERE id = $1 AND store_id = $2) as store_id_match,
                    EXISTS(SELECT 1 FROM store_team_members WHERE id = $1 AND status = 'active') as is_active,
                    EXISTS(SELECT 1 FROM store_team_members WHERE id = $1 AND user_id IS NOT NULL) as has_user_id
                "
        )
        .bind(request.team_member_id)
        .bind(request.store_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error verifying team member: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Validate all conditions
        let team_member_valid = exists && store_id_match && is_active && has_user_id;

        if !team_member_valid {
            // Provide more specific error message
            let error_msg = if !exists {
                format!("Team member {} does not exist", request.team_member_id)
            } else if !store_id_match {
                format!(
                    "Team member {} does not belong to store {}",
                    request.team_member_id, request.store_id
                )
            } else if !is_active {
                format!(
                    "Team member {} exists but is not active (status is not 'active')",
                    request.team_member_id
                )
            } else if !has_user_id {
                format!(
                    "Team member {} exists but has no user_id (pending invitation)",
                    request.team_member_id
                )
            } else {
                format!(
                    "Team member {} does not meet routing requirements",
                    request.team_member_id
                )
            };

            return Err(AppError::ValidationError(error_msg));
        }

        // Insert routing rule (UNIQUE constraint will prevent duplicates)
        let routing_setting = sqlx::query_as::<_, CallRoutingSetting>(
            "INSERT INTO call_routing_settings (store_id, intent_type, team_member_id) 
             VALUES ($1, $2, $3)
             ON CONFLICT (store_id, intent_type, team_member_id) DO UPDATE SET updated_at = NOW()
             RETURNING *",
        )
        .bind(request.store_id)
        .bind(intent_type as CallIntentType)
        .bind(request.team_member_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error inserting routing setting: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!(
            "Successfully added routing rule for store_id: {}, intent_type: {}, team_member_id: {}",
            request.store_id, request.intent_type, request.team_member_id
        );

        Ok(routing_setting)
    }

    /// Delete routing rules
    pub async fn delete_routing_rule(
        &self,
        user_id: Uuid,
        request: DeleteCallRoutingRuleRequest,
    ) -> Result<(), AppError> {
        info!(
            "Deleting call routing rule for store_id: {} by user_id: {}",
            request.store_id, user_id
        );

        // Verify user owns the store
        let store_owner = sqlx::query_scalar::<_, Uuid>(
            "SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'",
        )
        .bind(request.store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking store ownership: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let store_owner_id = store_owner
            .ok_or_else(|| AppError::NotFoundError("Store not found or inactive".to_string()))?;

        if store_owner_id != user_id {
            return Err(AppError::AuthorizationError(
                "You do not own this store".to_string(),
            ));
        }

        // Build delete query based on what's provided
        let deleted = if let (Some(intent_type_str), Some(team_member_id)) =
            (&request.intent_type, &request.team_member_id)
        {
            // Delete specific rule
            let intent_type = match intent_type_str.as_str() {
                "browsing" => CallIntentType::BrowsingInquiry,
                "ready_to_buy" => CallIntentType::ReadyToBuy,
                "enquiry" => CallIntentType::Enquiry,
                _ => {
                    return Err(AppError::ValidationError(format!(
                        "Invalid intent_type: {}",
                        intent_type_str
                    )));
                }
            };

            sqlx::query(
                "DELETE FROM call_routing_settings WHERE store_id = $1 AND intent_type = $2 AND team_member_id = $3",
            )
            .bind(request.store_id)
            .bind(intent_type as CallIntentType)
            .bind(team_member_id)
            .execute(&self.db)
            .await
        } else if let Some(intent_type_str) = &request.intent_type {
            // Delete all rules for this intent_type
            let intent_type = match intent_type_str.as_str() {
                "browsing" => CallIntentType::BrowsingInquiry,
                "ready_to_buy" => CallIntentType::ReadyToBuy,
                "enquiry" => CallIntentType::Enquiry,
                _ => {
                    return Err(AppError::ValidationError(format!(
                        "Invalid intent_type: {}",
                        intent_type_str
                    )));
                }
            };

            sqlx::query(
                "DELETE FROM call_routing_settings WHERE store_id = $1 AND intent_type = $2",
            )
            .bind(request.store_id)
            .bind(intent_type as CallIntentType)
            .execute(&self.db)
            .await
        } else {
            // Delete all rules for this store
            sqlx::query("DELETE FROM call_routing_settings WHERE store_id = $1")
                .bind(request.store_id)
                .execute(&self.db)
                .await
        }
        .map_err(|e| {
            error!("Database error deleting routing setting: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!(
            "Successfully deleted routing rule(s) for store_id: {}",
            request.store_id
        );

        Ok(())
    }

    /// Get team member user IDs for a store and intent type (used for call routing)
    pub async fn get_routed_team_member_user_ids(
        &self,
        store_id: Uuid,
        intent_type: CallIntentType,
    ) -> Result<Vec<Uuid>, AppError> {
        // Check if ANY routing rules exist for this store
        let routing_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM call_routing_settings WHERE store_id = $1"
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .unwrap_or(0);

        // If NO routing rules exist at all, return empty Vec
        // This signals to the caller to use default behavior (all team members)
        if routing_count == 0 {
            return Ok(Vec::new());
        }

        // Get full routing settings to check owner boolean
        let routing_settings = self.get_routing_settings(store_id).await?;

        // Get store owner_id
        let owner_id = routing_settings.owner_id;

        // Get the routing rule for this intent type
        let intent_type_str = match intent_type {
            CallIntentType::BrowsingInquiry => "browsing_inquiry",
            CallIntentType::ReadyToBuy => "ready_to_buy",
            CallIntentType::Enquiry => "enquiry",
        };

        let routing_rule = routing_settings
            .routing_rules
            .get(intent_type_str)
            .cloned()
            .unwrap_or_else(|| RoutingRule {
                owner: true, // Default: owner included
                team_member_ids: Vec::new(),
            });

        let mut user_ids = Vec::new();

        // If owner is enabled, include owner_id
        if routing_rule.owner {
            user_ids.push(owner_id);
        }

        // Get user_ids for team members (only active ones)
        if !routing_rule.team_member_ids.is_empty() {
            let team_member_user_ids: Vec<Uuid> = sqlx::query_scalar(
                "SELECT user_id FROM store_team_members 
                 WHERE id = ANY($1) AND store_id = $2 AND status = 'active'",
            )
            .bind(&routing_rule.team_member_ids)
            .bind(store_id)
            .fetch_all(&self.db)
            .await
            .map_err(|e| {
                error!("Database error getting team member user IDs: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            user_ids.extend(team_member_user_ids);
        }

        // If no users are found (owner false and no team members), default to owner as fallback
        if user_ids.is_empty() {
            user_ids.push(owner_id);
        }

        Ok(user_ids)
    }
}

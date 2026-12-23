use crate::errors::AppError;
use crate::models::chat::{
    KeywordCategoryChatRequest, KeywordCategoryChatRequestDto, KeywordCategoryChatRequestMessage,
    KeywordCategoryChatRequestStatus, KeywordCategoryChatRequestTarget, StartKeywordChatRequest,
};
use crate::models::keyword::keyword::Keyword;
use crate::models::keyword::keyword_store::KeywordStore;
use crate::services::chat_service::ChatService;
use crate::services::conversation_consolidation_service::{ConversationSource, SourceMetadata};
use crate::services::typesense_service::TypesenseService;
use chrono::{Duration, Utc};
use log::{error, info, warn};
use sqlx::{Pool, Postgres};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Weights for ranking vendors for a keyword/category request.
///
/// This is intentionally a separate struct so additional metrics can be added
/// without changing the rest of the flow.
#[derive(Clone, Debug)]
pub struct KeywordVendorRankingWeights {
    pub rating_weight: f64,
    pub online_weight: f64,
    pub response_time_weight: f64,
}
// Determine simple online flag per store using team_member_status.
#[derive(sqlx::FromRow)]
struct StoreOnlineRow {
    store_id: Uuid,
    is_online: bool,
}

// Compute scores for each candidate
#[derive(Clone)]
struct CandidateScore {
    store_id: Uuid,
    score: f64,
} // Fetch simple rating summary per store
#[derive(sqlx::FromRow)]
struct RatingRow {
    store_id: Uuid,
    avg_rating: Option<f64>,
}

impl Default for KeywordVendorRankingWeights {
    fn default() -> Self {
        Self {
            // Rating is the primary factor
            rating_weight: 0.5,
            // Prefer online stores strongly
            online_weight: 0.3,
            // Reward fast responders, but keep this tunable
            response_time_weight: 0.2,
        }
    }
}

pub struct KeywordChatService {
    db: Pool<Postgres>,
    ranking_weights: KeywordVendorRankingWeights,
    typesense_service: Option<TypesenseService>,
}

impl KeywordChatService {
    pub fn new(db: Pool<Postgres>) -> Self {
        Self {
            db,
            ranking_weights: KeywordVendorRankingWeights::default(),
            typesense_service: None,
        }
    }

    pub fn new_with_typesense(db: Pool<Postgres>, typesense_service: TypesenseService) -> Self {
        Self {
            db,
            ranking_weights: KeywordVendorRankingWeights::default(),
            typesense_service: Some(typesense_service),
        }
    }

    /// Search Typesense for products matching a keyword name and extract unique store IDs.
    /// This mirrors what the GET /v1/keywords/{id} endpoint does.
    async fn search_stores_via_typesense(&self, keyword_name: &str) -> Result<Vec<Uuid>, AppError> {
        let typesense = match &self.typesense_service {
            Some(ts) => ts,
            None => {
                info!("[KeywordChat] Typesense not available, skipping Typesense search");
                return Ok(Vec::new());
            }
        };

        info!(
            "[KeywordChat] Searching Typesense for products with keyword: '{}'",
            keyword_name
        );

        // Search products in Typesense using the keyword name
        let search_query = keyword_name.trim().to_string();
        let typesense_results = typesense
            .search_products_with_filters(
                &search_query,
                vec![],             // No additional filters
                "_text_match:desc", // Sort by relevance
                250,                // Get enough products to find unique stores
            )
            .await;

        let results = match typesense_results {
            Ok(r) => r,
            Err(e) => {
                warn!(
                    "[KeywordChat] Typesense search failed (will fallback to DB): {}",
                    e
                );
                return Ok(Vec::new());
            }
        };

        // Parse results to extract unique store IDs
        let hits = match results["hits"].as_array() {
            Some(h) => h,
            None => {
                warn!("[KeywordChat] Invalid Typesense response format, no hits array");
                return Ok(Vec::new());
            }
        };

        let mut store_ids = HashSet::new();
        for hit in hits {
            let document = &hit["document"];
            if let Some(store_id_str) = document["store_id"].as_str() {
                if let Ok(store_uuid) = Uuid::parse_str(store_id_str) {
                    store_ids.insert(store_uuid);
                }
            }
        }

        let store_vec: Vec<Uuid> = store_ids.into_iter().collect();
        info!(
            "[KeywordChat] Typesense found {} unique store(s) for keyword '{}'",
            store_vec.len(),
            keyword_name
        );

        Ok(store_vec)
    }

    /// Helper: compute ranking score for a candidate store.
    fn compute_score(
        &self,
        avg_rating: Option<f64>,
        avg_response_time_hours: Option<f64>,
        is_online: bool,
    ) -> f64 {
        // Normalize rating to 0..1 (default to mid-rating if unknown)
        let rating = avg_rating.unwrap_or(3.0).clamp(0.0, 5.0) / 5.0;

        // Lower response time is better. If unknown, assume relatively slow.
        let rt_hours = avg_response_time_hours.unwrap_or(24.0).max(0.0);
        let response_score = 1.0 / (1.0 + rt_hours); // ~1.0 for very fast, ~0 for very slow

        let online_bonus = if is_online { 1.0 } else { 0.0 };

        (rating * self.ranking_weights.rating_weight)
            + (response_score * self.ranking_weights.response_time_weight)
            + (online_bonus * self.ranking_weights.online_weight)
    }

    /// Find an existing active (pending and not expired) request for the same user + keyword/category.
    pub async fn find_active_request(
        &self,
        user_id: Uuid,
        keyword_id: Option<Uuid>,
        store_category_id: Option<i32>,
    ) -> Result<Option<KeywordCategoryChatRequest>, AppError> {
        let now = Utc::now();

        info!(
            "[KeywordChat] Looking for existing active request: user_id={}, keyword_id={:?}, store_category_id={:?}",
            user_id, keyword_id, store_category_id
        );

        // Build query based on what we're searching for
        let request: Option<KeywordCategoryChatRequest> = if let Some(kid) = keyword_id {
            // Search by keyword_id
            sqlx::query_as(
                r#"
                SELECT * FROM keyword_category_chat_requests
                WHERE user_id = $1
                  AND status = 'pending'
                  AND expires_at > $2
                  AND keyword_id = $3
                ORDER BY created_at DESC
                LIMIT 1
                "#,
            )
            .bind(user_id)
            .bind(now)
            .bind(kid)
            .fetch_optional(&self.db)
            .await?
        } else if let Some(scid) = store_category_id {
            // Search by store_category_id (only when keyword_id is not provided)
            sqlx::query_as(
                r#"
                SELECT * FROM keyword_category_chat_requests
                WHERE user_id = $1
                  AND status = 'pending'
                  AND expires_at > $2
                  AND store_category_id = $3
                  AND keyword_id IS NULL
                ORDER BY created_at DESC
                LIMIT 1
                "#,
            )
            .bind(user_id)
            .bind(now)
            .bind(scid)
            .fetch_optional(&self.db)
            .await?
        } else {
            // Neither provided - shouldn't happen but handle gracefully
            None
        };

        if let Some(ref req) = request {
            info!(
                "[KeywordChat] ✓ Found existing active request: id={}, expires_at={}",
                req.id, req.expires_at
            );
        } else {
            info!(
                "[KeywordChat] No existing active request found for this user + keyword/category"
            );
        }

        Ok(request)
    }

    /// Add a message to an existing keyword chat request.
    pub async fn add_message_to_request(
        &self,
        request_id: Uuid,
        message_text: &str,
    ) -> Result<KeywordCategoryChatRequestMessage, AppError> {
        info!(
            "[KeywordChat] Adding message to existing request {}",
            request_id
        );

        let message: KeywordCategoryChatRequestMessage = sqlx::query_as(
            r#"
            INSERT INTO keyword_category_chat_request_messages (request_id, message_text)
            VALUES ($1, $2)
            RETURNING *
            "#,
        )
        .bind(request_id)
        .bind(message_text)
        .fetch_one(&self.db)
        .await?;

        // Also update the initial_message_text to the latest message for backwards compat
        sqlx::query(
            r#"
            UPDATE keyword_category_chat_requests
            SET initial_message_text = $1, updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(message_text)
        .bind(request_id)
        .execute(&self.db)
        .await?;

        info!(
            "[KeywordChat] Message added successfully, message_id={}",
            message.id
        );
        Ok(message)
    }

    /// Get all messages for a request.
    pub async fn get_request_messages(
        &self,
        request_id: Uuid,
    ) -> Result<Vec<KeywordCategoryChatRequestMessage>, AppError> {
        let messages: Vec<KeywordCategoryChatRequestMessage> = sqlx::query_as(
            r#"
            SELECT * FROM keyword_category_chat_request_messages
            WHERE request_id = $1
            ORDER BY created_at ASC
            "#,
        )
        .bind(request_id)
        .fetch_all(&self.db)
        .await?;

        Ok(messages)
    }

    /// Create a new keyword/category chat request OR add message to existing one.
    /// Returns (request_dto, is_new_request) where is_new_request indicates if we created
    /// a new request or appended to an existing one.
    pub async fn create_or_append_request(
        &self,
        user_id: Uuid,
        payload: &StartKeywordChatRequest,
    ) -> Result<(KeywordCategoryChatRequestDto, bool), AppError> {
        info!("========================================");
        info!("[KeywordChat] === CHAT REQUEST ===");
        info!("========================================");
        info!("[KeywordChat] User ID: {}", user_id);
        info!("[KeywordChat] Keyword ID: {:?}", payload.keyword_id);
        info!(
            "[KeywordChat] Store Category ID: {:?}",
            payload.store_category_id
        );
        info!(
            "[KeywordChat] Message: {}",
            payload.message_text.chars().take(100).collect::<String>()
        );

        if payload.keyword_id.is_none() && payload.store_category_id.is_none() {
            error!("[KeywordChat] ERROR: Neither keyword_id nor store_category_id provided");
            return Err(AppError::BadRequestError(
                "Either keyword_id or store_category_id must be provided".to_string(),
            ));
        }

        // Check for existing active request first
        if let Some(existing_request) = self
            .find_active_request(user_id, payload.keyword_id, payload.store_category_id)
            .await?
        {
            info!(
                "[KeywordChat] Found existing active request: {} (expires at {})",
                existing_request.id, existing_request.expires_at
            );

            // Add message to existing request
            self.add_message_to_request(existing_request.id, &payload.message_text)
                .await?;

            // Return the existing request DTO
            let mut dto = KeywordCategoryChatRequestDto::from(existing_request.clone());

            // Enrich with keyword name if applicable
            if let Some(keyword_id) = existing_request.keyword_id {
                if let Ok(Some(keyword)) =
                    sqlx::query_as::<_, Keyword>("SELECT * FROM keywords WHERE id = $1")
                        .bind(keyword_id)
                        .fetch_optional(&self.db)
                        .await
                {
                    dto.keyword_name = Some(keyword.name);
                    dto.keyword_image_url = keyword.image_url;
                }
            }

            info!(
                "[KeywordChat] Message appended to existing request {}. No new request created.",
                existing_request.id
            );
            return Ok((dto, false)); // false = not a new request
        }

        info!("[KeywordChat] No existing active request found. Creating new request...");

        // No existing request - create a new one
        let dto = self.create_request(user_id, payload).await?;
        Ok((dto, true)) // true = is a new request
    }

    /// Create a new keyword/category chat request from a customer, select top vendors,
    /// and persist both the request and its notified targets.
    pub async fn create_request(
        &self,
        user_id: Uuid,
        payload: &StartKeywordChatRequest,
    ) -> Result<KeywordCategoryChatRequestDto, AppError> {
        info!("========================================");
        info!("[KeywordChat] === NEW CHAT REQUEST ===");
        info!("========================================");
        info!("[KeywordChat] User ID: {}", user_id);
        info!("[KeywordChat] Keyword ID: {:?}", payload.keyword_id);
        info!(
            "[KeywordChat] Store Category ID: {:?}",
            payload.store_category_id
        );
        info!(
            "[KeywordChat] Message: {}",
            payload.message_text.chars().take(100).collect::<String>()
        );

        if payload.keyword_id.is_none() && payload.store_category_id.is_none() {
            error!("[KeywordChat] ERROR: Neither keyword_id nor store_category_id provided");
            return Err(AppError::BadRequestError(
                "Either keyword_id or store_category_id must be provided".to_string(),
            ));
        }

        // Log keyword details if provided
        if let Some(keyword_id) = payload.keyword_id {
            if let Ok(Some(keyword)) =
                sqlx::query_as::<_, Keyword>("SELECT * FROM keywords WHERE id = $1")
                    .bind(keyword_id)
                    .fetch_optional(&self.db)
                    .await
            {
                info!(
                    "[KeywordChat] Keyword found: name='{}', is_active={}",
                    keyword.name, keyword.is_active
                );
            } else {
                warn!(
                    "[KeywordChat] WARNING: Keyword {} not found in database!",
                    keyword_id
                );
            }
        }

        // Expiry set to 10 minutes from now
        let expires_at = Utc::now() + Duration::minutes(10);
        info!("[KeywordChat] Request will expire at: {}", expires_at);

        // Insert request
        info!("[KeywordChat] Inserting request into keyword_category_chat_requests table...");
        let request: KeywordCategoryChatRequest = sqlx::query_as(
            r#"
            INSERT INTO keyword_category_chat_requests (
                user_id,
                keyword_id,
                store_category_id,
                initial_message_text,
                status,
                expires_at
            )
            VALUES ($1, $2, $3, $4, 'pending', $5)
            RETURNING *
            "#,
        )
        .bind(user_id)
        .bind(payload.keyword_id)
        .bind(payload.store_category_id)
        .bind(&payload.message_text)
        .bind(expires_at)
        .fetch_one(&self.db)
        .await?;

        // Also insert the first message into the messages table
        sqlx::query(
            r#"
            INSERT INTO keyword_category_chat_request_messages (request_id, message_text, created_at)
            VALUES ($1, $2, $3)
            "#,
        )
        .bind(request.id)
        .bind(&payload.message_text)
        .bind(request.created_at)
        .execute(&self.db)
        .await?;

        info!(
            "[KeywordChat] ✓ Request created in DB with ID: {}",
            request.id
        );

        // Select candidate stores and insert top 10 targets
        info!("[KeywordChat] Now selecting candidate vendors...");
        let candidates = self
            .select_and_save_top_candidates(&request, payload)
            .await?;

        info!("----------------------------------------");
        info!(
            "[KeywordChat] SUMMARY: Request {} created for user {} with {} vendor targets",
            request.id,
            user_id,
            candidates.len()
        );
        if candidates.is_empty() {
            error!("[KeywordChat] ⚠️  NO VENDORS FOUND for this request!");
        } else {
            info!("[KeywordChat] ✓ Vendors will be notified");
        }
        info!("========================================");

        // Enrich DTO with keyword info (name + image) for display
        let mut dto = KeywordCategoryChatRequestDto::from(request);

        if let Some(keyword_id) = dto.keyword_id {
            if let Ok(Some(keyword)) = sqlx::query_as::<_, Keyword>(
                "SELECT * FROM keywords WHERE id = $1 AND is_active = true",
            )
            .bind(keyword_id)
            .fetch_optional(&self.db)
            .await
            {
                dto.keyword_name = Some(keyword.name);
                dto.keyword_image_url = keyword.image_url;
            }
        }

        Ok(dto)
    }

    /// Internal: select candidate stores from keyword/category mappings,
    /// compute scores, persist them as targets, and return the in-memory list.
    async fn select_and_save_top_candidates(
        &self,
        request: &KeywordCategoryChatRequest,
        _payload: &StartKeywordChatRequest,
    ) -> Result<Vec<KeywordCategoryChatRequestTarget>, AppError> {
        // Fetch candidate stores using multiple sources:
        // 1. PRIMARY: Typesense product search (same as GET /v1/keywords/{id} endpoint)
        // 2. FALLBACK: keyword_stores table (for manual assignments)
        let mut stores: Vec<Uuid> = Vec::new();

        if let Some(keyword_id) = request.keyword_id {
            info!(
                "[KeywordChat] Looking up stores for keyword_id: {}",
                keyword_id
            );

            // Get keyword name first for Typesense search
            let keyword: Option<Keyword> =
                sqlx::query_as("SELECT * FROM keywords WHERE id = $1 AND is_active = true")
                    .bind(keyword_id)
                    .fetch_optional(&self.db)
                    .await?;

            if let Some(kw) = keyword {
                info!("[KeywordChat] Keyword name: '{}'", kw.name);

                // 1. PRIMARY: Search Typesense for products matching keyword name
                let typesense_stores = self.search_stores_via_typesense(&kw.name).await?;
                info!(
                    "[KeywordChat] Typesense returned {} store(s)",
                    typesense_stores.len()
                );
                for (i, store_id) in typesense_stores.iter().enumerate() {
                    info!(
                        "[KeywordChat]   Typesense Store #{}: store_id={}",
                        i + 1,
                        store_id
                    );
                }
                stores.extend(typesense_stores);
            } else {
                warn!(
                    "[KeywordChat] Keyword {} not found or inactive, skipping Typesense search",
                    keyword_id
                );
            }

            // 2. FALLBACK/MERGE: Also check keyword_stores table for manual assignments
            let keyword_stores: Vec<KeywordStore> = sqlx::query_as(
                r#"
                SELECT
                    id,
                    keyword_id,
                    store_id,
                    relevance_score::float8 as relevance_score,
                    assignment_type,
                    assigned_by,
                    created_at,
                    updated_at
                FROM keyword_stores
                WHERE keyword_id = $1
                "#,
            )
            .bind(keyword_id)
            .fetch_all(&self.db)
            .await?;

            if !keyword_stores.is_empty() {
                info!(
                    "[KeywordChat] Also found {} store(s) in keyword_stores table (manual assignments)",
                    keyword_stores.len()
                );
                for (i, ks) in keyword_stores.iter().enumerate() {
                    info!(
                        "[KeywordChat]   DB Store #{}: store_id={}",
                        i + 1,
                        ks.store_id
                    );
                }
                stores.extend(keyword_stores.into_iter().map(|ks| ks.store_id));
            }
        }

        // Pure category-based requests: use store_category_assignments to find all stores
        // that belong to this system category.
        if request.keyword_id.is_none() {
            if let Some(category_id) = request.store_category_id {
                info!(
                    "[KeywordChat] Looking up stores for category_id: {}",
                    category_id
                );

                let category_stores: Vec<Uuid> = sqlx::query_scalar(
                    r#"
                    SELECT DISTINCT sca.store_id
                    FROM store_category_assignments sca
                    JOIN stores s ON s.id = sca.store_id
                    WHERE sca.category_id = $1
                      AND sca.category_type = 'system'
                      AND s.status = 'active'
                      AND s.is_hidden = false
                    "#,
                )
                .bind(category_id)
                .fetch_all(&self.db)
                .await
                .unwrap_or_else(|e| {
                    error!(
                        "[KeywordChat] Failed to load stores for category {}: {}",
                        category_id, e
                    );
                    Vec::new()
                });

                info!(
                    "[KeywordChat] Found {} store(s) in category {}",
                    category_stores.len(),
                    category_id
                );

                for (i, store_id) in category_stores.iter().enumerate() {
                    info!("[KeywordChat]   Store #{}: store_id={}", i + 1, store_id);
                }

                stores.extend(category_stores.into_iter());
            }
        }

        // Deduplicate candidate stores
        stores.sort();
        stores.dedup();

        info!(
            "[KeywordChat] Total unique candidate stores (before filtering): {}",
            stores.len()
        );

        if stores.is_empty() {
            // No candidates – keep request pending but with no targets.
            error!(
                "[KeywordChat] ⚠️  No candidate stores found for request {}",
                request.id
            );
            error!("[KeywordChat] This means NO vendors will be notified!");
            return Ok(Vec::new());
        }

        // Fetch store names for better logging
        #[derive(sqlx::FromRow)]
        struct StoreInfo {
            id: Uuid,
            name: String,
            owner_id: Uuid,
        }

        let store_infos: Vec<StoreInfo> =
            sqlx::query_as("SELECT id, name, owner_id FROM stores WHERE id = ANY($1)")
                .bind(&stores)
                .fetch_all(&self.db)
                .await
                .unwrap_or_default();

        let store_info_map: std::collections::HashMap<Uuid, StoreInfo> =
            store_infos.into_iter().map(|s| (s.id, s)).collect();

        // Filter out stores owned by the requesting user (can't request from yourself!)
        let original_count = stores.len();
        stores.retain(|store_id| {
            if let Some(store_info) = store_info_map.get(store_id) {
                if store_info.owner_id == request.user_id {
                    info!(
                        "[KeywordChat] Excluding store '{}' ({}) - owned by requesting user",
                        store_info.name, store_id
                    );
                    return false;
                }
            }
            true
        });

        if stores.len() < original_count {
            info!(
                "[KeywordChat] Filtered out {} store(s) owned by the requesting user",
                original_count - stores.len()
            );
        }

        info!(
            "[KeywordChat] Total unique candidate stores (after filtering): {}",
            stores.len()
        );

        if stores.is_empty() {
            error!("[KeywordChat] ⚠️  No candidate stores remaining after filtering own stores");
            error!("[KeywordChat] This means NO vendors will be notified!");
            return Ok(Vec::new());
        }

        info!("[KeywordChat] Candidate store details:");
        for store_id in &stores {
            if let Some(info) = store_info_map.get(store_id) {
                info!(
                    "[KeywordChat]   - {} (id={}, owner_id={})",
                    info.name, info.id, info.owner_id
                );
            } else {
                info!("[KeywordChat]   - Unknown store (id={})", store_id);
            }
        }

        info!("[KeywordChat] Checking online status for each store...");
        let online_rows: Vec<StoreOnlineRow> = sqlx::query_as(
            r#"
            SELECT
                stm.store_id,
                COALESCE(
                    MAX(CASE WHEN tms.is_online = true AND COALESCE(tms.is_available_for_chats, true) = true THEN 1 ELSE 0 END),
                    0
                ) = 1 AS is_online
            FROM store_team_members stm
            LEFT JOIN team_member_status tms
              ON tms.user_id = stm.user_id
             AND tms.store_id = stm.store_id
            WHERE stm.store_id = ANY($1)
              AND stm.invitation_token IS NULL
            GROUP BY stm.store_id
            "#,
        )
        .bind(&stores)
        .fetch_all(&self.db)
        .await
        .unwrap_or_else(|e| {
            error!(
                "[KeywordChat] Failed to load team_member_status for ranking: {}",
                e
            );
            Vec::new()
        });

        let mut online_map: HashMap<Uuid, bool> = HashMap::new();
        for row in &online_rows {
            online_map.insert(row.store_id, row.is_online);
            let store_name = store_info_map
                .get(&row.store_id)
                .map(|s| s.name.as_str())
                .unwrap_or("Unknown");
            info!(
                "[KeywordChat]   {} ({}): online={}",
                store_name, row.store_id, row.is_online
            );
        }

        info!("[KeywordChat] Fetching ratings for stores...");
        let rating_rows: Vec<RatingRow> = sqlx::query_as(
            r#"
            SELECT store_id, AVG(rating)::float8 AS avg_rating
            FROM store_ratings
            WHERE store_id = ANY($1)
            GROUP BY store_id
            "#,
        )
        .bind(&stores)
        .fetch_all(&self.db)
        .await
        .unwrap_or_else(|e| {
            error!(
                "[KeywordChat] Failed to load store ratings for ranking: {}",
                e
            );
            Vec::new()
        });

        let mut rating_map: HashMap<Uuid, f64> = HashMap::new();
        for row in rating_rows {
            if let Some(r) = row.avg_rating {
                rating_map.insert(row.store_id, r);
            }
        }

        info!(
            "[KeywordChat] Computing scores for {} candidates...",
            stores.len()
        );
        let mut candidate_scores: Vec<CandidateScore> = Vec::new();

        for store_id in &stores {
            let avg_rating = rating_map.get(store_id).copied();
            // Response time metrics are not yet tracked; keep as None for now.
            let avg_response_time_hours: Option<f64> = None;
            let is_online = *online_map.get(store_id).unwrap_or(&false);

            let score = self.compute_score(avg_rating, avg_response_time_hours, is_online);

            let store_name = store_info_map
                .get(store_id)
                .map(|s| s.name.as_str())
                .unwrap_or("Unknown");
            info!(
                "[KeywordChat]   {} ({}): rating={:.2}, online={}, score={:.4}",
                store_name,
                store_id,
                avg_rating.unwrap_or(0.0),
                is_online,
                score
            );

            candidate_scores.push(CandidateScore {
                store_id: *store_id,
                score,
            });
        }

        // Sort by score descending and take top 10
        candidate_scores.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        candidate_scores.truncate(10);

        info!(
            "[KeywordChat] Top {} vendors selected (max 10):",
            candidate_scores.len()
        );
        for (rank, candidate) in candidate_scores.iter().enumerate() {
            let store_name = store_info_map
                .get(&candidate.store_id)
                .map(|s| s.name.as_str())
                .unwrap_or("Unknown");
            info!(
                "[KeywordChat]   #{}: {} (id={}, score={:.4})",
                rank + 1,
                store_name,
                candidate.store_id,
                candidate.score
            );
        }

        // Persist targets
        info!("[KeywordChat] Saving targets to keyword_category_chat_request_targets table...");
        let mut saved_targets = Vec::new();

        for (i, candidate) in candidate_scores.iter().enumerate() {
            let target: KeywordCategoryChatRequestTarget = sqlx::query_as(
                r#"
                INSERT INTO keyword_category_chat_request_targets (
                    request_id,
                    store_id,
                    score
                )
                VALUES ($1, $2, $3)
                RETURNING *
                "#,
            )
            .bind(request.id)
            .bind(candidate.store_id)
            .bind(candidate.score)
            .fetch_one(&self.db)
            .await?;

            let store_name = store_info_map
                .get(&candidate.store_id)
                .map(|s| s.name.as_str())
                .unwrap_or("Unknown");
            let owner_id = store_info_map
                .get(&candidate.store_id)
                .map(|s| s.owner_id.to_string())
                .unwrap_or_else(|| "Unknown".to_string());

            info!(
                "[KeywordChat]   ✓ Target #{} saved: store='{}', store_id={}, owner_id={}, target_id={}",
                i + 1,
                store_name,
                candidate.store_id,
                owner_id,
                target.id
            );

            saved_targets.push(target);
        }

        info!(
            "[KeywordChat] ✓ {} vendor targets saved to database",
            saved_targets.len()
        );

        // Log the store owner user IDs who should receive notifications
        info!("[KeywordChat] Store owners who should be notified:");
        for target in &saved_targets {
            if let Some(info) = store_info_map.get(&target.store_id) {
                info!(
                    "[KeywordChat]   → User {} (owner of store '{}')",
                    info.owner_id, info.name
                );
            }
        }

        Ok(saved_targets)
    }

    /// List pending (non-expired) requests created by a given user.
    /// Excludes expired and already-assigned requests.
    pub async fn list_user_requests(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<KeywordCategoryChatRequestDto>, AppError> {
        let rows: Vec<KeywordCategoryChatRequest> = sqlx::query_as(
            r#"
            SELECT *
            FROM keyword_category_chat_requests
            WHERE user_id = $1
              AND status = 'pending'
              AND expires_at > NOW()
            ORDER BY created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        let mut dtos: Vec<KeywordCategoryChatRequestDto> = rows
            .into_iter()
            .map(KeywordCategoryChatRequestDto::from)
            .collect();

        // Optionally, enrich keyword display info for all rows
        let keyword_ids: Vec<Uuid> = dtos.iter().filter_map(|d| d.keyword_id).collect();

        if !keyword_ids.is_empty() {
            let keywords: Vec<Keyword> =
                sqlx::query_as("SELECT * FROM keywords WHERE id = ANY($1)")
                    .bind(&keyword_ids)
                    .fetch_all(&self.db)
                    .await
                    .unwrap_or_default();

            use std::collections::HashMap;
            let keyword_map: HashMap<Uuid, Keyword> =
                keywords.into_iter().map(|k| (k.id, k)).collect();

            for dto in &mut dtos {
                if let Some(kid) = dto.keyword_id {
                    if let Some(k) = keyword_map.get(&kid) {
                        dto.keyword_name = Some(k.name.clone());
                        dto.keyword_image_url = k.image_url.clone();
                    }
                }
            }
        }

        Ok(dtos)
    }

    /// Vendor-side: list pending keyword/category requests that target any store
    /// where this user is the owner or a team member.
    /// Returns one DTO per request, with target_store_id populated to indicate
    /// which store this request targets.
    pub async fn list_store_requests_for_user(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<KeywordCategoryChatRequestDto>, AppError> {
        // Determine all stores owned by or where the user is a team member
        #[derive(sqlx::FromRow)]
        struct StoreRow {
            store_id: Uuid,
        }

        let stores: Vec<StoreRow> = sqlx::query_as(
            r#"
            SELECT DISTINCT s.id AS store_id
            FROM stores s
            LEFT JOIN store_team_members stm
              ON stm.store_id = s.id
            WHERE (s.owner_id = $1 OR stm.user_id = $1)
              AND s.status = 'active'
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        if stores.is_empty() {
            return Ok(Vec::new());
        }

        let store_ids: Vec<Uuid> = stores.into_iter().map(|s| s.store_id).collect();

        // Fetch requests with their target store_id for this user's stores
        #[derive(sqlx::FromRow)]
        struct RequestWithTarget {
            // All KeywordCategoryChatRequest fields
            id: Uuid,
            user_id: Uuid,
            keyword_id: Option<Uuid>,
            store_category_id: Option<i32>,
            initial_message_text: String,
            status: String,
            expires_at: chrono::DateTime<chrono::Utc>,
            created_at: chrono::DateTime<chrono::Utc>,
            updated_at: chrono::DateTime<chrono::Utc>,
            assigned_store_id: Option<Uuid>,
            conversation_id: Option<Uuid>,
            // Target store_id
            target_store_id: Uuid,
        }

        let rows: Vec<RequestWithTarget> = sqlx::query_as(
            r#"
            SELECT DISTINCT
                kcr.id,
                kcr.user_id,
                kcr.keyword_id,
                kcr.store_category_id,
                kcr.initial_message_text,
                kcr.status,
                kcr.expires_at,
                kcr.created_at,
                kcr.updated_at,
                kcr.assigned_store_id,
                kcr.conversation_id,
                t.store_id AS target_store_id
            FROM keyword_category_chat_requests kcr
            JOIN keyword_category_chat_request_targets t
              ON t.request_id = kcr.id
            WHERE kcr.status = 'pending'
              AND t.response_status = 'pending'
              AND t.store_id = ANY($1)
              AND kcr.expires_at > NOW()
            ORDER BY kcr.created_at DESC
            "#,
        )
        .bind(&store_ids)
        .fetch_all(&self.db)
        .await?;

        let mut dtos: Vec<KeywordCategoryChatRequestDto> = rows
            .into_iter()
            .map(|row| KeywordCategoryChatRequestDto {
                id: row.id,
                status: KeywordCategoryChatRequestStatus::from(row.status.as_str()),
                user_id: row.user_id,
                keyword_id: row.keyword_id,
                store_category_id: row.store_category_id,
                initial_message_text: row.initial_message_text,
                expires_at: row.expires_at,
                created_at: row.created_at,
                updated_at: row.updated_at,
                assigned_store_id: row.assigned_store_id,
                conversation_id: row.conversation_id,
                keyword_name: None,
                keyword_image_url: None,
                target_store_id: Some(row.target_store_id),
            })
            .collect();

        // Enrich keyword display info
        let keyword_ids: Vec<Uuid> = dtos.iter().filter_map(|d| d.keyword_id).collect();

        if !keyword_ids.is_empty() {
            let keywords: Vec<Keyword> =
                sqlx::query_as("SELECT * FROM keywords WHERE id = ANY($1)")
                    .bind(&keyword_ids)
                    .fetch_all(&self.db)
                    .await
                    .unwrap_or_default();

            use std::collections::HashMap;
            let keyword_map: HashMap<Uuid, Keyword> =
                keywords.into_iter().map(|k| (k.id, k)).collect();

            for dto in &mut dtos {
                if let Some(kid) = dto.keyword_id {
                    if let Some(k) = keyword_map.get(&kid) {
                        dto.keyword_name = Some(k.name.clone());
                        dto.keyword_image_url = k.image_url.clone();
                    }
                }
            }
        }

        Ok(dtos)
    }

    /// Vendor accepts a request and sends the first message, if still pending.
    ///
    /// This method:
    /// - Ensures the request is still pending and not expired
    /// - Ensures the store is one of the notified targets
    /// - Marks the request as assigned and its target as accepted
    /// - Creates a conversation + first message via ChatService
    /// - Stores the resulting conversation_id back on the request
    pub async fn accept_request_and_send_message(
        &self,
        request_id: Uuid,
        store_id: Uuid,
        vendor_user_id: Uuid,
        message_text: String,
        chat_service: &ChatService,
    ) -> Result<
        (
            KeywordCategoryChatRequestDto,
            crate::models::chat::MessageDto,
        ),
        AppError,
    > {
        // Atomically try to mark the request as assigned to this store,
        // but only if it is still pending, not expired, and this store
        // was one of the pending targets.
        let updated_request: Option<KeywordCategoryChatRequest> = sqlx::query_as(
            r#"
            UPDATE keyword_category_chat_requests kcr
            SET status = 'assigned',
                assigned_store_id = $2,
                updated_at = NOW()
            WHERE kcr.id = $1
              AND kcr.status = 'pending'
              AND kcr.expires_at > NOW()
              AND EXISTS (
                  SELECT 1
                  FROM keyword_category_chat_request_targets t
                  WHERE t.request_id = kcr.id
                    AND t.store_id = $2
                    AND t.response_status = 'pending'
              )
            RETURNING *
            "#,
        )
        .bind(request_id)
        .bind(store_id)
        .fetch_optional(&self.db)
        .await?;

        let mut request = match updated_request {
            Some(req) => req,
            None => {
                return Err(AppError::BadRequestError(
                    "Request is no longer available or this store is not eligible".to_string(),
                ))
            }
        };

        // Mark this target as accepted and others as expired for this request.
        // It's possible that this runs concurrently with other updates, but only
        // one store will have successfully changed the request status above.
        sqlx::query(
            r#"
            UPDATE keyword_category_chat_request_targets
            SET response_status = CASE WHEN store_id = $2 THEN 'accepted' ELSE 'expired' END,
                responded_at = CASE WHEN store_id = $2 THEN NOW() ELSE responded_at END
            WHERE request_id = $1
            "#,
        )
        .bind(request.id)
        .bind(store_id)
        .execute(&self.db)
        .await?;

        // Now create the actual chat conversation + first message.
        // Vendor is the sender, customer is the recipient.
        // Use the source-aware method to track that this came from a keyword request
        let send_req = crate::models::chat::SendMessageRequest {
            conversation_id: None,
            group_conversation_id: None,
            recipient_id: Some(request.user_id),
            store_id: Some(store_id),
            keyword_id: None,
            store_category_id: None,
            message_type: Some(crate::models::chat::MessageType::Text.as_str().to_string()),
            cart: None,
            custom_event_type: None,
            custom_payload: None,
            message_text: message_text.clone(),
        };

        // Build source metadata for tracking
        let source_metadata = if let Some(keyword_id) = request.keyword_id {
            // Fetch keyword name for better context
            let keyword_name: Option<String> =
                sqlx::query_scalar("SELECT name FROM keywords WHERE id = $1")
                    .bind(keyword_id)
                    .fetch_optional(&self.db)
                    .await?;

            Some(SourceMetadata::new().with_keyword(
                keyword_id,
                keyword_name.unwrap_or_else(|| "Unknown Keyword".to_string()),
            ))
        } else if let Some(category_id) = request.store_category_id {
            // Fetch category name for better context
            let category_name: Option<String> =
                sqlx::query_scalar("SELECT name FROM store_categories WHERE id = $1")
                    .bind(category_id)
                    .fetch_optional(&self.db)
                    .await?;

            Some(SourceMetadata::new().with_category(
                category_id,
                category_name.unwrap_or_else(|| "Unknown Category".to_string()),
            ))
        } else {
            None
        };

        // Determine source type based on request
        let source = if request.keyword_id.is_some() {
            ConversationSource::Keyword
        } else if request.store_category_id.is_some() {
            ConversationSource::Category
        } else {
            ConversationSource::StoreDirect
        };

        let message = chat_service
            .send_text_message_with_source(vendor_user_id, &send_req, source, source_metadata)
            .await?;

        // Link conversation back to the request and mark as assigned
        request.conversation_id = message.conversation_id;
        request.assigned_store_id = Some(store_id);
        request.status = KeywordCategoryChatRequestStatus::Assigned
            .as_str()
            .to_string();

        let updated_request: KeywordCategoryChatRequest = sqlx::query_as(
            r#"
            UPDATE keyword_category_chat_requests
            SET status = $2,
                assigned_store_id = $3,
                conversation_id = $4,
                updated_at = NOW()
            WHERE id = $1
            RETURNING *
            "#,
        )
        .bind(request.id)
        .bind(&request.status)
        .bind(request.assigned_store_id)
        .bind(request.conversation_id)
        .fetch_one(&self.db)
        .await?;

        let dto = KeywordCategoryChatRequestDto::from(updated_request);

        Ok((dto, message))
    }

    /// List pending keyword/category requests for a specific store.
    pub async fn list_store_requests(
        &self,
        store_id: Uuid,
    ) -> Result<Vec<KeywordCategoryChatRequestDto>, AppError> {
        let rows: Vec<KeywordCategoryChatRequest> = sqlx::query_as(
            r#"
            SELECT DISTINCT kcr.*
            FROM keyword_category_chat_requests kcr
            JOIN keyword_category_chat_request_targets t
              ON t.request_id = kcr.id
            WHERE kcr.status = 'pending'
              AND t.response_status = 'pending'
              AND t.store_id = $1
              AND kcr.expires_at > NOW()
            ORDER BY kcr.created_at DESC
            "#,
        )
        .bind(store_id)
        .fetch_all(&self.db)
        .await?;

        let mut dtos: Vec<KeywordCategoryChatRequestDto> = rows
            .into_iter()
            .map(KeywordCategoryChatRequestDto::from)
            .collect();

        // Enrich keyword display info
        let keyword_ids: Vec<Uuid> = dtos.iter().filter_map(|d| d.keyword_id).collect();

        if !keyword_ids.is_empty() {
            let keywords: Vec<Keyword> =
                sqlx::query_as("SELECT * FROM keywords WHERE id = ANY($1)")
                    .bind(&keyword_ids)
                    .fetch_all(&self.db)
                    .await
                    .unwrap_or_default();

            use std::collections::HashMap;
            let keyword_map: HashMap<Uuid, Keyword> =
                keywords.into_iter().map(|k| (k.id, k)).collect();

            for dto in &mut dtos {
                if let Some(kid) = dto.keyword_id {
                    if let Some(k) = keyword_map.get(&kid) {
                        dto.keyword_name = Some(k.name.clone());
                        dto.keyword_image_url = k.image_url.clone();
                    }
                }
            }
        }

        Ok(dtos)
    }

    /// Vendor declines a keyword/category chat request.
    pub async fn decline_request(&self, request_id: Uuid, store_id: Uuid) -> Result<(), AppError> {
        // Mark this target as expired (declined)
        // Note: The constraint only allows 'pending', 'accepted', 'expired'
        let result = sqlx::query(
            r#"
            UPDATE keyword_category_chat_request_targets
            SET response_status = 'expired',
                responded_at = NOW()
            WHERE request_id = $1
              AND store_id = $2
              AND response_status = 'pending'
            "#,
        )
        .bind(request_id)
        .bind(store_id)
        .execute(&self.db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::BadRequestError(
                "Request not found or already responded to".to_string(),
            ));
        }

        info!(
            "[KeywordChat] Store {} declined request {}",
            store_id, request_id
        );

        Ok(())
    }
}

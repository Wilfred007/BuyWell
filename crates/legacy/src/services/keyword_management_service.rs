use crate::errors::AppError;
use crate::models::keyword::{
    keyword::{
        Keyword, KeywordBriefResponse, KeywordCreateRequest, KeywordDetailQuery,
        KeywordDetailResponse, KeywordListResponse, KeywordPagination, KeywordProductStoreInfo,
        KeywordResponse, KeywordSearchQuery, KeywordUpdateRequest, PaginationInfo,
    },
    keyword_store::{
        KeywordStore, KeywordStoreAssignRequest, KeywordStoreResponse, StoreKeywordListResponse,
    },
};
use crate::services::typesense_service::TypesenseService;
use bigdecimal::{BigDecimal, FromPrimitive};
use chrono::Utc;
use num_traits::ToPrimitive;
use sqlx::{PgPool, Row};
use tracing::{error, info, warn};
use uuid::Uuid;

/// Scale a Typesense `text_match` into the 0.0..=1.0 that
/// `keyword_stores.relevance_score` and `keyword_products.relevance_score`
/// accept (`DECIMAL(3,2)` with a CHECK constraint).
///
/// # Why not clamp
///
/// This previously read `raw.min(1.0).max(0.0)`. Typesense `text_match` is a
/// packed int64 in the order of 10^18, so **every** score clamped to exactly
/// 1.0: a barely-relevant match and a perfect one were stored identically. That
/// made `ORDER BY relevance_score DESC` a no-op and left no way to apply a
/// relevance threshold afterwards, because the information had already been
/// thrown away on write.
///
/// Dividing by the best score in the same search keeps the ordering and lands
/// in range. `best` is the first hit of the first page, since both searches sort
/// `_text_match:desc`.
fn normalise_text_match(raw: f64, best: Option<f64>) -> f64 {
    match best {
        // A non-finite or non-positive best score means we cannot say anything
        // about relative relevance; record the floor rather than inventing a
        // ranking.
        Some(best) if best.is_finite() && best > 0.0 && raw.is_finite() => {
            (raw / best).clamp(0.0, 1.0)
        }
        _ => 0.0,
    }
}

#[derive(Clone)]
pub struct KeywordManagementService {
    pool: PgPool,
    typesense_service: Option<TypesenseService>,
}

#[derive(Debug)]
pub struct AutoLinkResult {
    pub stores_assigned: i32,
    pub stores_updated: i32,
    pub products_assigned: i32,
    pub products_updated: i32,
    pub services_available: i32,
}

#[derive(Debug)]
pub struct AllKeywordsAutoLinkResult {
    pub keywords_processed: usize,
    pub successful: usize,
    pub failed: usize,
    pub total_stores_assigned: i32,
    pub total_stores_updated: i32,
    pub total_products_assigned: i32,
    pub total_products_updated: i32,
}

impl KeywordManagementService {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            typesense_service: None,
        }
    }

    pub fn new_with_typesense(pool: PgPool, typesense_service: TypesenseService) -> Self {
        Self {
            pool,
            typesense_service: Some(typesense_service),
        }
    }

    /// Calculate distance between two points using Haversine formula
    fn calculate_distance_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
        const EARTH_RADIUS_KM: f64 = 6371.0;

        let lat1_rad = lat1.to_radians();
        let lat2_rad = lat2.to_radians();
        let delta_lat = (lat2 - lat1).to_radians();
        let delta_lng = (lng2 - lng1).to_radians();

        let a = (delta_lat / 2.0).sin().powi(2)
            + lat1_rad.cos() * lat2_rad.cos() * (delta_lng / 2.0).sin().powi(2);
        let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());

        EARTH_RADIUS_KM * c
    }

    // KEYWORD CRUD OPERATIONS

    pub async fn create_keyword(
        &self,
        request: KeywordCreateRequest,
        created_by: Uuid,
    ) -> Result<KeywordResponse, AppError> {
        let keyword_id = Uuid::new_v4();

        let keyword = sqlx::query_as::<_, Keyword>(
            r#"
            INSERT INTO keywords (id, name, description, store_category_id, icon, image_url, is_active)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at
            "#,
        )
        .bind(keyword_id)
        .bind(&request.name)
        .bind(&request.description)
        .bind(request.store_category_id)
        .bind(&request.icon)
        .bind(&request.image_url)
        .bind(true)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to create keyword: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Created keyword: {} with ID: {}", keyword.name, keyword.id);

        // Get category name by joining with store_category_mappings
        let category_name = sqlx::query_scalar::<_, String>(
            "SELECT name FROM store_category_mappings WHERE id = $1",
        )
        .bind(keyword.store_category_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to get category name: {}", e);
            AppError::DatabaseError(e.to_string())
        })?
        .unwrap_or_else(|| "Unknown".to_string());

        // If auto_link is enabled, trigger automatic linking
        if request.auto_link.unwrap_or(false) {
            if let Err(e) = self
                .auto_link_keyword_to_stores_and_products(keyword.id)
                .await
            {
                warn!("Failed to auto-link keyword {}: {}", keyword.id, e);
            }
        }

        // Calculate total_stores and total_products
        let total_stores = self.get_keyword_store_count(keyword.id).await?;
        let total_products = self.get_keyword_product_count(keyword.id).await?;
        let popularity_score = self.calculate_keyword_popularity_score(keyword.id).await?;

        Ok(KeywordResponse {
            id: keyword.id,
            name: keyword.name,
            description: keyword.description,
            image_url: keyword.image_url,
            icon: keyword.icon,
            store_category_id: keyword.store_category_id,
            category_name,
            is_active: keyword.is_active,
            total_stores,
            total_products,
            popularity_score,
            created_at: keyword.created_at,
            updated_at: keyword.updated_at,
        })
    }

    pub async fn get_keyword_by_id(
        &self,
        keyword_id: Uuid,
    ) -> Result<Option<KeywordResponse>, AppError> {
        let keyword = sqlx::query_as::<_, Keyword>(
            "SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1 AND is_active = true",
        )
        .bind(keyword_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to get keyword by ID: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if let Some(kw) = keyword {
            // Get category name
            let category_name = sqlx::query_scalar::<_, String>(
                "SELECT name FROM store_category_mappings WHERE id = $1",
            )
            .bind(kw.store_category_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| {
                error!("Failed to get category name: {}", e);
                AppError::DatabaseError(e.to_string())
            })?
            .unwrap_or_else(|| "Unknown".to_string());

            Ok(Some(KeywordResponse {
                id: kw.id,
                name: kw.name,
                description: kw.description,
                image_url: kw.image_url,
                icon: kw.icon,
                store_category_id: kw.store_category_id,
                category_name,
                is_active: kw.is_active,
                total_stores: self.get_keyword_store_count(kw.id).await?,
                total_products: self.get_keyword_product_count(kw.id).await?,
                popularity_score: self.calculate_keyword_popularity_score(kw.id).await?,
                created_at: kw.created_at,
                updated_at: kw.updated_at,
            }))
        } else {
            Ok(None)
        }
    }

    /// Keyword detail retrieval using database
    pub async fn get_keyword_detail_optimized(
        &self,
        keyword_id: Uuid,
        query: KeywordDetailQuery,
    ) -> Result<Option<KeywordDetailResponse>, AppError> {
        // Get keyword basic info from database
        let keyword = sqlx::query_as::<_, Keyword>(
            "SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1",
        )
        .bind(keyword_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let keyword = match keyword {
            Some(k) => k,
            None => return Ok(None),
        };

        // Get aggregated data from database
        let total_products = self.get_keyword_product_count(keyword_id).await?;
        let total_reviews = self.get_keyword_review_count(keyword_id).await?;
        let popularity_score = self.calculate_keyword_popularity_score(keyword_id).await?;

        // Track keyword view for analytics in database
        if let Err(e) = self.track_keyword_view(keyword_id).await {
            warn!("Failed to track keyword view: {}", e);
            // Continue execution - tracking failure shouldn't break the API
        }

        // Get stores using database search (with geo-filtering if provided)
        let stores = if let (Some(lat), Some(lng)) = (query.lat, query.lng) {
            let radius_km = query.max_kilometer.unwrap_or(10.0); // Default to 10km if not specified
            self.get_keyword_stores_with_geo(
                keyword_id,
                lat,
                lng,
                radius_km,
                query.stores_limit.unwrap_or(10),
            )
            .await?
        } else {
            // Search stores without geo-filtering using PostgreSQL only
            self.get_keyword_stores_paginated_db(
                keyword_id,
                query.stores_page.unwrap_or(1),
                query.stores_limit.unwrap_or(10),
            )
            .await?
        };

        // For the keyword detail endpoint, total_stores should reflect
        // the number of stores actually returned in this response.
        let total_stores = stores.len() as i64;
        let stores_items_per_page = total_stores as i32;

        // Get products using database search (with geo-filtering if provided)
        let products = if let (Some(lat), Some(lng)) = (query.lat, query.lng) {
            let radius_km = query.max_kilometer.unwrap_or(10.0); // Default to 10km if not specified
            self.get_keyword_products_with_geo(
                keyword_id,
                lat,
                lng,
                radius_km,
                query.products_limit.unwrap_or(10),
            )
            .await?
        } else {
            self.get_keyword_products_paginated_db(
                keyword_id,
                query.products_page.unwrap_or(1),
                query.products_limit.unwrap_or(10),
            )
            .await?
        };

        // For reviews, we still need to query PostgreSQL as they're not in Typesense
        let reviews = self
            .get_keyword_reviews_paginated(
                keyword_id,
                query.reviews_page.unwrap_or(1),
                query.reviews_limit.unwrap_or(10),
            )
            .await?;

        // Get keyword analytics from database
        let analytics_result = self.get_keyword_analytics(keyword_id, Some(30)).await;

        if let Err(e) = &analytics_result {
            warn!("Failed to get keyword analytics: {}", e);
            // Continue execution - analytics failure shouldn't break the API
        }

        // Get category name
        let category_name = sqlx::query_scalar::<_, String>(
            "SELECT name FROM store_category_mappings WHERE id = $1",
        )
        .bind(keyword.store_category_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?
        .unwrap_or_else(|| "Unknown".to_string());

        // Get total services count
        let total_services = self.get_keyword_service_count(keyword_id).await?;

        // Build response using database data
        Ok(Some(KeywordDetailResponse {
            keyword: KeywordResponse {
                id: keyword_id,
                name: keyword.name.clone(),
                description: keyword.description.clone(),
                image_url: keyword.image_url.clone(),
                icon: keyword.icon.clone(),
                store_category_id: keyword.store_category_id,
                category_name,
                is_active: keyword.is_active,
                total_stores,
                total_products,
                popularity_score,
                created_at: keyword.created_at,
                updated_at: keyword.updated_at,
            },
            stores,
            products,
            reviews,
            total_stores,
            total_products,
            total_services,
            total_reviews,
            pagination: KeywordPagination {
                stores: PaginationInfo {
                    current_page: 1,
                    total_pages: 1,
                    total_items: total_stores,
                    items_per_page: stores_items_per_page,
                },
                products: PaginationInfo {
                    current_page: query.products_page.unwrap_or(1),
                    total_pages: ((total_products as f64)
                        / (query.products_limit.unwrap_or(10) as f64))
                        .ceil() as i32,
                    total_items: total_products,
                    items_per_page: query.products_limit.unwrap_or(10),
                },
                reviews: PaginationInfo {
                    current_page: query.reviews_page.unwrap_or(1),
                    total_pages: ((total_reviews as f64)
                        / (query.reviews_limit.unwrap_or(10) as f64))
                        .ceil() as i32,
                    total_items: total_reviews,
                    items_per_page: query.reviews_limit.unwrap_or(10),
                },
            },
        }))
    }

    /// Legacy keyword detail retrieval using PostgreSQL (fallback)

    pub async fn list_keywords(
        &self,
        query: KeywordSearchQuery,
    ) -> Result<KeywordListResponse, AppError> {
        let limit = query.limit;
        let offset = query.offset.unwrap_or(0);

        let mut query_builder = sqlx::QueryBuilder::new(
            "SELECT k.id, k.name, k.description, k.store_category_id, k.image_url, k.is_active, k.created_at, k.updated_at,
                    scm.name as category_name
             FROM keywords k
             INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
             WHERE "
        );

        // Add base condition
        query_builder.push("k.is_active = true");

        // Add search condition if provided
        if let Some(search) = &query.q {
            let search_pattern1 = format!("%{}%", search);
            let search_pattern2 = format!("%{}%", search);
            query_builder.push(" AND (k.name ILIKE ");
            query_builder.push_bind(search_pattern1);
            query_builder.push(" OR k.description ILIKE ");
            query_builder.push_bind(search_pattern2);
            query_builder.push(")");
        }

        // Add category filter if provided
        if let Some(category_id) = &query.category_id {
            query_builder.push(" AND k.store_category_id = ");
            query_builder.push_bind(*category_id);
        }

        // Add ordering
        query_builder.push(" ORDER BY k.name ASC");

        // Add pagination only if limit is specified
        if let Some(limit_val) = limit {
            query_builder.push(" LIMIT ");
            query_builder.push_bind(limit_val.min(100) as i64);
            query_builder.push(" OFFSET ");
            query_builder.push_bind(offset as i64);
        }

        let keywords = query_builder
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(|e| {
                error!("Failed to list keywords: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

        // First collect all keyword data
        let mut keyword_responses: Vec<KeywordBriefResponse> = keywords
            .into_iter()
            .map(|row| {
                let keyword_id: Uuid = row.get("id");
                KeywordBriefResponse {
                    id: keyword_id,
                    name: row.get("name"),
                    description: row.get("description"),
                    image_url: row.get("image_url"),
                    store_category_id: row.get("store_category_id"),
                    category_name: row.get("category_name"),
                    // Will be calculated below
                    total_stores: 0,
                    total_products: 0,
                    popularity_score: 0.0,
                }
            })
            .collect();

        // Calculate counts for all keywords
        for kw in &mut keyword_responses {
            kw.total_stores = self.get_keyword_store_count(kw.id).await?;
            kw.total_products = self.get_keyword_product_count(kw.id).await?;
            kw.popularity_score = self.calculate_keyword_popularity_score(kw.id).await?;
        }

        // Get categorized keywords for frontend
        let categorized_keywords = self.get_categorized_keywords().await?;

        Ok(KeywordListResponse {
            keywords: keyword_responses,
            categories: categorized_keywords,
        })
    }

    pub async fn update_keyword(
        &self,
        keyword_id: Uuid,
        request: KeywordUpdateRequest,
    ) -> Result<KeywordResponse, AppError> {
        let keyword = sqlx::query_as::<_, Keyword>(
            r#"
            UPDATE keywords 
            SET name = COALESCE($2, name),
                description = COALESCE($3, description),
                store_category_id = COALESCE($4, store_category_id),
                icon = COALESCE($5, icon),
                image_url = COALESCE($6, image_url),
                updated_at = NOW()
            WHERE id = $1 AND is_active = true
            RETURNING id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at
            "#,
        )
        .bind(keyword_id)
        .bind(&request.name)
        .bind(&request.description)
        .bind(&request.store_category_id)
        .bind(&request.icon)
        .bind(&request.image_url)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to update keyword: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Get category name
        let category_name = sqlx::query_scalar::<_, String>(
            "SELECT name FROM store_category_mappings WHERE id = $1",
        )
        .bind(keyword.store_category_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to get category name: {}", e);
            AppError::DatabaseError(e.to_string())
        })?
        .unwrap_or_else(|| "Unknown".to_string());

        info!("Updated keyword: {}", keyword_id);

        // Calculate total_stores and total_products
        let total_stores = self.get_keyword_store_count(keyword.id).await?;
        let total_products = self.get_keyword_product_count(keyword.id).await?;
        let popularity_score = self.calculate_keyword_popularity_score(keyword.id).await?;

        Ok(KeywordResponse {
            id: keyword.id,
            name: keyword.name,
            description: keyword.description,
            image_url: keyword.image_url,
            icon: keyword.icon,
            store_category_id: keyword.store_category_id,
            category_name,
            is_active: keyword.is_active,
            total_stores,
            total_products,
            popularity_score,
            created_at: keyword.created_at,
            updated_at: keyword.updated_at,
        })
    }

    pub async fn delete_keyword(&self, keyword_id: Uuid) -> Result<(), AppError> {
        let result = sqlx::query!(
            "UPDATE keywords SET is_active = false, updated_at = NOW() WHERE id = $1",
            keyword_id
        )
        .execute(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to delete keyword: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError("Keyword not found".to_string()));
        }

        // Update TypeSense - sync all affected stores
        if let Some(ref typesense) = self.typesense_service {
            // Get all stores that had this keyword and update their keywords in TypeSense
            let affected_stores = sqlx::query_scalar!(
                "SELECT DISTINCT store_id FROM keyword_stores WHERE keyword_id = $1",
                keyword_id
            )
            .fetch_all(&self.pool)
            .await
            .unwrap_or_default();
        }

        info!("Deleted keyword: {}", keyword_id);
        Ok(())
    }

    // KEYWORD-STORE OPERATIONS

    pub async fn assign_keyword_to_store(
        &self,
        keyword_id: Uuid,
        store_id: Uuid,
        request: KeywordStoreAssignRequest,
        assigned_by: Uuid,
    ) -> Result<KeywordStoreResponse, AppError> {
        let relevance_score = request.relevance_score.unwrap_or(0.5);

        let row = sqlx::query!(
            r#"
            INSERT INTO keyword_stores (id, keyword_id, store_id, relevance_score, assignment_type, assigned_by)
            VALUES ($1, $2, $3, $4, 'manual', $5)
            ON CONFLICT (keyword_id, store_id) 
            DO UPDATE SET 
                relevance_score = $4,
                assignment_type = 'manual',
                assigned_by = $5,
                updated_at = NOW()
            RETURNING id, keyword_id, store_id, relevance_score, assignment_type, assigned_by, created_at, updated_at
            "#,
            Uuid::new_v4(),
            keyword_id,
            store_id,
            BigDecimal::from_f64(relevance_score).unwrap_or_default(),
            assigned_by
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to assign keyword to store: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let keyword_store = KeywordStore {
            id: row.id,
            keyword_id: row.keyword_id,
            store_id: row.store_id,
            relevance_score: row.relevance_score.to_f64().unwrap_or(0.0),
            assignment_type: row.assignment_type,
            assigned_by: row.assigned_by,
            created_at: row.created_at,
            updated_at: row.updated_at,
        };

        info!("Assigned keyword {} to store {}", keyword_id, store_id);
        Ok(KeywordStoreResponse::from(keyword_store))
    }

    pub async fn remove_keyword_from_store(
        &self,
        keyword_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        let result = sqlx::query!(
            "DELETE FROM keyword_stores WHERE keyword_id = $1 AND store_id = $2",
            keyword_id,
            store_id
        )
        .execute(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to remove keyword from store: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFoundError(
                "Keyword-store assignment not found".to_string(),
            ));
        }

        info!("Removed keyword {} from store {}", keyword_id, store_id);
        Ok(())
    }

    pub async fn get_store_keywords(
        &self,
        store_id: Uuid,
    ) -> Result<StoreKeywordListResponse, AppError> {
        let keywords = sqlx::query(
            r#"
            SELECT 
                ks.keyword_id,
                k.name as keyword_name,
                scm.name as keyword_category_name,
                k.icon as keyword_icon,
                ks.relevance_score,
                ks.assignment_type,
                ks.assigned_by,
                ks.created_at
            FROM keyword_stores ks
            JOIN keywords k ON ks.keyword_id = k.id
            INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
            WHERE ks.store_id = $1 AND k.is_active = true
            ORDER BY ks.relevance_score DESC, k.name ASC
            "#,
        )
        .bind(store_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to get store keywords: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let keyword_infos: Vec<_> = keywords
            .into_iter()
            .map(
                |row| crate::models::keyword::keyword_store::StoreKeywordInfo {
                    keyword_id: row.get("keyword_id"),
                    keyword_name: row.get("keyword_name"),
                    keyword_category_name: row.get("keyword_category_name"),
                    keyword_icon: row.get("keyword_icon"),
                    relevance_score: row.try_get::<f64, _>("relevance_score").unwrap_or_else(
                        |_| {
                            // Try as BigDecimal if f64 fails
                            row.get::<BigDecimal, _>("relevance_score")
                                .to_string()
                                .parse::<f64>()
                                .unwrap_or(0.0)
                        },
                    ),
                    assignment_type: row.get("assignment_type"),
                    assigned_by: row.get("assigned_by"),
                    created_at: row.get("created_at"),
                },
            )
            .collect();

        let total_keywords = keyword_infos.len() as i64;

        Ok(StoreKeywordListResponse {
            store_id,
            keywords: keyword_infos,
            total_keywords,
        })
    }

    // ANALYTICS OPERATIONS

    pub async fn track_keyword_view(&self, keyword_id: Uuid) -> Result<(), AppError> {
        let today = Utc::now().date_naive();

        sqlx::query!(
            r#"
            INSERT INTO keyword_analytics (id, keyword_id, date, view_count, click_count, search_count, conversion_count)
            VALUES ($1, $2, $3, 1, 0, 0, 0)
            ON CONFLICT (keyword_id, date)
            DO UPDATE SET 
                view_count = keyword_analytics.view_count + 1,
                updated_at = NOW()
            "#,
            Uuid::new_v4(),
            keyword_id,
            today
        )
        .execute(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to track keyword view: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    pub async fn track_keyword_click(&self, keyword_id: Uuid) -> Result<(), AppError> {
        let today = Utc::now().date_naive();

        sqlx::query!(
            r#"
            INSERT INTO keyword_analytics (id, keyword_id, date, view_count, click_count, search_count, conversion_count)
            VALUES ($1, $2, $3, 0, 1, 0, 0)
            ON CONFLICT (keyword_id, date)
            DO UPDATE SET 
                click_count = keyword_analytics.click_count + 1,
                updated_at = NOW()
            "#,
            Uuid::new_v4(),
            keyword_id,
            today
        )
        .execute(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to track keyword click: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    pub async fn get_keyword_analytics(
        &self,
        keyword_id: Uuid,
        days: Option<i32>,
    ) -> Result<serde_json::Value, AppError> {
        let days = days.unwrap_or(30);

        let analytics = sqlx::query!(
            r#"
            SELECT 
                date,
                view_count,
                click_count,
                search_count,
                conversion_count
            FROM keyword_analytics 
            WHERE keyword_id = $1 AND date >= CURRENT_DATE - INTERVAL '1 day' * $2
            ORDER BY date DESC
            "#,
            keyword_id,
            days as f64
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let analytics_data: Vec<serde_json::Value> = analytics
            .iter()
            .map(|record| {
                serde_json::json!({
                    "date": record.date.to_string(),
                    "view_count": record.view_count,
                    "click_count": record.click_count,
                    "search_count": record.search_count,
                    "conversion_count": record.conversion_count
                })
            })
            .collect();

        let analytics_json = serde_json::json!({
            "analytics": analytics_data,
            "period_days": days
        });

        Ok(analytics_json)
    }

    pub async fn get_popular_keywords_from_search(
        &self,
        limit: usize,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordBriefResponse>, AppError> {
        let keywords = sqlx::query(
            r#"
            SELECT 
                k.id,
                k.name,
                k.description,
                k.image_url,
                k.store_category_id,
                k.is_active,
                k.created_at,
                k.updated_at,
                scm.name as category_name
            FROM keywords k
            INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
            WHERE k.is_active = true
            ORDER BY (
                SELECT COALESCE(SUM(ka.view_count), 0) + COALESCE(SUM(ka.click_count), 0) * 2 + COALESCE(SUM(ka.search_count), 0) * 1.5
                FROM keyword_analytics ka 
                WHERE ka.keyword_id = k.id 
                AND ka.date >= CURRENT_DATE - INTERVAL '30 days'
            ) DESC
            LIMIT $1
            "#,
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let mut responses = Vec::new();
        for row in keywords {
            let id: Uuid = row.get("id");
            let total_stores = self.get_keyword_store_count(id).await?;
            let total_products = self.get_keyword_product_count(id).await?;
            let popularity_score = self.calculate_keyword_popularity_score(id).await?;

            responses.push(crate::models::keyword::keyword::KeywordBriefResponse {
                id,
                name: row.get("name"),
                description: row.get("description"),
                image_url: row.get("image_url"),
                store_category_id: row.get("store_category_id"),
                category_name: row.get("category_name"),
                total_stores,
                total_products,
                popularity_score,
            });
        }

        Ok(responses)
    }

    pub async fn search_stores_by_keyword_geo(
        &self,
        keyword: &str,
        latitude: Option<f64>,  // Optional - if None, perform non-geo search
        longitude: Option<f64>, // Optional - if None, perform non-geo search
        radius_km: f64,
        limit: usize,
    ) -> Result<Vec<serde_json::Value>, AppError> {
        // TODO: Implement actual search logic
        // If lat/lng are provided, perform geo-aware search
        // If lat/lng are None, perform regular keyword search
        match (latitude, longitude) {
            (Some(lat), Some(lng)) => {
                info!("Geographic keyword store search for '{}' at ({}, {}) within {}km - returning empty results (to be implemented)", 
                      keyword, lat, lng, radius_km);
            }
            _ => {
                info!("Non-geographic keyword store search for '{}' - returning empty results (to be implemented)", keyword);
            }
        }
        Ok(vec![])
    }

    pub async fn search_products_by_keyword_geo(
        &self,
        keyword: &str,
        latitude: Option<f64>,  // Optional - if None, perform non-geo search
        longitude: Option<f64>, // Optional - if None, perform non-geo search
        radius_km: f64,
        limit: usize,
    ) -> Result<Vec<serde_json::Value>, AppError> {
        // TODO: Implement actual search logic
        // If lat/lng are provided, perform geo-aware search
        // If lat/lng are None, perform regular keyword search
        match (latitude, longitude) {
            (Some(lat), Some(lng)) => {
                info!("Geographic keyword product search for '{}' at ({}, {}) within {}km - returning empty results (to be implemented)", 
                      keyword, lat, lng, radius_km);
            }
            _ => {
                info!("Non-geographic keyword product search for '{}' - returning empty results (to be implemented)", keyword);
            }
        }
        Ok(vec![])
    }

    // HELPER METHODS

    async fn get_keyword_store_count(&self, keyword_id: Uuid) -> Result<i64, AppError> {
        // Counted from the same view the list is served from, so the number
        // shown beside a keyword cannot promise vendors the list will not show.
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM keyword_public_stores WHERE keyword_id = $1",
            keyword_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?
        .unwrap_or(0);

        Ok(count)
    }

    async fn get_keyword_product_count(&self, keyword_id: Uuid) -> Result<i64, AppError> {
        // Same view as the product list, for the same reason as the store count.
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM keyword_public_products WHERE keyword_id = $1",
            keyword_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?
        .unwrap_or(0);

        Ok(count)
    }

    async fn get_keyword_service_count(&self, keyword_id: Uuid) -> Result<i64, AppError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM services sv 
             JOIN keyword_stores ks ON sv.store_id = ks.store_id 
             JOIN stores s ON ks.store_id = s.id
             WHERE ks.keyword_id = $1 AND s.status = 'active' AND s.is_hidden = false"
        )
        .bind(keyword_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(count)
    }

    async fn get_keyword_review_count(&self, keyword_id: Uuid) -> Result<i64, AppError> {
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM store_reviews sr 
             JOIN keyword_stores ks ON sr.store_id = ks.store_id 
             WHERE ks.keyword_id = $1",
            keyword_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?
        .unwrap_or(0);

        Ok(count)
    }

    async fn calculate_keyword_popularity_score(&self, keyword_id: Uuid) -> Result<f64, AppError> {
        let analytics = sqlx::query!(
            r#"
            SELECT 
                COALESCE(SUM(view_count), 0) as total_views,
                COALESCE(SUM(click_count), 0) as total_clicks,
                COALESCE(SUM(search_count), 0) as total_searches
            FROM keyword_analytics 
            WHERE keyword_id = $1 AND date >= CURRENT_DATE - INTERVAL '30 days'
            "#,
            keyword_id
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let total_views = analytics.total_views.unwrap_or(0) as f64;
        let total_clicks = analytics.total_clicks.unwrap_or(0) as f64;
        let total_searches = analytics.total_searches.unwrap_or(0) as f64;

        // Simple popularity calculation - can be enhanced
        let popularity = (total_views * 0.3 + total_clicks * 0.5 + total_searches * 0.2) / 100.0;
        Ok(popularity.min(1.0))
    }

    async fn get_categorized_keywords(
        &self,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordCategoryGroup>, AppError> {
        let categories = sqlx::query(
            r#"
            SELECT 
                scm.id as category_id,
                scm.name as category_name,
                COUNT(*) as keyword_count,
                ARRAY_AGG(
                    JSON_BUILD_OBJECT(
                        'id', k.id,
                        'name', k.name,
                        'icon', k.icon,
                        'store_category_id', k.store_category_id,
                        'category_name', scm.name
                    )
                ) as keywords
            FROM keywords k
            INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
            WHERE k.is_active = true 
            GROUP BY scm.id, scm.name
            ORDER BY scm.name
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let category_groups = categories
            .into_iter()
            .map(|row| {
                let category_id: i32 = row.get("category_id");
                let category_name: String = row.get("category_name");
                let keywords_json: Option<serde_json::Value> = row.get("keywords");

                let keywords: Vec<crate::models::keyword::keyword::KeywordBriefResponse> =
                    keywords_json
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|v| {
                            let obj = v.as_object()?;
                            Some(crate::models::keyword::keyword::KeywordBriefResponse {
                                id: obj.get("id")?.as_str()?.parse().ok()?,
                                name: obj.get("name")?.as_str()?.to_string(),
                                description: None,
                                image_url: obj
                                    .get("image_url")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string()),
                                store_category_id: obj.get("store_category_id")?.as_i64()? as i32,
                                category_name: obj.get("category_name")?.as_str()?.to_string(),
                                total_stores: 0,
                                total_products: 0,
                                popularity_score: 0.0,
                            })
                        })
                        .collect();

                crate::models::keyword::keyword::KeywordCategoryGroup {
                    category_id,
                    category_name,
                    keywords,
                }
            })
            .collect();

        Ok(category_groups)
    }

    /// Get keywords properly categorized with all required fields
    pub async fn get_keywords_by_category(
        &self,
    ) -> Result<crate::models::keyword::keyword::KeywordCategorizedResponse, AppError> {
        // Get all active keywords with their category information
        let keywords_with_categories = sqlx::query(
            r#"
            SELECT 
                k.id,
                k.name,
                k.description,
                k.store_category_id,
                k.image_url,
                k.is_active,
                scm.id as category_id,
                scm.name as category_name
            FROM keywords k
            INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
            WHERE k.is_active = true 
            ORDER BY scm.name, k.name
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to fetch keywords: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Group keywords by category
        let mut categories_map: std::collections::HashMap<
            (i32, String),
            Vec<crate::models::keyword::keyword::KeywordBriefResponse>,
        > = std::collections::HashMap::new();

        // Collect all keyword IDs first for batch counting
        let keyword_ids: Vec<Uuid> = keywords_with_categories
            .iter()
            .map(|row| row.get::<Uuid, _>("id"))
            .collect();

        // Batch fetch counts for all keywords in a single query
        let keyword_counts: std::collections::HashMap<Uuid, (i64, i64, f64)> =
            if !keyword_ids.is_empty() {
                // Get store counts (only active, non-hidden stores)
                let store_counts = sqlx::query!(
                    "SELECT keyword_id, COUNT(*) as count FROM keyword_stores ks 
                 JOIN stores s ON ks.store_id = s.id 
                 WHERE keyword_id = ANY($1) AND s.status = 'active' AND s.is_hidden = false 
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Get product counts (only from active, non-hidden stores)
                let product_counts = sqlx::query!(
                    "SELECT keyword_id, COUNT(*) as count FROM keyword_stores ks 
                 JOIN products p ON p.store_id = ks.store_id 
                 JOIN stores s ON ks.store_id = s.id
                 WHERE keyword_id = ANY($1) AND s.status = 'active' AND s.is_hidden = false 
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Get popularity scores (simplified - using view_count for now)
                let popularity_scores = sqlx::query!(
                    "SELECT keyword_id, COALESCE(SUM(view_count), 0)::float as score 
                 FROM keyword_analytics 
                 WHERE keyword_id = ANY($1) AND date >= CURRENT_DATE - INTERVAL '30 days'
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Build map
                let mut counts_map = std::collections::HashMap::new();
                for row in store_counts {
                    let count = row.count.unwrap_or(0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (count, existing.1, existing.2);
                }
                for row in product_counts {
                    let count = row.count.unwrap_or(0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (existing.0, count, existing.2);
                }
                for row in popularity_scores {
                    let score = row.score.unwrap_or(0.0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (existing.0, existing.1, score);
                }
                counts_map
            } else {
                std::collections::HashMap::new()
            };

        for row in keywords_with_categories {
            let keyword_id: Uuid = row.get("id");
            let category_id: i32 = row.get("category_id");
            let category_name: String = row.get("category_name");
            let (total_stores, total_products, popularity_score) = keyword_counts
                .get(&keyword_id)
                .copied()
                .unwrap_or((0, 0, 0.0));

            let keyword_brief = crate::models::keyword::keyword::KeywordBriefResponse {
                id: keyword_id,
                name: row.get("name"),
                description: row.get("description"),
                image_url: row.get("image_url"),
                store_category_id: row.get("store_category_id"),
                category_name: category_name.clone(),
                total_stores,
                total_products,
                popularity_score,
            };

            categories_map
                .entry((category_id, category_name))
                .or_insert_with(Vec::new)
                .push(keyword_brief);
        }

        // Convert to the required format
        let mut categories: Vec<crate::models::keyword::keyword::KeywordCategoryGroup> =
            categories_map
                .into_iter()
                .map(|((category_id, category_name), keywords)| {
                    crate::models::keyword::keyword::KeywordCategoryGroup {
                        category_id,
                        category_name,
                        keywords,
                    }
                })
                .collect();

        // Sort categories alphabetically by name
        categories.sort_by(|a, b| a.category_name.cmp(&b.category_name));

        Ok(crate::models::keyword::keyword::KeywordCategorizedResponse { categories })
    }

    /// Get keywords by category with optional filtering and pagination.
    ///
    /// Every active keyword is returned regardless of whether it currently
    /// has an eligible vendor — a keyword is a browsable/shareable container,
    /// same as a category (owner decision 2026-08-24). `keyword_public_stores`
    /// is still used below purely to compute `total_stores` per keyword
    /// (0 for an empty one); it is not a filter on which keywords appear.
    pub async fn get_keywords_by_category_filtered(
        &self,
        category_id: Option<i32>, // Filter by category_id (None = all categories)
        limit: Option<i32>,
        offset: Option<i32>,
        sort_by_stores: Option<bool>, // If true, sort keywords by store count (descending)
    ) -> Result<crate::models::keyword::keyword::KeywordCategorizedResponse, AppError> {
        // When sorting by stores, we need to fetch all keywords first to calculate store counts
        // and sort properly, then apply pagination. Otherwise, we can paginate at SQL level.
        let should_fetch_all = sort_by_stores == Some(true);

        // Build the query with optional category filter
        let mut query_builder = sqlx::QueryBuilder::new(
            r#"
            SELECT 
                k.id,
                k.name,
                k.description,
                k.store_category_id,
                k.image_url,
                k.is_active,
                scm.id as category_id,
                scm.name as category_name
            FROM keywords k
            INNER JOIN store_category_mappings scm ON k.store_category_id = scm.id
            WHERE k.is_active = true
            "#,
        );

        // Add category filter if provided
        if let Some(cat_id) = category_id {
            query_builder.push(" AND scm.id = ");
            query_builder.push_bind(cat_id);
        }

        query_builder.push(" ORDER BY scm.name, k.name");

        // Only apply SQL-level pagination if we're NOT sorting by stores
        // (when sorting by stores, we'll paginate after sorting in memory)
        if !should_fetch_all {
            if let Some(lim) = limit {
                query_builder.push(" LIMIT ");
                query_builder.push_bind(lim);
            }
            if let Some(off) = offset {
                query_builder.push(" OFFSET ");
                query_builder.push_bind(off);
            }
        }

        let keywords_with_categories =
            query_builder
                .build()
                .fetch_all(&self.pool)
                .await
                .map_err(|e| {
                    error!("Failed to fetch keywords: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;

        // Group keywords by category
        let mut categories_map: std::collections::HashMap<
            (i32, String),
            Vec<crate::models::keyword::keyword::KeywordBriefResponse>,
        > = std::collections::HashMap::new();

        // Collect all keyword IDs first for batch counting
        let keyword_ids: Vec<Uuid> = keywords_with_categories
            .iter()
            .map(|row| row.get::<Uuid, _>("id"))
            .collect();

        // Batch fetch counts for all keywords in a single query
        let keyword_counts: std::collections::HashMap<Uuid, (i64, i64, f64)> =
            if !keyword_ids.is_empty() {
                // Store counts, through the eligibility view — matches what the
                // vendor screen actually shows, not just active+non-hidden.
                let store_counts = sqlx::query!(
                    "SELECT keyword_id as \"keyword_id!\", COUNT(*) as count FROM keyword_public_stores
                 WHERE keyword_id = ANY($1)
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Product counts, through keyword_public_products — products
                // actually tagged to this keyword, not a store's whole catalogue
                // (the raw-keyword_stores JOIN this replaced counted every
                // product a tagged store carries, regardless of keyword tag).
                let product_counts = sqlx::query!(
                    "SELECT keyword_id as \"keyword_id!\", COUNT(*) as count FROM keyword_public_products
                 WHERE keyword_id = ANY($1)
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Get popularity scores (simplified - using view_count for now)
                let popularity_scores = sqlx::query!(
                    "SELECT keyword_id, COALESCE(SUM(view_count), 0)::float as score 
                 FROM keyword_analytics 
                 WHERE keyword_id = ANY($1) AND date >= CURRENT_DATE - INTERVAL '30 days'
                 GROUP BY keyword_id",
                    &keyword_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                // Build map
                let mut counts_map = std::collections::HashMap::new();
                for row in store_counts {
                    let count = row.count.unwrap_or(0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (count, existing.1, existing.2);
                }
                for row in product_counts {
                    let count = row.count.unwrap_or(0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (existing.0, count, existing.2);
                }
                for row in popularity_scores {
                    let score = row.score.unwrap_or(0.0);
                    let existing = counts_map.entry(row.keyword_id).or_insert((0, 0, 0.0));
                    *existing = (existing.0, existing.1, score);
                }
                counts_map
            } else {
                std::collections::HashMap::new()
            };

        for row in keywords_with_categories {
            let keyword_id: Uuid = row.get("id");
            let category_id: i32 = row.get("category_id");
            let category_name: String = row.get("category_name");
            let (total_stores, total_products, popularity_score) = keyword_counts
                .get(&keyword_id)
                .copied()
                .unwrap_or((0, 0, 0.0));

            let keyword_brief = crate::models::keyword::keyword::KeywordBriefResponse {
                id: keyword_id,
                name: row.get("name"),
                description: row.get("description"),
                image_url: row.get("image_url"),
                store_category_id: row.get("store_category_id"),
                category_name: category_name.clone(),
                total_stores,
                total_products,
                popularity_score,
            };

            categories_map
                .entry((category_id, category_name))
                .or_insert_with(Vec::new)
                .push(keyword_brief);
        }

        // Convert to the required format and handle sorting
        let categories: Vec<crate::models::keyword::keyword::KeywordCategoryGroup> =
            if sort_by_stores.unwrap_or(false) {
                // When sorting by stores, we need to:
                // 1. Sort ALL keywords globally by store count (not just within categories)
                // 2. Apply pagination
                // 3. Re-group into categories
                // 4. Sort categories by their highest keyword's store count (descending)

                info!("Sorting keywords globally by store count");

                // Flatten all keywords with their category info
                let mut all_keywords: Vec<(
                    i32,
                    String,
                    crate::models::keyword::keyword::KeywordBriefResponse,
                )> = Vec::new();
                for ((category_id, category_name), keywords) in categories_map {
                    for keyword in keywords {
                        all_keywords.push((category_id, category_name.clone(), keyword));
                    }
                }

                // Sort globally by store count (descending)
                all_keywords.sort_by(|a, b| b.2.total_stores.cmp(&a.2.total_stores));

                // Apply pagination if provided
                let start = offset.unwrap_or(0) as usize;
                let paginated_keywords: Vec<_> = if let Some(lim) = limit {
                    all_keywords
                        .into_iter()
                        .skip(start)
                        .take(lim as usize)
                        .collect()
                } else {
                    all_keywords.into_iter().skip(start).collect()
                };

                // Re-group paginated keywords back into categories
                let mut paginated_categories_map: std::collections::HashMap<
                    (i32, String),
                    Vec<crate::models::keyword::keyword::KeywordBriefResponse>,
                > = std::collections::HashMap::new();

                for (cat_id, cat_name, keyword) in paginated_keywords {
                    paginated_categories_map
                        .entry((cat_id, cat_name))
                        .or_insert_with(Vec::new)
                        .push(keyword);
                }

                // Convert to KeywordCategoryGroup, maintaining the sorted order within each category
                // Sort categories by their highest keyword's store count (descending)
                let mut category_groups: Vec<_> = paginated_categories_map
                    .into_iter()
                    .map(|((category_id, category_name), keywords)| {
                        // Keywords are already sorted by store count from global sort
                        let max_store_count = keywords.first().map(|k| k.total_stores).unwrap_or(0);
                        (category_id, category_name, keywords, max_store_count)
                    })
                    .collect();

                // Sort categories by their highest keyword's store count (descending)
                category_groups.sort_by(|a, b| b.3.cmp(&a.3));

                category_groups
                    .into_iter()
                    .map(|(category_id, category_name, keywords, _)| {
                        crate::models::keyword::keyword::KeywordCategoryGroup {
                            category_id,
                            category_name,
                            keywords, // Already sorted by store count from global sort
                        }
                    })
                    .collect()
            } else {
                // Default behavior: sort keywords within each category alphabetically
                categories_map
                    .into_iter()
                    .map(|((category_id, category_name), mut keywords)| {
                        // Sort keywords alphabetically by name (default)
                        keywords.sort_by(|a, b| a.name.cmp(&b.name));

                        crate::models::keyword::keyword::KeywordCategoryGroup {
                            category_id,
                            category_name,
                            keywords,
                        }
                    })
                    .collect()
            };

        // Sort categories alphabetically by name (only when NOT sorting by stores)
        let mut sorted_categories = categories;
        if !sort_by_stores.unwrap_or(false) {
            info!("Sorting categories alphabetically");
            sorted_categories.sort_by(|a, b| a.category_name.cmp(&b.category_name));
        } else {
            info!("Categories already sorted by store count - maintaining order");
        }

        Ok(
            crate::models::keyword::keyword::KeywordCategorizedResponse {
                categories: sorted_categories,
            },
        )
    }

    /// Get all store categories with their keywords including category metadata
    pub async fn get_store_categories_with_keywords(
        &self,
    ) -> Result<crate::models::keyword::keyword::StoreCategoriesWithKeywordsResponse, AppError>
    {
        // Get all store categories with their keywords
        let categories_with_keywords = sqlx::query(
            r#"
            SELECT 
                scm.id as category_id,
                scm.name as category_name,
                scm.description as category_description,
                scm.icon as category_icon,
                k.id as keyword_id,
                k.name as keyword_name,
                k.description as keyword_description,
                k.image_url as keyword_image_url,
                k.store_category_id
            FROM store_category_mappings scm
            LEFT JOIN keywords k ON scm.id = k.store_category_id AND k.is_active = true
            ORDER BY scm.name, k.name
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            error!("Failed to fetch store categories with keywords: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Group keywords by category
        let mut categories_map: std::collections::HashMap<
            (i32, String, Option<String>, Option<String>),
            Vec<crate::models::keyword::keyword::KeywordBriefResponse>,
        > = std::collections::HashMap::new();

        for row in categories_with_keywords {
            let category_id: i32 = row.get("category_id");
            let category_name: String = row.get("category_name");
            let category_description: Option<String> = row.get("category_description");
            let category_icon: Option<String> = row.get("category_icon");

            // Get keyword_id (may be NULL due to LEFT JOIN)
            let keyword_id: Option<uuid::Uuid> = row.get("keyword_id");

            // Only add keyword if it exists (LEFT JOIN may return NULL)
            if let Some(kw_id) = keyword_id {
                // Calculate counts for this keyword
                let total_stores = self.get_keyword_store_count(kw_id).await?;
                let total_products = self.get_keyword_product_count(kw_id).await?;
                let popularity_score = self.calculate_keyword_popularity_score(kw_id).await?;

                let keyword_brief = crate::models::keyword::keyword::KeywordBriefResponse {
                    id: kw_id,
                    name: row.get("keyword_name"),
                    description: row.get("keyword_description"),
                    image_url: row.get("keyword_image_url"),
                    store_category_id: category_id,
                    category_name: category_name.clone(),
                    total_stores,
                    total_products,
                    popularity_score,
                };

                categories_map
                    .entry((
                        category_id,
                        category_name.clone(),
                        category_description.clone(),
                        category_icon.clone(),
                    ))
                    .or_insert_with(Vec::new)
                    .push(keyword_brief);
            } else {
                // Category with no keywords - still include it
                categories_map
                    .entry((
                        category_id,
                        category_name.clone(),
                        category_description.clone(),
                        category_icon.clone(),
                    ))
                    .or_insert_with(Vec::new);
            }
        }

        // Convert to the required format
        let mut categories: Vec<crate::models::keyword::keyword::StoreCategoryWithKeywords> =
            categories_map
                .into_iter()
                .map(
                    |((category_id, category_name, description, icon), keywords)| {
                        crate::models::keyword::keyword::StoreCategoryWithKeywords {
                            category_id,
                            category_name,
                            description,
                            icon,
                            keywords,
                        }
                    },
                )
                .collect();

        // Sort categories alphabetically by name
        categories.sort_by(|a, b| a.category_name.cmp(&b.category_name));

        let total_categories = categories.len() as i64;
        let total_keywords: i64 = categories.iter().map(|c| c.keywords.len() as i64).sum();

        Ok(
            crate::models::keyword::keyword::StoreCategoriesWithKeywordsResponse {
                categories,
                total_categories,
                total_keywords,
            },
        )
    }

    // Store/product retrieval for keyword detail – PostgreSQL only (no Typesense)
    async fn get_keyword_stores_with_geo(
        &self,
        keyword_id: Uuid,
        latitude: f64,
        longitude: f64,
        radius_km: f64,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordStoreResponse>, AppError> {
        let config = crate::config::Config::from_env();
        let delivery_url = config.cloudflare.delivery_url;

        let rows = sqlx::query!(
            r#"
            SELECT
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.address,
                s.status,
                s.is_hidden,
                s.latitude,
                s.longitude,
                ks.relevance_score::float8 AS relevance_score,
                COALESCE(AVG(sr.rating), 0.0) AS avg_rating,
                COUNT(sr.*)                   AS total_reviews,
                avg_price.avg_price::float8  AS average_price,
                CASE
                    WHEN s.latitude IS NOT NULL AND s.longitude IS NOT NULL THEN
                        6371.0 * acos(
                            cos(radians($2)) * cos(radians(s.latitude)) * cos(radians(s.longitude) - radians($3))
                            + sin(radians($2)) * sin(radians(s.latitude))
                        )
                    ELSE NULL
                END AS distance_km
            -- See the note in get_keyword_stores_paginated_db: the public
            -- listing rule lives in this view so the geo and non-geo lists
            -- cannot disagree about who is eligible.
            FROM keyword_public_stores ks
            JOIN stores s ON ks.store_id = s.id
            LEFT JOIN store_ratings sr ON sr.store_id = s.id
            LEFT JOIN (
                SELECT store_id, AVG(price)::float8 AS avg_price
                FROM products
                WHERE status = 'Available'
                GROUP BY store_id
            ) AS avg_price ON avg_price.store_id = s.id
            WHERE
                ks.keyword_id = $1
                AND s.latitude IS NOT NULL
                AND s.longitude IS NOT NULL
                AND (
                    6371.0 * acos(
                        cos(radians($2)) * cos(radians(s.latitude)) * cos(radians(s.longitude) - radians($3))
                        + sin(radians($2)) * sin(radians(s.latitude))
                    )
                ) <= $4
            GROUP BY
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.address,
                s.status,
                s.is_hidden,
                s.latitude,
                s.longitude,
                ks.relevance_score,
                avg_price.avg_price
            ORDER BY distance_km ASC, ks.relevance_score DESC
            LIMIT $5
            "#,
            keyword_id,
            latitude,
            longitude,
            radius_km,
            limit as i64
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let stores = rows
            .into_iter()
            .map(
                |row| crate::models::keyword::keyword::KeywordStoreResponse {
                    id: row.id,
                    name: row.name,
                    description: Some(row.description),
                    image_url: row
                        .logo_image_id
                        .as_ref()
                        .map(|id| format!("{}/{}/public", delivery_url, id)),
                    address: row.address,
                    latitude: row.latitude,
                    longitude: row.longitude,
                    distance_km: row.distance_km,
                    rating: Some(row.avg_rating.unwrap_or(0.0)),
                    total_reviews: row.total_reviews.unwrap_or(0),
                    is_open: row.status == "active",
                    response_time_hours: Some(0.0),
                    relevance_score: row.relevance_score.unwrap_or(0.0),
                    contact_phone: Some("Contact via App".to_string()),
                    business_hours: Some("Flexible hours".to_string()),
                    services: Vec::new(),
                    verified: false,
                    average_price: Some(row.average_price.unwrap_or(0.0)),
                },
            )
            .collect();

        Ok(stores)
    }

    async fn get_keyword_products_with_geo(
        &self,
        keyword_id: Uuid,
        latitude: f64,
        longitude: f64,
        radius_km: f64,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordProductResponse>, AppError> {
        let rows = sqlx::query!(
            r#"
            SELECT
                p.id,
                p.product_name,
                p.description,
                p.price::float8 AS price,
                p.status,
                s.id                AS store_id,
                s.name              AS store_name,
                s.latitude,
                s.longitude,
                COALESCE((
                    SELECT COUNT(*)::int8
                    FROM user_product_interactions upi
                    WHERE upi.product_id = p.id AND upi.interaction_type = 'view'
                ), 0)              AS view_count,
                ARRAY(
                    SELECT pi.image_id
                    FROM product_images pi
                    WHERE pi.product_id = p.id
                    ORDER BY pi.display_order
                )                  AS image_ids,
                CASE
                    WHEN s.latitude IS NOT NULL AND s.longitude IS NOT NULL THEN
                        6371.0 * acos(
                            cos(radians($2)) * cos(radians(s.latitude)) * cos(radians(s.longitude) - radians($3))
                            + sin(radians($2)) * sin(radians(s.latitude))
                        )
                    ELSE NULL
                END AS distance_km
            -- Driven by the per-product tag, not the store's tag. Reaching
            -- products through keyword_stores meant a vendor tagged to a
            -- keyword contributed its whole catalogue to that keyword.
            FROM keyword_public_products kpp
            JOIN products p ON p.id = kpp.product_id
            JOIN stores s ON p.store_id = s.id
            WHERE
                kpp.keyword_id = $1
                AND s.latitude IS NOT NULL
                AND s.longitude IS NOT NULL
                AND (
                    6371.0 * acos(
                        cos(radians($2)) * cos(radians(s.latitude)) * cos(radians(s.longitude) - radians($3))
                        + sin(radians($2)) * sin(radians(s.latitude))
                    )
                ) <= $4
            ORDER BY distance_km ASC, p.product_name ASC
            LIMIT $5
            "#,
            keyword_id,
            latitude,
            longitude,
            radius_km,
            limit as i64
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let products = rows
            .into_iter()
            .map(|row| {
                let image_urls: Vec<String> = row
                    .image_ids
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| format!("{}/{}/public", delivery_url, id))
                    .collect();

                crate::models::keyword::keyword::KeywordProductResponse {
                    id: row.id,
                    name: row.product_name,
                    description: row.description,
                    price: Some(row.price),
                    currency: "NGN".to_string(),
                    image_urls,
                    store: crate::models::keyword::keyword::KeywordProductStoreInfo {
                        id: row.store_id,
                        name: row.store_name,
                        distance_km: row.distance_km,
                    },
                    category: None,
                    availability: row.status,
                    relevance_score: 1.0,
                    view_count: row.view_count.unwrap_or(0),
                    // No per-product rating column here; default to 5.0
                    rating: Some(5.0),
                }
            })
            .collect();

        Ok(products)
    }

    // PostgreSQL-only pagination helpers used by get_keyword_detail_optimized
    async fn get_keyword_stores_paginated_db(
        &self,
        keyword_id: Uuid,
        page: i32,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordStoreResponse>, AppError> {
        let config = crate::config::Config::from_env();
        let delivery_url = config.cloudflare.delivery_url;

        let offset = (page - 1) * limit;

        let rows = sqlx::query(
            r#"
            SELECT
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.address,
                s.latitude,
                s.longitude,
                s.status,
                s.is_hidden,
                ks.relevance_score::float8 AS relevance_score,
                COALESCE(AVG(sr.rating), 0.0) AS avg_rating,
                COUNT(sr.*)                   AS total_reviews,
                avg_price.avg_price::float8  AS average_price
            -- keyword_public_stores, not keyword_stores: it applies the public
            -- listing rule (owner KYC verified, and at least one available
            -- product tagged to THIS keyword) in one place, shared with the geo
            -- variant and the counts. See the view's migration for the rule.
            FROM keyword_public_stores ks
            JOIN stores s ON ks.store_id = s.id
            LEFT JOIN store_ratings sr ON sr.store_id = s.id
            LEFT JOIN (
                SELECT store_id, AVG(price)::float8 AS avg_price
                FROM products
                WHERE status = 'Available'
                GROUP BY store_id
            ) AS avg_price ON avg_price.store_id = s.id
            WHERE
                ks.keyword_id = $1
            GROUP BY
                s.id,
                s.name,
                s.description,
                s.logo_image_id,
                s.address,
                s.latitude,
                s.longitude,
                s.status,
                s.is_hidden,
                ks.relevance_score,
                avg_price.avg_price
            ORDER BY ks.relevance_score DESC, s.name ASC
            LIMIT $2 OFFSET $3
            "#
        )
        .bind(keyword_id)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let stores = rows
            .into_iter()
            .map(
                |row| crate::models::keyword::keyword::KeywordStoreResponse {
                    id: row.get("id"),
                    name: row.get("name"),
                    description: row.get("description"),
                    image_url: row
                        .get::<Option<String>, _>("logo_image_id")
                        .as_ref()
                        .map(|id| format!("{}/{}/public", delivery_url, id)),
                    address: row.get("address"),
                    latitude: row.get("latitude"),
                    longitude: row.get("longitude"),
                    distance_km: None,
                    rating: Some(row.get::<f64, _>("avg_rating")),
                    total_reviews: row.get::<i64, _>("total_reviews"),
                    is_open: row.get::<String, _>("status") == "active",
                    response_time_hours: Some(0.0),
                    relevance_score: row.get::<f64, _>("relevance_score"),
                    contact_phone: Some("Contact via App".to_string()),
                    business_hours: Some("Flexible hours".to_string()),
                    services: Vec::new(),
                    verified: false,
                    average_price: row.get::<Option<f64>, _>("average_price"),
                },
            )
            .collect();

        Ok(stores)
    }

    async fn get_keyword_products_paginated_db(
        &self,
        keyword_id: Uuid,
        page: i32,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordProductResponse>, AppError> {
        let offset = (page - 1) * limit;

        let rows = sqlx::query!(
            r#"
            SELECT
                p.id,
                p.product_name,
                p.description,
                p.price::float8 AS price,
                p.status,
                s.id                AS store_id,
                s.name              AS store_name,
                COALESCE((
                    SELECT COUNT(*)::int8
                    FROM user_product_interactions upi
                    WHERE upi.product_id = p.id AND upi.interaction_type = 'view'
                ), 0)              AS view_count,
                ARRAY(
                    SELECT pi.image_id
                    FROM product_images pi
                    WHERE pi.product_id = p.id
                    ORDER BY pi.display_order
                )                  AS image_ids
            -- Per-product tag, as in the geo variant above.
            FROM keyword_public_products kpp
            JOIN products p ON p.id = kpp.product_id
            JOIN stores s ON p.store_id = s.id
            WHERE
                kpp.keyword_id = $1
            ORDER BY kpp.relevance_score DESC, p.product_name ASC
            LIMIT $2 OFFSET $3
            "#,
            keyword_id,
            limit as i64,
            offset as i64
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let products = rows
            .into_iter()
            .map(|row| {
                let image_urls: Vec<String> = row
                    .image_ids
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| format!("{}/{}/public", delivery_url, id))
                    .collect();

                crate::models::keyword::keyword::KeywordProductResponse {
                    id: row.id,
                    name: row.product_name,
                    description: row.description,
                    price: Some(row.price),
                    currency: "NGN".to_string(),
                    image_urls,
                    store: crate::models::keyword::keyword::KeywordProductStoreInfo {
                        id: row.store_id,
                        name: row.store_name,
                        distance_km: None,
                    },
                    category: None,
                    availability: row.status,
                    relevance_score: 1.0,
                    view_count: row.view_count.unwrap_or(0),
                    rating: None,
                }
            })
            .collect();

        Ok(products)
    }

    async fn get_keyword_stores_paginated(
        &self,
        keyword_id: Uuid,
        page: i32,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordStoreResponse>, AppError> {
        // First, get the keyword to extract its name for searching
        let keyword = sqlx::query_as::<_, Keyword>("SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1")
            .bind(keyword_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| AppError::DatabaseError("Keyword not found".to_string()))?;

        // Calculate offset for pagination
        let offset = (page - 1) * limit;

        // Search products in Typesense using ONLY the keyword name for precise matching
        // Using only the name prevents cross-contamination (e.g., "food" matching "food-grade" in unrelated products)
        let search_query = keyword.name.trim().to_string();

        // Get a larger set of products to extract unique store IDs
        let typesense_results = self
            .typesense_service
            .as_ref()
            .ok_or_else(|| {
                AppError::InternalServerError("Typesense service not available".to_string())
            })?
            .search_products_with_filters(
                &search_query,
                vec![],             // No additional filters
                "_text_match:desc", // Sort by relevance
                250,                // Get more products to find unique stores
            )
            .await?;

        // Parse Typesense results to extract unique store IDs
        let hits = typesense_results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid Typesense response format".to_string()))?;

        // Collect unique store IDs from the product search results
        let mut store_ids = std::collections::HashSet::new();
        for hit in hits {
            let document = &hit["document"];
            if let Some(store_id_str) = document["store_id"].as_str() {
                if let Ok(store_uuid) = Uuid::parse_str(store_id_str) {
                    store_ids.insert(store_uuid);
                }
            }
        }

        // Convert to vector and apply pagination
        let store_ids_vec: Vec<Uuid> = store_ids.into_iter().collect();

        // Apply pagination to store IDs
        let paginated_store_ids: Vec<Uuid> = store_ids_vec
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();

        // Now search for these specific stores in Typesense to get full store data
        let mut stores = Vec::new();

        for store_id in paginated_store_ids {
            // Search for this specific store in Typesense
            let store_filter = format!("id:={}", store_id);
            let store_results = self
                .typesense_service
                .as_ref()
                .unwrap()
                .search_stores_with_filters(
                    "*", // Match all
                    vec![store_filter],
                    "_text_match:desc",
                    1, // Only need one result
                )
                .await?;

            if let Some(store_hits) = store_results["hits"].as_array() {
                if let Some(store_hit) = store_hits.first() {
                    let store_document = &store_hit["document"];

                    // Extract store data from Typesense document
                    let store_name = store_document["store_name"]
                        .as_str()
                        .unwrap_or("Unknown Store")
                        .to_string();

                    let description = store_document["description"]
                        .as_str()
                        .map(|s| s.to_string());

                    let mut address = store_document["address"].as_str().map(|s| s.to_string());

                    // If address is null in Typesense, fetch from database
                    if address.is_none() {
                        if let Ok(db_store) =
                            sqlx::query!("SELECT address FROM stores WHERE id = $1", store_id)
                                .fetch_optional(&self.pool)
                                .await
                        {
                            if let Some(store_row) = db_store {
                                address = store_row.address;
                            }
                        }
                    }

                    let contact_phone = store_document["contact_phone"]
                        .as_str()
                        .map(|s| s.to_string());

                    let store_image_url = store_document["store_image_url"]
                        .as_str()
                        .map(|s| s.to_string());

                    let is_verified = store_document["is_verified"].as_bool().unwrap_or(false);

                    let average_rating = store_document["average_rating"].as_f64().unwrap_or(0.0);

                    let total_reviews = store_document["total_reviews"].as_i64().unwrap_or(0);

                    let delivery_options = store_document["delivery_options"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();

                    let average_price = store_document["average_price"].as_f64();

                    stores.push(crate::models::keyword::keyword::KeywordStoreResponse {
                        id: store_id,
                        name: store_name,
                        description: Some(if description.as_deref().unwrap_or("").is_empty() { "Available for orders".to_string() } else { description.unwrap_or_default() }),
                        image_url: Some(if store_image_url.as_deref().unwrap_or("").is_empty() { "https://pub-7977443685514f7396658097d74db789.r2.dev/placeholder_store.png".to_string() } else { store_image_url.unwrap_or_default() }),
                        address,
                        latitude: None,
                        longitude: None,
                        distance_km: None,
                        rating: Some(average_rating),
                        total_reviews,
                        is_open: true,
                        response_time_hours: Some(0.0),
                        relevance_score: 1.0,
                        contact_phone: Some(if contact_phone.as_deref().unwrap_or("").is_empty() { "Contact via App".to_string() } else { contact_phone.unwrap_or_default() }),
                        business_hours: Some("Contact vendor for hours".to_string()),
                        services: delivery_options,
                        verified: is_verified,
                        average_price: Some(average_price.unwrap_or(0.0)),
                    });
                }
            }
        }

        Ok(stores)
    }

    async fn get_keyword_products_paginated(
        &self,
        keyword_id: Uuid,
        page: i32,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordProductResponse>, AppError> {
        // First, get the keyword to extract its name for searching
        let keyword = sqlx::query_as::<_, Keyword>("SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1")
            .bind(keyword_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| AppError::DatabaseError("Keyword not found".to_string()))?;

        // Calculate offset for pagination
        let offset = (page - 1) * limit;

        // Search products in Typesense using ONLY the keyword name for precise matching
        // Using only the name prevents cross-contamination (e.g., "food" matching "food-grade" in unrelated products)
        let search_query = keyword.name.trim().to_string();

        // Add debug logging
        log::info!("🔍 Searching for products with query: '{}'", search_query);

        // Calculate how many results we need to get for pagination
        let total_needed = offset + limit;
        let search_limit = std::cmp::min(total_needed, 250); // Respect Typesense limit

        log::info!(
            "📊 Pagination: page={}, limit={}, offset={}, search_limit={}",
            page,
            limit,
            offset,
            search_limit
        );

        let typesense_results = self
            .typesense_service
            .as_ref()
            .ok_or_else(|| {
                AppError::InternalServerError("Typesense service not available".to_string())
            })?
            .search_products_with_filters(
                &search_query,
                vec![],             // No additional filters
                "_text_match:desc", // Sort by relevance
                search_limit as usize,
            )
            .await?;

        log::info!("🎯 Typesense search completed, parsing results...");

        // Parse Typesense results
        let hits = typesense_results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid Typesense response format".to_string()))?;

        log::info!("📦 Found {} hits from Typesense", hits.len());

        // Apply manual pagination since Typesense doesn't support offset
        let paginated_hits: Vec<&serde_json::Value> = hits
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();

        log::info!(
            "📄 After pagination: {} hits to process",
            paginated_hits.len()
        );

        let mut products = Vec::new();

        for hit in paginated_hits {
            let document = &hit["document"];

            // Extract product data from Typesense document
            let product_id_str = document["id"]
                .as_str()
                .ok_or_else(|| AppError::ParseError("Product ID not found".to_string()))?;
            let product_id = product_id_str
                .parse::<i32>()
                .map_err(|_| AppError::ParseError("Invalid product ID format".to_string()))?;

            let store_id_str = document["store_id"]
                .as_str()
                .ok_or_else(|| AppError::ParseError("Store ID not found".to_string()))?;
            let store_id = Uuid::parse_str(store_id_str)
                .map_err(|_| AppError::ParseError("Invalid store ID format".to_string()))?;

            let product_name = document["product_name"]
                .as_str()
                .unwrap_or("Unknown Product")
                .to_string();

            let description = document["description"].as_str().map(|s| s.to_string());

            let price = document["price"].as_f64();
            let currency = document["currency"].as_str().unwrap_or("NGN").to_string();

            let image_urls = document["image_urls"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();

            let store_name = document["store_name"]
                .as_str()
                .unwrap_or("Unknown Store")
                .to_string();

            let category = document["category"].as_str().map(|s| s.to_string());

            let availability = document["availability"]
                .as_str()
                .unwrap_or("unknown")
                .to_string();

            let rating = document["rating"].as_f64();
            let view_count = document["view_count"].as_i64().unwrap_or(0);

            log::info!(
                "✅ Processing product: {} (ID: {})",
                product_name,
                product_id
            );

            products.push(crate::models::keyword::keyword::KeywordProductResponse {
                id: product_id,
                name: product_name,
                description,
                price,
                currency,
                image_urls,
                store: crate::models::keyword::keyword::KeywordProductStoreInfo {
                    id: store_id,
                    name: store_name,
                    distance_km: None, // We don't have distance calculation here
                },
                category,
                availability,
                relevance_score: 1.0, // Default relevance score
                view_count,
                rating,
            });
        }

        log::info!("🎉 Returning {} products", products.len());
        Ok(products)
    }

    async fn get_keyword_reviews_paginated(
        &self,
        keyword_id: Uuid,
        page: i32,
        limit: i32,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordReviewResponse>, AppError> {
        // First, get the keyword to extract its name for searching
        let keyword = sqlx::query_as::<_, Keyword>("SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1")
            .bind(keyword_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| AppError::DatabaseError("Keyword not found".to_string()))?;

        // Calculate offset for pagination
        let offset = (page - 1) * limit;

        // Search products in Typesense using ONLY the keyword name for precise matching
        // Using only the name prevents cross-contamination (e.g., "food" matching "food-grade" in unrelated products)
        let search_query = keyword.name.trim().to_string();

        // Get products that match the keyword to find their stores (limited to 250)
        let typesense_results = self
            .typesense_service
            .as_ref()
            .ok_or_else(|| {
                AppError::InternalServerError("Typesense service not available".to_string())
            })?
            .search_products_with_filters(
                &search_query,
                vec![],             // No additional filters
                "_text_match:desc", // Sort by relevance
                250,                // Maximum allowed by Typesense
            )
            .await?;

        // Parse Typesense results to extract unique store IDs
        let hits = typesense_results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid Typesense response format".to_string()))?;

        // Collect unique store IDs from the product search results
        let mut store_ids = std::collections::HashSet::new();
        for hit in hits {
            let document = &hit["document"];
            if let Some(store_id_str) = document["store_id"].as_str() {
                if let Ok(store_uuid) = Uuid::parse_str(store_id_str) {
                    store_ids.insert(store_uuid);
                }
            }
        }

        // Convert to vector for database query
        let store_ids_vec: Vec<Uuid> = store_ids.into_iter().collect();

        if store_ids_vec.is_empty() {
            return Ok(vec![]);
        }

        // Query reviews for these stores from the database
        let reviews = sqlx::query_as::<_, (Uuid, Uuid, String, String, i32, String, chrono::DateTime<chrono::Utc>, bool)>(
            r#"
            SELECT r.id, r.store_id, s.name as store_name, CONCAT(u.first_name, ' ', u.last_name) as user_name, 
                   r.rating, r.review_text, r.created_at
            FROM store_reviews r
            JOIN stores s ON r.store_id = s.id
            JOIN users u ON r.user_id = u.id
            WHERE r.store_id = ANY($1)
            ORDER BY r.created_at DESC
            LIMIT $2 OFFSET $3
            "#
        )
        .bind(&store_ids_vec)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        let keyword_reviews: Vec<crate::models::keyword::keyword::KeywordReviewResponse> = reviews
            .into_iter()
            .map(
                |(
                    id,
                    store_id,
                    store_name,
                    user_name,
                    rating,
                    comment,
                    created_at,
                    verified_purchase,
                )| {
                    crate::models::keyword::keyword::KeywordReviewResponse {
                        id,
                        store_id,
                        store_name,
                        user_name,
                        rating,
                        comment,
                        created_at,
                        verified_purchase,
                    }
                },
            )
            .collect();

        Ok(keyword_reviews)
    }

    // Placeholder for automatic linking algorithm
    /// Automatically link keyword to stores and products using Typesense search
    pub async fn auto_link_keyword_to_stores_and_products(
        &self,
        keyword_id: Uuid,
    ) -> Result<AutoLinkResult, AppError> {
        // 1. Get keyword from database
        let keyword = sqlx::query_as::<_, Keyword>(
            "SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE id = $1 AND is_active = true"
        )
        .bind(keyword_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Keyword not found or inactive".to_string()))?;

        // 2. Build search query from keyword
        // Use ONLY the keyword name for precise matching (not description which can add noise)
        // This ensures "food" only matches food-related products, not "food-grade materials" in garden tools
        let search_query = keyword.name.trim().to_string();

        // Get category name for filtering to ensure we only match products/stores in the correct category
        let category_name = sqlx::query_scalar::<_, String>(
            "SELECT name FROM store_category_mappings WHERE id = $1",
        )
        .bind(keyword.store_category_id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or_default();

        info!(
            "Auto-linking keyword '{}' (ID: {}) using Typesense search{}",
            keyword.name,
            keyword_id,
            if !category_name.is_empty() {
                format!(" with category filter: '{}'", category_name)
            } else {
                String::new()
            }
        );

        // Check if Typesense service is available
        let typesense = self.typesense_service.as_ref().ok_or_else(|| {
            AppError::InternalServerError("Typesense service not available".to_string())
        })?;

        // Build filter_by clause if category is specified
        // Note: The "products" collection doesn't have store_category field
        // Instead, we'll get store IDs that belong to this category from the database
        // and filter products by store_id
        let mut product_filters = Vec::new();
        // The same category restriction, expressed against the stores collection
        // (whose documents key the store by `id`, not `store_id`). Held here so
        // the store search in step 5 is constrained by the category too — it
        // previously was not, which is how vendors from unrelated categories
        // ended up assigned to a keyword.
        let mut store_filters: Vec<String> = Vec::new();
        if !category_name.is_empty() {
            // Get all store IDs that belong to this category
            let store_ids: Vec<Uuid> = sqlx::query_scalar!(
                "SELECT DISTINCT store_id FROM store_category_assignments
                 WHERE category_id = $1 AND category_type = 'system'",
                keyword.store_category_id
            )
            .fetch_all(&self.pool)
            .await?;

            if !store_ids.is_empty() {
                // Convert UUIDs to strings for Typesense filter
                // Typesense filter syntax for multiple values: store_id:=id1 || store_id:=id2 || ...
                let store_id_filters: Vec<String> = store_ids
                    .iter()
                    .map(|id| format!("store_id:={}", id))
                    .collect();
                product_filters.push(store_id_filters.join(" || "));

                let own_id_filters: Vec<String> =
                    store_ids.iter().map(|id| format!("id:={}", id)).collect();
                store_filters.push(own_id_filters.join(" || "));
            } else {
                // No stores in this category, return early with empty results
                info!(
                    "No stores found in category '{}' for keyword '{}', skipping product search",
                    category_name, keyword.name
                );
                return Ok(AutoLinkResult {
                    stores_assigned: 0,
                    stores_updated: 0,
                    products_assigned: 0,
                    products_updated: 0,
                    services_available: 0,
                });
            }
        }

        // 3. Search Typesense for PRODUCTS matching keyword with pagination
        // Process results as they arrive (streaming) to avoid memory accumulation
        let per_page = 250; // Typesense limit per page
        let mut page = 1;
        let mut total_found = 0;
        let mut total_processed = 0;

        // Collections to accumulate (will be chunked for DB operations)
        let mut stores_to_assign: std::collections::HashMap<Uuid, f64> =
            std::collections::HashMap::new();
        let mut products_to_assign = Vec::new();
        // Note: Services are linked via stores - no separate tracking needed

        // The best `text_match` this keyword's product search produced. Results
        // are sorted `_text_match:desc`, so the first hit of the first page is
        // the maximum, and every later score divided by it lands in 0.0..=1.0 —
        // which is the range `keyword_products.relevance_score` accepts.
        let mut best_product_match: Option<f64> = None;

        // Process pages as they arrive (streaming approach)
        loop {
            let product_results = typesense
                .search_products_for_keyword_assignment(
                    &search_query,
                    product_filters.clone(), // Pass category filter
                    per_page,
                    page,
                )
                .await?;

            let hits = product_results["hits"].as_array().ok_or_else(|| {
                AppError::ParseError("Invalid Typesense response format".to_string())
            })?;

            if hits.is_empty() {
                break; // No more results
            }

            // Get total found count from first page
            if page == 1 {
                total_found = product_results["found"].as_u64().unwrap_or(0);
            }

            // 4. Extract products, services, and their stores from Typesense results
            // Process immediately (streaming) instead of accumulating in memory
            // Both products and services are in the products collection
            // Products have numeric IDs, services have "service-{id}" format
            for hit in hits {
                let document = &hit["document"];
                let raw_score = hit["text_match"].as_f64().unwrap_or(0.0);
                if best_product_match.is_none() {
                    best_product_match = Some(raw_score);
                }
                let relevance_score = normalise_text_match(raw_score, best_product_match);

                // Extract store_id and store info from both products AND services
                // Typesense product/service documents include:
                // - store_id (required)
                // - store_name (available in document)
                // - store_address (optional, available in document)
                // - store_location (optional, available in document)
                if let Some(store_id_str) = document["store_id"].as_str() {
                    if let Ok(store_id) = Uuid::parse_str(store_id_str) {
                        // Use highest relevance score for store
                        let current_score = stores_to_assign.entry(store_id).or_insert(0.0);
                        if relevance_score > *current_score {
                            *current_score = relevance_score;
                        }
                    }
                }

                // Extract product (only if it's NOT a service)
                // Services have IDs like "service-123", products have numeric IDs
                if let Some(item_id_str) = document["id"].as_str() {
                    // Check if it's a service (starts with "service-")
                    if !item_id_str.starts_with("service-") {
                        // It's a product - parse and add to products list
                        if let Ok(product_id) = item_id_str.parse::<i32>() {
                            products_to_assign.push((product_id, relevance_score));
                        }
                    }
                    // Services are automatically linked via store_id extraction above
                    // No separate keyword_services table - services come through stores
                }
            }

            total_processed += hits.len();

            // Check if we've fetched all results
            if (page * per_page) as u64 >= total_found {
                break;
            }

            page += 1;
        }

        info!(
            "Found {} total products/services matching keyword '{}' (processed {} items from {} pages)",
            total_found, keyword.name, total_processed, page
        );

        // 5. Also search Typesense for STORES directly, in case the store's own
        // name matches the keyword even though none of its products do.
        //
        // This search is constrained by `store_filters` (the keyword's category)
        // and uses the exact-match search rather than the fuzzy one a human gets
        // in a search box. Both matter: an unfiltered fuzzy search here assigned
        // every store whose name or description merely resembled the keyword to
        // that keyword, regardless of category.
        // Same normalisation basis as the product search, kept separate because
        // the two searches produce scores on unrelated scales.
        let mut best_store_match: Option<f64> = None;

        let mut store_page = 1;
        loop {
            let store_results = typesense
                .search_stores_for_keyword_assignment(
                    &search_query,
                    store_filters.clone(),
                    per_page,
                    store_page,
                )
                .await?;

            let store_hits = store_results["hits"].as_array().ok_or_else(|| {
                AppError::ParseError("Invalid Typesense response format".to_string())
            })?;

            if store_hits.is_empty() {
                break;
            }

            for hit in store_hits {
                let document = &hit["document"];
                let raw_score = hit["text_match"].as_f64().unwrap_or(0.0);
                if best_store_match.is_none() {
                    best_store_match = Some(raw_score);
                }
                let relevance_score = normalise_text_match(raw_score, best_store_match);

                if let Some(store_id_str) = document["id"].as_str() {
                    if let Ok(store_id) = Uuid::parse_str(store_id_str) {
                        let current_score = stores_to_assign.entry(store_id).or_insert(0.0);
                        if relevance_score > *current_score {
                            *current_score = relevance_score;
                        }
                    }
                }
            }

            // Check if there are more pages
            let store_found = store_results["found"].as_u64().unwrap_or(0);
            if (store_page * per_page) as u64 >= store_found {
                break;
            }

            store_page += 1;
        }

        // 6. Assign stores to keyword in database using chunked bulk operations
        // Process in chunks to avoid PostgreSQL array limits and large transactions
        const CHUNK_SIZE: usize = 5000; // Process 5k items at a time for optimal performance

        let mut stores_assigned = 0;
        let mut stores_updated = 0;

        if !stores_to_assign.is_empty() {
            let store_items: Vec<(Uuid, f64)> = stores_to_assign.into_iter().collect();

            // Process stores in chunks
            for chunk in store_items.chunks(CHUNK_SIZE) {
                let store_ids: Vec<Uuid> = chunk.iter().map(|(id, _)| *id).collect();

                // Batch check existing assignments (only automatic ones can be updated)
                let existing_stores = sqlx::query!(
                    "SELECT store_id, assignment_type FROM keyword_stores 
                     WHERE keyword_id = $1 AND store_id = ANY($2)",
                    keyword_id,
                    &store_ids[..] as &[Uuid]
                )
                .fetch_all(&self.pool)
                .await?;

                let existing_store_map: std::collections::HashMap<Uuid, String> = existing_stores
                    .into_iter()
                    .map(|row| (row.store_id, row.assignment_type))
                    .collect();

                // Separate stores into new and existing (automatic only)
                let mut stores_to_insert: Vec<(Uuid, f64)> = Vec::new();
                let mut stores_to_update: Vec<(Uuid, f64)> = Vec::new();

                for (store_id, relevance_score) in chunk.iter() {
                    if let Some(assignment_type) = existing_store_map.get(store_id) {
                        // Only update if it's automatic (don't overwrite manual)
                        if assignment_type == "automatic" {
                            stores_to_update.push((*store_id, *relevance_score));
                        }
                    } else {
                        // New assignment
                        stores_to_insert.push((*store_id, *relevance_score));
                    }
                }

                // Bulk insert new stores using unnest() for true bulk operation
                if !stores_to_insert.is_empty() {
                    let insert_store_ids: Vec<Uuid> =
                        stores_to_insert.iter().map(|(id, _)| *id).collect();
                    let insert_scores: Vec<BigDecimal> = stores_to_insert
                        .iter()
                        .map(|(_, score)| BigDecimal::from_f64(*score).unwrap_or_default())
                        .collect();

                    let result = sqlx::query!(
                        r#"
                        INSERT INTO keyword_stores 
                        (id, keyword_id, store_id, relevance_score, assignment_type, assigned_by)
                        SELECT 
                            gen_random_uuid(),
                            $1,
                            unnest($2::uuid[]),
                            unnest($3::numeric[]),
                            'automatic',
                            NULL
                        ON CONFLICT (keyword_id, store_id) DO NOTHING
                        "#,
                        keyword_id,
                        &insert_store_ids[..] as &[Uuid],
                        &insert_scores[..] as &[BigDecimal]
                    )
                    .execute(&self.pool)
                    .await?;

                    stores_assigned += result.rows_affected() as i32;
                }

                // Bulk update existing automatic stores using unnest()
                if !stores_to_update.is_empty() {
                    let update_store_ids: Vec<Uuid> =
                        stores_to_update.iter().map(|(id, _)| *id).collect();
                    let update_scores: Vec<BigDecimal> = stores_to_update
                        .iter()
                        .map(|(_, score)| BigDecimal::from_f64(*score).unwrap_or_default())
                        .collect();

                    // Use a temporary table approach for bulk updates
                    let mut tx = self.pool.begin().await?;

                    // Create temp table (use query instead of query! for temp tables)
                    sqlx::query(
                        "CREATE TEMP TABLE IF NOT EXISTS temp_store_updates (
                            store_id uuid,
                            relevance_score numeric(3,2)
                        ) ON COMMIT DROP",
                    )
                    .execute(&mut *tx)
                    .await?;

                    // Insert into temp table
                    sqlx::query(
                        r#"
                        INSERT INTO temp_store_updates (store_id, relevance_score)
                        SELECT unnest($1::uuid[]), unnest($2::numeric[])
                        "#,
                    )
                    .bind(&update_store_ids[..] as &[Uuid])
                    .bind(&update_scores[..] as &[BigDecimal])
                    .execute(&mut *tx)
                    .await?;

                    // Bulk update from temp table
                    let result = sqlx::query(
                        r#"
                        UPDATE keyword_stores ks
                        SET relevance_score = t.relevance_score,
                            updated_at = NOW()
                        FROM temp_store_updates t
                        WHERE ks.keyword_id = $1 
                          AND ks.store_id = t.store_id
                          AND ks.assignment_type = 'automatic'
                        "#,
                    )
                    .bind(keyword_id)
                    .execute(&mut *tx)
                    .await?;

                    stores_updated += result.rows_affected() as i32;
                    tx.commit().await?;
                }
            }
        }

        // 7. Assign products to keyword in database using chunked bulk operations
        // Process in chunks to avoid PostgreSQL array limits and large transactions
        let mut products_assigned = 0;
        let mut products_updated = 0;

        if !products_to_assign.is_empty() {
            // Process products in chunks (using same CHUNK_SIZE as stores)
            for chunk in products_to_assign.chunks(CHUNK_SIZE) {
                let product_ids: Vec<i32> = chunk.iter().map(|(id, _)| *id).collect();

                // Batch check existing assignments
                let existing_products = sqlx::query!(
                    "SELECT product_id, assignment_type FROM keyword_products 
                     WHERE keyword_id = $1 AND product_id = ANY($2)",
                    keyword_id,
                    &product_ids[..] as &[i32]
                )
                .fetch_all(&self.pool)
                .await?;

                let existing_product_map: std::collections::HashMap<i32, String> =
                    existing_products
                        .into_iter()
                        .map(|row| (row.product_id, row.assignment_type))
                        .collect();

                // Separate products into new and existing (automatic only)
                let mut products_to_insert: Vec<(i32, f64)> = Vec::new();
                let mut products_to_update: Vec<(i32, f64)> = Vec::new();

                for (product_id, relevance_score) in chunk.iter() {
                    if let Some(assignment_type) = existing_product_map.get(product_id) {
                        if assignment_type == "automatic" {
                            products_to_update.push((*product_id, *relevance_score));
                        }
                    } else {
                        products_to_insert.push((*product_id, *relevance_score));
                    }
                }

                // Bulk insert new products using unnest() for true bulk operation
                if !products_to_insert.is_empty() {
                    let insert_product_ids: Vec<i32> =
                        products_to_insert.iter().map(|(id, _)| *id).collect();
                    let insert_scores: Vec<BigDecimal> = products_to_insert
                        .iter()
                        .map(|(_, score)| BigDecimal::from_f64(*score).unwrap_or_default())
                        .collect();

                    let result = sqlx::query!(
                        r#"
                        INSERT INTO keyword_products 
                        (id, keyword_id, product_id, relevance_score, assignment_type, assigned_by)
                        SELECT 
                            gen_random_uuid(),
                            $1,
                            unnest($2::int[]),
                            unnest($3::numeric[]),
                            'automatic',
                            NULL
                        ON CONFLICT (keyword_id, product_id) DO NOTHING
                        "#,
                        keyword_id,
                        &insert_product_ids[..] as &[i32],
                        &insert_scores[..] as &[BigDecimal]
                    )
                    .execute(&self.pool)
                    .await?;

                    products_assigned += result.rows_affected() as i32;
                }

                // Bulk update existing automatic products using temp table
                if !products_to_update.is_empty() {
                    let update_product_ids: Vec<i32> =
                        products_to_update.iter().map(|(id, _)| *id).collect();
                    let update_scores: Vec<BigDecimal> = products_to_update
                        .iter()
                        .map(|(_, score)| BigDecimal::from_f64(*score).unwrap_or_default())
                        .collect();

                    // Use a temporary table approach for bulk updates
                    let mut tx = self.pool.begin().await?;

                    // Create temp table (use query instead of query! for temp tables)
                    sqlx::query(
                        "CREATE TEMP TABLE IF NOT EXISTS temp_product_updates (
                            product_id int,
                            relevance_score numeric(3,2)
                        ) ON COMMIT DROP",
                    )
                    .execute(&mut *tx)
                    .await?;

                    // Insert into temp table
                    sqlx::query(
                        r#"
                        INSERT INTO temp_product_updates (product_id, relevance_score)
                        SELECT unnest($1::int[]), unnest($2::numeric[])
                        "#,
                    )
                    .bind(&update_product_ids[..] as &[i32])
                    .bind(&update_scores[..] as &[BigDecimal])
                    .execute(&mut *tx)
                    .await?;

                    // Bulk update from temp table
                    let result = sqlx::query(
                        r#"
                        UPDATE keyword_products kp
                        SET relevance_score = t.relevance_score,
                            updated_at = NOW()
                        FROM temp_product_updates t
                        WHERE kp.keyword_id = $1 
                          AND kp.product_id = t.product_id
                          AND kp.assignment_type = 'automatic'
                        "#,
                    )
                    .bind(keyword_id)
                    .execute(&mut *tx)
                    .await?;

                    products_updated += result.rows_affected() as i32;
                    tx.commit().await?;
                }
            }
        }

        info!(
            "Auto-link completed for keyword '{}': {} stores assigned, {} stores updated, {} products assigned, {} products updated",
            keyword.name, stores_assigned, stores_updated, products_assigned, products_updated
        );

        Ok(AutoLinkResult {
            stores_assigned,
            stores_updated,
            products_assigned,
            products_updated,
            services_available: stores_assigned + stores_updated, // Services come from stores
        })
    }

    /// Auto-link all active keywords
    pub async fn auto_link_all_keywords(&self) -> Result<AllKeywordsAutoLinkResult, AppError> {
        // Get all active keywords
        let keywords = sqlx::query_as::<_, Keyword>(
            "SELECT id, name, description, store_category_id, icon, image_url, is_active, created_at, updated_at FROM keywords WHERE is_active = true"
        )
        .fetch_all(&self.pool)
        .await?;

        let keywords_count = keywords.len();
        info!("Starting auto-link for {} active keywords", keywords_count);

        let mut total_stores_assigned = 0;
        let mut total_stores_updated = 0;
        let mut total_products_assigned = 0;
        let mut total_products_updated = 0;
        let mut successful = 0;
        let mut failed = 0;

        for keyword in keywords {
            match self
                .auto_link_keyword_to_stores_and_products(keyword.id)
                .await
            {
                Ok(result) => {
                    total_stores_assigned += result.stores_assigned;
                    total_stores_updated += result.stores_updated;
                    total_products_assigned += result.products_assigned;
                    total_products_updated += result.products_updated;
                    successful += 1;
                }
                Err(e) => {
                    error!(
                        "Failed to auto-link keyword {} ({}): {}",
                        keyword.id, keyword.name, e
                    );
                    failed += 1;
                }
            }
        }

        info!(
            "Auto-link all keywords completed: {} successful, {} failed. Total: {} stores assigned, {} stores updated, {} products assigned, {} products updated",
            successful, failed, total_stores_assigned, total_stores_updated, total_products_assigned, total_products_updated
        );

        Ok(AllKeywordsAutoLinkResult {
            keywords_processed: keywords_count,
            successful,
            failed,
            total_stores_assigned,
            total_stores_updated,
            total_products_assigned,
            total_products_updated,
        })
    }

    /// Helper method to convert Typesense store search results to KeywordStoreResponse
    async fn convert_typesense_stores_to_responses(
        &self,
        typesense_result: serde_json::Value,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordStoreResponse>, AppError> {
        let empty_vec = vec![];
        let hits = typesense_result["hits"].as_array().unwrap_or(&empty_vec);

        let mut stores = Vec::new();

        for hit in hits {
            if let Some(document) = hit["document"].as_object() {
                // Typesense store documents use `store_image_url` (see typesense_service schema).
                let image_url = document["store_image_url"]
                    .as_str()
                    .map(|s| s.to_string())
                    .or_else(|| document["image_url"].as_str().map(|s| s.to_string()));

                let store_response = crate::models::keyword::keyword::KeywordStoreResponse {
                    id: document["id"]
                        .as_str()
                        .and_then(|s| Uuid::parse_str(s).ok())
                        .unwrap_or_else(|| Uuid::new_v4()),
                    name: document["store_name"].as_str().unwrap_or("Unknown Store").to_string(),
                    description: document["description"].as_str().map(|s| s.to_string()),
                    image_url,
                    address: document["store_address"].as_str().map(|s| s.to_string()),
                    latitude: document["latitude"].as_f64(),
                    longitude: document["longitude"].as_f64(),
                    distance_km: hit["geo_distance_meters"]
                        .as_object()
                        .and_then(|geo| geo["location"].as_f64())
                        .map(|meters| meters / 1000.0),
                    rating: Some(document["rating"].as_f64().unwrap_or(0.0)),
                    total_reviews: document["total_reviews"].as_i64().unwrap_or(0),
                    is_open: document["is_open"].as_bool().unwrap_or(true),
                    response_time_hours: Some(document["response_time_hours"].as_f64().unwrap_or(0.0)),
                    relevance_score: hit["text_match"].as_f64().unwrap_or(0.0),
                    contact_phone: Some(document["contact_phone"].as_str().filter(|s| !s.is_empty()).unwrap_or("Contact via App").to_string()),
                    business_hours: Some(document["business_hours"].as_str().filter(|s| !s.is_empty()).unwrap_or("Contact vendor for hours").to_string()),
                    services: document["services"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_else(Vec::new),
                    verified: document["is_verified"].as_bool().unwrap_or(false),
                    average_price: Some(document["average_price"].as_f64().unwrap_or(0.0)),
                };
                stores.push(store_response);
            }
        }

        Ok(stores)
    }

    /// Helper method to convert Typesense product search results to KeywordProductResponse
    async fn convert_typesense_products_to_responses(
        &self,
        typesense_result: serde_json::Value,
    ) -> Result<Vec<crate::models::keyword::keyword::KeywordProductResponse>, AppError> {
        let empty_vec = vec![];
        let hits = typesense_result["hits"].as_array().unwrap_or(&empty_vec);

        let mut products = Vec::new();

        for hit in hits {
            if let Some(document) = hit["document"].as_object() {
                let product_response = crate::models::keyword::keyword::KeywordProductResponse {
                    id: document["id"]
                        .as_str()
                        .unwrap_or("0")
                        .parse::<i32>()
                        .unwrap_or(0),
                    name: document["product_name"].as_str().unwrap_or("").to_string(),
                    description: if document["description"].as_str().unwrap_or("").is_empty() {
                        None
                    } else {
                        document["description"].as_str().map(|s| s.to_string())
                    },
                    price: document["price"].as_f64(),
                    currency: "NGN".to_string(),
                    image_urls: document["image_urls"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_else(Vec::new),
                    store: KeywordProductStoreInfo {
                        id: Uuid::parse_str(document["store_id"].as_str().unwrap_or(""))
                            .unwrap_or_else(|_| Uuid::new_v4()),
                        name: document["store_name"].as_str().unwrap_or("").to_string(),
                        distance_km: hit["geo_distance_meters"]
                            .as_object()
                            .and_then(|geo| geo["location"].as_f64())
                            .map(|meters| meters / 1000.0),
                    },
                    category: document["category_id"].as_str().map(|s| s.to_string()),
                    availability: if document["is_available"].as_bool().unwrap_or(true) {
                        "available".to_string()
                    } else {
                        "out_of_stock".to_string()
                    },
                    relevance_score: hit["text_match"].as_f64().unwrap_or(0.0),
                    view_count: document["view_count"].as_i64().unwrap_or(0),
                    rating: document["rating"].as_f64(),
                };
                products.push(product_response);
            }
        }

        Ok(products)
    }

    /// Get paginated products for a keyword (for discovery screen products tab)
    pub async fn get_keyword_products(
        &self,
        keyword_id: Uuid,
        query: crate::models::keyword::keyword::ProductsQuery,
    ) -> Result<crate::models::keyword::keyword::KeywordProductsResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count
        let total_count = self.get_keyword_product_count(keyword_id).await?;

        // Build query with filters
        let mut query_builder = sqlx::QueryBuilder::new(
            r#"
            SELECT 
                p.id,
                p.product_name,
                p.description,
                p.price,
                p.store_id,
                s.name as store_name,
                s.logo_image_id as store_logo_image_id,
                s.latitude as store_latitude,
                s.longitude as store_longitude,
                COALESCE(AVG(sr.rating), 0) as rating
            FROM products p
            INNER JOIN keyword_products kp ON p.id = kp.product_id
            INNER JOIN stores s ON p.store_id = s.id
            LEFT JOIN store_reviews sr ON s.id = sr.store_id
            WHERE kp.keyword_id = "#,
        );
        query_builder.push_bind(keyword_id);
        query_builder.push(" AND p.status = 'active' AND s.status = 'active' AND s.is_hidden = false");
        
        // Add rating filter
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_only" {
                query_builder.push(" GROUP BY p.id, p.product_name, p.description, p.price, p.store_id, s.name, s.logo_image_id, s.latitude, s.longitude HAVING AVG(sr.rating) >= 4.0");
            }
        } else {
            query_builder.push(" GROUP BY p.id, p.product_name, p.description, p.price, p.store_id, s.name, s.logo_image_id, s.latitude, s.longitude");
        }

        // Add sorting
        if let Some(ref sort) = query.product_sort {
            match sort.as_str() {
                "price_asc" => query_builder.push(" ORDER BY p.price ASC NULLS LAST"),
                "price_desc" => query_builder.push(" ORDER BY p.price DESC NULLS LAST"),
                _ => query_builder.push(" ORDER BY p.product_name ASC"),
            };
        } else if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_first" {
                query_builder.push(" ORDER BY rating DESC, p.product_name ASC");
            } else {
                query_builder.push(" ORDER BY p.product_name ASC");
            }
        } else {
            query_builder.push(" ORDER BY p.product_name ASC");
        }

        query_builder.push(" LIMIT ");
        query_builder.push_bind(limit as i64);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset as i64);

        let rows = query_builder.build().fetch_all(&self.pool).await?;

        let delivery_url = std::env::var("CLOUDFLARE_DELIVERY_URL")
            .unwrap_or_else(|_| "https://imagedelivery.net/your-account-hash".to_string());

        let mut products = Vec::new();
        for row in rows {
            let product_id: i32 = row.get("id");
            let store_id: Uuid = row.get("store_id");
            let store_logo_image_id: Option<String> = row.get("store_logo_image_id");
            let store_latitude: Option<f64> = row.get("store_latitude");
            let store_longitude: Option<f64> = row.get("store_longitude");

            // Calculate distance if user coordinates provided
            let distance_km = if let (Some(lat), Some(lng), Some(store_lat), Some(store_lng)) =
                (query.latitude, query.longitude, store_latitude, store_longitude)
            {
                Some(Self::calculate_distance_km(lat, lng, store_lat, store_lng))
            } else {
                None
            };

            // Get product images
            let image_rows = sqlx::query!(
                "SELECT image_id FROM product_images WHERE product_id = $1 ORDER BY display_order",
                product_id
            )
            .fetch_all(&self.pool)
            .await?;

            let image_urls: Vec<String> = image_rows
                .iter()
                .map(|r| format!("{}/{}/public", delivery_url, r.image_id))
                .collect();

            let store_image_url = store_logo_image_id
                .map(|id| format!("{}/{}/public", delivery_url, id));

            products.push(crate::models::keyword::keyword::KeywordProductResponse {
                id: product_id,
                name: row.get("product_name"),
                description: row.get("description"),
                price: row.try_get::<Option<f64>, _>("price").ok().flatten(),
                currency: "NGN".to_string(),
                image_urls,
                store: crate::models::keyword::keyword::KeywordProductStoreInfo {
                    id: store_id,
                    name: row.get("store_name"),
                    distance_km,
                },
                category: None,
                availability: "available".to_string(),
                relevance_score: 1.0,
                view_count: 0,
                rating: row.try_get::<Option<f64>, _>("rating").ok().flatten(),
            });
        }

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::keyword::keyword::KeywordProductsResponse {
            products,
            meta: crate::models::keyword::keyword::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }

    /// Get paginated services for a keyword (for discovery screen services tab)
    pub async fn get_keyword_services(
        &self,
        keyword_id: Uuid,
        query: crate::models::keyword::keyword::ServicesQuery,
    ) -> Result<crate::models::keyword::keyword::KeywordServicesResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count
        let total_count = self.get_keyword_service_count(keyword_id).await?;

        // Build query with filters
        let mut query_builder = sqlx::QueryBuilder::new(
            r#"
            SELECT 
                serv.id,
                serv.service_name,
                serv.description,
                serv.pricing_type,
                serv.store_id,
                s.name as store_name,
                s.logo_image_id as store_logo_image_id,
                s.latitude as store_latitude,
                s.longitude as store_longitude,
                s.updated_at as store_updated_at,
                COALESCE(AVG(sr.rating), 0) as rating
            FROM services serv
            INNER JOIN keyword_stores ks ON serv.store_id = ks.store_id
            INNER JOIN stores s ON serv.store_id = s.id
            LEFT JOIN store_reviews sr ON s.id = sr.store_id
            WHERE ks.keyword_id = "#,
        );
        query_builder.push_bind(keyword_id);
        query_builder.push(" AND serv.status = 'active' AND s.status = 'active' AND s.is_hidden = false");

        // Add rating filter
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_only" {
                query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at HAVING AVG(sr.rating) >= 4.0");
            } else {
                query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at");
            }
        } else {
            query_builder.push(" GROUP BY serv.id, serv.service_name, serv.description, serv.pricing_type, serv.store_id, s.name, s.logo_image_id, s.latitude, s.longitude, s.updated_at");
        }

        // Add activity filter
        if let Some(ref activity) = query.activity {
            if activity == "online" {
                // Online means updated in last 5 minutes
                query_builder.push(" AND s.updated_at >= NOW() - INTERVAL '5 minutes'");
            } else if activity == "online_recently" {
                // Online recently means updated in last 24 hours
                query_builder.push(" AND s.updated_at >= NOW() - INTERVAL '24 hours'");
            }
        }

        // Add sorting
        if let Some(ref rating_filter) = query.rating {
            if rating_filter == "top_rated_first" {
                query_builder.push(" ORDER BY rating DESC, serv.service_name ASC");
            } else {
                query_builder.push(" ORDER BY serv.service_name ASC");
            }
        } else {
            query_builder.push(" ORDER BY serv.service_name ASC");
        }

        query_builder.push(" LIMIT ");
        query_builder.push_bind(limit as i64);
        query_builder.push(" OFFSET ");
        query_builder.push_bind(offset as i64);

        let rows = query_builder.build().fetch_all(&self.pool).await?;

        let delivery_url = std::env::var("CLOUDFLARE_DELIVERY_URL")
            .unwrap_or_else(|_| "https://imagedelivery.net/your-account-hash".to_string());

        let mut services = Vec::new();
        for row in rows {
            let service_id: i32 = row.get("id");
            let store_id: Uuid = row.get("store_id");
            let store_logo_image_id: Option<String> = row.get("store_logo_image_id");
            let store_latitude: Option<f64> = row.get("store_latitude");
            let store_longitude: Option<f64> = row.get("store_longitude");

            // Calculate distance if user coordinates provided
            let distance_km = if let (Some(lat), Some(lng), Some(store_lat), Some(store_lng)) =
                (query.latitude, query.longitude, store_latitude, store_longitude)
            {
                Some(Self::calculate_distance_km(lat, lng, store_lat, store_lng))
            } else {
                None
            };

            // Get service image (first one)
            let image_row = sqlx::query(
                "SELECT image_id FROM service_images WHERE service_id = $1 ORDER BY display_order LIMIT 1"
            )
            .bind(service_id)
            .fetch_optional(&self.pool)
            .await?;

            let image_url = image_row.map(|r| {
                let image_id: String = r.get("image_id");
                format!("{}/{}/public", delivery_url, image_id)
            });

            services.push(crate::models::keyword::keyword::KeywordServiceResponse {
                id: service_id,
                name: row.get("service_name"),
                description: row.get("description"),
                price: None, // Services use pricing_type, not fixed price
                image_url,
                store: crate::models::keyword::keyword::KeywordProductStoreInfo {
                    id: store_id,
                    name: row.get("store_name"),
                    distance_km,
                },
                category: None,
                availability: "available".to_string(),
                relevance_score: 1.0,
                view_count: 0,
                rating: row.try_get::<Option<f64>, _>("rating").ok().flatten(),
            });
        }

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::keyword::keyword::KeywordServicesResponse {
            services,
            meta: crate::models::keyword::keyword::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }

    /// Get paginated reviews for a keyword (for discovery screen reviews tab)
    pub async fn get_keyword_reviews(
        &self,
        keyword_id: Uuid,
        query: crate::models::keyword::keyword::ReviewsQuery,
    ) -> Result<crate::models::keyword::keyword::KeywordReviewsResponse, AppError> {
        let page = query.page.unwrap_or(1).max(1);
        let limit = query.limit.unwrap_or(20).min(50).max(1);
        let offset = (page - 1) * limit;

        // Get total count
        let total_count = self.get_keyword_review_count(keyword_id).await?;

        // Get reviews
        let rows = sqlx::query(
            r#"
            SELECT 
                sr.id,
                sr.store_id,
                sr.user_id,
                sr.rating,
                sr.review_text,
                sr.created_at,
                s.name as store_name,
                s.logo_image_id as store_logo_image_id,
                COALESCE(u.first_name || ' ' || u.last_name, u.first_name, u.last_name, 'Anonymous') as user_name,
                u.profile_image_id as user_profile_image_id
            FROM store_reviews sr
            INNER JOIN keyword_stores ks ON sr.store_id = ks.store_id
            INNER JOIN stores s ON sr.store_id = s.id
            LEFT JOIN users u ON sr.user_id = u.id
            WHERE ks.keyword_id = $1
                AND s.status = 'active'
                AND s.is_hidden = false
            ORDER BY sr.created_at DESC
            LIMIT $2 OFFSET $3
            "#
        )
        .bind(keyword_id)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&self.pool)
        .await?;

        let delivery_url = std::env::var("CLOUDFLARE_DELIVERY_URL")
            .unwrap_or_else(|_| "https://imagedelivery.net/your-account-hash".to_string());

        let reviews: Vec<crate::models::keyword::keyword::KeywordReviewResponse> = rows
            .iter()
            .map(|row| crate::models::keyword::keyword::KeywordReviewResponse {
                id: row.get("id"),
                store_id: row.get("store_id"),
                store_name: row.get("store_name"),
                user_name: row.get("user_name"),
                rating: row.get::<f64, _>("rating") as i32,
                comment: row.get::<Option<String>, _>("review_text").unwrap_or_default(),
                created_at: row.get("created_at"),
                verified_purchase: false, // Not tracked in current schema
            })
            .collect();

        let last_page = ((total_count as f64) / (limit as f64)).ceil() as i32;

        Ok(crate::models::keyword::keyword::KeywordReviewsResponse {
            reviews,
            meta: crate::models::keyword::keyword::PaginationMeta {
                current_page: page,
                last_page,
                total: total_count,
                per_page: limit,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::normalise_text_match;

    /// Typesense `text_match` values are packed int64s in the order of 10^18.
    /// These are two real-shaped scores: a strong match and a much weaker one.
    const STRONG: f64 = 578_730_123_365_187_705.0;
    const WEAK: f64 = 144_682_530_841_296_926.0;

    #[test]
    fn the_best_match_scores_one() {
        assert_eq!(normalise_text_match(STRONG, Some(STRONG)), 1.0);
    }

    #[test]
    fn a_weaker_match_scores_below_the_best() {
        // The regression this function exists for: the old code clamped with
        // `raw.min(1.0)`, so STRONG and WEAK both stored 1.00 and the ordering
        // was lost before it ever reached the database.
        let strong = normalise_text_match(STRONG, Some(STRONG));
        let weak = normalise_text_match(WEAK, Some(STRONG));

        assert!(
            weak < strong,
            "a weaker text_match must score lower: weak={weak}, strong={strong}"
        );
        assert!((weak - 0.25).abs() < 1e-9, "expected ~0.25, got {weak}");
    }

    #[test]
    fn every_score_lands_in_the_range_the_column_accepts() {
        // relevance_score is DECIMAL(3,2) CHECK (>= 0.0 AND <= 1.0); a value
        // outside that range fails the insert rather than the assignment.
        for raw in [0.0, WEAK, STRONG, f64::MAX] {
            let score = normalise_text_match(raw, Some(STRONG));
            assert!(
                (0.0..=1.0).contains(&score),
                "score {score} out of range for raw={raw}"
            );
        }
    }

    #[test]
    fn an_unusable_basis_scores_zero_rather_than_inventing_a_ranking() {
        assert_eq!(normalise_text_match(STRONG, None), 0.0);
        assert_eq!(normalise_text_match(STRONG, Some(0.0)), 0.0);
        assert_eq!(normalise_text_match(STRONG, Some(f64::NAN)), 0.0);
        assert_eq!(normalise_text_match(f64::NAN, Some(STRONG)), 0.0);
    }
}

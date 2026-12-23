use crate::errors::AppError;
use crate::models::recommendation::*;
use crate::services::typesense_service::TypesenseService;
use chrono::{Duration, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

pub struct RecommendationService {
    pool: PgPool,
    typesense_service: TypesenseService,
}

impl RecommendationService {
    pub fn new(pool: PgPool, typesense_service: TypesenseService) -> Self {
        Self {
            pool,
            typesense_service,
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

    /// Get store coordinates from database
    async fn get_store_coordinates(&self, store_id: Uuid) -> Result<Option<(f64, f64)>, AppError> {
        let result = sqlx::query!(
            "SELECT latitude, longitude FROM stores WHERE id = $1",
            store_id
        )
        .fetch_optional(&self.pool)
        .await?;

        match result {
            Some(row) => {
                if let (Some(lat), Some(lng)) = (row.latitude, row.longitude) {
                    Ok(Some((lat, lng)))
                } else {
                    Ok(None)
                }
            }
            None => Ok(None),
        }
    }

    /// Get top vendors by labels with location filtering
    pub async fn get_top_vendors_by_labels(
        &self,
        labels: Vec<String>,
        lat: Option<f64>,
        lng: Option<f64>,
        radius_km: f64,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let query = labels.join(" ");

        let results = if let (Some(latitude), Some(longitude)) = (lat, lng) {
            // Use geo search for location-based filtering
            self.typesense_service
                .geo_search_stores(&query, latitude, longitude, radius_km, None, limit)
                .await?
        } else {
            // Use regular search without location filtering
            self.typesense_service
                .search_stores_with_filters(&query, vec![], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(results)
    }

    /// Get vendors near user location
    pub async fn get_vendors_near_you(
        &self,
        lat: f64,
        lng: f64,
        distance: f64,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        // Get stores near the location
        let store_results = self
            .typesense_service
            .geo_search_stores("*", lat, lng, distance, None, limit)
            .await?;

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Get vendors with products under a specific price
    pub async fn get_vendors_under_price(
        &self,
        max_price: Option<f64>,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        max_distance_km: f64,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        // Use a very high default price if none is provided
        let max_price = max_price.unwrap_or(9999.0);

        // Filter stores by average price using Typesense
        let price_filter = format!("average_price:<={}", max_price);
        let active_filter = "is_store_open:true".to_string();
        let filters = vec![price_filter, active_filter];

        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            // Use geo-search if location is provided
            self.typesense_service
                .geo_search_stores("*", lat, lng, max_distance_km, Some(filters), limit)
                .await?
        } else {
            // Use regular search with sorting by average price (ascending)
            self.typesense_service
                .search_stores_with_filters(
                    "*",
                    filters,
                    "average_price:asc,store_rating:desc",
                    limit,
                )
                .await?
        };

        let mut recommendations =
            self.convert_typesense_stores_to_recommendations(store_results)?;

        // Enhance recommendations with additional data
        for recommendation in &mut recommendations {
            // Calculate distance if user location is provided
            if let (Some(user_lat), Some(user_lng)) = (user_lat, user_lng) {
                if let Ok(Some((store_lat, store_lng))) =
                    self.get_store_coordinates(recommendation.id).await
                {
                    recommendation.distance_km = Some(Self::calculate_distance_km(
                        user_lat, user_lng, store_lat, store_lng,
                    ));
                }
            }

            // Get store rating and review count
            if let Ok((rating, review_count)) =
                self.get_store_rating_and_reviews(recommendation.id).await
            {
                recommendation.rating = rating.unwrap_or(0.0);
                recommendation.review_count = review_count;
            }
        }

        Ok(recommendations)
    }

    /// Get vendors with new arrivals (stores with products created in the last 30 days)
    pub async fn get_vendors_with_new_arrivals(
        &self,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let thirty_days_ago = Utc::now() - Duration::days(30);

        log::info!(
            "New arrivals search: Looking for products created after timestamp: {} ({})",
            thirty_days_ago.timestamp(),
            thirty_days_ago
        );

        // Step 1: Find products created in the last 30 days
        let product_date_filter = format!("created_at:>{}", thirty_days_ago.timestamp());

        log::info!("Product search filter: {}", product_date_filter);

        let product_results = self
            .typesense_service
            .search_products_with_filters("*", vec![product_date_filter], "created_at:desc", 250)
            .await?;

        log::info!(
            "Found {} products matching criteria",
            product_results["hits"]
                .as_array()
                .map(|h| h.len())
                .unwrap_or(0)
        );

        // Step 2: Extract store IDs that have products created in the last 30 days
        let qualifying_store_ids = self.extract_store_ids_from_results(&product_results)?;

        log::info!(
            "Extracted {} unique store IDs: {:?}",
            qualifying_store_ids.len(),
            qualifying_store_ids
        );

        if qualifying_store_ids.is_empty() {
            log::warn!("No store IDs found from products, returning empty result");
            return Ok(vec![]);
        }

        // Get store details for these qualifying stores, ensuring they are open
        // Create filter for qualifying stores - remove quotes from UUIDs
        let store_ids_without_quotes: Vec<String> = qualifying_store_ids
            .iter()
            .map(|id| id.trim_matches('"').to_string())
            .collect();
        let store_filter = format!("id:[{}]", store_ids_without_quotes.join(","));
        let store_status_filter = "is_store_open:true".to_string();

        log::info!(
            "Store search filters: {} && {}",
            store_filter,
            store_status_filter
        );

        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores(
                    "*",
                    lat,
                    lng,
                    20.0,
                    Some(vec![store_filter, store_status_filter]),
                    limit,
                )
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters(
                    "*",
                    vec![store_filter, store_status_filter],
                    "created_at:desc",
                    limit,
                )
                .await?
        };

        log::info!(
            "Found {} stores matching criteria",
            store_results["hits"]
                .as_array()
                .map(|h| h.len())
                .unwrap_or(0)
        );

        let mut recommendations =
            self.convert_typesense_stores_to_recommendations(store_results)?;

        // Calculate distance if user location is provided
        if let (Some(user_lat), Some(user_lng)) = (user_lat, user_lng) {
            log::debug!(
                "Calculating distances for {} stores with user location: ({}, {})",
                recommendations.len(),
                user_lat,
                user_lng
            );
            for recommendation in &mut recommendations {
                match self.get_store_coordinates(recommendation.id).await {
                    Ok(Some((store_lat, store_lng))) => {
                        let distance =
                            Self::calculate_distance_km(user_lat, user_lng, store_lat, store_lng);
                        log::debug!(
                            "Store {} coordinates: ({}, {}), distance: {:.2} km",
                            recommendation.id,
                            store_lat,
                            store_lng,
                            distance
                        );
                        recommendation.distance_km = Some(distance);
                    }
                    Ok(None) => {
                        log::debug!(
                            "Store {} has no coordinates, setting distance to 0",
                            recommendation.id
                        );
                        recommendation.distance_km = Some(0.0);
                    }
                    Err(e) => {
                        log::error!(
                            "Error getting coordinates for store {}: {}",
                            recommendation.id,
                            e
                        );
                        recommendation.distance_km = Some(0.0);
                    }
                }
            }
        } else {
            log::debug!("No user location provided, distance_km will remain null");
        }

        log::info!(
            "Returning {} vendors with new arrivals",
            recommendations.len()
        );

        Ok(recommendations)
    }

    /// Get trending vendors (stores with high-performing products)
    pub async fn get_trending_vendors(
        &self,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let view_filter = "view_count:>10".to_string();

        // Find trending products
        let product_results = self
            .typesense_service
            .search_products_with_filters(
                "*",
                vec![view_filter],
                "view_count:desc,purchase_count:desc",
                limit * 3,
            )
            .await?;

        // Extract unique store IDs from trending products
        let store_ids = self.extract_store_ids_from_results(&product_results)?;

        if store_ids.is_empty() {
            return Ok(vec![]);
        }

        // Get store details for these stores
        let store_filter = format!("id:[{}]", store_ids.join(","));
        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores("*", lat, lng, 15.0, Some(vec![store_filter]), limit)
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters("*", vec![store_filter], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Get vendors with flash sales (stores with discounted and featured products)
    pub async fn get_vendors_with_flash_sales(
        &self,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let discount_filter = "discount_percentage:>0".to_string();
        let featured_filter = "is_featured:true".to_string();

        // Find products with flash sales
        let product_results = self
            .typesense_service
            .search_products_with_filters(
                "*",
                vec![discount_filter, featured_filter],
                "discount_percentage:desc",
                limit * 3,
            )
            .await?;

        // Extract unique store IDs from flash sale products
        let store_ids = self.extract_store_ids_from_results(&product_results)?;

        if store_ids.is_empty() {
            return Ok(vec![]);
        }

        // Get store details for these stores
        let store_filter = format!("id:[{}]", store_ids.join(","));
        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores("*", lat, lng, 25.0, Some(vec![store_filter]), limit)
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters("*", vec![store_filter], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Get vendors with fast selling products (stores with high sales velocity)
    pub async fn get_vendors_with_fast_selling(
        &self,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        // Find fast selling products (high purchase count in recent period)
        let purchase_filter = "purchase_count:>5".to_string();
        let product_results = self
            .typesense_service
            .search_products_with_filters(
                "*",
                vec![purchase_filter],
                "purchase_count:desc",
                limit * 3,
            )
            .await?;

        // Extract unique store IDs from fast selling products
        let store_ids = self.extract_store_ids_from_results(&product_results)?;

        if store_ids.is_empty() {
            return Ok(vec![]);
        }

        // Get store details for these stores
        let store_filter = format!("id:[{}]", store_ids.join(","));
        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores("*", lat, lng, 20.0, Some(vec![store_filter]), limit)
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters("*", vec![store_filter], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Get today's spotlight stores (featured stores)
    pub async fn get_todays_spotlight(
        &self,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let featured_filter = "is_verified:true".to_string();
        let results = self
            .typesense_service
            .search_stores_with_filters("*", vec![featured_filter], "store_rating:desc", limit)
            .await?;

        self.convert_typesense_stores_to_recommendations(results)
    }

    /// Get products by category
    pub async fn get_products_by_category(
        &self,
        category: &str,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationProduct>, AppError> {
        let category_filter = format!("category:={}", category);
        let results = self
            .typesense_service
            .search_products_with_filters("*", vec![category_filter], "rating:desc", limit)
            .await?;

        self.convert_typesense_products_to_recommendations(results, user_lat, user_lng)
            .await
    }

    /// Get personalized vendor recommendations based on user interactions
    pub async fn get_personalized_vendor_recommendations(
        &self,
        user_id: Uuid,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        // Get user's interaction history from database
        let user_categories = self.get_user_preferred_categories(user_id).await?;

        if user_categories.is_empty() {
            // Fallback to trending vendors if no user history
            return self
                .get_trending_vendors(user_lat, user_lng, limit, _offset)
                .await;
        }

        // Search for products in user's preferred categories to find relevant stores
        let category_filter = format!("category_id:[{}]", user_categories.join(","));
        let product_results = self
            .typesense_service
            .search_products_with_filters(
                "*",
                vec![category_filter],
                "view_count:desc,created_at:desc",
                limit * 3,
            )
            .await?;

        // Extract unique store IDs from products
        let store_ids = self.extract_store_ids_from_results(&product_results)?;

        if store_ids.is_empty() {
            return Ok(vec![]);
        }

        // Get store details for these stores
        let store_filter = format!("id:[{}]", store_ids.join(","));
        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores("*", lat, lng, 30.0, Some(vec![store_filter]), limit)
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters("*", vec![store_filter], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Get vendors where user has purchased before (buy again vendors)
    pub async fn get_buy_again_vendors(
        &self,
        user_id: Uuid,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
        limit: usize,
        _offset: usize,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        // Get user's purchase history from database
        let purchased_product_ids = self.get_user_purchase_history(user_id).await?;

        if purchased_product_ids.is_empty() {
            return Ok(vec![]);
        }

        // Search for these specific products to get their store IDs
        let product_filter = format!("id:[{}]", purchased_product_ids.join(","));
        let product_results = self
            .typesense_service
            .search_products_with_filters("*", vec![product_filter], "created_at:desc", limit * 3)
            .await?;

        // Extract unique store IDs from purchased products
        let store_ids = self.extract_store_ids_from_results(&product_results)?;

        if store_ids.is_empty() {
            return Ok(vec![]);
        }

        // Get store details for these stores
        let store_filter = format!("id:[{}]", store_ids.join(","));
        let store_results = if let (Some(lat), Some(lng)) = (user_lat, user_lng) {
            self.typesense_service
                .geo_search_stores("*", lat, lng, 30.0, Some(vec![store_filter]), limit)
                .await?
        } else {
            self.typesense_service
                .search_stores_with_filters("*", vec![store_filter], "store_rating:desc", limit)
                .await?
        };

        self.convert_typesense_stores_to_recommendations(store_results)
    }

    /// Helper method to get user's preferred categories from database
    async fn get_user_preferred_categories(&self, user_id: Uuid) -> Result<Vec<String>, AppError> {
        let categories = sqlx::query_scalar!(
            "SELECT p.category_id FROM user_product_interactions upi 
             JOIN products p ON p.id = upi.product_id 
             WHERE upi.user_id = $1 AND upi.interaction_type IN ('view', 'purchase') 
             GROUP BY p.category_id 
             ORDER BY MAX(upi.last_interaction) DESC LIMIT 10",
            user_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(categories.into_iter().map(|id| id.to_string()).collect())
    }

    /// Helper method to get user's purchase history from database
    async fn get_user_purchase_history(&self, user_id: Uuid) -> Result<Vec<String>, AppError> {
        let product_ids = sqlx::query_scalar!(
            "SELECT upi.product_id FROM user_product_interactions upi
             WHERE upi.user_id = $1 AND upi.interaction_type = 'purchase'
             GROUP BY upi.product_id
             ORDER BY MAX(upi.last_interaction) DESC LIMIT 20",
            user_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(product_ids.into_iter().map(|id| id.to_string()).collect())
    }

    /// Extract store IDs from Typesense store search results
    fn extract_store_ids_from_store_results(
        &self,
        results: &Value,
    ) -> Result<Vec<String>, AppError> {
        let hits = results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid search results format".to_string()))?;

        let store_ids: Vec<String> = hits
            .iter()
            .filter_map(|hit| hit["document"]["id"].as_str())
            .map(|id| format!("\"{}\"", id))
            .collect();

        Ok(store_ids)
    }

    /// Extract store IDs from Typesense product search results
    fn extract_store_ids_from_results(&self, results: &Value) -> Result<Vec<String>, AppError> {
        let hits = results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid search results format".to_string()))?;

        let store_ids: Vec<String> = hits
            .iter()
            .filter_map(|hit| hit["document"]["store_id"].as_str())
            .map(|id| format!("\"{}\"", id))
            .collect();

        Ok(store_ids)
    }

    /// Convert Typesense store search results to RecommendationStore
    fn convert_typesense_stores_to_recommendations(
        &self,
        results: Value,
    ) -> Result<Vec<RecommendationStore>, AppError> {
        let hits = results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid search results format".to_string()))?;

        let recommendations: Result<Vec<RecommendationStore>, AppError> = hits
            .iter()
            .map(|hit| {
                let doc = &hit["document"];

                // Parse created_at from timestamp
                let created_at = doc["created_at"]
                    .as_i64()
                    .map(|timestamp| {
                        chrono::DateTime::from_timestamp(timestamp, 0)
                            .unwrap_or_else(|| chrono::Utc::now())
                    })
                    .unwrap_or_else(|| chrono::Utc::now());

                // Handle image URL - convert empty string to None, this represents the store's logo
                let image_url = doc["store_image_url"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());

                Ok(RecommendationStore {
                    id: Uuid::parse_str(doc["id"].as_str().unwrap_or_default()).unwrap_or_default(),
                    user_id: Uuid::parse_str(doc["user_id"].as_str().unwrap_or_default())
                        .unwrap_or_default(),
                    name: doc["store_name"]
                        .as_str()
                        .unwrap_or("Unknown Store")
                        .to_string(),
                    description: doc["description"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string()),
                    image_url,
                    rating: doc["store_rating"].as_f64().unwrap_or(0.0),
                    review_count: 0, // Will be calculated separately if needed
                    is_active: doc["is_store_open"].as_bool().unwrap_or(true),
                    created_at,
                    distance_km: None, // Will be calculated if user location is provided
                    labels: doc["store_keywords"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                    product_count: doc["total_products"].as_i64().unwrap_or(0) as i32,
                    relevance_score: hit
                        .get("text_match")
                        .and_then(|v| v.as_f64())
                        .or_else(|| {
                            hit.get("text_match_info")
                                .and_then(|info| info.get("score"))
                                .and_then(|score| score.as_f64())
                        })
                        .or(Some(1.0)), // Default relevance score for wildcard searches
                    average_price: doc["average_price"].as_f64(),
                })
            })
            .collect();

        recommendations
    }

    /// Get average price for products in a store
    async fn get_store_average_price(&self, store_id: Uuid) -> Result<f64, AppError> {
        let result = sqlx::query!(
            "SELECT AVG(price) as avg_price FROM products WHERE store_id = $1 AND status = 'Available'",
            store_id
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(result.avg_price.unwrap_or(0.0) as f64)
    }

    /// Get store rating and review count
    async fn get_store_rating_and_reviews(
        &self,
        store_id: Uuid,
    ) -> Result<(Option<f64>, i32), AppError> {
        let result = sqlx::query!(
            "SELECT AVG(rating) as avg_rating, COUNT(*) as review_count FROM store_ratings WHERE store_id = $1",
            store_id
        )
        .fetch_one(&self.pool)
        .await?;

        let avg_rating = result.avg_rating.map(|r| r as f64);
        let review_count = result.review_count.unwrap_or(0) as i32;

        Ok((avg_rating, review_count))
    }

    /// Convert Typesense product search results to RecommendationProduct
    async fn convert_typesense_products_to_recommendations(
        &self,
        results: Value,
        user_lat: Option<f64>,
        user_lng: Option<f64>,
    ) -> Result<Vec<RecommendationProduct>, AppError> {
        let hits = results["hits"]
            .as_array()
            .ok_or_else(|| AppError::ParseError("Invalid search results format".to_string()))?;

        let mut recommendations = Vec::new();

        for hit in hits {
            let doc = &hit["document"];

            // Extract image URLs from the array if available
            let image_url = doc["image_urls"]
                .as_array()
                .and_then(|urls| urls.first())
                .and_then(|url| url.as_str())
                .map(|s| s.to_string());

            // Parse created_at timestamp
            let created_at = doc["created_at"]
                .as_i64()
                .map(|timestamp| chrono::DateTime::from_timestamp(timestamp, 0))
                .flatten()
                .unwrap_or_else(|| chrono::Utc::now());

            // Get store ID and calculate average price
            let store_id =
                Uuid::parse_str(doc["store_id"].as_str().unwrap_or_default()).unwrap_or_default();
            let average_price = self.get_store_average_price(store_id).await.unwrap_or(0.0);

            // Calculate distance if user coordinates are provided
            let distance_km = if let (Some(user_lat), Some(user_lng)) = (user_lat, user_lng) {
                match self.get_store_coordinates(store_id).await? {
                    Some((store_lat, store_lng)) => Some(Self::calculate_distance_km(
                        user_lat, user_lng, store_lat, store_lng,
                    )),
                    None => Some(0.0), // Default to 0 if store coordinates not available
                }
            } else {
                Some(0.0) // Default to 0 if user coordinates not provided
            };

            let recommendation = RecommendationProduct {
                user_id: Uuid::parse_str(doc["user_id"].as_str().unwrap_or_default())
                    .unwrap_or_default(),
                id: doc["id"]
                    .as_str()
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(0),
                price: average_price,
                image_url,
                store_id,
                store_name: doc["store_name"].as_str().unwrap_or_default().to_string(),
                category: doc["category_id"].as_str().map(|s| s.to_string()),
                rating: 4.5, // Default rating
                review_count: 0,
                is_available: doc["status"]
                    .as_str()
                    .map(|s| s == "Available")
                    .unwrap_or(true),
                created_at,
                distance_km,
                relevance_score: Some(hit["text_match"].as_f64().unwrap_or(1.0)), // Use text_match score
            };

            recommendations.push(recommendation);
        }

        Ok(recommendations)
    }
}

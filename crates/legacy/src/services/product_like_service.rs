use crate::config::Config;
use crate::errors::AppError;
use crate::models::interaction::ProductInteractionType;
use crate::models::product::{
    LikeResponse, LikedProductsResponse, ProductLikeStats, ProductWithLikeStatus, UserProductLike,
};
use crate::models::store::notification::NotificationCreateRequest;
use crate::services::{
    cloudflare_service::CloudflareService, user_interaction_service::UserInteractionService,
    NotificationService,
};
use chrono::Utc;
use serde_json::json;
use sqlx::{PgPool, Row};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, sqlx::FromRow)]
struct RawLikedProduct {
    product_id: i32,
    name: String,
    description: Option<String>,
    price: Option<String>,
    primary_image_id: Option<String>,
    is_liked: bool,
    like_count: i64,
    store_name: Option<String>,
}

#[derive(Clone)]
pub struct ProductLikeService {
    db: Arc<PgPool>,
    interaction_service: Arc<UserInteractionService>,
    notification_service: Arc<NotificationService>,
}

impl ProductLikeService {
    pub fn new(
        db: Arc<PgPool>,
        interaction_service: Arc<UserInteractionService>,
        notification_service: Arc<NotificationService>,
    ) -> Self {
        Self {
            db,
            interaction_service,
            notification_service,
        }
    }

    /// Toggle like status for a product (like if not liked, unlike if already liked)
    pub async fn toggle_product_like(
        &self,
        user_id: Uuid,
        product_id: i32,
    ) -> Result<LikeResponse, AppError> {
        let mut tx = self.db.begin().await?;

        // Check if the user has already liked this product
        let existing_like = sqlx::query_as::<_, UserProductLike>(
            "SELECT * FROM user_product_likes WHERE user_id = $1 AND product_id = $2",
        )
        .bind(user_id)
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await?;

        let (liked, message) = if existing_like.is_some() {
            // Unlike the product
            sqlx::query("DELETE FROM user_product_likes WHERE user_id = $1 AND product_id = $2")
                .bind(user_id)
                .bind(product_id)
                .execute(&mut *tx)
                .await?;

            // Track unlike interaction
            self.interaction_service
                .track_product_interaction(user_id, product_id, ProductInteractionType::Unlike)
                .await?;

            (false, "Product unliked successfully".to_string())
        } else {
            // Like the product
            sqlx::query(
                "INSERT INTO user_product_likes (user_id, product_id, created_at, updated_at) 
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(user_id)
            .bind(product_id)
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;

            // Track like interaction
            self.interaction_service
                .track_product_interaction(user_id, product_id, ProductInteractionType::Like)
                .await?;

            // --- Vendor Notification ---
            // 1. Fetch vendor user_id and product name
            let product_info_row = sqlx::query(
                r#"
                SELECT p.product_name, s.owner_id
                FROM products p
                JOIN stores s ON p.store_id = s.id
                WHERE p.id = $1
                "#,
            )
            .bind(product_id)
            .fetch_optional(&mut *tx)
            .await?;

            if let Some(row) = product_info_row {
                let product_name: String = row.get("product_name");
                let owner_id: Uuid = row.get("owner_id");

                // 2. Fetch liker's name
                let liker_name = sqlx::query_scalar::<_, Option<String>>(
                    "SELECT COALESCE(first_name || ' ' || last_name, phone_number) FROM users WHERE id = $1"
                )
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await
                .unwrap_or(None)
                .unwrap_or_else(|| "Someone".to_string());

                // 3. Create notification for vendor
                let notification_request = NotificationCreateRequest {
                    user_id: owner_id,
                    store_id: None, // This is a user-level notification for the owner
                    notification_type: "PRODUCT_LIKE".to_string(),
                    title: "Product Liked".to_string(),
                    message: format!("{} liked your product: {}", liker_name, product_name),
                    metadata: Some(json!({
                        "product_id": product_id,
                        "liker_id": user_id,
                        "product_name": product_name
                    })),
                };

                // Non-blocking creation (we already committed or will commit DB changes,
                // but notification failure shouldn't rollback the like)
                let ns = self.notification_service.clone();
                tokio::spawn(async move {
                    let _ = ns.create_notification(notification_request).await;
                });
            }

            (true, "Product liked successfully".to_string())
        };

        tx.commit().await?;

        Ok(LikeResponse {
            success: true,
            liked,
            message,
        })
    }

    /// Check if a user has liked a specific product
    pub async fn is_product_liked(&self, user_id: Uuid, product_id: i32) -> Result<bool, AppError> {
        let result = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM user_product_likes WHERE user_id = $1 AND product_id = $2)"
        )
        .bind(user_id)
        .bind(product_id)
        .fetch_one(&*self.db)
        .await?;

        Ok(result)
    }

    /// Get all products liked by a user with pagination
    pub async fn get_liked_products(
        &self,
        user_id: Uuid,
        page: i32,
        per_page: i32,
    ) -> Result<LikedProductsResponse, AppError> {
        let offset = (page - 1) * per_page;

        // Get total count
        let total_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM user_product_likes WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&*self.db)
                .await?;

        // Get liked products with product details
        let raw_products = sqlx::query_as::<_, RawLikedProduct>(
            r#"
            SELECT 
                p.id as product_id,
                p.product_name as name,
                p.description,
                p.price::TEXT as price,
                (
                    SELECT image_id
                    FROM product_images pi
                    WHERE pi.product_id = p.id
                    ORDER BY pi.display_order ASC
                    LIMIT 1
                ) as primary_image_id,
                true as is_liked,
                (SELECT COUNT(*) FROM user_product_likes WHERE product_id = p.id) as like_count,
                s.name as store_name
            FROM user_product_likes upl
            JOIN products p ON upl.product_id = p.id
            LEFT JOIN stores s ON p.store_id = s.id
            WHERE upl.user_id = $1
                AND s.id IS NOT NULL
                AND s.status = 'active'
            ORDER BY upl.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
        )
        .bind(user_id)
        .bind(per_page)
        .bind(offset)
        .fetch_all(&*self.db)
        .await?;

        let cloudflare_service = CloudflareService::new(Config::from_env());

        let products: Vec<ProductWithLikeStatus> = raw_products
            .into_iter()
            .map(|raw| {
                let image_url = raw
                    .primary_image_id
                    .as_ref()
                    .map(|id| cloudflare_service.get_image_url(id));

                ProductWithLikeStatus {
                    product_id: raw.product_id,
                    image_id: raw.primary_image_id.clone(),
                    name: raw.name,
                    description: raw.description,
                    price: raw.price,
                    image_url,
                    is_liked: raw.is_liked,
                    like_count: raw.like_count,
                    store_name: raw.store_name,
                }
            })
            .collect();

        let total_pages = (total_count as f64 / per_page as f64).ceil() as i32;

        Ok(LikedProductsResponse {
            products,
            total_count,
            page,
            per_page,
            total_pages,
        })
    }

    /// Get like statistics for a product
    pub async fn get_product_like_stats(
        &self,
        product_id: i32,
    ) -> Result<ProductLikeStats, AppError> {
        let total_likes: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM user_product_likes WHERE product_id = $1")
                .bind(product_id)
                .fetch_one(&*self.db)
                .await?;

        let recent_likes: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM user_product_likes 
             WHERE product_id = $1 AND created_at >= NOW() - INTERVAL '24 hours'",
        )
        .bind(product_id)
        .fetch_one(&*self.db)
        .await?;

        Ok(ProductLikeStats {
            product_id,
            total_likes,
            recent_likes,
        })
    }

    /// Get like status for multiple products for a user
    pub async fn get_products_like_status(
        &self,
        user_id: Uuid,
        product_ids: Vec<i32>,
    ) -> Result<Vec<(i32, bool)>, AppError> {
        if product_ids.is_empty() {
            return Ok(vec![]);
        }

        let results = sqlx::query_as::<_, (i32, bool)>(
            "SELECT product_id, true as is_liked 
             FROM user_product_likes 
             WHERE user_id = $1 AND product_id = ANY($2)",
        )
        .bind(user_id)
        .bind(&product_ids)
        .fetch_all(&*self.db)
        .await?;

        // Create a map of liked products
        let liked_products: std::collections::HashSet<i32> =
            results.into_iter().map(|(id, _)| id).collect();

        // Return status for all requested products
        let status: Vec<(i32, bool)> = product_ids
            .into_iter()
            .map(|id| (id, liked_products.contains(&id)))
            .collect();

        Ok(status)
    }

    /// Get users who liked a specific product
    pub async fn get_product_likers(
        &self,
        product_id: i32,
        limit: Option<i32>,
    ) -> Result<Vec<Uuid>, AppError> {
        let limit = limit.unwrap_or(100);

        let user_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM user_product_likes 
             WHERE product_id = $1 
             ORDER BY created_at DESC 
             LIMIT $2",
        )
        .bind(product_id)
        .bind(limit)
        .fetch_all(&*self.db)
        .await?;

        Ok(user_ids)
    }

    /// Get all user IDs who liked a specific product (for notifications)
    pub async fn get_product_liker_ids(&self, product_id: i32) -> Result<Vec<Uuid>, AppError> {
        let user_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM user_product_likes WHERE product_id = $1",
        )
        .bind(product_id)
        .fetch_all(&*self.db)
        .await?;

        Ok(user_ids)
    }
}

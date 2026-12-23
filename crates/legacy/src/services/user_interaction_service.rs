use crate::errors::AppError;
use crate::models::interaction::*;
use bigdecimal::BigDecimal as Decimal;
use chrono::{Duration, NaiveDate, TimeZone, Utc};
use sqlx::PgPool;
use std::str::FromStr;
use tracing::info;
use uuid::Uuid;

pub struct UserInteractionService {
    pool: PgPool,
}

impl UserInteractionService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Track a user interaction with a store
    pub async fn track_store_interaction(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        interaction_type: InteractionType,
        interaction_value: Option<Decimal>,
        session_id: Option<String>,
        user_location: Option<String>,
    ) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            INSERT INTO user_store_interactions 
            (user_id, store_id, interaction_type, interaction_value, session_id, interaction_count)
            VALUES ($1, $2, $3, $4, $5, 1)
            ON CONFLICT (user_id, store_id, interaction_type, session_id)
            DO UPDATE SET 
                interaction_count = user_store_interactions.interaction_count + 1,
                interaction_value = COALESCE($4, user_store_interactions.interaction_value),
                last_interaction = NOW()
            "#,
            user_id,
            store_id,
            interaction_type.to_string(),
            interaction_value,
            session_id
        )
        .execute(&self.pool)
        .await?;

        info!(
            "Tracked store interaction: user={}, store={}, type={}",
            user_id,
            store_id,
            interaction_type.to_string()
        );
        Ok(())
    }

    /// Track a user interaction with a product
    pub async fn track_product_interaction(
        &self,
        user_id: Uuid,
        product_id: i32,
        interaction_type: ProductInteractionType,
    ) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            INSERT INTO user_product_interactions 
            (user_id, product_id, interaction_type, interaction_count)
            VALUES ($1, $2, $3, 1)
            ON CONFLICT (user_id, product_id, interaction_type)
            DO UPDATE SET 
                interaction_count = user_product_interactions.interaction_count + 1,
                last_interaction = NOW()
            "#,
            user_id,
            product_id,
            interaction_type.to_string()
        )
        .execute(&self.pool)
        .await?;

        info!(
            "Tracked product interaction: user={}, product={}, type={}",
            user_id,
            product_id,
            interaction_type.to_string()
        );
        Ok(())
    }

    /// Calculate and update store performance metrics for a given date
    pub async fn update_store_performance_metrics(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> Result<(), AppError> {
        // Calculate metrics from user interactions
        let metrics = self.calculate_store_metrics(store_id, metric_date).await?;

        // Upsert the metrics
        sqlx::query!(
            r#"
            INSERT INTO store_performance_metrics 
            (store_id, metric_date, total_views, unique_viewers, total_searches, 
             conversion_rate, total_orders, total_revenue, avg_order_value, 
             avg_rating, total_ratings, return_customer_rate, view_growth_rate, order_growth_rate)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
            ON CONFLICT (store_id, metric_date)
            DO UPDATE SET 
                total_views = $3,
                unique_viewers = $4,
                total_searches = $5,
                conversion_rate = $6,
                total_orders = $7,
                total_revenue = $8,
                avg_order_value = $9,
                avg_rating = $10,
                total_ratings = $11,
                return_customer_rate = $12,
                view_growth_rate = $13,
                order_growth_rate = $14,
                updated_at = NOW()
            "#,
            store_id,
            metric_date,
            metrics.total_views,
            metrics.unique_viewers,
            metrics.total_searches,
            metrics.conversion_rate,
            metrics.total_orders,
            metrics.total_revenue,
            metrics.avg_order_value,
            metrics.avg_rating,
            metrics.total_ratings,
            metrics.return_customer_rate,
            metrics.view_growth_rate,
            metrics.order_growth_rate
        )
        .execute(&self.pool)
        .await?;

        info!(
            "Updated store performance metrics for store {} on {}",
            store_id, metric_date
        );
        Ok(())
    }

    /// Calculate store metrics from raw interaction data
    async fn calculate_store_metrics(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> Result<StorePerformanceMetrics, AppError> {
        let start_date = Utc.from_utc_datetime(&metric_date.and_hms_opt(0, 0, 0).unwrap());
        let end_date = Utc.from_utc_datetime(&metric_date.and_hms_opt(23, 59, 59).unwrap());

        // Get basic interaction metrics
        let interaction_metrics = sqlx::query!(
            r#"
            SELECT 
                COUNT(CASE WHEN interaction_type IN ('store_view', 'product_view') THEN 1 END) as total_views,
                COUNT(DISTINCT CASE WHEN interaction_type IN ('store_view', 'product_view') THEN user_id END) as unique_viewers,
                COUNT(CASE WHEN interaction_type IN ('store_search', 'product_search') THEN 1 END) as total_searches,
                COUNT(CASE WHEN interaction_type = 'purchase' THEN 1 END) as total_orders,
                COALESCE(SUM(CASE WHEN interaction_type = 'purchase' THEN interaction_value END), 0) as total_revenue
            FROM user_store_interactions 
            WHERE store_id = $1 
                AND last_interaction >= $2 
                AND last_interaction <= $3
            "#,
            store_id,
            start_date,
            end_date
        )
        .fetch_one(&self.pool)
        .await?;

        let total_views = interaction_metrics.total_views.unwrap_or(0) as i32;
        let unique_viewers = interaction_metrics.unique_viewers.unwrap_or(0) as i32;
        let total_searches = interaction_metrics.total_searches.unwrap_or(0) as i32;
        let total_orders = interaction_metrics.total_orders.unwrap_or(0) as i32;
        let total_revenue = interaction_metrics
            .total_revenue
            .unwrap_or(Decimal::from(0));

        // Calculate conversion rate
        let conversion_rate = if total_views > 0 {
            Decimal::from(total_orders) / Decimal::from(total_views)
        } else {
            Decimal::from(0)
        };

        // Calculate average order value
        let avg_order_value = if total_orders > 0 {
            total_revenue.clone() / Decimal::from(total_orders)
        } else {
            Decimal::from(0)
        };

        // Get store ratings
        let rating_metrics = sqlx::query!(
            r#"
            SELECT 
                AVG(rating) as avg_rating,
                COUNT(*) as total_ratings
            FROM store_ratings 
            WHERE store_id = $1 
                AND created_at >= $2 
                AND created_at <= $3
            "#,
            store_id,
            start_date,
            end_date
        )
        .fetch_one(&self.pool)
        .await?;

        let avg_rating = rating_metrics
            .avg_rating
            .map(|r| Decimal::from_str(&r.to_string()).unwrap_or(Decimal::from(0)));
        let total_ratings = rating_metrics.total_ratings.unwrap_or(0) as i32;

        // Calculate return customer rate
        let return_customer_rate = self
            .calculate_return_customer_rate(store_id, metric_date)
            .await?;

        // Calculate growth rates
        let (view_growth_rate, order_growth_rate) =
            self.calculate_growth_rates(store_id, metric_date).await?;

        Ok(StorePerformanceMetrics {
            id: Uuid::new_v4(), // This will be overwritten by the database
            store_id,
            metric_date,
            total_views,
            unique_viewers,
            total_searches,
            conversion_rate,
            avg_response_time_hours: None, // This would need to be calculated from call/message data
            total_orders,
            total_revenue,
            avg_order_value,
            avg_rating,
            total_ratings,
            return_customer_rate,
            view_growth_rate,
            order_growth_rate,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
    }

    /// Calculate return customer rate for a store
    async fn calculate_return_customer_rate(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> Result<Decimal, AppError> {
        let start_date = Utc.from_utc_datetime(&metric_date.and_hms_opt(0, 0, 0).unwrap());
        let end_date = Utc.from_utc_datetime(&metric_date.and_hms_opt(23, 59, 59).unwrap());

        let result = sqlx::query!(
            r#"
            WITH customer_purchases AS (
                SELECT user_id, COUNT(*) as purchase_count
                FROM user_store_interactions 
                WHERE store_id = $1 
                    AND interaction_type = 'purchase'
                    AND last_interaction >= $2 
                    AND last_interaction <= $3
                GROUP BY user_id
            )
            SELECT 
                COUNT(*) as total_customers,
                COUNT(CASE WHEN purchase_count > 1 THEN 1 END) as return_customers
            FROM customer_purchases
            "#,
            store_id,
            start_date,
            end_date
        )
        .fetch_one(&self.pool)
        .await?;

        let total_customers = result.total_customers.unwrap_or(0);
        let return_customers = result.return_customers.unwrap_or(0);

        if total_customers > 0 {
            Ok(Decimal::from(return_customers) / Decimal::from(total_customers))
        } else {
            Ok(Decimal::from(0))
        }
    }

    /// Calculate growth rates compared to previous period
    async fn calculate_growth_rates(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> Result<(Decimal, Decimal), AppError> {
        let previous_date = metric_date - Duration::days(1);

        let current_metrics = sqlx::query!(
            r#"
            SELECT total_views as "total_views!", total_orders as "total_orders!"
            FROM store_performance_metrics 
            WHERE store_id = $1 AND metric_date = $2
            "#,
            store_id,
            metric_date
        )
        .fetch_optional(&self.pool)
        .await?;

        let previous_metrics = sqlx::query!(
            r#"
            SELECT total_views as "total_views!", total_orders as "total_orders!"
            FROM store_performance_metrics 
            WHERE store_id = $1 AND metric_date = $2
            "#,
            store_id,
            previous_date
        )
        .fetch_optional(&self.pool)
        .await?;

        let (view_growth, order_growth) = match (current_metrics, previous_metrics) {
            (Some(current), Some(previous)) => {
                let view_growth = if previous.total_views > 0 {
                    (Decimal::from(current.total_views - previous.total_views))
                        / Decimal::from(previous.total_views)
                } else {
                    Decimal::from(0)
                };

                let order_growth = if previous.total_orders > 0 {
                    (Decimal::from(current.total_orders - previous.total_orders))
                        / Decimal::from(previous.total_orders)
                } else {
                    Decimal::from(0)
                };

                (view_growth, order_growth)
            }
            _ => (Decimal::from(0), Decimal::from(0)),
        };

        Ok((view_growth, order_growth))
    }

    /// Get store performance metrics for a specific date
    pub async fn get_store_metrics(
        &self,
        store_id: Uuid,
        metric_date: NaiveDate,
    ) -> Result<Option<StorePerformanceMetrics>, AppError> {
        let metrics = sqlx::query_as!(
            StorePerformanceMetrics,
            r#"
            SELECT 
                id, store_id, metric_date,
                total_views as "total_views!",
                unique_viewers as "unique_viewers!",
                total_searches as "total_searches!",
                conversion_rate as "conversion_rate!",
                avg_response_time_hours,
                total_orders as "total_orders!",
                total_revenue as "total_revenue!",
                avg_order_value as "avg_order_value!",
                avg_rating,
                total_ratings as "total_ratings!",
                return_customer_rate as "return_customer_rate!",
                view_growth_rate as "view_growth_rate!",
                order_growth_rate as "order_growth_rate!",
                created_at as "created_at!",
                updated_at as "updated_at!"
            FROM store_performance_metrics 
            WHERE store_id = $1 AND metric_date = $2
            "#,
            store_id,
            metric_date
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(metrics)
    }

    /// Get user interaction history for a store
    pub async fn get_user_store_interactions(
        &self,
        user_id: Uuid,
        store_id: Uuid,
        limit: i64,
    ) -> Result<Vec<UserStoreInteraction>, AppError> {
        let interactions = sqlx::query_as!(
            UserStoreInteraction,
            r#"
            SELECT 
                id, user_id, store_id, 
                interaction_type as "interaction_type: InteractionType",
                interaction_count as "interaction_count!", 
                interaction_value, session_id, 
                NULL::text as user_location, 
                last_interaction as "last_interaction!",
                created_at as "created_at!"
            FROM user_store_interactions 
            WHERE user_id = $1 AND store_id = $2
            ORDER BY last_interaction DESC
            LIMIT $3
            "#,
            user_id,
            store_id,
            limit
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(interactions)
    }

    /// Get all active stores for metrics calculation
    pub async fn get_active_stores(&self) -> Result<Vec<Uuid>, AppError> {
        let stores = sqlx::query!(
            r#"
            SELECT id FROM stores 
            WHERE status = 'active' OR status IS NULL
            "#
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(stores.into_iter().map(|s| s.id).collect())
    }

    /// Update label performance metrics
    pub async fn update_label_performance(
        &self,
        store_id: Uuid,
        label_id: i32,
    ) -> Result<(), AppError> {
        // Calculate performance metrics since keyword assignment
        let performance = sqlx::query!(
            r#"
            SELECT 
                sl.assigned_at,
                COUNT(CASE WHEN usi.interaction_type IN ('store_view', 'product_view') THEN 1 END) as views,
                COUNT(CASE WHEN usi.interaction_type = 'purchase' THEN 1 END) as conversions,
                COALESCE(SUM(CASE WHEN usi.interaction_type = 'purchase' THEN usi.interaction_value END), 0) as revenue
            FROM store_labels sl
            LEFT JOIN user_store_interactions usi ON usi.store_id = sl.store_id 
                AND usi.last_interaction >= sl.assigned_at
            WHERE sl.store_id = $1 AND sl.label_id = $2 AND sl.is_active = true
            GROUP BY sl.assigned_at
            "#,
            store_id,
            label_id
        )
        .fetch_optional(&self.pool)
        .await?;

        if let Some(perf) = performance {
            let views = perf.views.unwrap_or(0) as i32;
            let conversions = perf.conversions.unwrap_or(0) as i32;
            let revenue = perf.revenue.unwrap_or(Decimal::from(0));

            let conversion_rate = if views > 0 {
                Decimal::from(conversions) / Decimal::from(views)
            } else {
                Decimal::from(0)
            };

            // Calculate effectiveness score (0-1 scale)
            let effectiveness_score =
                self.calculate_label_effectiveness_score(views, conversions, revenue.clone());

            sqlx::query!(
                r#"
                INSERT INTO label_performance 
                (store_id, label_id, views_since_assignment, conversions_since_assignment, 
                 revenue_since_assignment, label_conversion_rate, label_effectiveness_score, assignment_date)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                ON CONFLICT (store_id, label_id)
                DO UPDATE SET 
                    views_since_assignment = $3,
                    conversions_since_assignment = $4,
                    revenue_since_assignment = $5,
                    label_conversion_rate = $6,
                    label_effectiveness_score = $7,
                    last_performance_check = NOW()
                "#,
                store_id,
                label_id,
                views,
                conversions,
                revenue,
                conversion_rate,
                effectiveness_score,
                perf.assigned_at
            )
            .execute(&self.pool)
            .await?;

            info!(
                "Updated label performance: store={}, label={}, effectiveness={}",
                store_id, label_id, effectiveness_score
            );
        }

        Ok(())
    }

    /// Calculate label effectiveness score (0-1 scale)
    fn calculate_label_effectiveness_score(
        &self,
        views: i32,
        conversions: i32,
        revenue: Decimal,
    ) -> Decimal {
        use std::str::FromStr;

        // Simple effectiveness scoring algorithm
        // This can be made more sophisticated based on business requirements

        let view_score = if views > 100 {
            Decimal::from_str("0.3").unwrap()
        } else if views > 50 {
            Decimal::from_str("0.2").unwrap()
        } else if views > 10 {
            Decimal::from_str("0.1").unwrap()
        } else {
            Decimal::from(0)
        };

        let conversion_score = if conversions > 5 {
            Decimal::from_str("0.4").unwrap()
        } else if conversions > 1 {
            Decimal::from_str("0.2").unwrap()
        } else {
            Decimal::from(0)
        };

        let revenue_score = if revenue > Decimal::from(1000) {
            Decimal::from_str("0.3").unwrap()
        } else if revenue > Decimal::from(500) {
            Decimal::from_str("0.2").unwrap()
        } else if revenue > Decimal::from(100) {
            Decimal::from_str("0.1").unwrap()
        } else {
            Decimal::from(0)
        };

        view_score + conversion_score + revenue_score
    }
}

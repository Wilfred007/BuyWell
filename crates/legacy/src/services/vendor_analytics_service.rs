use crate::errors::AppError;
use crate::models::interaction::{AnalyticsSummary, ChartPoint, RatingDistribution};
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub struct VendorAnalyticsService {
    pool: PgPool,
}

impl VendorAnalyticsService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn get_summary(
        &self,
        store_id: Uuid,
        period: &str,
    ) -> Result<AnalyticsSummary, AppError> {
        let (start_date, prev_start_date) = self.get_period_dates(period);

        // Current period stats
        let current_stats = sqlx::query(
            r#"
            SELECT 
                COALESCE(SUM(total_amount), 0)::float8 as revenue,
                COUNT(*) FILTER (WHERE status = 'delivered') as orders_completed
            FROM orders
            WHERE store_id = $1 AND paid_at >= $2
            "#,
        )
        .bind(store_id)
        .bind(start_date)
        .fetch_one(&self.pool)
        .await?;

        // Previous period stats for growth calculation
        let prev_stats = sqlx::query(
            r#"
            SELECT 
                COALESCE(SUM(total_amount), 0)::float8 as revenue,
                COUNT(*) FILTER (WHERE status = 'delivered') as orders_completed
            FROM orders
            WHERE store_id = $1 AND paid_at >= $2 AND paid_at < $3
            "#,
        )
        .bind(store_id)
        .bind(prev_start_date)
        .bind(start_date)
        .fetch_one(&self.pool)
        .await?;

        // Call volume
        let call_volume: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM calls WHERE store_id = $1 AND created_at >= $2",
        )
        .bind(store_id.to_string())
        .bind(start_date)
        .fetch_one(&self.pool)
        .await?;

        // Average rating
        let avg_rating: f64 = sqlx::query_scalar(
            "SELECT COALESCE(AVG(rating), 0)::float8 FROM store_reviews WHERE store_id = $1",
        )
        .bind(store_id)
        .fetch_one(&self.pool)
        .await?;

        // Mock response time for now (would join calls + call_sessions in production)
        let response_time_mins = 2.5;

        let revenue: f64 = current_stats.get(0);
        let prev_revenue: f64 = prev_stats.get(0);
        let revenue_growth = if prev_revenue > 0.0 {
            ((revenue - prev_revenue) / prev_revenue) * 100.0
        } else {
            0.0
        };

        let orders: i64 = current_stats.get(1);
        let prev_orders: i64 = prev_stats.get(1);
        let orders_growth = if prev_orders > 0 {
            ((orders - prev_orders) as f64 / prev_orders as f64) * 100.0
        } else {
            0.0
        };

        Ok(AnalyticsSummary {
            revenue,
            revenue_growth,
            orders_completed: orders,
            orders_growth,
            call_volume,
            avg_rating,
            response_time_mins,
        })
    }

    pub async fn get_revenue_chart(
        &self,
        store_id: Uuid,
        period: &str,
    ) -> Result<Vec<ChartPoint>, AppError> {
        let (start_date, _) = self.get_period_dates(period);

        let rows = sqlx::query(
            r#"
            SELECT 
                to_char(day, 'Mon DD') as label,
                COALESCE(SUM(total_amount), 0)::float8 as value
            FROM (
                SELECT generate_series($2::timestamp, now()::timestamp, '1 day')::date as day
            ) d
            LEFT JOIN orders o ON date_trunc('day', o.paid_at) = d.day AND o.store_id = $1
            GROUP BY d.day
            ORDER BY d.day
            "#,
        )
        .bind(store_id)
        .bind(start_date)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| ChartPoint {
                label: row.get(0),
                value: row.get(1),
                secondary_value: None,
            })
            .collect())
    }

    pub async fn get_orders_chart(
        &self,
        store_id: Uuid,
        period: &str,
    ) -> Result<Vec<ChartPoint>, AppError> {
        let (start_date, _) = self.get_period_dates(period);

        let rows = sqlx::query(
            r#"
            SELECT 
                to_char(day, 'Mon DD') as label,
                COUNT(o.id)::float8 as total,
                COUNT(o.id) FILTER (WHERE o.status = 'delivered')::float8 as delivered
            FROM (
                SELECT generate_series($2::timestamp, now()::timestamp, '1 day')::date as day
            ) d
            LEFT JOIN orders o ON date_trunc('day', o.paid_at) = d.day AND o.store_id = $1
            GROUP BY d.day
            ORDER BY d.day
            "#,
        )
        .bind(store_id)
        .bind(start_date)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| ChartPoint {
                label: row.get(0),
                value: row.get(1),
                secondary_value: Some(row.get(2)),
            })
            .collect())
    }

    pub async fn get_calls_chart(
        &self,
        store_id: Uuid,
        period: &str,
    ) -> Result<Vec<ChartPoint>, AppError> {
        let (start_date, _) = self.get_period_dates(period);

        let rows = sqlx::query(
            r#"
            SELECT 
                to_char(day, 'Mon DD') as label,
                COUNT(c.id)::float8 as value
            FROM (
                SELECT generate_series($2::timestamp, now()::timestamp, '1 day')::date as day
            ) d
            LEFT JOIN calls c ON date_trunc('day', c.created_at) = d.day AND c.store_id = $1::text
            GROUP BY d.day
            ORDER BY d.day
            "#,
        )
        .bind(store_id.to_string())
        .bind(start_date)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| ChartPoint {
                label: row.get(0),
                value: row.get(1),
                secondary_value: None,
            })
            .collect())
    }

    pub async fn get_ratings_distribution(
        &self,
        store_id: Uuid,
    ) -> Result<Vec<RatingDistribution>, AppError> {
        let rows = sqlx::query(
            "SELECT rating::i32, COUNT(*) FROM store_reviews WHERE store_id = $1 GROUP BY 1 ORDER BY 1 DESC"
        )
        .bind(store_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| RatingDistribution {
                rating: row.get(0),
                count: row.get(1),
            })
            .collect())
    }

    fn get_period_dates(&self, period: &str) -> (DateTime<Utc>, DateTime<Utc>) {
        let now = Utc::now();
        let duration = match period {
            "week" => Duration::days(7),
            "month" => Duration::days(30),
            _ => Duration::days(7),
        };
        (now - duration, now - (duration * 2))
    }
}

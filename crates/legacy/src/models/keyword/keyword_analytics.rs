use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct KeywordAnalytics {
    pub id: Uuid,
    pub keyword_id: Uuid,
    pub date: NaiveDate,
    pub view_count: i32,
    pub click_count: i32,
    pub search_count: i32,
    pub conversion_count: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordAnalyticsResponse {
    pub keyword_id: Uuid,
    pub keyword_name: String,
    pub date: NaiveDate,
    pub view_count: i32,
    pub click_count: i32,
    pub search_count: i32,
    pub conversion_count: i32,
    pub click_through_rate: f64,
    pub conversion_rate: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordPerformanceSummary {
    pub keyword_id: Uuid,
    pub keyword_name: String,
    pub total_views: i64,
    pub total_clicks: i64,
    pub total_searches: i64,
    pub total_conversions: i64,
    pub average_ctr: f64,
    pub average_conversion_rate: f64,
    pub popularity_score: f64,
    pub trend: String, // 'up', 'down', 'stable'
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordAnalyticsQuery {
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub keyword_ids: Option<Vec<Uuid>>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordAnalyticsSummaryResponse {
    pub total_keywords: i64,
    pub total_views: i64,
    pub total_clicks: i64,
    pub total_searches: i64,
    pub total_conversions: i64,
    pub average_ctr: f64,
    pub average_conversion_rate: f64,
    pub top_performing_keywords: Vec<KeywordPerformanceSummary>,
    pub date_range: DateRange,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DateRange {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordTrendData {
    pub keyword_id: Uuid,
    pub keyword_name: String,
    pub daily_metrics: Vec<DailyMetric>,
    pub trend_direction: String,
    pub growth_percentage: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DailyMetric {
    pub date: NaiveDate,
    pub views: i32,
    pub clicks: i32,
    pub searches: i32,
    pub conversions: i32,
    pub ctr: f64,
    pub conversion_rate: f64,
}

impl KeywordAnalyticsResponse {
    pub fn from_analytics_with_keyword(analytics: KeywordAnalytics, keyword_name: String) -> Self {
        let click_through_rate = if analytics.view_count > 0 {
            (analytics.click_count as f64 / analytics.view_count as f64) * 100.0
        } else {
            0.0
        };

        let conversion_rate = if analytics.click_count > 0 {
            (analytics.conversion_count as f64 / analytics.click_count as f64) * 100.0
        } else {
            0.0
        };

        Self {
            keyword_id: analytics.keyword_id,
            keyword_name,
            date: analytics.date,
            view_count: analytics.view_count,
            click_count: analytics.click_count,
            search_count: analytics.search_count,
            conversion_count: analytics.conversion_count,
            click_through_rate,
            conversion_rate,
        }
    }
}

use crate::errors::AppError;
use bigdecimal::BigDecimal;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::ipnetwork::IpNetwork;
use sqlx::{Pool, Postgres};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub struct OtpUsageLog {
    pub id: Uuid,
    pub otp_id: Uuid,
    pub user_id: Option<Uuid>,
    pub admin_id: Option<Uuid>,
    pub action: String,
    pub otp_code: Option<String>,
    pub phone_number: Option<String>,
    pub ip_address: Option<std::net::IpAddr>,
    pub user_agent: Option<String>,
    pub success: bool,
    pub error_message: Option<String>,
    pub metadata: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OtpAnalytics {
    pub id: Uuid,
    pub date: NaiveDate,
    pub otp_type: String,
    pub total_generated: i32,
    pub total_sent: i32,
    pub total_verified: i32,
    pub total_failed_attempts: i32,
    pub total_expired: i32,
    pub total_blocked: i32,
    pub unique_users: i32,
    pub unique_phone_numbers: i32,
    pub success_rate: BigDecimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OtpCodeUsage {
    pub id: Uuid,
    pub otp_code: String,
    pub usage_count: i32,
    pub last_used_at: Option<DateTime<Utc>>,
    pub last_used_by_user_id: Option<Uuid>,
    pub last_used_by_admin_id: Option<Uuid>,
    pub last_used_phone_number: Option<String>,
    pub is_default_token: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OtpUsageStats {
    pub total_otps_generated: i64,
    pub total_otps_verified: i64,
    pub total_failed_attempts: i64,
    pub success_rate: BigDecimal,
    pub most_used_codes: Vec<OtpCodeUsage>,
    pub daily_stats: Vec<OtpAnalytics>,
    pub user_activity: HashMap<String, i32>,
    pub blocked_otps: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OtpTrackingRequest {
    pub otp_id: Uuid,
    pub user_id: Option<Uuid>,
    pub admin_id: Option<Uuid>,
    pub action: String, // 'generated', 'sent', 'verified', 'failed_attempt', 'expired', 'blocked'
    pub otp_code: Option<String>,
    pub phone_number: Option<String>,
    pub ip_address: Option<std::net::IpAddr>,
    pub user_agent: Option<String>,
    pub success: bool,
    pub error_message: Option<String>,
    pub metadata: Option<serde_json::Value>,
}

pub struct OtpTrackingService {
    db: Pool<Postgres>,
}

impl OtpTrackingService {
    pub fn new(db: Pool<Postgres>) -> Self {
        Self { db }
    }

    /// Log an OTP-related action for tracking and analytics
    pub async fn log_otp_action(&self, request: OtpTrackingRequest) -> Result<(), AppError> {
        // Insert into usage logs
        sqlx::query!(
            r#"
            INSERT INTO otp_usage_logs (
                otp_id, user_id, admin_id, action, otp_code, phone_number, 
                ip_address, user_agent, success, error_message, metadata
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            request.otp_id,
            request.user_id,
            request.admin_id,
            request.action,
            request.otp_code,
            request.phone_number,
            request.ip_address.map(|ip| IpNetwork::from(ip)),
            request.user_agent,
            request.success,
            request.error_message,
            request.metadata
        )
        .execute(&self.db)
        .await?;

        // Update OTP table with usage information
        if request.action == "verified" && request.success {
            sqlx::query!(
                r#"
                UPDATE otps 
                SET usage_count = usage_count + 1, 
                    last_used_at = NOW(),
                    ip_address = $2,
                    user_agent = $3
                WHERE id = $1
                "#,
                request.otp_id,
                request.ip_address.map(|ip| IpNetwork::from(ip)),
                request.user_agent
            )
            .execute(&self.db)
            .await?;

            // Update code usage tracking if it's a default token
            if let Some(otp_code) = &request.otp_code {
                sqlx::query!(
                    r#"
                    INSERT INTO otp_code_usage (
                        otp_code, usage_count, last_used_at, last_used_by_user_id, 
                        last_used_by_admin_id, last_used_phone_number, is_default_token
                    )
                    VALUES ($1, 1, NOW(), $2, $3, $4, TRUE)
                    ON CONFLICT (otp_code) DO UPDATE SET
                        usage_count = otp_code_usage.usage_count + 1,
                        last_used_at = NOW(),
                        last_used_by_user_id = EXCLUDED.last_used_by_user_id,
                        last_used_by_admin_id = EXCLUDED.last_used_by_admin_id,
                        last_used_phone_number = EXCLUDED.last_used_phone_number,
                        updated_at = NOW()
                    "#,
                    otp_code,
                    request.user_id,
                    request.admin_id,
                    request.phone_number
                )
                .execute(&self.db)
                .await?;
            }
        }

        // Handle failed attempts and blocking
        if request.action == "failed_attempt" {
            sqlx::query!(
                r#"
                UPDATE otps 
                SET verification_attempts = verification_attempts + 1,
                    is_blocked = CASE 
                        WHEN verification_attempts + 1 >= max_attempts THEN TRUE 
                        ELSE FALSE 
                    END,
                    blocked_at = CASE 
                        WHEN verification_attempts + 1 >= max_attempts THEN NOW() 
                        ELSE blocked_at 
                    END
                WHERE id = $1
                "#,
                request.otp_id
            )
            .execute(&self.db)
            .await?;
        }

        Ok(())
    }

    /// Get comprehensive OTP usage statistics
    pub async fn get_usage_stats(&self, days: Option<i32>) -> Result<OtpUsageStats, AppError> {
        let days = days.unwrap_or(30);

        // Get total statistics
        let total_stats = sqlx::query!(
            r#"
            SELECT 
                COUNT(*) as total_generated,
                COUNT(*) FILTER (WHERE verified = true) as total_verified,
                COUNT(*) FILTER (WHERE is_blocked = true) as total_blocked
            FROM otps 
            WHERE created_at >= NOW() - INTERVAL '1 day' * $1
            "#,
            days as f64
        )
        .fetch_one(&self.db)
        .await?;

        let total_failed = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) 
            FROM otp_usage_logs 
            WHERE action = 'failed_attempt' 
            AND created_at >= NOW() - INTERVAL '1 day' * $1
            "#,
            days as f64
        )
        .fetch_one(&self.db)
        .await?
        .unwrap_or(0);

        let total_generated = total_stats.total_generated.unwrap_or(0);
        let total_verified = total_stats.total_verified.unwrap_or(0);
        let success_rate = if total_generated > 0 {
            BigDecimal::from(total_verified * 100) / BigDecimal::from(total_generated)
        } else {
            BigDecimal::from(0)
        };

        // Get most used codes
        let most_used_codes = sqlx::query_as!(
            OtpCodeUsage,
            r#"
            SELECT id, otp_code, usage_count as "usage_count!", last_used_at, last_used_by_user_id,
                   last_used_by_admin_id, last_used_phone_number, is_default_token as "is_default_token!",
                   created_at, updated_at
            FROM otp_code_usage 
            ORDER BY usage_count DESC 
            LIMIT 10
            "#
        )
        .fetch_all(&self.db)
        .await?;

        // Get daily analytics
        let daily_stats = sqlx::query_as!(
            OtpAnalytics,
            r#"
            SELECT id, date, otp_type, total_generated as "total_generated!", total_sent as "total_sent!", total_verified as "total_verified!",
                   total_failed_attempts as "total_failed_attempts!", total_expired as "total_expired!", total_blocked as "total_blocked!", unique_users as "unique_users!",
                   unique_phone_numbers as "unique_phone_numbers!", success_rate as "success_rate!", created_at, updated_at
            FROM otp_analytics 
            WHERE date >= CURRENT_DATE - INTERVAL '1 day' * $1
            ORDER BY date DESC
            "#,
            days as f64
        )
        .fetch_all(&self.db)
        .await?;

        // Get user activity (phone numbers with OTP counts)
        let user_activity_rows = sqlx::query!(
            r#"
            SELECT phone_number, COUNT(*) as otp_count
            FROM otps 
            WHERE created_at >= NOW() - INTERVAL '1 day' * $1
            GROUP BY phone_number
            ORDER BY otp_count DESC
            LIMIT 20
            "#,
            days as f64
        )
        .fetch_all(&self.db)
        .await?;

        let mut user_activity = HashMap::new();
        for row in user_activity_rows {
            user_activity.insert(row.phone_number, row.otp_count.unwrap_or(0) as i32);
        }

        Ok(OtpUsageStats {
            total_otps_generated: total_generated,
            total_otps_verified: total_verified,
            total_failed_attempts: total_failed,
            success_rate,
            most_used_codes,
            daily_stats,
            user_activity,
            blocked_otps: total_stats.total_blocked.unwrap_or(0),
        })
    }

    /// Get usage statistics for a specific OTP code
    pub async fn get_code_usage(&self, otp_code: &str) -> Result<Option<OtpCodeUsage>, AppError> {
        let usage = sqlx::query_as!(
            OtpCodeUsage,
            r#"
            SELECT id, otp_code, usage_count as "usage_count!", last_used_at, last_used_by_user_id,
                   last_used_by_admin_id, last_used_phone_number, is_default_token as "is_default_token!",
                   created_at, updated_at
            FROM otp_code_usage 
            WHERE otp_code = $1
            "#,
            otp_code
        )
        .fetch_optional(&self.db)
        .await?;

        Ok(usage)
    }

    /// Get usage logs for a specific user or admin
    pub async fn get_user_otp_history(
        &self,
        user_id: Option<Uuid>,
        admin_id: Option<Uuid>,
        limit: Option<i32>,
    ) -> Result<Vec<OtpUsageLog>, AppError> {
        let limit = limit.unwrap_or(50) as i64;

        #[derive(Debug)]
        struct TempOtpUsageLog {
            id: Uuid,
            otp_id: Uuid,
            user_id: Option<Uuid>,
            admin_id: Option<Uuid>,
            action: String,
            otp_code: Option<String>,
            phone_number: Option<String>,
            ip_address: Option<String>,
            user_agent: Option<String>,
            success: bool,
            error_message: Option<String>,
            metadata: Option<serde_json::Value>,
            created_at: DateTime<Utc>,
        }

        let logs = sqlx::query_as!(
            TempOtpUsageLog,
            r#"
            SELECT id, otp_id, user_id, admin_id, action, otp_code, phone_number,
                   ip_address::text as "ip_address", user_agent, success as "success!", 
                   error_message, metadata, created_at
            FROM otp_usage_logs 
            WHERE ($1::uuid IS NULL OR user_id = $1) 
            AND ($2::uuid IS NULL OR admin_id = $2)
            ORDER BY created_at DESC 
            LIMIT $3
            "#,
            user_id,
            admin_id,
            limit
        )
        .fetch_all(&self.db)
        .await?;

        // Convert IP address strings back to IpAddr
        let mut converted_logs = Vec::new();
        for log in logs {
            // Parse IP address if present
            let ip_addr = if let Some(ip_str) = &log.ip_address {
                ip_str.parse().ok()
            } else {
                None
            };

            converted_logs.push(OtpUsageLog {
                id: log.id,
                otp_id: log.otp_id,
                user_id: log.user_id,
                admin_id: log.admin_id,
                action: log.action,
                otp_code: log.otp_code,
                phone_number: log.phone_number,
                ip_address: ip_addr,
                user_agent: log.user_agent,
                success: log.success,
                error_message: log.error_message,
                metadata: log.metadata,
                created_at: log.created_at,
            });
        }

        Ok(converted_logs)
    }

    /// Check if an OTP is blocked due to too many failed attempts
    pub async fn is_otp_blocked(&self, otp_id: Uuid) -> Result<bool, AppError> {
        let result = sqlx::query_scalar!("SELECT is_blocked FROM otps WHERE id = $1", otp_id)
            .fetch_optional(&self.db)
            .await?;

        // If OTP doesn't exist, consider it not blocked
        let is_blocked = result.flatten().unwrap_or(false);

        Ok(is_blocked)
    }

    /// Get analytics for a specific date range and OTP type
    pub async fn get_analytics_by_type(
        &self,
        otp_type: &str,
        start_date: NaiveDate,
        end_date: NaiveDate,
    ) -> Result<Vec<OtpAnalytics>, AppError> {
        let analytics = sqlx::query_as!(
            OtpAnalytics,
            r#"
            SELECT id, date, otp_type, total_generated as "total_generated!", total_sent as "total_sent!", total_verified as "total_verified!",
                   total_failed_attempts as "total_failed_attempts!", total_expired as "total_expired!", total_blocked as "total_blocked!", unique_users as "unique_users!",
                   unique_phone_numbers as "unique_phone_numbers!", success_rate as "success_rate!", created_at, updated_at
            FROM otp_analytics 
            WHERE otp_type = $1 AND date BETWEEN $2 AND $3
            ORDER BY date ASC
            "#,
            otp_type,
            start_date,
            end_date
        )
        .fetch_all(&self.db)
        .await?;

        Ok(analytics)
    }

    /// Reset usage count for a specific OTP code (admin function)
    pub async fn reset_code_usage(&self, otp_code: &str) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            UPDATE otp_code_usage 
            SET usage_count = 0, 
                last_used_at = NULL,
                last_used_by_user_id = NULL,
                last_used_by_admin_id = NULL,
                last_used_phone_number = NULL,
                updated_at = NOW()
            WHERE otp_code = $1
            "#,
            otp_code
        )
        .execute(&self.db)
        .await?;

        Ok(())
    }
}

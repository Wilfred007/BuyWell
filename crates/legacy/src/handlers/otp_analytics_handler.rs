use actix_web::{web, HttpResponse, Result};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

use crate::{errors::AppError, models::response::ApiResponse, services::OtpTrackingService};

#[derive(Debug, Deserialize)]
pub struct OtpAnalyticsQuery {
    pub days: Option<i32>,
    pub otp_type: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
}

#[derive(Debug, Deserialize)]
pub struct UserOtpHistoryQuery {
    pub user_id: Option<Uuid>,
    pub admin_id: Option<Uuid>,
    pub limit: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct CodeUsageQuery {
    pub otp_code: String,
}

#[derive(Debug, Deserialize)]
pub struct ResetCodeUsageRequest {
    pub otp_code: String,
}

/// Get comprehensive OTP usage statistics
pub async fn get_otp_usage_stats(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    query: web::Query<OtpAnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let stats = tracking_service.get_usage_stats(query.days).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        stats,
        "OTP usage statistics retrieved successfully",
    )))
}

/// Get analytics data filtered by OTP type and date range
pub async fn get_analytics_by_type(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    query: web::Query<OtpAnalyticsQuery>,
) -> Result<HttpResponse, AppError> {
    let otp_type = query
        .otp_type
        .as_ref()
        .ok_or_else(|| AppError::ValidationError("otp_type is required".to_string()))?;

    let start_date = query
        .start_date
        .ok_or_else(|| AppError::ValidationError("start_date is required".to_string()))?;

    let end_date = query
        .end_date
        .ok_or_else(|| AppError::ValidationError("end_date is required".to_string()))?;

    let analytics = tracking_service
        .get_analytics_by_type(otp_type, start_date, end_date)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        analytics,
        "OTP analytics retrieved successfully",
    )))
}

/// Get usage statistics for a specific OTP code
pub async fn get_code_usage(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    query: web::Query<CodeUsageQuery>,
) -> Result<HttpResponse, AppError> {
    let usage = tracking_service.get_code_usage(&query.otp_code).await?;

    match usage {
        Some(usage_data) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            usage_data,
            "OTP code usage retrieved successfully",
        ))),
        None => Ok(HttpResponse::NotFound().json(ApiResponse::<()>::error(
            "OTP code not found in usage tracking",
        ))),
    }
}

/// Get OTP history for a specific user or admin
pub async fn get_user_otp_history(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    query: web::Query<UserOtpHistoryQuery>,
) -> Result<HttpResponse, AppError> {
    if query.user_id.is_none() && query.admin_id.is_none() {
        return Err(AppError::ValidationError(
            "Either user_id or admin_id must be provided".to_string(),
        ));
    }

    let history = tracking_service
        .get_user_otp_history(query.user_id, query.admin_id, query.limit)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        history,
        "OTP history retrieved successfully",
    )))
}

/// Reset usage count for a specific OTP code (admin only)
pub async fn reset_code_usage(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    request: web::Json<ResetCodeUsageRequest>,
) -> Result<HttpResponse, AppError> {
    tracking_service.reset_code_usage(&request.otp_code).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "OTP code usage reset successfully",
    )))
}

/// Get all default OTP codes and their usage statistics
pub async fn get_default_codes_usage(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
) -> Result<HttpResponse, AppError> {
    // Get usage for all default codes
    let default_codes = vec![
        "123456", "111111", "222222", "333333", "444444", "555555", "666666", "777777", "888888",
        "999999", "000000",
    ];

    let mut usage_data = Vec::new();
    for code in default_codes {
        if let Some(usage) = tracking_service.get_code_usage(code).await? {
            usage_data.push(usage);
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        usage_data,
        "Default OTP codes usage retrieved successfully",
    )))
}

/// Check if a specific OTP is blocked
pub async fn check_otp_blocked(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let otp_id = path.into_inner();
    let is_blocked = tracking_service.is_otp_blocked(otp_id).await?;

    #[derive(Serialize)]
    struct BlockedStatus {
        otp_id: Uuid,
        is_blocked: bool,
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        BlockedStatus { otp_id, is_blocked },
        "OTP blocked status retrieved successfully",
    )))
}

/// Get OTP analytics dashboard data (summary for admin dashboard)
pub async fn get_dashboard_analytics(
    tracking_service: web::Data<Arc<OtpTrackingService>>,
) -> Result<HttpResponse, AppError> {
    // Get last 7 days stats
    let stats = tracking_service.get_usage_stats(Some(7)).await?;

    // Get today's stats
    let today_stats = tracking_service
        .get_analytics_by_type(
            "user_auth",
            chrono::Utc::now().date_naive(),
            chrono::Utc::now().date_naive(),
        )
        .await?;

    #[derive(Serialize)]
    struct DashboardData {
        weekly_stats: crate::services::otp_tracking_service::OtpUsageStats,
        today_stats: Vec<crate::services::otp_tracking_service::OtpAnalytics>,
        top_used_codes: Vec<crate::services::otp_tracking_service::OtpCodeUsage>,
    }

    let dashboard_data = DashboardData {
        weekly_stats: stats,
        today_stats,
        top_used_codes: tracking_service
            .get_usage_stats(Some(30))
            .await?
            .most_used_codes,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        dashboard_data,
        "Dashboard analytics retrieved successfully",
    )))
}

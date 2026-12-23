//! Liveness and readiness probes.
//!
//! Split deliberately: liveness answers "is the process serving requests"
//! and must never depend on anything downstream — a slow or dead database
//! must not make an orchestrator kill and restart a perfectly healthy
//! process. Readiness answers "can this process actually do its job right
//! now" and is allowed to check the database, because that is exactly what
//! it exists to report.

use crate::error::ApiError;
use crate::openapi::tags;
use actix_web::web;
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

/// The liveness payload.
#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    /// Always `"ok"` when the process is live.
    #[schema(example = "ok")]
    pub status: &'static str,
}

/// The readiness payload.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReadinessResponse {
    /// Always `"ready"` when the database is reachable.
    #[schema(example = "ready")]
    pub status: &'static str,
}

/// Liveness check.
///
/// Returns 200 while the process is serving requests. Performs no I/O — a
/// downstream outage must never cause an orchestrator to restart a live
/// process on this signal.
#[utoipa::path(
    get,
    path = "/health/live",
    tag = tags::SYSTEM,
    responses((status = 200, description = "The process is live", body = HealthResponse)),
)]
pub async fn live_handler() -> Result<web::Json<HealthResponse>, ApiError> {
    Ok(web::Json(HealthResponse { status: "ok" }))
}

/// Readiness check.
///
/// Returns 200 when the database is reachable, 503 otherwise. An
/// orchestrator uses this to decide whether to route traffic to this
/// instance — unlike liveness, a failure here is expected to happen
/// (a migration, a database failover) and must not restart the process.
#[utoipa::path(
    get,
    path = "/health/ready",
    tag = tags::SYSTEM,
    responses(
        (status = 200, description = "The database is reachable", body = ReadinessResponse),
        (status = 503, description = "The database is not reachable", body = ApiError),
    ),
)]
pub async fn ready_handler(
    pool: web::Data<PgPool>,
) -> Result<web::Json<ReadinessResponse>, ApiError> {
    match sqlx::query("SELECT 1").execute(pool.get_ref()).await {
        Ok(_) => Ok(web::Json(ReadinessResponse { status: "ready" })),
        Err(e) => {
            tracing::warn!("readiness check failed: {e}");
            Err(ApiError::not_ready())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App};

    #[actix_web::test]
    async fn live_returns_ok_with_no_pool_in_scope() {
        // No PgPool app_data is registered — proves liveness performs no I/O
        // and cannot be coupled to the database being reachable.
        let app =
            test::init_service(App::new().route("/health/live", web::get().to(live_handler))).await;
        let req = test::TestRequest::get().uri("/health/live").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["status"], "ok");
    }
}

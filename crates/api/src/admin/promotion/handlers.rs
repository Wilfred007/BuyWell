//! Admin promotion handlers: `/v1/admin/promotions/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::promotion::GetPromotionLeaderboard;

use crate::admin::promotion::dto::{LeaderboardQuery, PromotionLeaderboardResponse};
use crate::authz::{AdminAuthorized, ViewPromotionLeaderboard};
use crate::error::ApiError;
use crate::openapi::tags;

/// Read the top of the current promotion season's activity leaderboard.
///
/// Requires `view_promotion_leaderboard` (Ops or SuperAdmin). Does not
/// filter by KYC verification — confirm a candidate's KYC status
/// independently before paying anyone out; this endpoint only measures and
/// ranks activity, it never moves money.
#[utoipa::path(
    get,
    path = "/v1/admin/promotions/leaderboard",
    tag = tags::ADMIN_ANALYTICS,
    params(LeaderboardQuery),
    responses(
        (status = 200, description = "The top of the current season's leaderboard", body = PromotionLeaderboardResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Admin lacks view_promotion_leaderboard", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_promotion_leaderboard_handler(
    _admin: AdminAuthorized<ViewPromotionLeaderboard>,
    query: web::Query<LeaderboardQuery>,
    uc: web::Data<Arc<GetPromotionLeaderboard>>,
) -> Result<web::Json<PromotionLeaderboardResponse>, ApiError> {
    let entries = uc.execute(query.effective_limit()).await?;
    Ok(web::Json(entries.into()))
}

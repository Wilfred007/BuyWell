use crate::{
    middleware::auth::AuthenticatedUser,
    models::{
        chat::{CreateContributionRequest, DonateRequest, UpdateContributionRequest},
        response::ApiResponse,
    },
    services::ContributionService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Responder};
use std::sync::Arc;
use uuid::Uuid;

pub async fn create_contribution(
    req: web::Json<CreateContributionRequest>,
    http_req: HttpRequest,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    match service.create_contribution(user_id, req.into_inner()).await {
        Ok(contribution) => HttpResponse::Created().json(ApiResponse::success(contribution, "Contribution created")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn get_contribution(
    path: web::Path<Uuid>,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let id = path.into_inner();
    match service.get_contribution_details(id).await {
        Ok(details) => HttpResponse::Ok().json(ApiResponse::success(details, "Contribution details fetched")),
        Err(e) => HttpResponse::NotFound().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn get_group_contributions(
    path: web::Path<Uuid>,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let group_id = path.into_inner();
    match service.get_group_contributions(group_id).await {
        Ok(contributions) => HttpResponse::Ok().json(ApiResponse::success(contributions, "Group contributions fetched")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn donate(
    path: web::Path<Uuid>,
    req: web::Json<DonateRequest>,
    http_req: HttpRequest,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let contribution_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    match service.process_donation(user_id, contribution_id, req.amount, req.is_anonymous).await {
        Ok(_) => HttpResponse::Ok().json(ApiResponse::<()>::message_only("Donation successful")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn release_funds(
    path: web::Path<Uuid>,
    http_req: HttpRequest,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let contribution_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    match service.release_funds(user_id, contribution_id).await {
        Ok(_) => HttpResponse::Ok().json(ApiResponse::<()>::message_only("Funds released successfully")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn update_contribution(
    path: web::Path<Uuid>,
    req: web::Json<UpdateContributionRequest>,
    http_req: HttpRequest,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let contribution_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    match service.update_contribution(user_id, contribution_id, req.into_inner()).await {
        Ok(updated) => HttpResponse::Ok().json(ApiResponse::success(updated, "Contribution updated")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn get_leaderboard(
    path: web::Path<Uuid>,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let id = path.into_inner();
    match service.get_top_3(id).await {
        Ok(top_3) => HttpResponse::Ok().json(ApiResponse::success(top_3, "Leaderboard fetched")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn get_recommendations(
    path: web::Path<Uuid>,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let id = path.into_inner();
    match service.get_recommendations(id).await {
        Ok(recommendations) => HttpResponse::Ok().json(ApiResponse::success(recommendations, "Recommendations fetched")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn get_active_group_contribution(
    path: web::Path<Uuid>,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let group_id = path.into_inner();
    match service.get_active_group_contribution(group_id).await {
        Ok(contribution) => HttpResponse::Ok().json(ApiResponse::success(contribution, "Active contribution fetched")),
        Err(e) => HttpResponse::NotFound().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn cancel_contribution(
    path: web::Path<Uuid>,
    http_req: HttpRequest,
    service: web::Data<Arc<ContributionService>>,
) -> impl Responder {
    let contribution_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    match service.cancel_contribution(user_id, contribution_id).await {
        Ok(_) => HttpResponse::Ok().json(ApiResponse::<()>::message_only("Contribution canceled successfully")),
        Err(e) => HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

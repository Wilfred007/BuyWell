use crate::errors::AppError;
use crate::middleware::AuthenticatedUser;
use crate::models::address::{CreatePreferredAddressRequest, UpdatePreferredAddressRequest};
use crate::models::response::ApiResponse;
use crate::services::address_service::AddressService;
use crate::utils::pagination::{extract_pagination, DEFAULT_LIMIT, DEFAULT_PAGE};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use sqlx::PgPool;
use uuid::Uuid;
use validator::Validate;

// Extract user ID from authenticated request
fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    info!("extract_user_id: called");
    let binding = req.extensions();
    let authenticated_user = binding
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    info!(
        "extract_user_id: found AuthenticatedUser for user_id: {}",
        authenticated_user.user_id
    );
    Ok(authenticated_user.user_id)
}

/// Create a new preferred address
pub async fn create_preferred_address(
    req: HttpRequest,
    db: web::Data<PgPool>,
    data: web::Json<CreatePreferredAddressRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    data.validate()?;

    let address = AddressService::create_preferred_address(&db, user_id, data.into_inner()).await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        address,
        "Address created successfully",
    )))
}

/// Get all preferred addresses for the authenticated user
pub async fn get_user_addresses(
    req: HttpRequest,
    db: web::Data<PgPool>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let (page, limit) = extract_pagination(&query, DEFAULT_PAGE, DEFAULT_LIMIT);
    let addresses = AddressService::get_user_addresses(&db, user_id, page, limit).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        addresses,
        "Addresses retrieved successfully",
    )))
}

/// Get a specific preferred address by ID
pub async fn get_address_by_id(
    req: HttpRequest,
    db: web::Data<PgPool>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let address_id = path.into_inner();

    let address = AddressService::get_address_by_id(&db, user_id, address_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        address,
        "Address retrieved successfully",
    )))
}

/// Get the default address for the authenticated user
pub async fn get_default_address(
    req: HttpRequest,
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let address = AddressService::get_default_address(&db, user_id).await?;

    match address {
        Some(addr) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            addr,
            "Default address retrieved successfully",
        ))),
        None => {
            Ok(HttpResponse::NotFound().json(ApiResponse::<()>::error("No default address found")))
        }
    }
}

/// Update a preferred address
pub async fn update_preferred_address(
    req: HttpRequest,
    db: web::Data<PgPool>,
    path: web::Path<i32>,
    data: web::Json<UpdatePreferredAddressRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let address_id = path.into_inner();

    data.validate()?;

    let address =
        AddressService::update_preferred_address(&db, user_id, address_id, data.into_inner())
            .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        address,
        "Address updated successfully",
    )))
}

/// Delete a preferred address
pub async fn delete_preferred_address(
    req: HttpRequest,
    db: web::Data<PgPool>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let address_id = path.into_inner();

    AddressService::delete_preferred_address(&db, user_id, address_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Address deleted successfully",
    )))
}

/// Set an address as default
pub async fn set_default_address(
    req: HttpRequest,
    db: web::Data<PgPool>,
    path: web::Path<i32>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let address_id = path.into_inner();

    let address = AddressService::set_default_address(&db, user_id, address_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        address,
        "Default address set successfully",
    )))
}

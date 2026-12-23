use crate::config::Config;
use crate::errors::AppError;
use crate::middleware::AuthenticatedUser;
use crate::models::cart::{AddToCartRequest, UpdateCartItemRequest};
use crate::models::response::ApiResponse;
use crate::services::cart_service::CartService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use sqlx::PgPool;
use uuid::Uuid;
use validator::Validate;

// Add the extract_user_id function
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

pub async fn add_to_cart(
    req: HttpRequest,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
    data: web::Json<AddToCartRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let store_id = path.into_inner();

    data.validate()?;

    let cart_item =
        CartService::add_to_cart(&db, user_id, store_id, data.into_inner(), &config).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        cart_item,
        "Product added to cart successfully",
    )))
}

pub async fn get_cart(
    req: HttpRequest,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let cart = CartService::get_user_cart(&db, user_id, &config).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(cart, "Cart retrieved successfully")))
}

pub async fn update_cart_item(
    req: HttpRequest,
    data: web::Json<UpdateCartItemRequest>,
    path: web::Path<i32>, // item_id
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let item_id = path.into_inner();

    data.validate()?;

    let cart_item = CartService::update_cart_item(&db, user_id, item_id, data.into_inner()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        cart_item,
        "Cart item updated successfully",
    )))
}

pub async fn remove_cart_item(
    req: HttpRequest,
    path: web::Path<i32>, // item_id
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let item_id = path.into_inner();

    CartService::remove_cart_item(&db, user_id, item_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Cart item removed successfully",
    )))
}

pub async fn clear_cart(
    req: HttpRequest,
    query: web::Query<std::collections::HashMap<String, String>>,
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let store_id = query.get("store_id").and_then(|s| s.parse::<Uuid>().ok()); // Changed from i32 to Uuid

    CartService::clear_cart(&db, user_id, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Cart cleared successfully")))
}

pub async fn checkout_cart(
    req: HttpRequest,
    path: web::Path<Uuid>,
    db: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let store_id = path.into_inner();

    let payment_request_id = CartService::checkout_cart(&db, user_id, store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({"payment_request_id": payment_request_id}),
        "Checkout initiated successfully",
    )))
}

// Add service to cart
pub async fn add_service_to_cart(
    req: HttpRequest,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    path: web::Path<Uuid>,
    data: web::Json<crate::models::cart::AddServiceToCartRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let store_id = path.into_inner();

    data.validate()?;

    let cart_item = CartService::add_service_to_cart(&db, user_id, store_id, data.into_inner(), &config).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        cart_item,
        "Service added to cart successfully",
    )))
}

// Get service quote (REST fallback for offline recovery)
pub async fn get_service_quote(
    req: HttpRequest,
    db: web::Data<PgPool>,
    path: web::Path<i32>, // item_id
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let item_id = path.into_inner();

    let quote = CartService::get_service_quote(&db, item_id, user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        quote,
        "Service quote retrieved successfully",
    )))
}

// Get customer's cart for vendor (vendor views customer's cart)
pub async fn get_customer_cart_for_vendor(
    req: HttpRequest,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    path: web::Path<(Uuid, Uuid)>,
) -> Result<HttpResponse, AppError> {
    let vendor_id = extract_user_id(&req)?;
    let (store_id, customer_id) = path.into_inner();

    let cart = CartService::get_customer_cart_for_vendor(&db, vendor_id, store_id, customer_id, &config).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        cart,
        "Customer cart retrieved successfully",
    )))
}

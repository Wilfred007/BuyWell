//! Authorized vendor cart reads and buyer cart clearing.

use super::quote_dto::ServiceQuoteResponse;
use crate::{
    authz::{Authorized, ManageStore},
    error::ApiError,
    extractor::AuthenticatedUser,
    openapi::tags,
};
use actix_web::{body::BoxBody, web, HttpRequest, HttpResponse, Responder};
use kudicall_app::commerce::{clear_cart::ClearCart, get_vendor_cart::GetVendorCart};
use kudicall_common::{StoreId, UserId};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

/// One canonical product selection belonging to the requested store.
#[derive(Debug, Serialize, ToSchema)]
pub struct VendorCartLineResponse {
    /// Canonical catalog product UUID.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub product_id: String,
    /// Current catalog name.
    #[schema(example = "Ankara fabric")]
    pub product_name: String,
    /// Current NGN price as an exact decimal string; advisory until checkout.
    #[schema(example = "2500.1234")]
    pub unit_price: String,
    /// Canonical selected quantity.
    #[schema(example = 2)]
    pub quantity: u32,
}

/// One store's product cart and active quotes. Quotes are separate offers,
/// not selected product lines and are never included in a product cart total.
#[derive(Debug, Serialize, ToSchema)]
pub struct VendorCartResponse {
    /// Store UUID from the authorized path.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Customer UUID from the verified store/customer relationship.
    #[schema(example = "c4f1c2d4-5e6f-7081-92a3-b4c5d6e7f810")]
    pub customer_user_id: String,
    /// Current active product selections for this store only.
    #[schema(example = json!([]))]
    pub products: Vec<VendorCartLineResponse>,
    /// Unexpired quotes on this store's active services for this customer.
    #[schema(example = json!([]))]
    pub quotes: Vec<ServiceQuoteResponse>,
}

impl Responder for VendorCartResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok()
            .insert_header(("Cache-Control", "no-store"))
            .json(self)
    }
}

/// Synchronize a vendor's customer view from the canonical server cart.
/// Requires a current owner/manager role and verified store/customer relationship.
/// Empty selections remain readable while that relationship is valid.
#[utoipa::path(
    get, path = "/v1/stores/{store_id}/customers/{customer_id}/cart", tag = tags::CART,
    params(
        ("store_id" = String, Path, description = "Store managed by the actor"),
        ("customer_id" = String, Path, description = "Customer with a verified store relationship")
    ),
    responses(
        (status = 200, description = "Canonical store-scoped products and active quotes", body = VendorCartResponse),
        (status = 400, description = "Malformed path identifiers", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Seller role, current manager membership or customer relationship missing", body = ApiError),
        (status = 500, description = "Cart projection unavailable", body = ApiError)
    ), security(("bearer_auth" = []))
)]
pub async fn get_vendor_cart_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<(uuid::Uuid, uuid::Uuid)>,
    uc: web::Data<Arc<GetVendorCart>>,
) -> Result<VendorCartResponse, ApiError> {
    let (store, customer) = path.into_inner();
    let view = uc
        .execute(
            actor.user_id(),
            StoreId::from_uuid(store),
            UserId::from_uuid(customer),
        )
        .await?;
    Ok(VendorCartResponse {
        store_id: store.to_string(),
        customer_user_id: customer.to_string(),
        products: view
            .products
            .into_iter()
            .map(|line| VendorCartLineResponse {
                product_id: line.product_id.to_string(),
                product_name: line.product_name,
                unit_price: line.unit_price.money().amount().to_string(),
                quantity: line.quantity,
            })
            .collect(),
        quotes: view.quotes.into_iter().map(Into::into).collect(),
    })
}

/// Confirmation that the authenticated buyer's product cart is empty.
#[derive(Debug, Serialize, ToSchema)]
pub struct CartClearedResponse {
    /// True when the clear completed, including an already empty cart.
    #[schema(example = true)]
    pub cleared: bool,
}
impl Responder for CartClearedResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}

/// Clear the authenticated buyer's product cart. Service quotes remain separate.
#[utoipa::path(
    delete, path = "/v1/cart", tag = tags::CART,
    responses(
        (status = 200, description = "Product cart cleared", body = CartClearedResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 500, description = "Cart persistence unavailable", body = ApiError)
    ), security(("bearer_auth" = []))
)]
pub async fn clear_cart_handler(
    actor: AuthenticatedUser,
    uc: web::Data<Arc<ClearCart>>,
) -> Result<CartClearedResponse, ApiError> {
    uc.execute(actor.user_id).await?;
    Ok(CartClearedResponse { cleared: true })
}

use actix_web::{web, HttpRequest, HttpResponse, HttpMessage};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;
use std::str::FromStr;
use aes_gcm::{
    aead::{AeadCore, OsRng},
    Aes256Gcm,
};
use base64::{engine::general_purpose, Engine as _};

use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::handlers::ws_handler::{UserConnMap, WsOutgoingMessage, SendText};

#[derive(Debug, Deserialize)]
pub struct SubmitQuoteRequest {
    pub cart_item_id: i32,
    pub service_id: i32,
    pub final_price: f64,
    pub customer_id: Uuid,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ServiceQuote {
    pub id: i32,
    pub cart_item_id: i32,
    pub service_id: i32,
    pub customer_id: Uuid,
    pub vendor_id: Uuid,
    pub store_id: Uuid,
    pub quoted_price: sqlx::types::BigDecimal,
    pub final_price: sqlx::types::BigDecimal,
    pub vendor_message: Option<String>,
    pub status: Option<String>,
    pub expires_at: Option<chrono::NaiveDateTime>,
    pub created_at: Option<chrono::NaiveDateTime>,
    pub updated_at: Option<chrono::NaiveDateTime>,
}

#[derive(Debug, Serialize)]
pub struct QuoteResponse {
    pub id: i32,
    pub cart_item_id: i32,
    pub service_id: i32,
    pub final_price: f64,
    pub customer_id: String,
    pub store_id: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<ServiceQuote> for QuoteResponse {
    fn from(quote: ServiceQuote) -> Self {
        QuoteResponse {
            id: quote.id,
            cart_item_id: quote.cart_item_id,
            service_id: quote.service_id,
            final_price: quote.final_price.to_string().parse::<f64>().unwrap_or(0.0),
            customer_id: quote.customer_id.to_string(),
            store_id: quote.store_id.to_string(),
            created_at: quote.created_at
                .map(|dt| chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc).to_rfc3339())
                .unwrap_or_default(),
            updated_at: quote.updated_at
                .map(|dt| chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc).to_rfc3339())
                .unwrap_or_default(),
        }
    }
}

/// POST /v1/quotes - Vendor submits a quote for a service
pub async fn submit_quote(
    req: HttpRequest,
    pool: web::Data<PgPool>,
    user_conn_map: web::Data<UserConnMap>,
    body: web::Json<SubmitQuoteRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let vendor_id = authenticated_user.user_id;

    // Get vendor's store_id
    let store = sqlx::query!(
        r#"
        SELECT id as store_id FROM stores WHERE owner_id = $1
        "#,
        vendor_id
    )
    .fetch_optional(pool.get_ref())
    .await?;

    let store_id = match store {
        Some(s) => s.store_id,
        None => {
            return Err(AppError::ValidationError(
                "Vendor does not have a store".to_string(),
            ));
        }
    };

    // Validate the service belongs to the vendor's store
    let service = sqlx::query!(
        r#"
        SELECT id FROM services WHERE id = $1 AND store_id = $2
        "#,
        body.service_id,
        store_id
    )
    .fetch_optional(pool.get_ref())
    .await?;

    if service.is_none() {
        return Err(AppError::ValidationError(
            "Service not found or does not belong to your store".to_string(),
        ));
    }

    // UPSERT quote into service_quotes table
    let final_price_decimal = sqlx::types::BigDecimal::from_str(&body.final_price.to_string())
        .map_err(|_| AppError::ValidationError("Invalid final_price value".to_string()))?;

    let expires_at = (chrono::Utc::now() + chrono::Duration::hours(24)).naive_utc();

    let quote = sqlx::query_as!(
        ServiceQuote,
        r#"
        INSERT INTO service_quotes (cart_item_id, service_id, customer_id, vendor_id, store_id, quoted_price, final_price, vendor_message, expires_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $6, NULL, $7, NOW())
        ON CONFLICT (cart_item_id, customer_id, store_id)
        DO UPDATE SET 
            quoted_price = EXCLUDED.quoted_price,
            final_price = EXCLUDED.final_price,
            updated_at = NOW(),
            expires_at = EXCLUDED.expires_at,
            status = 'pending'
        RETURNING id, cart_item_id, service_id, customer_id, vendor_id, store_id, quoted_price, final_price, vendor_message, status, expires_at, created_at, updated_at
        "#,
        body.cart_item_id,
        body.service_id,
        body.customer_id,
        vendor_id,
        store_id,
        final_price_decimal,
        expires_at
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Get service name for chat message
    let service_name = sqlx::query_scalar::<_, Option<String>>(
        "SELECT service_name FROM services WHERE id = $1"
    )
    .bind(body.service_id)
    .fetch_one(pool.get_ref())
    .await?
    .ok_or_else(|| AppError::ValidationError("Service name not found".to_string()))?;

    // Get store name for chat message
    let store_name = sqlx::query_scalar::<_, Option<String>>(
        "SELECT name FROM stores WHERE id = $1"
    )
    .bind(store_id)
    .fetch_one(pool.get_ref())
    .await?
    .ok_or_else(|| AppError::ValidationError("Store name not found".to_string()))?;

    // Insert chat message: "Price Updated: ₦X,XXX.XX"
    let price_message = format!("Price updated to ₦{:.2} for {}", body.final_price, service_name);
    
    // Find or create conversation between vendor and customer
    let conversation = sqlx::query!(
        r#"
        SELECT id FROM conversations 
        WHERE (participant1_id = $1 AND participant2_id = $2) OR (participant1_id = $2 AND participant2_id = $1)
        "#,
        vendor_id,
        body.customer_id
    )
    .fetch_optional(pool.get_ref())
    .await?;

    let conversation_id = if let Some(conv) = conversation {
        conv.id
    } else {
        // Create conversation if it doesn't exist
        let new_conv = sqlx::query!(
            r#"
            INSERT INTO conversations (participant1_id, participant2_id, conversation_type, created_at, updated_at)
            VALUES ($1, $2, 'user_to_user', NOW(), NOW())
            RETURNING id
            "#,
            vendor_id,
            body.customer_id
        )
        .fetch_one(pool.get_ref())
        .await?;
        new_conv.id
    };

    // Insert the price update message with generated nonce
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let nonce_b64 = general_purpose::STANDARD.encode(&nonce);
    
    let message = sqlx::query!(
        r#"
        INSERT INTO messages (conversation_id, sender_id, encrypted_message, message_type, nonce, created_at)
        VALUES ($1, $2, $3, 'system', $4, NOW())
        RETURNING id, conversation_id, sender_id, encrypted_message, message_type, created_at, read_at
        "#,
        conversation_id,
        vendor_id,
        price_message,
        nonce_b64
    )
    .fetch_one(pool.get_ref())
    .await?;

    // Broadcast WebSocket notification to buyer
    if let Some(sessions) = user_conn_map.get(&body.customer_id.to_string()) {
        let ws_message = WsOutgoingMessage::ServiceQuoteReceived {
            cart_item_id: body.cart_item_id,
            service_id: body.service_id,
            final_price: body.final_price,
            store_id: store_id.to_string(),
            store_name: store_name.clone(),
            service_name: service_name.clone(),
        };

        if let Ok(json) = serde_json::to_string(&ws_message) {
            for session in sessions.value().iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }

    let quote_response: QuoteResponse = quote.into();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        quote_response,
        "Quote submitted successfully",
    )))
}

/// GET /v1/quotes - Buyer fetches their active quotes
pub async fn get_active_quotes(
    req: HttpRequest,
    pool: web::Data<PgPool>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let customer_id = authenticated_user.user_id;

    // Fetch all active quotes for the customer
    let quotes = sqlx::query_as!(
        ServiceQuote,
        r#"
        SELECT 
            sq.id, 
            sq.cart_item_id, 
            sq.service_id, 
            sq.customer_id,
            sq.vendor_id,
            sq.store_id,
            sq.quoted_price,
            sq.final_price, 
            sq.vendor_message,
            sq.status,
            sq.expires_at,
            sq.created_at, 
            sq.updated_at
        FROM service_quotes sq
        WHERE sq.customer_id = $1
        ORDER BY sq.updated_at DESC
        "#,
        customer_id
    )
    .fetch_all(pool.get_ref())
    .await?;

    let quote_responses: Vec<QuoteResponse> = quotes.into_iter().map(|q| q.into()).collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        quote_responses,
        "Active quotes retrieved successfully",
    )))
}

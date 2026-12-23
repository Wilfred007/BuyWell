use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::models::wallet::Wallet;
use crate::services::order_service::{CreateOrderFromPaymentData, OrderItemData, OrderService};
use crate::services::paystack::initialize_multi_store_payment;
use crate::services::pending_checkout_service::{
    PendingCheckout, PendingCheckoutRepository, PendingCheckoutUser, PendingOrderItem,
    PendingStoreOrder,
};
use crate::services::store_hours_service::StoreHoursService;
use crate::services::wallet_event_service::WalletEventService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Responder};
use hex;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha512;
use sqlx::{PgPool, Row};
use std::env;
use std::sync::Arc;
use uuid;

// Type alias for HMAC-SHA512
// HMAC key is your Paystack secret key

type HmacSha512 = Hmac<Sha512>;

/// Product item structure (same as single product payment)
#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct MultiStoreProductItem {
    pub product_id: i32,
    pub price: f64,
    pub quantity: i32,
}

/// Store order structure (similar to single product payment but per store)
#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct MultiStoreOrderRequest {
    pub store_id: String, // UUID as string
    pub store_name: String,
    pub store_image: Option<String>,
    pub product_id: i32,
    pub price: f64,
    pub quantity: i32,
    pub complimentary: Option<Vec<MultiStoreProductItem>>,
    pub extras: Option<Vec<MultiStoreProductItem>>,
    pub address: String,
    pub additional_note: Option<String>,
    pub total_amount: f64,                   // Total amount for this store
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date" (default: "instant")
    pub escrow_release_date: Option<chrono::DateTime<chrono::Utc>>, // Required if escrow_release_type is "custom_date"
}

/// Request body for starting a multi-store checkout from the mobile app.
#[derive(serde::Deserialize)]
pub struct MultiStoreCheckoutRequest {
    pub email: String,
    /// Total amount in NGN for all stores combined.
    pub amount: f64,
    /// Buyer's wallet account number (to associate with the payment).
    pub buyer_account_number: String,
    /// Array of store orders, each with structure similar to single product payment
    pub stores: Vec<MultiStoreOrderRequest>,
    /// Optional callback/redirect URL for Paystack to return to the mobile app.
    pub callback_url: Option<String>,
    /// Optional flag to save card for later use.
    pub save_card: Option<bool>,
}

/// Initialize Paystack transaction for a multi-store cart.
pub async fn start_multi_store_checkout(
    req: HttpRequest,
    pool: web::Data<PgPool>,
    config: web::Data<crate::config::Config>,
    payload: web::Json<MultiStoreCheckoutRequest>,
) -> impl Responder {
    use uuid::Uuid;

    let body = payload.into_inner();

    if body.amount <= 0.0 {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Amount must be greater than zero"));
    }

    if body.stores.is_empty() {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("stores must be a non-empty array"));
    }

    // Extract authenticated user from request extensions (set by Authentication middleware)
    let extensions = req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };
    let user_id = authenticated_user.user_id;

    // Build PendingStoreOrder structs from the new structure
    let mut stores: Vec<PendingStoreOrder> = Vec::new();
    let mut first_address: Option<String> = None;

    for store_req in &body.stores {
        // Parse store_id
        let store_id = match Uuid::parse_str(&store_req.store_id) {
            Ok(id) => id,
            Err(_) => {
                return HttpResponse::BadRequest()
                    .json(ApiResponse::<()>::error("Invalid store_id format"));
            }
        };

        // Check if store is open based on store hours
        let store_hours_service =
            StoreHoursService::new(pool.get_ref().clone(), config.get_ref().clone());
        match store_hours_service.is_store_open_now(store_id).await {
            Ok(false) => {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                    "Store is currently closed. Please try again during store hours.",
                ));
            }
            Err(e) => {
                // If there's an error checking hours, log it but continue (fail-safe)
                eprintln!("Error checking store hours for store {}: {}", store_id, e);
            }
            Ok(true) => {
                // Store is open, continue with payment
            }
        }

        // Validate total amount matches calculated total
        let mut calculated_total = store_req.price * store_req.quantity as f64;

        // Add complimentary items
        if let Some(ref complimentary) = store_req.complimentary {
            for item in complimentary {
                calculated_total += item.price * item.quantity as f64;
            }
        }

        // Add extras
        if let Some(ref extras) = store_req.extras {
            for item in extras {
                calculated_total += item.price * item.quantity as f64;
            }
        }

        // Validate total amount matches calculated total (allow small rounding difference)
        let total_difference = (store_req.total_amount - calculated_total).abs();
        if total_difference > 0.01 {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Store {} total amount mismatch. Expected: {:.2}, Provided: {:.2}",
                store_req.store_id, calculated_total, store_req.total_amount
            )));
        }

        // Store first address for main delivery_address
        if first_address.is_none() {
            first_address = Some(store_req.address.clone());
        }

        // Build order items: main product + complimentary + extras
        let mut pending_items = Vec::new();

        // Add main product
        // Note: We need product_name, but it's not in the request. We'll fetch it from DB or use a placeholder.
        // For now, we'll need to fetch product names. Let's do a batch fetch.
        pending_items.push(PendingOrderItem {
            product_id: store_req.product_id,
            product_name: String::new(), // Will be populated from DB
            price: store_req.price,
            quantity: store_req.quantity,
            line_total: store_req.price * store_req.quantity as f64,
            category_id: 0, // Not provided in new structure
            category_name: String::new(),
            description: None,
        });

        // Add complimentary items
        if let Some(ref complimentary) = store_req.complimentary {
            for item in complimentary {
                pending_items.push(PendingOrderItem {
                    product_id: item.product_id,
                    product_name: String::new(), // Will be populated from DB
                    price: item.price,
                    quantity: item.quantity,
                    line_total: item.price * item.quantity as f64,
                    category_id: 0,
                    category_name: String::new(),
                    description: None,
                });
            }
        }

        // Add extras
        if let Some(ref extras) = store_req.extras {
            for item in extras {
                pending_items.push(PendingOrderItem {
                    product_id: item.product_id,
                    product_name: String::new(), // Will be populated from DB
                    price: item.price,
                    quantity: item.quantity,
                    line_total: item.price * item.quantity as f64,
                    category_id: 0,
                    category_name: String::new(),
                    description: None,
                });
            }
        }

        stores.push(PendingStoreOrder {
            store_id,
            store_name: store_req.store_name.clone(),
            store_image: store_req.store_image.clone(),
            store_total_amount: store_req.total_amount,
            items: pending_items,
            escrow_release_type: store_req.escrow_release_type.clone(),
            escrow_release_date: store_req.escrow_release_date,
        });
    }

    // Fetch store info (name and logo) for all stores to ensure we have latest data
    let all_store_ids: Vec<Uuid> = stores.iter().map(|s| s.store_id).collect();
    let store_info_result = sqlx::query!(
        "SELECT id, name, logo_image_id FROM stores WHERE id = ANY($1)",
        &all_store_ids
    )
    .fetch_all(&**pool)
    .await;

    let mut store_info_map = std::collections::HashMap::new();
    if let Ok(info_list) = store_info_result {
        for s in info_list {
            store_info_map.insert(s.id, (s.name, s.logo_image_id));
        }
    }

    // Update store names and images in pending stores from database source of truth
    for store in &mut stores {
        if let Some((name, logo)) = store_info_map.get(&store.store_id) {
            store.store_name = name.clone();
            if let Some(logo_id) = logo {
                store.store_image = Some(logo_id.clone());
            }
        }
    }

    // Fetch product names for all items (batch query for efficiency)
    let mut all_product_ids: Vec<i32> = Vec::new();
    for store in &stores {
        for item in &store.items {
            all_product_ids.push(item.product_id);
        }
    }

    // Batch fetch product names
    let product_names_result = sqlx::query!(
        "SELECT id, product_name FROM products WHERE id = ANY($1)",
        &all_product_ids
    )
    .fetch_all(&**pool)
    .await;

    let mut product_names_map: std::collections::HashMap<i32, String> =
        std::collections::HashMap::new();
    if let Ok(products) = product_names_result {
        for product in products {
            product_names_map.insert(product.id, product.product_name);
        }
    }

    // Update product names in pending items
    for store in &mut stores {
        for item in &mut store.items {
            if let Some(product_name) = product_names_map.get(&item.product_id) {
                item.product_name = product_name.clone();
            }
        }
    }

    // Generate checkout_id and build PendingCheckout
    let checkout_id = Uuid::new_v4();

    let pending_checkout = PendingCheckout {
        checkout_id,
        user: PendingCheckoutUser {
            user_id,
            email: body.email.clone(),
            buyer_account_number: body.buyer_account_number.clone(),
        },
        delivery_address: first_address.unwrap_or_default(),
        additional_notes: body.stores.first().and_then(|s| s.additional_note.clone()),
        currency: "NGN".to_string(),
        total_amount: body.amount,
        stores,
    };

    // Save pending checkout in Redis
    let repo = match PendingCheckoutRepository::new(&config) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed to create PendingCheckoutRepository: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to initialize Redis"));
        }
    };

    // TTL: e.g., 2 hours
    if let Err(e) = repo
        .save_pending_checkout(&pending_checkout, 2 * 60 * 60)
        .await
    {
        eprintln!("Failed to save pending checkout to Redis: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to save pending checkout"));
    }

    // Also persist an authoritative checkout session in Postgres for idempotency/audit.
    let metadata_json = serde_json::to_value(&body.stores).unwrap_or(serde_json::Value::Null);
    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO checkout_sessions (
            checkout_id,
            user_id,
            amount,
            currency,
            payment_source,
            status,
            metadata
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (checkout_id) DO UPDATE
        SET
            amount         = EXCLUDED.amount,
            currency       = EXCLUDED.currency,
            payment_source = EXCLUDED.payment_source,
            status         = EXCLUDED.status,
            metadata       = EXCLUDED.metadata,
            updated_at     = NOW()
        "#,
    )
    .bind(checkout_id)
    .bind(user_id)
    .bind(body.amount)
    .bind("NGN")
    .bind("card_on_paystack")
    .bind("pending")
    .bind(&metadata_json)
    .execute(&**pool)
    .await
    {
        eprintln!(
            "Failed to upsert checkout_sessions for checkout_id {}: {}",
            checkout_id, e
        );
    }

    // Convert amount to i64 NGN representation for Paystack initializer (consistency with other flows).
    let amount_ngn = body.amount.round() as i64;

    // Convert stores to JSON for Paystack metadata
    let stores_json = serde_json::to_value(&body.stores).unwrap_or(serde_json::Value::Null);

    // For Paystack, pass stores data and checkout_id
    let result = initialize_multi_store_payment(
        body.email,
        amount_ngn,
        body.buyer_account_number,
        checkout_id,
        stores_json,
        body.callback_url,
        body.save_card,
    )
    .await;

    match result {
        Ok(response) => {
            // Attach checkout_id so the mobile app can reference it if needed.
            let mut resp_with_checkout = response.clone();
            if let Some(meta) = resp_with_checkout.get_mut("data") {
                meta["checkout_id"] = serde_json::Value::String(checkout_id.to_string());
            }
            HttpResponse::Ok().json(ApiResponse::success(
                resp_with_checkout,
                "Multi-store payment initialized",
            ))
        }
        Err(e) => {
            eprintln!("Error initializing multi-store payment: {e}");
            HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to initialize payment"))
        }
    }
}

pub async fn paystack_webhook_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: HttpRequest,
    body: web::Bytes,
) -> impl Responder {
    // 1. Parse webhook event body
    let event: Value = match serde_json::from_slice(&body) {
        Ok(val) => val,
        Err(_) => return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Invalid JSON")),
    };

    let event_type = event["event"].as_str().unwrap_or("");
    let paystack_event_id = event["id"].as_str().unwrap_or("");
    let data = &event["data"];
    let reference = data["reference"].as_str().unwrap_or("").to_string();

    // Capture basic headers for audit
    let signature_header = req
        .headers()
        .get("x-paystack-signature")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_string();
    let user_agent = req
        .headers()
        .get("user-agent")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_string();
    let headers_json = serde_json::json!({
        "x-paystack-signature": signature_header,
        "user-agent": user_agent,
    });

    // 2. Verify Paystack signature (except when explicitly skipped for testing)
    let paystack_secret = env::var("PAYSTACK_SECRET_KEY").unwrap_or_default();
    let mut verification_ok: Option<bool> = None;

    // Signature verification is mandatory: there is deliberately no runtime skip
    // flag. A bypass, if ever needed for local testing, belongs behind a
 // compile-time feature that is absent from release builds.
    if paystack_secret.is_empty()
        || paystack_secret.starts_with("pk_")
        || paystack_secret.contains("REPLACE_WITH_YOUR_ACTUAL_SECRET_KEY")
    {
        eprintln!(
            "Paystack webhook rejected: invalid PAYSTACK_SECRET_KEY configuration. \
             Refusing to process webhooks without a valid secret."
        );
        return HttpResponse::Unauthorized().json(ApiResponse::<()>::error(
            "Webhook misconfigured: invalid secret key",
        ));
    }

    let signature = match req
        .headers()
        .get("x-paystack-signature")
        .and_then(|s| s.to_str().ok())
    {
        Some(sig) => sig,
        None => {
            verification_ok = Some(false);
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Missing or invalid signature"));
        }
    };

    let mut mac = HmacSha512::new_from_slice(paystack_secret.as_bytes())
        .expect("HMAC can take key of any size");
    mac.update(&body);
    // Constant-time comparison: decode the provided hex tag and let the MAC
 // verify it, so a mismatch cannot be probed through timing.
    let provided = match hex::decode(signature) {
        Ok(bytes) => bytes,
        Err(_) => {
            verification_ok = Some(false);
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Invalid signature"));
        }
    };
    if mac.verify_slice(&provided).is_err() {
        verification_ok = Some(false);
        eprintln!(
            "Paystack webhook signature mismatch for reference {}",
            reference
        );
        return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("Invalid signature"));
    }

    verification_ok = Some(true);

    // 3. Idempotency guard + audit log using webhook_events
    if !reference.is_empty() {
        // Check if this reference has already been processed
        let existing_status: Option<String> =
            match sqlx::query_scalar("SELECT status FROM webhook_events WHERE reference = $1")
                .bind(&reference)
                .fetch_optional(&**pool)
                .await
            {
                Ok(row) => row,
                Err(e) => {
                    eprintln!(
                        "Error querying webhook_events for reference {}: {}",
                        reference, e
                    );
                    None
                }
            };

        if let Some(status) = existing_status {
            if status == "processed" {
                println!(
                    "Paystack webhook with reference {} already processed, short-circuiting",
                    reference
                );
                return HttpResponse::Ok()
                    .json(ApiResponse::<()>::message_only("Event already processed"));
            }
        }

        // Insert or update webhook_events row with status=processing
        let raw_body_str = String::from_utf8_lossy(&body).to_string();
        let verification_ok_bool = verification_ok.unwrap_or(false);

        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO webhook_events (
                reference,
                paystack_event_id,
                event_type,
                status,
                raw_body,
                headers_json,
                verification_ok
            )
            VALUES ($1, $2, $3, 'processing', $4, $5, $6)
            ON CONFLICT (reference) DO UPDATE
            SET
                paystack_event_id = EXCLUDED.paystack_event_id,
                event_type        = EXCLUDED.event_type,
                status            = EXCLUDED.status,
                raw_body          = EXCLUDED.raw_body,
                headers_json      = EXCLUDED.headers_json,
                verification_ok   = EXCLUDED.verification_ok,
                updated_at        = NOW()
            "#,
        )
        .bind(&reference)
        .bind(paystack_event_id)
        .bind(event_type)
        .bind(raw_body_str)
        .bind(headers_json)
        .bind(verification_ok_bool)
        .execute(&**pool)
        .await
        {
            eprintln!(
                "Failed to upsert webhook_events for reference {}: {}",
                reference, e
            );
        }
    }

    // Log the event type for debugging
    println!("Paystack webhook event received: {}", event_type);

    // Handle different event types: charge.success (card payments) and transfer.success (bank transfers)
    let is_valid_event = event_type == "charge.success" || event_type == "transfer.success";
    if !is_valid_event {
        println!(
            "Event type '{}' ignored, only processing charge.success or transfer.success",
            event_type
        );
        return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Event ignored"));
    }

    // 4. Extract account_number and amount
    let amount = data["amount"].as_f64().unwrap_or(0.0); // Paystack sends amount in kobo

    // Check if this is a product purchase or multi-store purchase
    let metadata = data.get("metadata").cloned().unwrap_or_default();

    let is_product_purchase = metadata
        .get("product_purchase")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if is_product_purchase {
        return handle_product_purchase_webhook(
            pool,
            wallet_event_service,
            data,
            amount,
            &reference,
        )
        .await;
    }

    let is_multi_store_purchase = metadata
        .get("multi_store_purchase")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if is_multi_store_purchase {
        return handle_multi_store_purchase_webhook(
            pool,
            wallet_event_service,
            data,
            amount,
            &reference,
        )
        .await;
    }

    // For bank transfers (dedicated_nuban), account_number might be in different locations
    // Check all possible paths based on Paystack webhook structure:
    // 1. authorization.receiver_bank_account_number (dedicated_nuban transfers)
    // 2. authorization.receiver_account_number (legacy)
    // 3. metadata.receiver_account_number (custom metadata)
    // 4. metadata.account_number (legacy metadata)
    // 5. recipient.account_number (transfer recipient)
    // 6. data.account_number (direct field)
    let account_number = data["authorization"]["receiver_bank_account_number"]
        .as_str()
        .or_else(|| data["authorization"]["receiver_account_number"].as_str())
        .or_else(|| data["metadata"]["receiver_account_number"].as_str())
        .or_else(|| data["metadata"]["account_number"].as_str())
        .or_else(|| {
            // Check custom_fields in metadata for receiver_account_number
            if let Some(custom_fields) = data["metadata"]["custom_fields"].as_array() {
                for field in custom_fields {
                    if let Some(var_name) = field["variable_name"].as_str() {
                        if var_name == "receiver_account_number" {
                            if let Some(value) = field["value"].as_str() {
                                return Some(value);
                            }
                        }
                    }
                }
            }
            None
        })
        .or_else(|| data["recipient"]["account_number"].as_str())
        .or_else(|| data["recipient"]["details"]["account_number"].as_str())
        .or_else(|| data["account_number"].as_str());

    // Log for debugging
    println!("Extracted account_number: {:?}", account_number);

    if account_number.is_none() || amount == 0.0 {
        println!(
            "Missing account_number or amount. account_number: {:?}, amount: {}",
            account_number, amount
        );
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Missing account_number or amount"));
    }
    let account_number = account_number.unwrap();

    // 4. Credit wallet
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    let wallet =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_number = $1 FOR UPDATE")
            .bind(account_number)
            .fetch_optional(&mut *tx)
            .await;
    let mut wallet = match wallet {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("Wallet not found"))
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    // Convert kobo to naira (assuming NGN)
    let amount_naira = amount / 100.00;
    println!(
        "Crediting wallet {} with ₦{:.2} ({} kobo)",
        account_number, amount_naira, amount
    );
    wallet.balance += amount_naira;
    // Update wallet balance
    let update_result = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&wallet.balance)
        .bind(&wallet.id)
        .execute(&mut *tx)
        .await;

    match update_result {
        Ok(result) => {
            if result.rows_affected() > 0 {
                println!(
                    "Wallet balance updated successfully. New balance: ₦{:.2}",
                    wallet.balance
                );
            } else {
                println!("Warning: Wallet balance update affected 0 rows");
            }
        }
        Err(e) => {
            eprintln!("Error updating wallet balance: {}", e);
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to update wallet balance"));
        }
    }
    // Insert transaction
    let transaction_result = sqlx::query(
        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    )
    .bind(&wallet.user_id)
    .bind("credit")
    .bind(&amount_naira)
    .bind("success")
    .bind(data["reference"].as_str().unwrap_or(""))
    .bind(data)
    .bind("paystack_card")
    .fetch_one(&mut *tx)
    .await;

    let transaction_id = match transaction_result {
        Ok(row) => row.get::<uuid::Uuid, _>("id").to_string(),
        Err(_) => "unknown".to_string(),
    };

    // Save card authorization if present and user requested save_card
    if let Some(auth) = data.get("authorization") {
        if data
            .get("metadata")
            .and_then(|m| m.get("save_card"))
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            let email = data
                .get("customer")
                .and_then(|c| c.get("email"))
                .and_then(|e| e.as_str())
                .or_else(|| {
                    data.get("customer")
                        .and_then(|c| c.get("customer_email"))
                        .and_then(|e| e.as_str())
                })
                .unwrap_or("");
            let _ = sqlx::query!(
                r#"
                INSERT INTO user_saved_cards (user_id, email, authorization_code, signature, authorization_json)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (user_id, signature) DO NOTHING
                "#,
                wallet.user_id,
                email,
                auth["authorization_code"].as_str().unwrap_or(""),
                auth["signature"].as_str().unwrap_or(""),
                auth
            )
            .execute(&mut *tx)
            .await;
        }
    }
    let _ = tx.commit().await;

    // Broadcast wallet balance update via WebSocket
    wallet_event_service
        .broadcast_deposit(
            &wallet.user_id.to_string(),
            wallet.balance,
            amount_naira,
            &transaction_id,
        )
        .await;

    // Mark webhook as processed if we have a reference
    if !reference.is_empty() {
        if let Err(e) = sqlx::query(
            "UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1",
        )
        .bind(&reference)
        .execute(&**pool)
        .await
        {
            eprintln!(
                "Failed to mark webhook_events row as processed for reference {}: {}",
                reference, e
            );
        }
    }

    HttpResponse::Ok().json(ApiResponse::success(wallet, "Wallet funded successfully"))
}

/// Handle product purchase webhook
async fn handle_product_purchase_webhook(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    data: &Value,
    amount: f64,
    reference: &str,
) -> HttpResponse {
    use uuid::Uuid;

    // Extract product_id from metadata
    let product_id = match data
        .get("metadata")
        .and_then(|m| m.get("product_id"))
        .and_then(|v| v.as_i64())
    {
        Some(id) => id as i32,
        None => {
            eprintln!("Product purchase webhook missing product_id");
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Missing product_id in metadata"));
        }
    };

    // Extract account_number (buyer's wallet)
    let account_number = data["metadata"]["account_number"]
        .as_str()
        .or_else(|| data["authorization"]["receiver_bank_account_number"].as_str())
        .or_else(|| data["account_number"].as_str());

    let account_number = match account_number {
        Some(acc) => acc,
        None => {
            eprintln!("Product purchase webhook missing account_number");
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Missing account_number"));
        }
    };

    let amount_naira = amount / 100.00;

    // Start transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            eprintln!("Failed to start transaction: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"));
        }
    };

    // Fetch product with store info (including store_name and store_image for order creation)
    let product_result = sqlx::query!(
        r#"
        SELECT p.id, p.store_id, p.product_name, p.price, p.quantity, p.status, 
               s.owner_id as "seller_id: Uuid",
               s.name as "store_name",
               s.logo_image_id as "store_image"
        FROM products p
        JOIN stores s ON p.store_id = s.id
        WHERE p.id = $1 AND p.status = 'Available'
        FOR UPDATE
        "#,
        product_id
    )
    .fetch_optional(&mut *tx)
    .await;

    let product = match product_result {
        Ok(Some(p)) => p,
        Ok(None) => {
            eprintln!("Product {} not found or unavailable", product_id);
            let _ = tx.rollback().await;
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Product not found or unavailable"));
        }
        Err(e) => {
            eprintln!("Error fetching product: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Check product quantity (query! returns i32 for NOT NULL columns)
    let current_quantity: i32 = product.quantity;
    if current_quantity <= 0 {
        eprintln!("Product {} is out of stock", product_id);
        let _ = tx.rollback().await;
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Product is out of stock"));
    }

    // Fetch buyer wallet
    let buyer_wallet_result =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_number = $1 FOR UPDATE")
            .bind(account_number)
            .fetch_optional(&mut *tx)
            .await;

    let buyer_wallet = match buyer_wallet_result {
        Ok(Some(w)) => w,
        Ok(None) => {
            eprintln!("Buyer wallet not found: {}", account_number);
            let _ = tx.rollback().await;
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Buyer wallet not found"));
        }
        Err(e) => {
            eprintln!("Error fetching buyer wallet: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"));
        }
    };

    // Fetch seller wallet
    let seller_id: Uuid = product.seller_id;
    let seller_wallet_result =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
            .bind(seller_id)
            .fetch_optional(&mut *tx)
            .await;

    let mut seller_wallet = match seller_wallet_result {
        Ok(Some(w)) => w,
        Ok(None) => {
            eprintln!("Seller wallet not found for user {}", seller_id);
            let _ = tx.rollback().await;
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Seller wallet not found"));
        }
        Err(e) => {
            eprintln!("Error fetching seller wallet: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"));
        }
    };

    // Extract metadata and determine escrow release type (default to "instant")
    let metadata = data.get("metadata").cloned().unwrap_or_default();
    let escrow_release_type = metadata
        .get("escrow_release_type")
        .and_then(|v| v.as_str())
        .unwrap_or("instant");

    // Credit seller wallet (payment is already made via Paystack) - only for instant releases
    // For escrow, funds will be held until release
    if escrow_release_type == "instant" {
        seller_wallet.balance += amount_naira;
        let update_seller = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
            .bind(&seller_wallet.balance)
            .bind(&seller_wallet.id)
            .execute(&mut *tx)
            .await;

        if let Err(e) = update_seller {
            eprintln!("Error updating seller wallet: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to update seller wallet"));
        }
    }

    // Update product quantity
    let new_quantity = current_quantity - 1;
    let new_status = if new_quantity <= 0 {
        "Out of stock"
    } else {
        "Available"
    };

    let update_product = sqlx::query!(
        "UPDATE products SET quantity = $1, status = $2, updated_at = NOW() WHERE id = $3",
        new_quantity,
        new_status,
        product_id
    )
    .execute(&mut *tx)
    .await;

    if let Err(e) = update_product {
        eprintln!("Error updating product quantity: {e}");
        let _ = tx.rollback().await;
        return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
            "Failed to update product quantity",
        ));
    }

    // Record buyer transaction (debit - payment made)
    let buyer_tx_result = sqlx::query(
        r#"
        INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) 
        VALUES ($1, 'debit', $2, 'success', $3, $4, $5, $6) RETURNING id
        "#,
    )
    .bind(&buyer_wallet.user_id)
    .bind(&amount_naira)
    .bind(data["reference"].as_str().unwrap_or(""))
    .bind(serde_json::json!({
        "product_id": product_id,
        "product_name": product.product_name,
        "transaction_type": "product_purchase",
        "payment_method": "card",
        "payment_source": "card_on_paystack"
    }))
    .bind("paystack_card")
    .fetch_one(&mut *tx)
    .await;

    // Record seller transaction (credit)
    // For instant: status = 'success', for escrow: status = 'pending'
    let status = if escrow_release_type == "instant" {
        "success"
    } else {
        "pending" // Will be updated to 'success' when escrow is released
    };

    let mut seller_metadata = serde_json::json!({
        "product_id": product_id,
        "product_name": product.product_name,
        "buyer_id": buyer_wallet.user_id.to_string(),
        "transaction_type": "product_sale",
        "payment_method": "card",
        "payment_source": "card_on_paystack"
    });

    if escrow_release_type != "instant" {
        seller_metadata["escrow"] = serde_json::json!(true);
        seller_metadata["escrow_release_type"] = serde_json::json!(escrow_release_type);
    }

    let seller_tx_result = sqlx::query(
        r#"
        INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) 
        VALUES ($1, 'credit', $2, $3, $4, $5, $6) RETURNING id
        "#,
    )
    .bind(&seller_wallet.user_id)
    .bind(&amount_naira)
    .bind(status)
    .bind(data["reference"].as_str().unwrap_or(""))
    .bind(&seller_metadata)
    .bind(if escrow_release_type == "instant" { "paystack_card" } else { "escrow_hold" })
    .fetch_one(&mut *tx)
    .await;

    // Extract order data from metadata
    let metadata = data.get("metadata").cloned().unwrap_or_default();
    let items_array = metadata
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let address = metadata
        .get("address")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let additional_note = metadata
        .get("additional_note")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    // Build order items from metadata items array
    let mut order_items = Vec::new();
    for item in items_array {
        if let (
            Some(product_name),
            Some(price),
            Some(quantity),
            Some(line_total),
            Some(item_type),
        ) = (
            item.get("product_name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            item.get("price").and_then(|v| v.as_f64()),
            item.get("quantity")
                .and_then(|v| v.as_i64())
                .map(|v| v as i32),
            item.get("line_total").and_then(|v| v.as_f64()),
            item.get("type")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        ) {
            let product_id = item.get("product_id")
                .and_then(|v| v.as_i64())
                .map(|v| v as i32);
            let service_id = item.get("service_id")
                .and_then(|v| v.as_i64())
                .map(|v| v as i32);

            order_items.push(OrderItemData {
                product_id,
                service_id,
                product_name,
                price,
                quantity,
                line_total,
                item_type,
            });
        }
    }

    // If items array is empty or invalid, create order from product data (fallback)
    if order_items.is_empty() {
        order_items.push(OrderItemData {
            product_id: Some(product_id),
            service_id: None,
            product_name: product.product_name.clone(),
            price: product.price,
            quantity: 1,
            line_total: amount_naira,
            item_type: "main".to_string(),
        });
    }

    // Create order using OrderService
    // Note: For single product card payments, escrow is not yet supported in webhook
    // Escrow fields will be extracted from metadata if available
    let escrow_release_type = metadata
        .get("escrow_release_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let escrow_release_date = metadata
        .get("escrow_release_date")
        .and_then(|v| v.as_str())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));

    // Store a reference to the release type string for later use
    let escrow_release_type_str = escrow_release_type.as_deref().unwrap_or("instant");

    let order_data = CreateOrderFromPaymentData {
        buyer_id: buyer_wallet.user_id,
        store_id: product.store_id,
        store_name: product.store_name.clone(),
        store_image: product.store_image.clone(),
        delivery_address: if address.is_empty() {
            "Address not provided".to_string()
        } else {
            address
        },
        additional_notes: additional_note,
        total_amount: amount_naira,
        paystack_reference: Some(reference.to_string()),
        items: order_items,
        escrow_release_type: escrow_release_type.clone(),
        escrow_release_date,
    };

    let order_result = OrderService::create_order_from_payment(&mut tx, order_data).await;
    let order = match order_result {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error creating order from webhook: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Payment processed but failed to create order. Please contact support.",
            ));
        }
    };

    // Create escrow if needed (for on_delivery or custom_date)
    if escrow_release_type_str != "instant" {
        use crate::services::escrow_service::{CreateEscrowData, EscrowService};
        let escrow_data = CreateEscrowData {
            order_id: order.id,
            buyer_id: buyer_wallet.user_id,
            seller_id,
            amount: amount_naira,
            release_type: escrow_release_type
                .clone()
                .unwrap_or_else(|| "on_delivery".to_string()),
            release_date: escrow_release_date,
        };

        let escrow_result = EscrowService::create_escrow(&mut tx, escrow_data).await;
        if let Err(e) = escrow_result {
            eprintln!("Error creating escrow: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Payment processed but failed to create escrow. Please contact support.",
            ));
        }

        // Send WebSocket notification to seller about escrow creation
        wallet_event_service
            .broadcast_escrow_created(
                &seller_id.to_string(),
                &order.id.to_string(),
                amount_naira,
                escrow_release_type_str,
                escrow_release_date,
            )
            .await;
    }

    let commit_result = tx.commit().await;
    if let Err(e) = commit_result {
        eprintln!("Error committing transaction: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to commit transaction"));
    }

    // Broadcast balance updates
    if let (Ok(buyer_tx), Ok(seller_tx)) = (&buyer_tx_result, &seller_tx_result) {
        let buyer_tx_id: uuid::Uuid = buyer_tx.get("id");
        wallet_event_service
            .broadcast_transfer(
                &buyer_wallet.user_id.to_string(),
                &seller_wallet.user_id.to_string(),
                buyer_wallet.balance,
                seller_wallet.balance,
                amount_naira,
                &buyer_tx_id.to_string(),
            )
            .await;
    }

    // Save card if requested
    if let Some(auth) = data.get("authorization") {
        if data
            .get("metadata")
            .and_then(|m| m.get("save_card"))
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            let email = data
                .get("customer")
                .and_then(|c| c.get("email"))
                .and_then(|e| e.as_str())
                .or_else(|| {
                    data.get("customer")
                        .and_then(|c| c.get("customer_email"))
                        .and_then(|e| e.as_str())
                })
                .unwrap_or("");
            let _ = sqlx::query!(
                r#"
                INSERT INTO user_saved_cards (user_id, email, authorization_code, signature, authorization_json)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (user_id, signature) DO NOTHING
                "#,
                buyer_wallet.user_id,
                email,
                auth["authorization_code"].as_str().unwrap_or(""),
                auth["signature"].as_str().unwrap_or(""),
                auth
            )
            .execute(&**pool)
            .await;
        }
    }

    // Mark webhook event as processed for this reference (if available)
    if !reference.is_empty() {
        if let Err(e) = sqlx::query(
            "UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1",
        )
        .bind(reference)
        .execute(&**pool)
        .await
        {
            eprintln!(
                "Failed to mark webhook_events row as processed for reference {}: {}",
                reference, e
            );
        }
    }

    HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Product purchase completed successfully",
    ))
}

/// Handle multi-store cart purchase webhook
/// Expects metadata.items to contain a list of cart line items with product and seller info.
async fn handle_multi_store_purchase_webhook(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    data: &Value,
    amount: f64,
    reference: &str,
) -> HttpResponse {
    use uuid::Uuid;

    // Extract checkout_id from metadata
    let checkout_id_str = match data
        .get("metadata")
        .and_then(|m| m.get("checkout_id"))
        .and_then(|v| v.as_str())
    {
        Some(id) => id,
        None => {
            eprintln!("Multi-store purchase webhook missing checkout_id");
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Missing checkout_id in metadata"));
        }
    };

    let checkout_id = match uuid::Uuid::parse_str(checkout_id_str) {
        Ok(id) => id,
        Err(_) => {
            eprintln!(
                "Invalid checkout_id format in metadata: {}",
                checkout_id_str
            );
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid checkout_id format"));
        }
    };

    let config = crate::config::Config::from_env();
    let repo = match PendingCheckoutRepository::new(&config) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed to create PendingCheckoutRepository: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to initialize Redis"));
        }
    };

    let pending = match repo.get_pending_checkout(&checkout_id).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            eprintln!(
                "No pending checkout found in Redis for checkout_id={}",
                checkout_id
            );
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Checkout session expired or not found",
            ));
        }
        Err(e) => {
            eprintln!("Error loading pending checkout from Redis: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to load checkout session"));
        }
    };

    let amount_naira = amount / 100.00;
    println!(
        "Processing multi-store checkout {}: total amount ₦{:.2}, stores count {}",
        checkout_id,
        amount_naira,
        pending.stores.len()
    );

    // Start DB transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            eprintln!("Failed to start transaction for multi-store checkout: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"));
        }
    };

    // Fetch buyer wallet (lock row)
    let buyer_wallet_result =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_number = $1 FOR UPDATE")
            .bind(&pending.user.buyer_account_number)
            .fetch_optional(&mut *tx)
            .await;

    let mut buyer_wallet = match buyer_wallet_result {
        Ok(Some(w)) => w,
        Ok(None) => {
            eprintln!(
                "Buyer wallet not found for account_number: {}",
                pending.user.buyer_account_number
            );
            let _ = tx.rollback().await;
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Buyer wallet not found"));
        }
        Err(e) => {
            eprintln!("Error fetching buyer wallet in multi-store checkout: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"));
        }
    };

    // Collect all product IDs across all stores for batch validation
    let mut all_product_ids = Vec::new();
    for store in &pending.stores {
        for item in &store.items {
            all_product_ids.push(item.product_id);
        }
    }

    // Batch fetch all products with store info
    let products_result = sqlx::query!(
        r#"
        SELECT p.id, p.store_id, p.product_name, p.price, p.quantity, p.status, 
               s.owner_id as "seller_id: Uuid"
        FROM products p
        JOIN stores s ON p.store_id = s.id
        WHERE p.id = ANY($1) AND p.status = 'Available'
        FOR UPDATE
        "#,
        &all_product_ids
    )
    .fetch_all(&mut *tx)
    .await;

    let products = match products_result {
        Ok(prods) => prods,
        Err(e) => {
            eprintln!("Error fetching products: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Create a map of product_id to product
    use std::collections::HashMap;
    let mut products_map: HashMap<i32, _> = HashMap::new();
    for product in products {
        products_map.insert(product.id, product);
    }

    // Validate all products and quantities, and collect seller info with escrow data
    let mut seller_store_map: HashMap<
        Uuid,
        (Uuid, f64, String, Option<chrono::DateTime<chrono::Utc>>),
    > = HashMap::new();
    // seller_id -> (store_id, store_total, escrow_release_type, escrow_release_date)

    for store in &pending.stores {
        let mut store_total = 0.0;
        let escrow_release_type = store.escrow_release_type.as_deref().unwrap_or("instant");

        for item in &store.items {
            let product = match products_map.get(&item.product_id) {
                Some(p) => p,
                None => {
                    eprintln!("Product {} not found or unavailable", item.product_id);
                    let _ = tx.rollback().await;
                    return HttpResponse::NotFound()
                        .json(ApiResponse::<()>::error("Product not found or unavailable"));
                }
            };

            // Stock check
            if product.quantity < item.quantity {
                eprintln!(
                    "Insufficient quantity for product {}: requested {}, available {}",
                    item.product_id, item.quantity, product.quantity
                );
                let _ = tx.rollback().await;
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                    "Insufficient quantity for product",
                ));
            }

            store_total += item.line_total;
        }

        // Get seller_id from first product in store (all products in a store have same seller)
        if let Some(first_item) = store.items.first() {
            if let Some(product) = products_map.get(&first_item.product_id) {
                seller_store_map.insert(
                    product.seller_id,
                    (
                        store.store_id,
                        store_total,
                        escrow_release_type.to_string(),
                        store.escrow_release_date,
                    ),
                );
            }
        }
    }

    // Fetch all seller wallets (one per store)
    let mut seller_wallets: HashMap<Uuid, Wallet> = HashMap::new();
    for seller_id in seller_store_map.keys() {
        let seller_wallet_result =
            sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
                .bind(seller_id)
                .fetch_optional(&mut *tx)
                .await;

        match seller_wallet_result {
            Ok(Some(w)) => {
                seller_wallets.insert(*seller_id, w);
            }
            Ok(None) => {
                eprintln!("Seller wallet not found for user {}", seller_id);
                let _ = tx.rollback().await;
                return HttpResponse::NotFound()
                    .json(ApiResponse::<()>::error("Seller wallet not found"));
            }
            Err(e) => {
                eprintln!("Error fetching seller wallet: {e}");
                let _ = tx.rollback().await;
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("DB error"));
            }
        }
    }

    // Debit buyer wallet ONCE for total amount (like single product payment)
    buyer_wallet.balance -= amount_naira;
    if let Err(e) = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&buyer_wallet.balance)
        .bind(&buyer_wallet.id)
        .execute(&mut *tx)
        .await
    {
        eprintln!("Error updating buyer wallet balance: {e}");
        let _ = tx.rollback().await;
        return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
            "Failed to update buyer wallet balance",
        ));
    }

    // Credit each seller wallet ONCE per store (their store total) - only for instant releases
    // For escrow, funds will be held until release
    for (seller_id, (_store_id, store_total, escrow_release_type, _escrow_release_date)) in
        &seller_store_map
    {
        if escrow_release_type == "instant" {
            if let Some(seller_wallet) = seller_wallets.get_mut(seller_id) {
                seller_wallet.balance += store_total;
                if let Err(e) = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
                    .bind(&seller_wallet.balance)
                    .bind(&seller_wallet.id)
                    .execute(&mut *tx)
                    .await
                {
                    eprintln!("Error updating seller wallet balance: {e}");
                    let _ = tx.rollback().await;
                    return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                        "Failed to update seller wallet balance",
                    ));
                }
            }
        }
        // For escrow (on_delivery or custom_date), funds are held - escrow will be created after orders
    }

    // Update all product quantities
    for store in &pending.stores {
        for item in &store.items {
            let product = products_map.get(&item.product_id).unwrap();
            let new_quantity = product.quantity - item.quantity;
            let new_status = if new_quantity <= 0 {
                "Out of stock"
            } else {
                "Available"
            };

            if let Err(e) = sqlx::query!(
                "UPDATE products SET quantity = $1, status = $2, updated_at = NOW() WHERE id = $3",
                new_quantity,
                new_status,
                item.product_id
            )
            .execute(&mut *tx)
            .await
            {
                eprintln!("Error updating product quantity: {e}");
                let _ = tx.rollback().await;
                return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                    "Failed to update product quantity",
                ));
            }
        }
    }

    // Prepare order data for OrderService
    use crate::services::order_service::{
        CreateMultiStoreOrdersData, MultiStoreOrderData, OrderItemData,
    };
    let mut store_orders_data = Vec::new();

    for store in &pending.stores {
        let mut order_items = Vec::new();
        for item in &store.items {
            order_items.push(OrderItemData {
                product_id: Some(item.product_id),
                service_id: None,
                product_name: item.product_name.clone(),
                price: item.price,
                quantity: item.quantity,
                line_total: item.line_total,
                item_type: "main".to_string(), // Multi-store items are all "main" type
            });
        }

        store_orders_data.push(MultiStoreOrderData {
            store_id: store.store_id,
            store_name: store.store_name.clone(),
            store_image: store.store_image.clone(),
            store_total_amount: store.store_total_amount,
            items: order_items,
            escrow_release_type: store.escrow_release_type.clone(),
            escrow_release_date: store.escrow_release_date,
        });
    }

    let orders_data = CreateMultiStoreOrdersData {
        checkout_id,
        buyer_id: buyer_wallet.user_id,
        delivery_address: pending.delivery_address.clone(),
        additional_notes: pending.additional_notes.clone(),
        paystack_reference: Some(reference.to_string()),
        stores: store_orders_data,
    };

    // Create all orders using OrderService
    let orders_result =
        OrderService::create_multi_store_orders_from_payment(&mut tx, orders_data).await;
    let orders = match orders_result {
        Ok(orders) => orders,
        Err(e) => {
            eprintln!("Error creating orders: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Payment processed but failed to create orders. Please contact support.",
            ));
        }
    };

    // Create escrow holdings for stores that need escrow (on_delivery or custom_date)
    use crate::services::escrow_service::{CreateEscrowData, EscrowService};
    for (idx, store) in pending.stores.iter().enumerate() {
        if let Some(order) = orders.get(idx) {
            let escrow_release_type = store.escrow_release_type.as_deref().unwrap_or("instant");

            if escrow_release_type != "instant" {
                // Get seller_id for this store
                if let Some(first_item) = store.items.first() {
                    if let Some(product) = products_map.get(&first_item.product_id) {
                        let escrow_data = CreateEscrowData {
                            order_id: order.id,
                            buyer_id: buyer_wallet.user_id,
                            seller_id: product.seller_id,
                            amount: store.store_total_amount,
                            release_type: escrow_release_type.to_string(),
                            release_date: store.escrow_release_date,
                        };

                        let escrow_result =
                            EscrowService::create_escrow(&mut tx, escrow_data).await;
                        if let Err(e) = escrow_result {
                            eprintln!("Error creating escrow for order {}: {e}", order.id);
                            let _ = tx.rollback().await;
                            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                                "Payment processed but failed to create escrow. Please contact support.",
                            ));
                        }

                        // Send WebSocket notification to seller about escrow creation
                        wallet_event_service
                            .broadcast_escrow_created(
                                &product.seller_id.to_string(),
                                &order.id.to_string(),
                                store.store_total_amount,
                                escrow_release_type,
                                store.escrow_release_date,
                            )
                            .await;
                    }
                }
            }
        }
    }

    // Record buyer transaction (debit) - ONE transaction for total amount
    let buyer_tx_result = sqlx::query(
        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    )
    .bind(&buyer_wallet.user_id)
    .bind("debit")
    .bind(&amount_naira)
    .bind("success")
    .bind(reference)
    .bind(serde_json::json!({
        "checkout_id": checkout_id.to_string(),
        "transaction_type": "multi_store_purchase",
        "payment_method": "card",
        "payment_source": "card_on_paystack",
        "stores_count": pending.stores.len()
    }))
    .bind("paystack_card")
    .fetch_one(&mut *tx)
    .await;

    // Record seller transactions (credit) - ONE transaction per store
    // For instant: status = 'success', for escrow: status = 'pending'
    let mut seller_tx_results = Vec::new();
    for (seller_id, (store_id, store_total, escrow_release_type, _escrow_release_date)) in
        &seller_store_map
    {
        let status = if escrow_release_type == "instant" {
            "success"
        } else {
            "pending" // Will be updated to 'success' when escrow is released
        };

        let mut metadata = serde_json::json!({
            "checkout_id": checkout_id.to_string(),
            "store_id": store_id.to_string(),
            "buyer_id": buyer_wallet.user_id.to_string(),
            "transaction_type": "multi_store_sale",
            "payment_method": "card",
            "payment_source": "card_on_paystack"
        });

        if escrow_release_type != "instant" {
            metadata["escrow"] = serde_json::json!(true);
            metadata["escrow_release_type"] = serde_json::json!(escrow_release_type);
        }

        let seller_tx_result = sqlx::query(
            "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
        )
        .bind(seller_id)
        .bind("credit")
        .bind(store_total)
        .bind(status)
        .bind(reference)
        .bind(&metadata)
        .bind(if escrow_release_type == "instant" { "paystack_card" } else { "escrow_hold" })
        .fetch_one(&mut *tx)
        .await;
        seller_tx_results.push((seller_id, seller_tx_result));
    }

    let commit_result = tx.commit().await;
    if let Err(e) = commit_result {
        eprintln!("Error committing transaction: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to commit transaction"));
    }

    // Broadcast balance updates via WebSocket
    if let Ok(buyer_tx) = buyer_tx_result {
        let buyer_tx_id: uuid::Uuid = buyer_tx.get("id");

        // Broadcast for each seller
        for (seller_id, seller_tx_result) in seller_tx_results {
            if let Ok(_seller_tx) = seller_tx_result {
                if let Some(seller_wallet) = seller_wallets.get(seller_id) {
                    wallet_event_service
                        .broadcast_transfer(
                            &buyer_wallet.user_id.to_string(),
                            &seller_id.to_string(),
                            buyer_wallet.balance,
                            seller_wallet.balance,
                            seller_store_map
                                .get(seller_id)
                                .map(|(_, total, _, _)| *total)
                                .unwrap_or(0.0),
                            &buyer_tx_id.to_string(),
                        )
                        .await;
                }
            }
        }
    }

    // Mark checkout session and webhook as processed
    if let Err(e) = sqlx::query(
        "UPDATE checkout_sessions SET status = 'processed', updated_at = NOW() WHERE checkout_id = $1",
    )
    .bind(checkout_id)
    .execute(&**pool)
    .await
    {
        eprintln!(
            "Failed to mark checkout_sessions row as processed for checkout_id {}: {}",
            checkout_id, e
        );
    }

    if !reference.is_empty() {
        if let Err(e) = sqlx::query(
            "UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1",
        )
        .bind(reference)
        .execute(&**pool)
        .await
        {
            eprintln!(
                "Failed to mark webhook_events row as processed for reference {}: {}",
                reference, e
            );
        }
    }

    // Best-effort delete of pending checkout from Redis
    let _ = repo.delete_pending_checkout(&checkout_id).await;

    HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Multi-store purchase completed successfully",
    ))
}


#[derive(serde::Deserialize)]
pub struct InitiateMonnifyPaymentRequest {
    pub amount: f64,
    pub description: Option<String>,
    pub redirect_url: Option<String>,
    pub customer_email: Option<String>,
    pub contribution_id: Option<uuid::Uuid>,
    pub is_anonymous: Option<bool>,
}

pub async fn initiate_monnify_payment(
    req: HttpRequest,
    pool: web::Data<PgPool>,
    payload: web::Json<InitiateMonnifyPaymentRequest>,
) -> impl Responder {
    println!("DEBUG: initiate_monnify_payment reached");
    let body = payload.into_inner();

    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };
    let user_id = authenticated_user.user_id;

    // Fetch user details for Monnify (email and name)
    let user_info = match sqlx::query(
        "SELECT email, name FROM users WHERE id = $1"
    )
    .bind(user_id)
    .fetch_one(pool.get_ref())
    .await {
        Ok(row) => {
            use sqlx::Row;
            let db_email: Option<String> = row.get("email");
            let name: Option<String> = row.get("name");
            
            // Prioritize customer_email from request, fallback to DB email
            let final_email = body.customer_email.clone().or(db_email);
            
            match final_email {
                Some(e) => (e, name),
                None => {
                    println!("DEBUG: No email found in request or database");
                    return HttpResponse::BadRequest()
                        .json(ApiResponse::<()>::error("User email is required for payment"));
                }
            }
        },
        Err(e) => {
            println!("DEBUG: Database error fetching user: {}", e);
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("User account not found"));
        }
    };

    let user_email = user_info.0;
    let user_name = user_info.1;
    println!("DEBUG: Using payment identity: {:?} <{}>", user_name, user_email);

    let config = match req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };

    let monnify_service = crate::services::monnify::MonnifyService::new(config.monnify.clone());

    let (payment_reference, default_description) = if let Some(cont_id) = body.contribution_id {
        (format!("CONT_{}_{}", cont_id, uuid::Uuid::new_v4()), "Contribution Funding via Card".to_string())
    } else {
        (format!("CARD_{}_{}", user_id, uuid::Uuid::new_v4()), "Wallet Funding via Card".to_string())
    };

    let description = body.description.unwrap_or(default_description);
    
    // Default redirect URL if not provided
    let redirect_url = body.redirect_url.unwrap_or_else(|| {
        "https://kudicall.tech/payment/callback".to_string()
    });

    println!("DEBUG: Calling monnify_service.initiate_transaction...");
    let result = monnify_service.initiate_transaction(
        body.amount,
        payment_reference.clone(),
        user_name.unwrap_or_else(|| "KudiCall User".to_string()),
        user_email,
        description,
        redirect_url,
    ).await;

    match result {
        Ok(response) => {
            println!("DEBUG: Monnify initiation success!");
            
            // Save transaction in DB as pending
            let metadata = if let Some(cont_id) = body.contribution_id {
                Some(serde_json::json!({
                    "contribution_id": cont_id,
                    "is_anonymous": body.is_anonymous.unwrap_or(false)
                }))
            } else {
                None
            };

            if let Err(e) = sqlx::query(
                "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, source, metadata) VALUES ($1, $2, $3, $4, $5, $6, $7)"
            )
            .bind(&user_id)
            .bind("credit")
            .bind(&body.amount)
            .bind("pending")
            .bind(&payment_reference)
            .bind("monnify_card")
            .bind(metadata)
            .execute(pool.get_ref())
            .await {
                eprintln!("Error saving pending Monnify transaction: {e}");
            }

            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "checkoutUrl": response.checkout_url,
                    "paymentReference": payment_reference
                }),
                "Payment initiated successfully"
            ))
        },
        Err(e) => {
            println!("DEBUG: Monnify initiation failed: {}", e);
            HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error(&format!("Monnify error: {}", e)))
        }
    }
}


pub async fn monnify_webhook_handler(
    pool: web::Data<PgPool>,
    contribution_service: web::Data<std::sync::Arc<crate::services::contribution_service::ContributionService>>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: HttpRequest,
    body: web::Bytes,
) -> impl Responder {
    let config = match req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Missing app config")),
    };

 // Signature verification is mandatory: no runtime skip flag.
    let monnify_secret = config.monnify.secret_key.clone();
    let signature = match req
        .headers()
        .get("monnify-signature")
        .and_then(|h| h.to_str().ok())
    {
        Some(sig) => sig.to_string(),
        None => {
            return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("Missing signature"))
        }
    };

    let mut mac = HmacSha512::new_from_slice(monnify_secret.as_bytes())
        .expect("HMAC can take key of any size");
    mac.update(&body);
    // Constant-time comparison via the MAC rather than a string `!=`.
    let provided = match hex::decode(&signature) {
        Ok(bytes) => bytes,
        Err(_) => {
            return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("Invalid signature"))
        }
    };
    if mac.verify_slice(&provided).is_err() {
        eprintln!("Monnify webhook signature mismatch");
        return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("Invalid signature"));
    }

    // 2. Parse payload
    let payload: Value = match serde_json::from_slice(&body) {
        Ok(val) => val,
        Err(_) => return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Invalid JSON")),
    };

    let event_type = payload["eventType"].as_str().unwrap_or("");
    let event_data = &payload["eventData"];

    println!("Monnify webhook event received: {}", event_type);

    // 3. Idempotency guard
    let transaction_reference = event_data["transactionReference"].as_str().unwrap_or("");
    if !transaction_reference.is_empty() {
        let existing_status: Option<String> = match sqlx::query_scalar("SELECT status FROM webhook_events WHERE reference = $1")
            .bind(transaction_reference)
            .fetch_optional(&**pool)
            .await
        {
            Ok(row) => row,
            Err(e) => {
                eprintln!("Error querying webhook_events for Monnify reference {}: {}", transaction_reference, e);
                None
            }
        };

        if let Some(status) = existing_status {
            if status == "processed" {
                println!("Monnify webhook with reference {} already processed, short-circuiting", transaction_reference);
                return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Event already processed"));
            }
        }

        // Insert or update webhook_events row
        let raw_body_str = String::from_utf8_lossy(&body).to_string();
        let _ = sqlx::query(
            r#"
            INSERT INTO webhook_events (reference, paystack_event_id, event_type, status, raw_body, headers_json, verification_ok)
            VALUES ($1, $2, $3, 'processing', $4, $5, $6)
            ON CONFLICT (reference) DO UPDATE SET updated_at = NOW()
            "#
        )
        .bind(transaction_reference)
        .bind(transaction_reference) // Reusing as event_id
        .bind(event_type)
        .bind(raw_body_str)
        .bind(json!({}))
        .bind(true)
        .execute(&**pool)
        .await;
    }

    // 4. Handle specific events
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error")),
    };

    match event_type {
        "SUCCESSFUL_TRANSACTION" => {
            let amount = event_data["amountPaid"].as_f64().unwrap_or(0.0);

            if transaction_reference.starts_with("CARD_") {
                // Handle Card Funding
                let card_details = &event_data["cardDetails"];
                let last4 = card_details["last4"].as_str().unwrap_or("****");
                let card_type = card_details["cardType"].as_str().unwrap_or("Unknown");

                // Find the existing pending transaction
                let tx_lookup = sqlx::query("SELECT user_id, id FROM wallet_transactions WHERE reference = $1 AND status = 'pending'")
                    .bind(transaction_reference)
                    .fetch_optional(&mut *tx)
                    .await;

                if let Ok(Some(row)) = tx_lookup {
                    let user_id: uuid::Uuid = row.get("user_id");
                    let internal_tx_id: uuid::Uuid = row.get("id");

                    // 1. Update wallet balance
                    let wallet_update = sqlx::query_as::<_, Wallet>(
                        "UPDATE wallets SET balance = balance + $1, updated_at = NOW() WHERE user_id = $2 RETURNING *"
                    )
                    .bind(amount)
                    .bind(user_id)
                    .fetch_one(&mut *tx)
                    .await;

                    // 2. Update transaction status and add metadata
                    let metadata = json!({
                        "card_last4": last4,
                        "card_type": card_type,
                        "full_webhook_payload": payload.clone()
                    });

                    let _ = sqlx::query("UPDATE wallet_transactions SET status = 'success', metadata = $1, updated_at = NOW() WHERE reference = $2")
                        .bind(metadata)
                        .bind(transaction_reference)
                        .execute(&mut *tx)
                        .await;

                    let _ = tx.commit().await;
                    
                    if let Ok(w) = wallet_update {
                        wallet_event_service.broadcast_deposit(
                            &w.user_id.to_string(),
                            w.balance,
                            amount,
                            &internal_tx_id.to_string()
                        ).await;
                    }

                    // Update webhook event status
                    let _ = sqlx::query("UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1")
                        .bind(transaction_reference)
                        .execute(&**pool)
                        .await;

                    println!("DEBUG: Card payment processed successfully for user: {}", user_id);
                    return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Card payment processed"));
                } else {
                    println!("DEBUG: Received SUCCESSFUL_TRANSACTION for CARD but no pending record found: {}", transaction_reference);
                }
            } else if transaction_reference.starts_with("CONT_") {
                // Handle Direct Contribution Payment
                let tx_lookup = sqlx::query("SELECT user_id, metadata FROM wallet_transactions WHERE reference = $1 AND status = 'pending'")
                    .bind(transaction_reference)
                    .fetch_optional(&mut *tx)
                    .await;

                if let Ok(Some(row)) = tx_lookup {
                    let user_id: uuid::Uuid = row.get("user_id");
                    let metadata: Value = row.get("metadata");
                    
                    let cont_id_str = metadata["contribution_id"].as_str().unwrap_or("");
                    let is_anonymous = metadata["is_anonymous"].as_bool().unwrap_or(false);

                    if let Ok(cont_id) = uuid::Uuid::parse_str(cont_id_str) {
                        // 1. Process donation in ContributionService
                        let amount_decimal = rust_decimal::Decimal::from_f64_retain(amount).unwrap_or_default();
                        
                        if let Err(e) = contribution_service.process_external_donation(
                            user_id,
                            cont_id,
                            amount_decimal,
                            is_anonymous
                        ).await {
                            eprintln!("Error processing external contribution donation: {e}");
                            let _ = tx.rollback().await;
                            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Failed to process contribution"));
                        }

                        // 2. Update transaction status
                        let _ = sqlx::query("UPDATE wallet_transactions SET status = 'success', updated_at = NOW() WHERE reference = $1")
                            .bind(transaction_reference)
                            .execute(&mut *tx)
                            .await;

                        let _ = tx.commit().await;

                        // Update webhook event status
                        let _ = sqlx::query("UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1")
                            .bind(transaction_reference)
                            .execute(&**pool)
                            .await;

                        println!("DEBUG: Contribution payment processed successfully for cont_id: {}", cont_id);
                        return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Contribution payment processed"));
                    }
                }
            } else {
                // Handle Reserved Account Funding
                let account_number = event_data["destinationAccountInformation"]["accountNumber"].as_str().unwrap_or("");
                let account_reference = event_data["accountReference"].as_str()
                    .or_else(|| event_data["product"]["reference"].as_str())
                    .unwrap_or("");

                if (account_number.is_empty() && account_reference.is_empty()) || amount <= 0.0 {
                    return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Invalid transaction data"));
                }

                // Find wallet by account_reference (preferred) or account_number
                let wallet = if !account_reference.is_empty() {
                    sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_reference = $1 FOR UPDATE")
                        .bind(account_reference)
                        .fetch_optional(&mut *tx)
                        .await
                } else {
                    sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_number = $1 FOR UPDATE")
                        .bind(account_number)
                        .fetch_optional(&mut *tx)
                        .await
                };

                if let Ok(Some(mut w)) = wallet {
                    w.balance += amount;
                    let _ = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
                        .bind(&w.balance)
                        .bind(&w.id)
                        .execute(&mut *tx)
                        .await;

                    // Record transaction
                    let tx_result = sqlx::query(
                        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
                    )
                    .bind(&w.user_id)
                    .bind("credit")
                    .bind(&amount)
                    .bind("success")
                    .bind(transaction_reference)
                    .bind(payload.clone())
                    .bind("monnify_reserved_account")
                    .fetch_one(&mut *tx)
                    .await;

                    let _ = tx.commit().await;

                    if let Ok(row) = tx_result {
                        let internal_tx_id: uuid::Uuid = row.get("id");
                        wallet_event_service.broadcast_deposit(
                            &w.user_id.to_string(),
                            w.balance,
                            amount,
                            &internal_tx_id.to_string()
                        ).await;
                    }

                    // Update webhook event status
                    let _ = sqlx::query("UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1")
                        .bind(transaction_reference)
                        .execute(&**pool)
                        .await;

                    return HttpResponse::Ok().json(ApiResponse::success(w, "Wallet funded via Monnify"));
                } else {
                    eprintln!("Monnify webhook: Wallet not found for account_reference: {} or account_number: {}", account_reference, account_number);
                }
            }
        },
        "SUCCESSFUL_DISBURSEMENT" | "FAILED_DISBURSEMENT" => {
            let reference = event_data["reference"].as_str().unwrap_or("");
            let is_success = event_type == "SUCCESSFUL_DISBURSEMENT";

            if reference.is_empty() {
                log::warn!("Disbursement webhook received with empty reference, ignoring");
                let _ = tx.commit().await;
                return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Missing reference, ignored"));
            }

            // Step 1: Read the pending transaction FIRST (before updating status) so we
            // have user_id, withdrawal amount, and total_debit (amount + fee - discount).
            // This also acts as an idempotency guard — if status is no longer 'pending'
            // we skip processing safely.
            let pending_tx_row = sqlx::query(
                "SELECT id, user_id, amount, metadata \
                 FROM wallet_transactions \
                 WHERE reference = $1 AND status = 'pending' \
                 LIMIT 1"
            )
            .bind(reference)
            .fetch_optional(&mut *tx)
            .await;

            let (tx_id, user_id, withdrawal_amount, total_debit) = match pending_tx_row {
                Ok(Some(row)) => {
                    let tx_id: uuid::Uuid = row.get("id");
                    let user_id: uuid::Uuid = row.get("user_id");
                    let withdrawal_amount: f64 = row.get("amount");
                    // total_debit (amount + fee - discount) was stored in metadata by withdraw_handler
                    let metadata: serde_json::Value = row.get("metadata");
                    let total_debit = metadata["total_debit"].as_f64().unwrap_or(withdrawal_amount);
                    (tx_id, user_id, withdrawal_amount, total_debit)
                }
                Ok(None) => {
                    log::warn!("Disbursement webhook: no pending transaction for reference: {} — already processed or unknown", reference);
                    let _ = tx.commit().await;
                    let _ = sqlx::query(
                        "UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1"
                    )
                    .bind(reference)
                    .execute(&**pool)
                    .await;
                    return HttpResponse::Ok().json(ApiResponse::<()>::message_only("No pending transaction found, skipped"));
                }
                Err(e) => {
                    log::error!("Disbursement webhook: DB error for reference {}: {}", reference, e);
                    let _ = tx.rollback().await;
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("DB error looking up withdrawal transaction"));
                }
            };

            // Step 2: Update withdrawal transaction status
            let new_status = if is_success { "success" } else { "failed" };
            if let Err(e) = sqlx::query(
                "UPDATE wallet_transactions SET status = $1, updated_at = NOW() WHERE id = $2"
            )
            .bind(new_status)
            .bind(tx_id)
            .execute(&mut *tx)
            .await
            {
                log::error!("Disbursement webhook: failed to update tx {} status: {}", tx_id, e);
                let _ = tx.rollback().await;
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Failed to update withdrawal transaction status"));
            }

            // Step 3: If failed, refund the full deducted amount (withdrawal + fee - discount)
            if !is_success {
                let wallet_update = sqlx::query_as::<_, Wallet>(
                    "UPDATE wallets SET balance = balance + $1, updated_at = NOW() \
                     WHERE user_id = $2 RETURNING *"
                )
                .bind(total_debit)
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await;

                match wallet_update {
                    Ok(w) => {
                        // Insert a credit record so the refund appears in transaction history
                        let refund_ref = format!("REFUND-{}", reference);
                        let refund_meta = json!({
                            "reason": "withdrawal_failed",
                            "original_reference": reference,
                            "refunded_amount": total_debit
                        });

                        let refund_row = sqlx::query(
                            "INSERT INTO wallet_transactions \
                             (user_id, type, amount, status, reference, metadata, source) \
                             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
                        )
                        .bind(user_id)
                        .bind("credit")
                        .bind(total_debit)
                        .bind("success")
                        .bind(&refund_ref)
                        .bind(&refund_meta)
                        .bind("withdrawal_refund")
                        .fetch_one(&mut *tx)
                        .await;

                        // Commit before broadcasting (balance must be durable first)
                        if let Err(e) = tx.commit().await {
                            log::error!("Disbursement refund commit failed for {}: {}", reference, e);
                            return HttpResponse::InternalServerError()
                                .json(ApiResponse::<()>::error("Refund commit failed"));
                        }

                        let refund_tx_id = refund_row
                            .map(|r| r.get::<uuid::Uuid, _>("id").to_string())
                            .unwrap_or_else(|_| reference.to_string());

                        // Notify user of refund in real time via WebSocket
                        wallet_event_service.broadcast_balance_update(
                            &w.user_id.to_string(),
                            w.balance,
                            "withdrawal_refund",
                            total_debit,
                            &refund_tx_id,
                        ).await;

                        log::info!(
                            "Disbursement FAILED for {}: refunded ₦{:.2} to user {}. New balance: ₦{:.2}",
                            reference, total_debit, user_id, w.balance
                        );
                    }
                    Err(e) => {
                        log::error!("Disbursement refund wallet update failed for {}: {}", reference, e);
                        let _ = tx.rollback().await;
                        return HttpResponse::InternalServerError()
                            .json(ApiResponse::<()>::error("Failed to refund wallet after failed disbursement"));
                    }
                }
            } else {
                // Success — commit the status update
                if let Err(e) = tx.commit().await {
                    log::error!("Disbursement success commit failed for {}: {}", reference, e);
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Commit failed"));
                }
                log::info!(
                    "Disbursement SUCCESSFUL for {}: ₦{:.2} sent to bank for user {}",
                    reference, withdrawal_amount, user_id
                );
            }

            // Step 4: Mark webhook event as processed using the disbursement reference
            let _ = sqlx::query(
                "UPDATE webhook_events SET status = 'processed', updated_at = NOW() WHERE reference = $1"
            )
            .bind(reference)
            .execute(&**pool)
            .await;

            return HttpResponse::Ok().json(ApiResponse::<()>::message_only("Disbursement webhook processed"));
        },
        _ => {
            println!("Unhandled Monnify event type: {}", event_type);
        }
    }

    let _ = tx.commit().await;
    HttpResponse::Ok().json(ApiResponse::<()>::message_only("Webhook received"))
}

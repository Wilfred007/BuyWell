use crate::config::Config;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::auth::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::models::store::notification::NotificationCreateRequest;
use crate::models::wallet::PaymentRequest;
use crate::models::wallet::UserSavedCard;
use crate::models::wallet::Wallet;
use crate::services::escrow_service::CreateEscrowData;
use crate::services::order_service::{CreateOrderFromPaymentData, OrderItemData, OrderService};
use crate::services::paystack::{
    charge_card_directly, initialize_wallet_payment, submit_otp,
    submit_pin,
};
use crate::services::store_hours_service::StoreHoursService;
use crate::services::wallet_event_service::WalletEventService;
use crate::services::wallet_service::WalletService;
use crate::services::{MonnifyService, NotificationService, loyalty_service::LoyaltyService};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::sync::Arc;
use crate::models::wallet::UserSavedBankAccount;
use serde::Serialize;
use actix_web::HttpMessage;
use actix_web::{web, HttpRequest, HttpResponse, Responder};
use redis::Client as RedisClient;
use sqlx::{PgPool, Row};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct CreateWalletRequest {
    #[serde(alias = "idType")]
    pub id_type: String, // BVN or NIN
    #[serde(alias = "idNumber")]
    pub id_number: String,
    #[serde(alias = "dateOfBirth")]
    pub date_of_birth: String, // YYYY-MM-DD
}

#[derive(sqlx::FromRow)]
struct InstantProductRow {
    saved_product_id: Option<i32>,
    store_id: Uuid,
    price: f64,
    product_name: String,
    status: Option<String>,
}
#[derive(Deserialize)]
pub struct FundWalletDirectRequest {
    pub amount: i64, // Required amount in NGN
    pub card_number: String,
    pub cvv: String,
    pub expiry_month: String,
    pub expiry_year: String,
    pub pin: Option<String>,
}

#[derive(Deserialize)]
pub struct TransferRequest {
    #[serde(alias = "recipientAccountNumber")]
    pub recipient_account_number: Option<String>,
    #[serde(alias = "recipientId")]
    pub recipient_id: Option<uuid::Uuid>,
    pub amount: f64,
    pub reference: Option<String>,
    pub metadata: Option<serde_json::Value>,
    #[serde(alias = "transactionPin")]
    pub transaction_pin: String, // Added for pin verification
}

pub async fn create_wallet_handler(
    pool: web::Data<PgPool>,
    req_body: web::Bytes,
    http_req: HttpRequest,
) -> impl Responder {
    // Manually deserialize to capture error and body for debugging
    let req: CreateWalletRequest = match serde_json::from_slice(&req_body) {
        Ok(data) => data,
        Err(e) => {
            // The request body carries KYC identifiers (idNumber = NIN/BVN); never
 // log it. Log only the deserialization error.
            log::error!("wallet create: request body failed to deserialize: {}", e);
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Invalid request format: {}. Make sure all required fields (idType, idNumber, dateOfBirth) are provided.",
                e
            )));
        }
    };

    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    // Check if wallet already exists for this user
    match sqlx::query_as::<_, crate::models::wallet::Wallet>(
        "SELECT * FROM wallets WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(&**pool)
    .await
    {
        Ok(Some(wallet)) => {
            return HttpResponse::Conflict().json(ApiResponse::message_and_data(
                wallet,
                "Wallet already exists for this user",
            ));
        }
        Ok(None) => {} // proceed
        Err(e) => {
            eprintln!("DB error checking wallet existence: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    }
    // Get config
    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };

    // Pass data to WalletService
    match WalletService::create_wallet_with_id(
        &pool,
        user_id,
        req.id_type.clone(),
        req.id_number.clone(),
        req.date_of_birth.clone(),
        &config,
    )
    .await
    {
        Ok(wallet) => {
            HttpResponse::Ok().json(ApiResponse::success(wallet, "Wallet created successfully"))
        }
        Err(e) => {
            eprintln!("Wallet creation error: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to create wallet: {e}"
            )))
        }
    }
}

pub async fn sync_wallet_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Missing app config")),
    };

    match WalletService::sync_wallet_with_monnify(&**pool, user_id, &config).await {
        Ok(wallet) => HttpResponse::Ok().json(ApiResponse::message_and_data(wallet, "Wallet synced successfully")),
        Err(e) => {
            eprintln!("Error syncing wallet: {e}");
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!("Failed to sync wallet: {}", e)))
        }
    }
}

pub async fn get_wallet_handler(pool: web::Data<PgPool>, http_req: HttpRequest) -> impl Responder {
    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    // Fetch wallet for user
    match sqlx::query_as::<_, crate::models::wallet::Wallet>(
        "SELECT * FROM wallets WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(&**pool)
    .await
    {
        Ok(Some(wallet)) => {
            HttpResponse::Ok().json(ApiResponse::success(wallet, "Wallet fetched successfully"))
        }
        Ok(None) => {
            HttpResponse::NotFound().json(ApiResponse::<()>::error("Wallet not found for user"))
        }
        Err(e) => {
            eprintln!("DB error fetching wallet: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Database error"))
        }
    }
}

pub async fn transfer_funds_handler(
    pool: web::Data<PgPool>,
    redis: web::Data<RedisClient>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<TransferRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract sender user_id
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let sender_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    // Verify transaction pin
    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let auth_service =
        crate::services::auth_service::AuthService::new((**pool).clone(), config.clone());
    match auth_service
        .verify_transaction_pin(sender_id, req.transaction_pin.clone())
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }
    // Start DB transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    // Fetch sender wallet (lock row)
    let sender_wallet =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
            .bind(sender_id)
            .fetch_optional(&mut *tx)
            .await;
    let mut sender_wallet = match sender_wallet {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Sender wallet not found"))
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    // Fetch recipient wallet (lock row)
    // Smart lookup: Check if recipient_id is provided, otherwise use account_number
    let recipient_wallet_result = if let Some(rec_id) = req.recipient_id {
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
            .bind(rec_id)
            .fetch_optional(&mut *tx)
            .await
    } else if let Some(ref acc_num) = req.recipient_account_number {
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE account_number = $1 FOR UPDATE")
            .bind(acc_num)
            .fetch_optional(&mut *tx)
            .await
    } else {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Either recipient_id or recipient_account_number is required"));
    };

    let mut recipient_wallet = match recipient_wallet_result {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Recipient wallet not found"))
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    // Check balance
    if sender_wallet.balance < req.amount {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Insufficient balance"));
    }

    // Debit sender — roll back and abort if this fails
    sender_wallet.balance -= &req.amount;
    if let Err(e) = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&sender_wallet.balance)
        .bind(&sender_wallet.id)
        .execute(&mut *tx)
        .await
    {
        let _ = tx.rollback().await;
        log::error!("Failed to debit sender wallet: {}", e);
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Transfer failed: could not debit sender"));
    }

    // Credit recipient — roll back (restoring sender debit) and abort if this fails
    recipient_wallet.balance += &req.amount;
    if let Err(e) = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&recipient_wallet.balance)
        .bind(&recipient_wallet.id)
        .execute(&mut *tx)
        .await
    {
        let _ = tx.rollback().await;
        log::error!("Failed to credit recipient wallet: {}", e);
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Transfer failed: could not credit recipient"));
    }

    // Fetch user details for both parties to enrich metadata
    let sender_user = sqlx::query!("SELECT id, first_name, last_name, profile_image_id FROM users WHERE id = $1", sender_wallet.user_id)
        .fetch_one(&mut *tx).await.ok();
    let recipient_user = sqlx::query!("SELECT id, first_name, last_name, profile_image_id FROM users WHERE id = $1", recipient_wallet.user_id)
        .fetch_one(&mut *tx).await.ok();

    let config_clone = config.clone();
    let get_profile_url = |image_id: Option<String>| {
        image_id.map(|id| format!("{}/{}/public", config_clone.cloudflare.delivery_url, id))
    };

    let sender_party = sender_user.as_ref().map(|u| json!({
        "id": u.id,
        "first_name": u.first_name,
        "last_name": u.last_name,
        "profile_image_url": get_profile_url(u.profile_image_id.clone())
    }));

    let recipient_party = recipient_user.as_ref().map(|u| json!({
        "id": u.id,
        "first_name": u.first_name,
        "last_name": u.last_name,
        "profile_image_url": get_profile_url(u.profile_image_id.clone())
    }));

    let mut metadata = req.metadata.clone().unwrap_or(json!({}));
    if let Some(s) = sender_party { metadata["sender"] = s; metadata["sender_id"] = json!(sender_wallet.user_id); }
    if let Some(r) = recipient_party { metadata["recipient"] = r; metadata["recipient_id"] = json!(recipient_wallet.user_id); }
    metadata["recipient_account_number"] = json!(recipient_wallet.account_number);
    metadata["sender_account_number"] = json!(sender_wallet.account_number);

    // Record sender debit transaction — roll back everything on failure
    let sender_tx_row = match sqlx::query(
        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    )
    .bind(&sender_wallet.user_id)
    .bind("debit")
    .bind(&req.amount)
    .bind("success")
    .bind(req.reference.as_deref().unwrap_or(""))
    .bind(&metadata)
    .bind("wallet_balance")
    .fetch_one(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            let _ = tx.rollback().await;
            log::error!("Failed to insert sender transaction record: {}", e);
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Transfer failed: could not record transaction"));
        }
    };

    // Record recipient credit transaction — roll back everything on failure
    let recipient_tx_row = match sqlx::query(
        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    )
    .bind(&recipient_wallet.user_id)
    .bind("credit")
    .bind(&req.amount)
    .bind("success")
    .bind(req.reference.as_deref().unwrap_or(""))
    .bind(&metadata)
    .bind("wallet_balance")
    .fetch_one(&mut *tx)
    .await
    {
        Ok(row) => row,
        Err(e) => {
            let _ = tx.rollback().await;
            log::error!("Failed to insert recipient transaction record: {}", e);
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Transfer failed: could not record transaction"));
        }
    };

    // All operations succeeded — commit atomically
    if let Err(e) = tx.commit().await {
        log::error!("Failed to commit transfer transaction: {}", e);
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Transfer failed: commit error, no funds were moved"));
    }

    let sender_tx_id: uuid::Uuid = sender_tx_row.get("id");

    // Broadcast real-time balance update to both users
    wallet_event_service
        .broadcast_transfer(
            &sender_wallet.user_id.to_string(),
            &recipient_wallet.user_id.to_string(),
            sender_wallet.balance,
            recipient_wallet.balance,
            req.amount,
            &sender_tx_id.to_string(),
        )
        .await;

    // --- Persistent Notifications ---
    let notification_service = NotificationService::new(
        (**pool).clone(),
        Arc::new(redis.get_ref().clone()),
        config.clone(),
    );

    // Fetch user names for friendliness
    let sender_name = sqlx::query_scalar::<_, Option<String>>(
        "SELECT COALESCE(first_name || ' ' || last_name, phone_number) FROM users WHERE id = $1"
    )
    .bind(sender_id)
    .fetch_one(&**pool)
    .await
    .unwrap_or(None)
    .unwrap_or_else(|| "User".to_string());

    let receiver_name = sqlx::query_scalar::<_, Option<String>>(
        "SELECT COALESCE(first_name || ' ' || last_name, phone_number) FROM users WHERE id = $1"
    )
    .bind(recipient_wallet.user_id)
    .fetch_one(&**pool)
    .await
    .unwrap_or(None)
    .unwrap_or_else(|| "User".to_string());

    // 1. Notify Sender
    let sender_notif = NotificationCreateRequest {
        user_id: sender_id,
        store_id: None,
        notification_type: "WALLET_TRANSFER_SENT".to_string(),
        title: "Money Sent".to_string(),
        message: format!("You sent ₦{:.2} to {}", req.amount, receiver_name),
        metadata: Some(json!({
            "transaction_id": sender_tx_id,
            "amount": req.amount,
            "recipient_name": receiver_name
        })),
    };
    let _ = notification_service.create_notification(sender_notif).await;

    // 2. Notify Receiver
    let receiver_notif = NotificationCreateRequest {
        user_id: recipient_wallet.user_id,
        store_id: None,
        notification_type: "WALLET_TRANSFER_RECEIVED".to_string(),
        title: "Money Received".to_string(),
        message: format!("You received ₦{:.2} from {}", req.amount, sender_name),
        metadata: Some(json!({
            "transaction_id": sender_tx_id,
            "amount": req.amount,
            "sender_name": sender_name
        })),
    };
    let _ = notification_service
        .create_notification(receiver_notif)
        .await;

    HttpResponse::Ok().json(ApiResponse::<()>::message_only("Transfer successful"))
}

#[derive(Deserialize)]
pub struct WithdrawRequest {
    pub amount: f64, // in naira
    #[serde(alias = "bankCode")]
    pub bank_code: String,
    #[serde(alias = "accountNumber")]
    pub account_number: String,
    #[serde(alias = "bankName")]
    pub bank_name: String,
    #[serde(alias = "accountName")]
    pub account_name: String,
    pub narration: Option<String>,
    #[serde(alias = "transactionPin")]
    pub transaction_pin: String,
    #[serde(alias = "saveAccount")]
    pub save_account: Option<bool>,
    #[serde(alias = "usePoints")]
    pub use_points: Option<bool>,
}

#[derive(Serialize)]
pub struct WithdrawalFeeResponse {
    pub amount: f64,
    pub fee: f64,
    pub points_discount: f64,
    pub total_to_pay: f64,
    pub available_points: i64,
}

pub async fn get_banks_handler(
    monnify: web::Data<Arc<MonnifyService>>,
) -> impl Responder {
    match monnify.get_banks().await {
        Ok(banks) => HttpResponse::Ok().json(ApiResponse::success(banks, "Banks fetched")),
        Err(e) => {
            log::error!("Handler failed to fetch banks from Monnify: {}", e);
            println!("ERROR: Monnify get_banks failed: {}", e);
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string()))
        }
    }
}

pub async fn resolve_bank_account_handler(
    monnify: web::Data<Arc<MonnifyService>>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> impl Responder {
    let account_number = match query.get("account_number") {
        Some(v) => v,
        None => return HttpResponse::BadRequest().json(ApiResponse::<()>::error("account_number is required")),
    };
    let bank_code = match query.get("bank_code") {
        Some(v) => v,
        None => return HttpResponse::BadRequest().json(ApiResponse::<()>::error("bank_code is required")),
    };

    match monnify.validate_account(account_number, bank_code).await {
        Ok(res) => {
            HttpResponse::Ok().json(ApiResponse::success(res, "Account resolved"))
        },
        Err(e) => {
            println!("ERROR: Monnify validate_account failed: {}", e);
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&e.to_string()))
        },
    }
}

pub async fn calculate_withdrawal_fee_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    // Parsed directly as Decimal, never as f64 — money math must not touch
    // binary floating point (CLAUDE.md §2.1).
    let amount: Decimal = query
        .get("amount")
        .and_then(|a| a.parse().ok())
        .unwrap_or(Decimal::ZERO);
    let use_points = query.get("use_points").map(|v| v == "true").unwrap_or(false);

    // Flat fee for now (e.g. N10 as seen in UI)
    let fee = Decimal::TEN;

    let loyalty_service = LoyaltyService::new((**pool).clone());
    let mut points_discount = Decimal::ZERO;
    let mut available_points = 0;

    if let Ok(points) = loyalty_service.get_user_points(user_id).await {
        available_points = points;
        if use_points {
            // 1 point = 1 Naira discount
            points_discount = Decimal::from(points);
            if points_discount > amount + fee {
                points_discount = amount + fee;
            }
        }
    }

    let total_to_pay = (amount + fee - points_discount).max(Decimal::ZERO);

    // Converted to f64 only here, at the JSON wire boundary, so the response
    // shape is unchanged for existing clients — the arithmetic above never
    // touches f64.
    HttpResponse::Ok().json(ApiResponse::success(WithdrawalFeeResponse {
        amount: amount.to_f64().unwrap_or(0.0),
        fee: fee.to_f64().unwrap_or(0.0),
        points_discount: points_discount.to_f64().unwrap_or(0.0),
        total_to_pay: total_to_pay.to_f64().unwrap_or(0.0),
        available_points,
    }, "Fee calculated"))
}

pub async fn withdraw_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    monnify: web::Data<Arc<MonnifyService>>,
    req: web::Json<WithdrawRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract user_id
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    // Verify transaction pin
    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let auth_service =
        crate::services::auth_service::AuthService::new((**pool).clone(), config.clone());
    match auth_service
        .verify_transaction_pin(user_id, req.transaction_pin.clone())
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }
    // Start DB transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };
    // Fetch wallet (lock row)
    let wallet = sqlx::query_as::<_, crate::models::wallet::Wallet>(
        "SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE",
    )
    .bind(user_id)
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
    // Calculate fee and points discount. `req.amount` arrives as f64 (the
    // established wire format for this JSON body — unchanged here), but every
    // computation from this point on happens in Decimal: money math must not
    // touch binary floating point (CLAUDE.md §2.1). `from_f64_retain` carries
    // over exactly the value already deserialized, without adding further
    // rounding on top of it.
    let amount = Decimal::from_f64_retain(req.amount).unwrap_or(Decimal::ZERO);
    let fee = Decimal::TEN;
    let mut points_discount = Decimal::ZERO;
    let loyalty_service = LoyaltyService::new((**pool).clone());

    if req.use_points.unwrap_or(false) {
        if let Ok(points) = loyalty_service.get_user_points(user_id).await {
            points_discount = Decimal::from(points);
            if points_discount > amount + fee {
                points_discount = amount + fee;
            }

            // Deduct points before honoring the discount below. If this fails —
            // e.g. a concurrent request already spent the points read above —
            // abort the withdrawal instead of silently granting a discount that
            // was never actually paid for with points.
            let points_to_deduct = points_discount.to_i64().unwrap_or(0);
            if points_to_deduct > 0 {
                if let Err(e) = loyalty_service.use_points(user_id, points_to_deduct).await {
                    tracing::warn!(user_id = %user_id, error = %e, "loyalty point deduction failed during withdrawal");
                    return HttpResponse::Conflict().json(ApiResponse::<()>::error(
                        "Your loyalty points balance changed — please retry the withdrawal",
                    ));
                }
            }
        }
    }

    let total_debit = amount + fee - points_discount;

    // `wallet.balance` is still an f64 column at the DB layer (a separate,
    // already-tracked structural issue — see Q-03 / artifacts/PLAN_AND_PROGRESS.md).
    // Comparing and subtracting through Decimal at least keeps this specific
    // fee/discount arithmetic exact; it does not fix the column type itself.
    let balance = Decimal::from_f64_retain(wallet.balance).unwrap_or(Decimal::ZERO);

    // Check balance with fee
    if balance < total_debit {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Insufficient balance for withdrawal and fees"));
    }

    // Debit wallet (amount + fee - discount)
    wallet.balance = (balance - total_debit).to_f64().unwrap_or(wallet.balance);
    let _ = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&wallet.balance)
        .bind(&wallet.id)
        .execute(&mut *tx)
        .await;

    // Optional: Save bank account
    if req.save_account.unwrap_or(false) {
        let _ = sqlx::query(
            "INSERT INTO user_saved_bank_accounts (user_id, bank_name, bank_code, account_number, account_name) 
             VALUES ($1, $2, $3, $4, $5) 
             ON CONFLICT (user_id, account_number, bank_code) DO UPDATE SET account_name = EXCLUDED.account_name, updated_at = NOW()"
        )
        .bind(user_id)
        .bind(&req.bank_name)
        .bind(&req.bank_code)
        .bind(&req.account_number)
        .bind(&req.account_name)
        .execute(&mut *tx)
        .await;
    }

    // Generate a unique reference for the Monnify transfer
    let reference = format!("WD-{}", uuid::Uuid::new_v4());
    
    // Call Monnify transfer (Disbursement)
    let monnify_result = monnify.initiate_single_transfer(
        req.amount,
        reference.clone(),
        req.narration.clone().unwrap_or_else(|| "Withdrawal".to_string()),
        req.bank_code.clone(),
        req.account_number.clone(),
    )
    .await;

    match monnify_result {
        Ok(res) => {
            // Record transaction
            let tx_result = sqlx::query(
                "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
            )
            .bind(&wallet.user_id)
            .bind("withdrawal")
            .bind(&req.amount)
            .bind("pending")
            .bind(&res.reference)
            .bind(&serde_json::json!({
                "monnify_response": res,
                "fee": fee.to_f64().unwrap_or(0.0),
                "points_discount": points_discount.to_f64().unwrap_or(0.0),
                "total_debit": total_debit.to_f64().unwrap_or(0.0)
            }))
            .bind("wallet_balance")
            .fetch_one(&mut *tx)
            .await;

            let _ = tx.commit().await;

            // Broadcast withdrawal update via WebSocket
            if let Ok(tx_row) = tx_result {
                let transaction_id: uuid::Uuid = tx_row.get("id");
                wallet_event_service
                    .broadcast_withdrawal(
                        &wallet.user_id.to_string(),
                        wallet.balance,
                        req.amount,
                        &transaction_id.to_string(),
                    )
                    .await;
            }

            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "amount": res.amount,
                    "reference": res.reference,
                    "status": res.status,
                    "dateCreated": res.date_created,
                    "totalFee": (fee - points_discount).to_f64().unwrap_or(0.0),
                    "destinationAccountName": res.destination_account_name,
                    "destinationBankName": res.destination_bank_name,
                    "destinationAccountNumber": res.destination_account_number,
                    "destinationBankCode": res.destination_bank_code,
                }),
                "Withdrawal initiated successfully via Monnify",
            ))
        }
        Err(e) => {
            log::error!("Monnify withdrawal failed: {}", e);
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!("Withdrawal failed: {e}")))
        }
    }
}

pub async fn list_saved_bank_accounts_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    let accounts = sqlx::query_as::<_, UserSavedBankAccount>(
        "SELECT * FROM user_saved_bank_accounts WHERE user_id = $1 ORDER BY updated_at DESC",
    )
    .bind(user_id)
    .fetch_all(&**pool)
    .await;

    match accounts {
        Ok(accounts) => HttpResponse::Ok().json(ApiResponse::success(accounts, "Saved bank accounts fetched")),
        Err(e) => HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn delete_saved_bank_account_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
    path: web::Path<uuid::Uuid>,
) -> impl Responder {
    let account_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => return HttpResponse::Unauthorized().json(ApiResponse::<()>::error("User not authenticated")),
    };

    let result = sqlx::query(
        "DELETE FROM user_saved_bank_accounts WHERE id = $1 AND user_id = $2",
    )
    .bind(account_id)
    .bind(user_id)
    .execute(&**pool)
    .await;

    match result {
        Ok(res) if res.rows_affected() > 0 => HttpResponse::Ok().json(ApiResponse::<()>::message_only("Saved bank account deleted")),
        Ok(_) => HttpResponse::NotFound().json(ApiResponse::<()>::error("Saved bank account not found")),
        Err(e) => HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&e.to_string())),
    }
}

pub async fn list_saved_cards_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    let cards = sqlx::query_as::<_, UserSavedCard>(
        "SELECT * FROM user_saved_cards WHERE user_id = $1 ORDER BY created_at DESC",
    )
    .bind(user_id)
    .fetch_all(&**pool)
    .await;
    match cards {
        Ok(cards) => HttpResponse::Ok().json(ApiResponse::success(
            cards,
            "Saved cards fetched successfully",
        )),
        Err(e) => {
            eprintln!("DB error fetching saved cards: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Database error"))
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreatePaymentRequest {
    pub buyer_id: Option<uuid::Uuid>, // Optional: if not provided, authenticated user is buyer
    pub seller_id: Option<uuid::Uuid>, // Optional: if not provided, authenticated user is seller
    pub amount: f64,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct ApprovePaymentRequest {
    pub transaction_pin: String,
}

// Create a payment request
// Supports two modes:
// 1. Seller creates request for buyer: seller_id = authenticated user, buyer_id from request
// 2. Buyer initiates payment: buyer_id = authenticated user, seller_id from request
pub async fn create_payment_request_handler(
    pool: web::Data<PgPool>,
    req: web::Json<CreatePaymentRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let authenticated_user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Determine seller_id and buyer_id based on what's provided
    let (seller_id, buyer_id) = match (req.seller_id, req.buyer_id) {
        // Mode 1: Seller creates request (seller_id = authenticated user, buyer_id provided)
        (None, Some(buyer)) => (authenticated_user_id, buyer),
        // Mode 2: Buyer initiates payment (buyer_id = authenticated user, seller_id provided)
        (Some(seller), None) => (seller, authenticated_user_id),
        // Mode 3: Both provided (explicit)
        (Some(seller), Some(buyer)) => (seller, buyer),
        // Mode 4: Neither provided - default to seller mode (authenticated user is seller)
        (None, None) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Either seller_id or buyer_id must be provided",
            ));
        }
    };

    // Allow self-payment for local testing
    // Note: Uncomment the following to prevent self-payments in production:
    // if seller_id == buyer_id {
    //     return HttpResponse::BadRequest().json(ApiResponse::<()> ::error("Seller and buyer cannot be the same user"));
    // }

    // Validate that both seller and buyer exist in the users table
    let seller_exists =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
            .bind(seller_id)
            .fetch_one(&**pool)
            .await;

    let buyer_exists =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
            .bind(buyer_id)
            .fetch_one(&**pool)
            .await;

    match seller_exists {
        Ok(false) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Seller ID does not exist. Please provide a valid user ID.",
            ));
        }
        Err(e) => {
            eprintln!("Error checking seller existence: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Database error while validating seller",
            ));
        }
        _ => {}
    }

    match buyer_exists {
        Ok(false) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Buyer ID does not exist. Please provide a valid user ID.",
            ));
        }
        Err(e) => {
            eprintln!("Error checking buyer existence: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Database error while validating buyer",
            ));
        }
        _ => {}
    }

    // Validate amount
    if req.amount <= 0.0 {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Amount must be greater than 0"));
    }

    let pr = sqlx::query_as::<_, PaymentRequest>(
        "INSERT INTO payment_requests (seller_id, buyer_id, amount, metadata) VALUES ($1, $2, $3, $4) RETURNING *"
    )
    .bind(seller_id)
    .bind(buyer_id)
    .bind(req.amount)
    .bind(&req.metadata)
    .fetch_one(&**pool)
    .await;
    match pr {
        Ok(pr) => HttpResponse::Ok().json(ApiResponse::success(pr, "Payment request created")),
        Err(e) => {
            eprintln!("Payment request creation error: {e}");
            // Check if it's a foreign key constraint error
            let error_msg = if e.to_string().contains("foreign key constraint") {
                "Invalid seller_id or buyer_id: user does not exist".to_string()
            } else {
                format!("DB error: {e}")
            };
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&error_msg))
        }
    }
}

// Buyer lists their payment requests
pub async fn list_payment_requests_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    let prs = sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE buyer_id = $1 ORDER BY created_at DESC",
    )
    .bind(buyer_id)
    .fetch_all(&**pool)
    .await;
    match prs {
        Ok(prs) => HttpResponse::Ok().json(ApiResponse::success(prs, "Payment requests fetched")),
        Err(e) => HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error(&format!("DB error: {e}"))),
    }
}

// Buyer approves a payment request (triggers transfer)
pub async fn approve_payment_request_handler(
    pool: web::Data<PgPool>,
    redis: web::Data<RedisClient>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    path: web::Path<uuid::Uuid>,
    req: web::Json<ApprovePaymentRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let payment_request_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    // Fetch payment request
    let pr = sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE id = $1 AND buyer_id = $2 AND status = 'pending'",
    )
    .bind(payment_request_id)
    .bind(buyer_id)
    .fetch_optional(&**pool)
    .await;
    let pr = match pr {
        Ok(Some(pr)) => pr,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Payment request not found or already processed",
            ))
        }
        Err(e) => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error(&format!("DB error: {e}")))
        }
    };
    // Pin verification
    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let auth_service =
        crate::services::auth_service::AuthService::new((**pool).clone(), config.clone());
    match auth_service
        .verify_transaction_pin(buyer_id, req.transaction_pin.clone())
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }
    let notification_service = NotificationService::new(
        (**pool).clone(),
        Arc::new(redis.get_ref().clone()),
        config.clone(),
    );

    match WalletService::execute_payment_request_approval(
        pool.get_ref(),
        &pr,
        wallet_event_service.get_ref(),
        &notification_service,
    )
    .await
    {
        Ok(()) => HttpResponse::Ok().json(ApiResponse::<()>::message_only(
            "Payment request approved and funds transferred",
        )),
        Err(e) => {
            let (status, msg) = match e {
                crate::errors::AppError::NotFoundError(m) => {
                    (actix_web::http::StatusCode::NOT_FOUND, m)
                }
                crate::errors::AppError::BadRequestError(m) => {
                    (actix_web::http::StatusCode::BAD_REQUEST, m)
                }
                _ => (
                    actix_web::http::StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to process payment".to_string(),
                ),
            };
            HttpResponse::build(status).json(ApiResponse::<()>::error(&msg))
        }
    }
}

/// Buyer rejects a payment request (no PIN required). Notifies seller via WebSocket so they see "Declined".
pub async fn reject_payment_request_handler(
    pool: web::Data<PgPool>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<uuid::Uuid>,
    http_req: HttpRequest,
) -> impl Responder {
    let payment_request_id = path.into_inner();
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };
    let pr = sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE id = $1 AND buyer_id = $2 AND status = 'pending'",
    )
    .bind(payment_request_id)
    .bind(buyer_id)
    .fetch_optional(&**pool)
    .await;
    let pr = match pr {
        Ok(Some(pr)) => pr,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Payment request not found or already processed",
            ));
        }
        Err(e) => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error(&format!("DB error: {e}")))
        }
    };
    let updated = sqlx::query(
        "UPDATE payment_requests SET status = 'rejected', updated_at = NOW() WHERE id = $1 AND buyer_id = $2 AND status = 'pending'",
    )
    .bind(payment_request_id)
    .bind(buyer_id)
    .execute(&**pool)
    .await;
    match updated {
        Ok(res) if res.rows_affected() > 0 => {}
        _ => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Payment request not found or already processed",
            ));
        }
    }
    // Notify seller via WebSocket so their chat shows "Declined" in real time
    if let (Some(conv_id), Some(msg_id)) = (pr.conversation_id, pr.message_id) {
        let ws_message = WsOutgoingMessage::ChatMessageReceived {
            message_id: msg_id.to_string(),
            conversation_id: conv_id.to_string(),
            sender_id: pr.seller_id.to_string(),
            sender_name: None,
            sender_full_name: None,
            sender_profile_image_url: None,
            message_text: None,
            message_type: "money_request".to_string(),
            file_name: None,
            file_url: None,
            thumbnail_url: None,
            mime_type: None,
            file_size: None,
            file_duration: None,
            reply_to: None,
            is_forwarded: Some(false),
            created_at: pr.created_at.to_rfc3339(),
            amount: Some(pr.amount),
            payment_request_id: Some(pr.id.to_string()),
            money_status: Some("rejected".to_string()),
            custom_event_type: None,
            custom_payload: None,
        };
        send_chat_message_notification(user_map.get_ref(), &pr.seller_id.to_string(), ws_message);
    }
    HttpResponse::Ok().json(ApiResponse::<()>::message_only("Payment request rejected"))
}

#[derive(Deserialize)]
pub struct FundWalletRequest {
    pub amount: i64,             // Required amount in NGN
    pub email: Option<String>,   // Optional, will use user's email if not provided
    pub save_card: Option<bool>, // Optional flag to save card for future use
}

/// Initialize Paystack payment for wallet funding
pub async fn fund_wallet_handler(
    pool: web::Data<PgPool>,
    req: web::Json<FundWalletRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Validate amount
    if req.amount <= 0 {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Amount must be greater than 0"));
    }

    // Fetch wallet
    let wallet = match sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(&**pool)
        .await
    {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Wallet not found. Please create a wallet first",
            ))
        }
        Err(e) => {
            eprintln!("DB error fetching wallet: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Fetch user to get email
    let user = match sqlx::query_as::<_, crate::models::auth::user::User>(
        "SELECT * FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&**pool)
    .await
    {
        Ok(Some(u)) => u,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("User not found"))
        }
        Err(e) => {
            eprintln!("DB error fetching user: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Use provided email or user's email
    let email = req.email.clone().unwrap_or_else(|| {
        user.email
            .clone()
            .unwrap_or_else(|| format!("user_{}@kudicall.com", user_id))
    });

    // Add save_card to metadata if not already present
    // This will be handled by the payment initialization

    // Initialize Paystack payment
    match initialize_wallet_payment(
        email,
        req.amount,
        wallet.account_number.clone(),
        None,          // Use default webhook URL from env
        req.save_card, // Pass save_card flag
    )
    .await
    {
        Ok(response) => {
            // Extract authorization_url from response
            let data = response.get("data").and_then(|d| d.as_object());
            let authorization_url = data
                .and_then(|d| d.get("authorization_url"))
                .and_then(|url| url.as_str())
                .unwrap_or("");

            let reference = data
                .and_then(|d| d.get("reference"))
                .and_then(|ref_val| ref_val.as_str())
                .unwrap_or("");

            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "authorization_url": authorization_url,
                    "reference": reference,
                    "amount": req.amount,
                    "account_number": wallet.account_number
                }),
                "Payment initialized successfully. Redirect user to authorization_url to complete payment."
            ))
        }
        Err(e) => {
            eprintln!("Error initializing Paystack payment: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to initialize payment: {e}"
            )))
        }
    }
}

#[derive(Deserialize)]
pub struct ChargeSavedCardRequest {
    pub card_id: uuid::Uuid,
    pub amount: i64, // Required amount in NGN
}

/// Charge a saved card for wallet funding
pub async fn charge_saved_card_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<ChargeSavedCardRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Validate amount
    if req.amount <= 0 {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Amount must be greater than 0"));
    }

    // Fetch saved card
    let card = match sqlx::query_as::<_, crate::models::wallet::UserSavedCard>(
        "SELECT * FROM user_saved_cards WHERE id = $1 AND user_id = $2",
    )
    .bind(req.card_id)
    .bind(user_id)
    .fetch_optional(&**pool)
    .await
    {
        Ok(Some(c)) => c,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Saved card not found or doesn't belong to you",
            ))
        }
        Err(e) => {
            eprintln!("DB error fetching saved card: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Fetch wallet
    let wallet = match sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(&**pool)
        .await
    {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Wallet not found. Please create a wallet first",
            ))
        }
        Err(e) => {
            eprintln!("DB error fetching wallet: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Extract authorization code from saved card
    let authorization_code = card.authorization_code.clone();

    // Charge the saved card
    match crate::services::paystack::charge_saved_card(
        authorization_code,
        card.email.clone(),
        req.amount,
        wallet.account_number.clone(),
    )
    .await
    {
        Ok(response) => {
            // Check if charge was successful
            let status = response
                .get("status")
                .and_then(|s| s.as_bool())
                .unwrap_or(false);
            let data = response.get("data");

            if status && data.is_some() {
                let transaction_ref = data
                    .and_then(|d| d.get("reference"))
                    .and_then(|r| r.as_str())
                    .unwrap_or("");

                // The webhook will handle the wallet update, but we can return success immediately
                HttpResponse::Ok().json(ApiResponse::success(
                    serde_json::json!({
                        "reference": transaction_ref,
                        "amount": req.amount,
                        "message": "Card charged successfully. Wallet will be updated shortly."
                    }),
                    "Card charged successfully",
                ))
            } else {
                let msg = response
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("Charge failed");
                HttpResponse::BadRequest().json(ApiResponse::<()>::error(msg))
            }
        }
        Err(e) => {
            eprintln!("Error charging saved card: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to charge card: {e}"
            )))
        }
    }
}

/// Get Paystack public key for frontend
pub async fn get_paystack_public_key_handler() -> impl Responder {
    match crate::services::paystack::get_public_key() {
        Ok(public_key) => {
            // Validate key format
            if !public_key.starts_with("pk_test_") && !public_key.starts_with("pk_live_") {
                eprintln!("Warning: Public key format may be invalid: {}", public_key);
            }
            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "public_key": public_key
                }),
                "Public key retrieved successfully",
            ))
        }
        Err(e) => {
            eprintln!("Error getting Paystack public key: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to get public key: {}",
                e
            )))
        }
    }
}

#[derive(Deserialize)]
pub struct TransactionHistoryQuery {
    pub page: Option<u32>,
    pub limit: Option<u32>,
    pub transaction_type: Option<String>, // Filter by type: wallet_funding, withdrawal, transfer, sale, purchase, all
    pub status: Option<String>,           // Filter by status: success, pending, failed, all
}

/// Get comprehensive transaction history including wallet transactions, sales, and purchases
pub async fn get_transaction_history_handler(
    pool: web::Data<PgPool>,
    http_req: HttpRequest,
    query: web::Query<TransactionHistoryQuery>,
) -> impl Responder {
    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(50);
    let offset = (page - 1) * limit;

    let mut transactions: Vec<crate::models::wallet::TransactionHistoryItem> = Vec::new();

    // 1. Get wallet transactions (funding, withdrawal, transfers)
    // Fetch more records to account for filtering later
    let fetch_limit = limit * 3; // Fetch more to ensure we have enough after filtering
    let wallet_transactions = sqlx::query_as::<_, crate::models::wallet::WalletTransaction>(
        "SELECT * FROM wallet_transactions WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(user_id)
    .bind(fetch_limit as i64)
    .fetch_all(&**pool)
    .await;

    if let Ok(wallet_txs) = wallet_transactions {
        for tx in wallet_txs {
            let transaction_type = match tx.r#type.as_str() {
                "credit" => {
                    // Determine if it's funding or transfer_in based on metadata
                    if let Some(meta) = &tx.metadata {
                        if meta
                            .get("wallet_topup")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            "wallet_funding"
                        } else {
                            "transfer_in"
                        }
                    } else {
                        "transfer_in"
                    }
                }
                "debit" => "transfer_out",
                "withdrawal" => "wallet_withdrawal",
                _ => &tx.r#type,
            };

            let description = match transaction_type {
                "wallet_funding" => format!("Wallet funded with ₦{:.2}", tx.amount),
                "wallet_withdrawal" => {
                    // Try to get bank info from metadata or use account number
                    let bank_info = tx
                        .metadata
                        .as_ref()
                        .and_then(|m| m.get("data"))
                        .and_then(|d| d.get("transfer"))
                        .and_then(|t| t.get("recipient"))
                        .and_then(|r| r.get("details"))
                        .and_then(|d| d.get("bank_name"))
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            tx.metadata
                                .as_ref()
                                .and_then(|m| m.get("bank_name"))
                                .and_then(|v| v.as_str())
                        })
                        .unwrap_or("bank account");
                    format!("Withdrawal to {} - ₦{:.2}", bank_info, tx.amount)
                }
                "transfer_out" => {
                    let recipient = tx
                        .metadata
                        .as_ref()
                        .and_then(|m| m.get("recipient_account_number"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("recipient");
                    format!("Transfer to {} - ₦{:.2}", recipient, tx.amount)
                }
                "transfer_in" => {
                    let sender = tx
                        .metadata
                        .as_ref()
                        .and_then(|m| m.get("sender_account_number"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("sender");
                    format!("Transfer from {} - ₦{:.2}", sender, tx.amount)
                }
                _ => format!("{} - ₦{:.2}", transaction_type, tx.amount),
            };

            let metadata_ref = tx.metadata.as_ref();
            let recipient_account_number = metadata_ref
                .and_then(|m| m.get("recipient_account_number"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let recipient_name = metadata_ref
                .and_then(|m| m.get("recipient_name"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let sender_account_number = metadata_ref
                .and_then(|m| m.get("sender_account_number"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let sender_name = metadata_ref
                .and_then(|m| m.get("sender_name"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let sender_id = metadata_ref
                .and_then(|m| m.get("sender_id"))
                .and_then(|v| v.as_str())
                .and_then(|s| uuid::Uuid::parse_str(s).ok());
            let recipient_id = metadata_ref
                .and_then(|m| m.get("recipient_id"))
                .and_then(|v| v.as_str())
                .and_then(|s| uuid::Uuid::parse_str(s).ok());

            let mut sender = metadata_ref
                .and_then(|m| m.get("sender"))
                .and_then(|v| serde_json::from_value::<crate::models::wallet::TransactionParty>(v.clone()).ok());
            let mut recipient = metadata_ref
                .and_then(|m| m.get("recipient"))
                .and_then(|v| serde_json::from_value::<crate::models::wallet::TransactionParty>(v.clone()).ok());

            use crate::services::cloudflare_service::CloudflareService;
            let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
                Some(cfg) => cfg.get_ref().clone(),
                None => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Missing app config")),
            };
            let cloudflare_service = CloudflareService::new(config);

            let mut counterpart_user_id = None;
            let mut counterpart_name = None;

            if transaction_type == "transfer_out" {
                if let Some(ref r) = recipient {
                    counterpart_user_id = Some(r.id);
                    let name = format!("{} {}", r.first_name.as_deref().unwrap_or(""), r.last_name.as_deref().unwrap_or("")).trim().to_string();
                    if !name.is_empty() { counterpart_name = Some(name); }
                } else if let Some(ref acc) = recipient_account_number {
                    if let Ok(Some(u)) = sqlx::query!(
                        "SELECT u.id, u.first_name, u.last_name FROM users u JOIN wallets w ON w.user_id = u.id WHERE w.account_number = $1",
                        acc
                    ).fetch_optional(&**pool).await {
                        counterpart_user_id = Some(u.id);
                        let name = format!("{} {}", u.first_name.as_deref().unwrap_or(""), u.last_name.as_deref().unwrap_or("")).trim().to_string();
                        if !name.is_empty() { counterpart_name = Some(name); }
                    }
                }
                if counterpart_name.is_none() {
                    counterpart_name = recipient_name.clone();
                }
                if counterpart_name.is_none() {
                    if let Some(m) = metadata_ref {
                        let tx_type = m.get("transaction_type").and_then(|v| v.as_str());
                        if tx_type == Some("product_purchase") {
                            if let Some(product_id) = m.get("product_id").and_then(|v| v.as_i64()) {
                                if let Ok(Some(store)) = sqlx::query!("SELECT s.name, s.logo_image_id, s.owner_id FROM stores s JOIN products p ON s.id = p.store_id WHERE p.id = $1", product_id as i32).fetch_optional(&**pool).await {
                                    counterpart_name = Some(store.name.clone());
                                    counterpart_user_id = Some(store.owner_id);
                                    if recipient.is_none() {
                                        let profile_image_url = store.logo_image_id.filter(|id| !id.is_empty()).map(|id| cloudflare_service.get_image_url(&id));
                                        recipient = Some(crate::models::wallet::TransactionParty {
                                            id: store.owner_id,
                                            first_name: Some(store.name),
                                            last_name: None,
                                            profile_image_url,
                                        });
                                    }
                                }
                            }
                        } else if tx_type == Some("multi_store_purchase") {
                            counterpart_name = Some("Multiple Stores".to_string());
                            if recipient.is_none() {
                                recipient = Some(crate::models::wallet::TransactionParty {
                                    id: uuid::Uuid::nil(),
                                    first_name: Some("Multiple Stores".to_string()),
                                    last_name: None,
                                    profile_image_url: None,
                                });
                            }
                        }
                    }
                }
            } else if transaction_type == "transfer_in" {
                if let Some(ref s) = sender {
                    counterpart_user_id = Some(s.id);
                    let name = format!("{} {}", s.first_name.as_deref().unwrap_or(""), s.last_name.as_deref().unwrap_or("")).trim().to_string();
                    if !name.is_empty() { counterpart_name = Some(name); }
                } else if let Some(ref acc) = sender_account_number {
                    if let Ok(Some(u)) = sqlx::query!(
                        "SELECT u.id, u.first_name, u.last_name FROM users u JOIN wallets w ON w.user_id = u.id WHERE w.account_number = $1",
                        acc
                    ).fetch_optional(&**pool).await {
                        counterpart_user_id = Some(u.id);
                        let name = format!("{} {}", u.first_name.as_deref().unwrap_or(""), u.last_name.as_deref().unwrap_or("")).trim().to_string();
                        if !name.is_empty() { counterpart_name = Some(name); }
                    }
                }
                if counterpart_name.is_none() {
                    counterpart_name = sender_name.clone();
                }
                if counterpart_name.is_none() {
                    if let Some(m) = metadata_ref {
                        let tx_type = m.get("transaction_type").and_then(|v| v.as_str());
                        if tx_type == Some("product_sale") || tx_type == Some("multi_store_sale") {
                            if let Some(buyer_id_str) = m.get("buyer_id").and_then(|v| v.as_str()) {
                                if let Ok(buyer_uuid) = uuid::Uuid::parse_str(buyer_id_str) {
                                    counterpart_user_id = Some(buyer_uuid);
                                    if let Ok(Some(u)) = sqlx::query!("SELECT first_name, last_name, profile_image_id FROM users WHERE id = $1", buyer_uuid).fetch_optional(&**pool).await {
                                        let name = format!("{} {}", u.first_name.as_deref().unwrap_or(""), u.last_name.as_deref().unwrap_or("")).trim().to_string();
                                        if !name.is_empty() { counterpart_name = Some(name.clone()); }
                                        if sender.is_none() {
                                            let profile_image_url = u.profile_image_id.filter(|id| !id.is_empty()).map(|id| cloudflare_service.get_image_url(&id));
                                            sender = Some(crate::models::wallet::TransactionParty {
                                                id: buyer_uuid,
                                                first_name: u.first_name,
                                                last_name: u.last_name,
                                                profile_image_url,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else if transaction_type == "wallet_withdrawal" {
                counterpart_name = recipient_name.clone();
            } else if transaction_type == "wallet_funding" {
                counterpart_name = sender_name.clone();
            }

            transactions.push(crate::models::wallet::TransactionHistoryItem {
                id: tx.id,
                transaction_type: transaction_type.to_string(),
                amount: tx.amount,
                status: tx.status,
                description,
                reference: tx.reference,
                metadata: tx.metadata.clone(),
                created_at: tx.created_at,
                recipient_account_number,
                recipient_name,
                sender_account_number,
                sender_name,
                payment_request_id: None,
                counterpart_user_id,
                counterpart_name,
                sender,
                recipient,
                sender_id,
                recipient_id,
            });
        }
    }

    // 2. Get sales (payment requests where user is seller)
    let sales = sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE seller_id = $1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(user_id)
    .bind(fetch_limit as i64)
    .fetch_all(&**pool)
    .await;

    if let Ok(sales_list) = sales {
        for sale in sales_list {
            // Get buyer details
            let buyer_row = sqlx::query!("SELECT id, first_name, last_name, profile_image_id, email, phone_number FROM users WHERE id = $1", sale.buyer_id)
                .fetch_one(&**pool).await.ok();
            
            let buyer_name = buyer_row.as_ref().map(|u| {
                let name = format!("{} {}", u.first_name.as_deref().unwrap_or(""), u.last_name.as_deref().unwrap_or("")).trim().to_string();
                if name.is_empty() {
                    u.email.clone().or(Some(u.phone_number.clone())).unwrap_or_else(|| "customer".to_string())
                } else {
                    name
                }
            });

            let config = crate::config::Config::from_env();
            let buyer_party = buyer_row.as_ref().map(|u| crate::models::wallet::TransactionParty {
                id: u.id,
                first_name: u.first_name.clone(),
                last_name: u.last_name.clone(),
                profile_image_url: u.profile_image_id.as_ref().map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id))
            });

            let buyer_name_display = buyer_name.as_deref().unwrap_or("customer");
            transactions.push(crate::models::wallet::TransactionHistoryItem {
                id: sale.id,
                transaction_type: "sale".to_string(),
                amount: sale.amount,
                status: sale.status.clone(),
                description: format!("Sale to {} - ₦{:.2}", buyer_name_display, sale.amount),
                reference: None,
                metadata: sale.metadata,
                created_at: sale.created_at,
                recipient_account_number: None,
                recipient_name: None,
                sender_account_number: None,
                sender_name: None,
                payment_request_id: Some(sale.id),
                counterpart_user_id: Some(sale.buyer_id),
                counterpart_name: buyer_name,
                sender: None, // Seller is the user, but we'll leave it for now
                recipient: buyer_party,
                sender_id: Some(user_id),
                recipient_id: Some(sale.buyer_id),
            });
        }
    }

    // 3. Get purchases (payment requests where user is buyer)
    let purchases = sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE buyer_id = $1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(user_id)
    .bind(fetch_limit as i64)
    .fetch_all(&**pool)
    .await;

    if let Ok(purchases_list) = purchases {
        for purchase in purchases_list {
            // Get seller details
            let seller_row = sqlx::query!("SELECT id, first_name, last_name, profile_image_id, email, phone_number FROM users WHERE id = $1", purchase.seller_id)
                .fetch_one(&**pool).await.ok();
            
            let seller_name = seller_row.as_ref().map(|u| {
                let name = format!("{} {}", u.first_name.as_deref().unwrap_or(""), u.last_name.as_deref().unwrap_or("")).trim().to_string();
                if name.is_empty() {
                    u.email.clone().or(Some(u.phone_number.clone())).unwrap_or_else(|| "vendor".to_string())
                } else {
                    name
                }
            });

            let config = crate::config::Config::from_env();
            let seller_party = seller_row.as_ref().map(|u| crate::models::wallet::TransactionParty {
                id: u.id,
                first_name: u.first_name.clone(),
                last_name: u.last_name.clone(),
                profile_image_url: u.profile_image_id.as_ref().map(|id| format!("{}/{}/public", config.cloudflare.delivery_url, id))
            });

            let seller_name_display = seller_name.as_deref().unwrap_or("vendor");
            transactions.push(crate::models::wallet::TransactionHistoryItem {
                id: purchase.id,
                transaction_type: "purchase".to_string(),
                amount: purchase.amount,
                status: purchase.status.clone(),
                description: format!("Purchase from {} - ₦{:.2}", seller_name_display, purchase.amount),
                reference: None,
                metadata: purchase.metadata,
                created_at: purchase.created_at,
                recipient_account_number: None,
                recipient_name: None,
                sender_account_number: None,
                sender_name: None,
                payment_request_id: Some(purchase.id),
                counterpart_user_id: Some(purchase.seller_id),
                counterpart_name: seller_name,
                sender: seller_party,
                recipient: None, // Buyer is the user
                sender_id: Some(purchase.seller_id),
                recipient_id: Some(user_id),
            });
        }
    }

    // Apply filters if provided
    let mut filtered_transactions = transactions;

    if let Some(t_type) = &query.transaction_type {
        if t_type != "all" {
            filtered_transactions.retain(|t| t.transaction_type == *t_type);
        }
    }

    if let Some(status_filter) = &query.status {
        if status_filter != "all" {
            filtered_transactions.retain(|t| t.status == *status_filter);
        }
    }

    // Sort by created_at descending
    filtered_transactions.sort_by(|a, b| b.created_at.cmp(&a.created_at));

    // Get total count before pagination
    let total_count = filtered_transactions.len();

    // Apply pagination
    let paginated_transactions: Vec<_> = filtered_transactions
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();

    HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "transactions": paginated_transactions,
            "pagination": {
                "page": page,
                "limit": limit,
                "total": total_count,
                "total_pages": if total_count > 0 { ((total_count as f64) / (limit as f64)).ceil() as u32 } else { 1 }
            }
        }),
        "Transaction history retrieved successfully"
    ))
}

// Product Payment Handlers

#[derive(Debug, Deserialize)]
pub struct ProductItem {
    pub product_id: i32,
    pub price: f64,
    pub quantity: i32,
}

#[derive(Debug, Deserialize)]
pub struct ProductItemGroup {
    pub complimentary: Option<Vec<ProductItem>>,
    pub extras: Option<Vec<ProductItem>>,
}

#[derive(Debug, Deserialize)]
pub struct ProductPaymentRequest {
    /// Item ID (Product ID or Service ID) - NEW FORMAT
    pub item_id: Option<i32>,
    /// DEPRECATED: Use item_id instead (maintained for backward compatibility)
    pub product_id: Option<i32>,
    /// Item type: "product" or "service"
    pub item_type: Option<String>,
    /// When paying for an instant product, send its UUID here; backend resolves to catalog product via saved_product_id.
    pub instant_product_id: Option<Uuid>,
    pub price: f64,
    pub quantity: i32,
    /// Nested group containing complimentary and extras - NEW FORMAT
    pub group: Option<ProductItemGroup>,
    /// DEPRECATED: Use group.complimentary instead (maintained for backward compatibility)
    pub complimentary: Option<Vec<ProductItem>>,
    /// DEPRECATED: Use group.extras instead (maintained for backward compatibility)
    pub extras: Option<Vec<ProductItem>>,
    pub address: String,                     // Delivery address
    pub additional_note: Option<String>,     // Optional additional notes for delivery
    pub total_amount: f64, // Total amount including all add-ons/complementary items
    pub payment_method: String, // "wallet" or "card"
    pub transaction_pin: Option<String>,     // Required if payment_method is "wallet"
    pub email: Option<String>,               // Required if payment_method is "card"
    pub save_card: Option<bool>,             // Optional: save card for future payments
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date" (default: "instant")
    pub escrow_release_date: Option<chrono::DateTime<chrono::Utc>>, // Required if escrow_release_type is "custom_date"
}

#[derive(Debug, Deserialize)]
pub struct CardPaymentRequest {
    pub email: String,
    pub amount: i64, // in kobo
    pub save_card: Option<bool>,
}

/// Polymorphic payment request for products or services
#[derive(Debug, Deserialize, Clone)]
pub struct PolymorphicPaymentRequest {
    pub item_id: i32,                    // Product ID or Service ID
    pub item_type: String,               // "product" or "service"
    pub amount: f64,                     // Expected amount to pay
    pub transaction_pin: String,         // Transaction PIN for wallet payment
    pub address: String,                 // Delivery address
    pub additional_note: Option<String>, // Optional delivery notes
    pub quantity: Option<i32>,           // Optional quantity (default: 1)
}

#[derive(Debug, Serialize)]
pub struct PolymorphicPaymentResponse {
    pub success: bool,
    pub transaction_id: String,
    pub order_id: Option<String>,
    pub amount: String,
    pub item_type: String,
    pub message: String,
}

/// Pay for a product using wallet balance
pub async fn pay_product_from_wallet_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<ProductPaymentRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    if req.payment_method != "wallet" {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
            "Invalid payment method. Use 'wallet' for this endpoint",
        ));
    }

    let transaction_pin = match &req.transaction_pin {
        Some(pin) => pin.clone(),
        None => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Transaction PIN is required for wallet payments",
            ));
        }
    };

    // Verify transaction pin
    let config = match http_req.app_data::<web::Data<crate::config::Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let auth_service = crate::services::auth_service::AuthService::new((**pool).clone(), config);
    match auth_service
        .verify_transaction_pin(buyer_id, transaction_pin)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }

    // Resolve instant_product_id to catalog product_id when paying for an instant product
    let mut req = req.into_inner();
    if let Some(instant_product_id) = req.instant_product_id.take() {
        #[derive(sqlx::FromRow)]
        struct InstantProductRow {
            saved_product_id: Option<i32>,
            store_id: Uuid,
            price: f64,
            product_name: String,
            status: Option<String>,
        }
        let ip_row = match sqlx::query_as::<_, InstantProductRow>(
            r#"
            SELECT saved_product_id, store_id, price::float8 AS price, product_name, status
            FROM instant_product_messages
            WHERE id = $1
            "#,
        )
        .bind(instant_product_id)
        .fetch_optional(pool.get_ref())
        .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                    "Instant product not found or expired",
                ));
            }
            Err(e) => {
                eprintln!("Error fetching instant product: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Database error"));
            }
        };
        let saved_product_id = match ip_row.saved_product_id {
            Some(id) => id,
            None => {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                    "This instant product must be linked to a catalog product before payment",
                ));
            }
        };
        if ip_row.status.as_deref() == Some("expired") {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "This instant product offer has expired",
            ));
        }
        if (req.price - ip_row.price).abs() > 0.01 {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Price mismatch. Instant product price: {:.2}",
                ip_row.price
            )));
        }
        req.product_id = Some(saved_product_id);
        req.complimentary = None;
        req.extras = None;
        req.group = None;
        req.quantity = req.quantity.max(1);
    }

    let item_id = match req.item_id.or(req.product_id) {
        Some(id) => id,
        None => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Either item_id or instant_product_id is required",
            ));
        }
    };

    // Extract complimentary and extras from group (support both old and new format)
    let complimentary = req.group.as_ref()
        .and_then(|g| g.complimentary.as_ref())
        .or(req.complimentary.as_ref());
    
    let extras = req.group.as_ref()
        .and_then(|g| g.extras.as_ref())
        .or(req.extras.as_ref());

    // Calculate expected total amount
    let mut calculated_total = req.price * req.quantity as f64;

    // Add complimentary items
    if let Some(comp_items) = complimentary {
        for item in comp_items {
            calculated_total += item.price * item.quantity as f64;
        }
    }

    // Add extras
    if let Some(extra_items) = extras {
        for item in extra_items {
            calculated_total += item.price * item.quantity as f64;
        }
    }

    // Validate total amount matches calculated total (allow small rounding difference)
    let total_difference = (req.total_amount - calculated_total).abs();
    if total_difference > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Total amount mismatch. Expected: {:.2}, Provided: {:.2}",
            calculated_total, req.total_amount
        )));
    }

    // Generate transaction reference
    let transaction_ref = Uuid::new_v4().to_string();

    // Start DB transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };

    // Determine item type and fetch main item details
    let item_type = req.item_type.as_deref().unwrap_or("product");
    let (main_item_price, store_id, seller_id, item_name, store_name, store_image, product_qty): (f64, Uuid, Uuid, String, String, Option<String>, i32) = 
        if item_type == "service" {
            // Fetch service details
            let service = match sqlx::query!(
                r#"
                SELECT s.id, s.service_name as name, s.base_price, s.pricing_type, s.store_id, 
                       st.owner_id as vendor_id, st.name as store_name, st.logo_url as store_image
                FROM services s
                JOIN stores st ON s.store_id = st.id
                WHERE s.id = $1 AND s.status = 'Available'
                "#,
                item_id
            )
            .fetch_optional(&mut *tx)
            .await
            {
                Ok(Some(s)) => s,
                Ok(None) => {
                    return HttpResponse::NotFound()
                        .json(ApiResponse::<()>::error("Service not found or unavailable"));
                }
                Err(e) => {
                    eprintln!("Error fetching service: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Database error"));
                }
            };

            // Determine price based on pricing_type
            let service_price = match service.pricing_type.as_str() {
                "fixed_price" => {
                    // Fixed price service - use base_price
                    service.base_price
                        .map(|p| p.to_string().parse::<f64>().unwrap_or(0.0))
                        .unwrap_or(0.0)
                }
                "hourly" | "range" => {
                    // Hourly/Range service - must have quote
                    let quote = match sqlx::query!(
                        r#"
                        SELECT final_price
                        FROM service_quotes
                        WHERE cart_item_id = $1 AND customer_id = $2 AND store_id = $3
                        ORDER BY updated_at DESC
                        LIMIT 1
                        "#,
                        item_id,
                        buyer_id,
                        service.store_id
                    )
                    .fetch_optional(&mut *tx)
                    .await
                    {
                        Ok(Some(q)) => q,
                        Ok(None) => {
                            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                                "No quote found for this service. Please wait for vendor to provide a quote.",
                            ));
                        }
                        Err(e) => {
                            eprintln!("Error fetching service quote: {e}");
                            return HttpResponse::InternalServerError()
                                .json(ApiResponse::<()>::error("Database error"));
                        }
                    };

                    quote.final_price.to_string().parse::<f64>().unwrap_or(0.0)
                }
                _ => {
                    return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                        "Invalid service pricing type",
                    ));
                }
            };

            // Services don't have quantity constraints - set to large number
            (service_price, service.store_id, service.vendor_id, service.name, service.store_name, Some(service.store_image), i32::MAX)
        } else {
            // Fetch product details (existing logic)
            let product = match sqlx::query!(
                r#"
                SELECT p.id, p.product_name, p.price, p.store_id, p.quantity, p.status,
                       s.owner_id as "seller_id: Uuid", s.name as store_name, s.logo_url as store_image
                FROM products p
                JOIN stores s ON p.store_id = s.id
                WHERE p.id = $1 AND p.status = 'Available'
                "#,
                item_id
            )
            .fetch_optional(&mut *tx)
            .await
            {
                Ok(Some(p)) => p,
                Ok(None) => {
                    return HttpResponse::NotFound()
                        .json(ApiResponse::<()>::error("Product not found or unavailable"));
                }
                Err(e) => {
                    eprintln!("Error fetching product: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Database error"));
                }
            };

            let price_f64 = product.price.to_string().parse::<f64>().unwrap_or(0.0);
            (price_f64, product.store_id, product.seller_id, product.product_name, product.store_name, Some(product.store_image), product.quantity)
        };

    // Validate main item price matches
    let price_diff = (main_item_price - req.price).abs();
    if price_diff > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Main item price mismatch. Expected: {:.2}, Provided: {:.2}",
            main_item_price, req.price
        )));
    }

    // Collect all product IDs for complimentary and extras
    let mut all_product_ids = vec![];
    if let Some(comp_items) = complimentary {
        for item in comp_items {
            all_product_ids.push(item.product_id);
        }
    }
    if let Some(extra_items) = extras {
        for item in extra_items {
            all_product_ids.push(item.product_id);
        }
    }

    // Fetch complimentary and extras products if any
    use std::collections::HashMap;
    let mut products_map: HashMap<i32, _> = HashMap::new();
    if !all_product_ids.is_empty() {
        let products_result = sqlx::query!(
            r#"
            SELECT p.id, p.store_id, p.product_name, p.price, p.quantity, p.status
            FROM products p
            WHERE p.id = ANY($1) AND p.status = 'Available'
            "#,
            &all_product_ids
        )
        .fetch_all(&mut *tx)
        .await;

        let products = match products_result {
            Ok(prods) => prods,
            Err(e) => {
                eprintln!("Error fetching complimentary/extras products: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Database error"));
            }
        };

        for product in products {
            products_map.insert(product.id, product);
        }
    }

    // Check if store is open based on store hours (for wallet payment)
    let config_for_hours = match http_req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let store_hours_service_wallet = StoreHoursService::new((**pool).clone(), config_for_hours);
    match store_hours_service_wallet
        .is_store_open_now(store_id)
        .await
    {
        Ok(false) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Store is currently closed. Please try again during store hours.",
            ));
        }
        Err(e) => {
            // If there's an error checking hours, log it but continue (fail-safe)
            eprintln!(
                "Error checking store hours for store {}: {}",
                store_id, e
            );
        }
        Ok(true) => {
            // Store is open, continue with payment
        }
    }

    if product_qty < req.quantity {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Insufficient quantity for main product. Available: {}, Requested: {}",
            product_qty, req.quantity
        )));
    }

    // Validate price matches
    let price_diff = (main_item_price - req.price).abs();
    if price_diff > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Main product price mismatch. Expected: {:.2}, Provided: {:.2}",
            main_item_price, req.price
        )));
    }

    // Validate complimentary items
    if let Some(comp_items) = complimentary {
        for item in comp_items {
            let product = match products_map.get(&item.product_id) {
                Some(p) => p,
                None => {
                    return HttpResponse::NotFound().json(ApiResponse::<()>::error(&format!(
                        "Complimentary product {} not found or unavailable",
                        item.product_id
                    )));
                }
            };

            if product.quantity < item.quantity {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Insufficient quantity for complimentary product {}. Available: {}, Requested: {}",
                    item.product_id, product.quantity, item.quantity
                )));
            }

            let price_diff = (product.price - item.price).abs();
            if price_diff > 0.01 {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Complimentary product {} price mismatch. Expected: {:.2}, Provided: {:.2}",
                    item.product_id, product.price, item.price
                )));
            }
        }
    }

    // Validate extras
    if let Some(extra_items) = extras {
        for item in extra_items {
            let product = match products_map.get(&item.product_id) {
                Some(p) => p,
                None => {
                    return HttpResponse::NotFound().json(ApiResponse::<()>::error(&format!(
                        "Extra product {} not found or unavailable",
                        item.product_id
                    )));
                }
            };

            if product.quantity < item.quantity {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Insufficient quantity for extra product {}. Available: {}, Requested: {}",
                    item.product_id, product.quantity, item.quantity
                )));
            }

            let price_diff = (product.price - item.price).abs();
            if price_diff > 0.01 {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Extra product {} price mismatch. Expected: {:.2}, Provided: {:.2}",
                    item.product_id, product.price, item.price
                )));
            }
        }
    }

    // Fetch buyer wallet (lock row)
    let buyer_wallet =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
            .bind(buyer_id)
            .fetch_optional(&mut *tx)
            .await;
    let mut buyer_wallet = match buyer_wallet {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Buyer wallet not found"))
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };

    // Check balance
    if buyer_wallet.balance < req.total_amount {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error("Insufficient balance"));
    }

    // Fetch seller wallet (lock row) - using main product's seller
    let seller_id: Uuid = seller_id;
    let seller_wallet =
        sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
            .bind(seller_id)
            .fetch_optional(&mut *tx)
            .await;
    let mut seller_wallet = match seller_wallet {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Seller wallet not found"))
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };

    // Determine escrow release type (default to "instant")
    let escrow_release_type = req.escrow_release_type.as_deref().unwrap_or("instant");

    // Debit buyer
    buyer_wallet.balance -= req.total_amount;
    let _ = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
        .bind(&buyer_wallet.balance)
        .bind(&buyer_wallet.id)
        .execute(&mut *tx)
        .await;

    // Handle escrow: if instant, credit seller immediately; otherwise create escrow
    let mut escrow_created = false;
    if escrow_release_type == "instant" {
        // Credit seller immediately (current behavior)
        seller_wallet.balance += req.total_amount;
        let _ = sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
            .bind(&seller_wallet.balance)
            .bind(&seller_wallet.id)
            .execute(&mut *tx)
            .await;
    } else {
        // Create escrow instead of crediting seller
        let escrow_data = CreateEscrowData {
            order_id: Uuid::new_v4(), // Will be updated after order creation
            buyer_id,
            seller_id,
            amount: req.total_amount,
            release_type: escrow_release_type.to_string(),
            release_date: req.escrow_release_date,
        };
        // Note: We'll create escrow after order is created since we need order_id
        escrow_created = true;
    }

    // Update main item quantity (only for products, not services)
    if item_type == "product" {
        let new_quantity = product_qty - req.quantity;
        let new_status = if new_quantity <= 0 {
            "Out of stock"
        } else {
            "Available"
        };

        let update_result = sqlx::query!(
            "UPDATE products SET quantity = $1, status = $2, updated_at = NOW() WHERE id = $3",
            new_quantity,
            new_status,
            item_id
        )
        .execute(&mut *tx)
        .await;

        if let Err(e) = update_result {
            eprintln!("Error updating main product quantity: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Failed to update main product quantity",
            ));
        }
    } else {
        // For services with quotes (hourly/range), delete the quote after successful payment
        let _ = sqlx::query!(
            "DELETE FROM service_quotes WHERE cart_item_id = $1 AND customer_id = $2 AND store_id = $3",
            item_id,
            buyer_id,
            store_id
        )
        .execute(&mut *tx)
        .await;
    }

    // Update complimentary items quantities
    if let Some(comp_items) = complimentary {
        for item in comp_items {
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
                eprintln!(
                    "Error updating complimentary product {} quantity: {e}",
                    item.product_id
                );
                let _ = tx.rollback().await;
                return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                    "Failed to update complimentary product quantity",
                ));
            }
        }
    }

    // Update extras quantities
    if let Some(extra_items) = extras {
        for item in extra_items {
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
                eprintln!(
                    "Error updating extra product {} quantity: {e}",
                    item.product_id
                );
                let _ = tx.rollback().await;
                return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                    "Failed to update extra product quantity",
                ));
            }
        }
    }

    // Prepare full breakdown for metadata
    let mut items_breakdown = vec![serde_json::json!({
        "product_id": item_id,
        "product_name": item_name.clone(),
        "price": req.price,
        "quantity": req.quantity,
        "line_total": req.price * req.quantity as f64,
        "type": "main"
    })];

    if let Some(comp_items) = complimentary {
        for item in comp_items {
            let product = products_map.get(&item.product_id).unwrap();
            items_breakdown.push(serde_json::json!({
                "product_id": item.product_id,
                "product_name": product.product_name.clone(),
                "price": item.price,
                "quantity": item.quantity,
                "line_total": item.price * item.quantity as f64,
                "type": "complimentary"
            }));
        }
    }

    if let Some(extra_items) = extras {
        for item in extra_items {
            let product = products_map.get(&item.product_id).unwrap();
            items_breakdown.push(serde_json::json!({
                "product_id": item.product_id,
                "product_name": product.product_name.clone(),
                "price": item.price,
                "quantity": item.quantity,
                "line_total": item.price * item.quantity as f64,
                "type": "extra"
            }));
        }
    }

    // Prepare metadata for transactions
    let buyer_metadata = serde_json::json!({
        "product_id": item_id,
        "product_name": item_name.clone(),
        "items": items_breakdown,
        "total_amount": req.total_amount,
        "address": req.address,
        "additional_note": req.additional_note,
        "transaction_type": "product_purchase",
        "payment_method": "wallet"
    });

    let seller_metadata = serde_json::json!({
        "product_id": item_id,
        "product_name": item_name.clone(),
        "buyer_id": buyer_id.to_string(),
        "items": items_breakdown,
        "total_amount": req.total_amount,
        "address": req.address,
        "additional_note": req.additional_note,
        "transaction_type": "product_sale",
        "payment_method": "wallet"
    });

    // Record buyer transaction (debit)
    let buyer_tx_result = sqlx::query(
        "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
    )
    .bind(&buyer_wallet.user_id)
    .bind("debit")
    .bind(&req.total_amount)
    .bind("success")
    .bind(&transaction_ref)
    .bind(&buyer_metadata)
    .bind("wallet_balance")
    .fetch_one(&mut *tx)
    .await;

    // Record seller transaction (credit) - only for instant releases
    let seller_tx_result = if escrow_release_type == "instant" {
        sqlx::query(
            "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
        )
        .bind(&seller_wallet.user_id)
        .bind("credit")
        .bind(&req.total_amount)
        .bind("success")
        .bind(&transaction_ref)
        .bind(&seller_metadata)
        .bind("wallet_balance")
        .fetch_one(&mut *tx)
        .await
    } else {
        // For escrow, create a placeholder transaction record with pending status
        let mut escrow_metadata = seller_metadata.clone();
        if let Some(obj) = escrow_metadata.as_object_mut() {
            obj.insert("escrow".to_string(), serde_json::json!(true));
            obj.insert(
                "escrow_release_type".to_string(),
                serde_json::json!(escrow_release_type),
            );
        }

        sqlx::query(
            "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id"
        )
        .bind(&seller_wallet.user_id)
        .bind("credit")
        .bind(&req.total_amount)
        .bind("pending") // Status will be updated to 'success' when escrow is released
        .bind(&transaction_ref)
        .bind(&escrow_metadata)
        .bind("escrow_hold")
        .fetch_one(&mut *tx)
        .await
    };

    // Create order with batch inserts for scalability
    let mut order_items = Vec::new();

    // Add main product or service based on item_type
    order_items.push(OrderItemData {
        product_id: if item_type == "product" { Some(item_id) } else { None },
        service_id: if item_type == "service" { Some(item_id) } else { None },
        product_name: item_name.clone(),
        price: req.price,
        quantity: req.quantity,
        line_total: req.price * req.quantity as f64,
        item_type: "main".to_string(),
    });

    // Add complimentary items
    if let Some(comp_items) = complimentary {
        for item in comp_items {
            let product = products_map.get(&item.product_id).unwrap();
            order_items.push(OrderItemData {
                product_id: Some(item.product_id),
                service_id: None,
                product_name: product.product_name.clone(),
                price: item.price,
                quantity: item.quantity,
                line_total: item.price * item.quantity as f64,
                item_type: "complimentary".to_string(),
            });
        }
    }

    // Add extras
    if let Some(extra_items) = extras {
        for item in extra_items {
            let product = products_map.get(&item.product_id).unwrap();
            order_items.push(OrderItemData {
                product_id: Some(item.product_id),
                service_id: None,
                product_name: product.product_name.clone(),
                price: item.price,
                quantity: item.quantity,
                line_total: item.price * item.quantity as f64,
                item_type: "extra".to_string(),
            });
        }
    }

    // Get store info from main product
    let store_name = store_name.clone();
    let store_image = store_image.clone();

    // Create order using OrderService
    let order_data = CreateOrderFromPaymentData {
        buyer_id,
        store_id: store_id,
        store_name,
        store_image,
        delivery_address: req.address.clone(),
        additional_notes: req.additional_note.clone(),
        total_amount: req.total_amount,
        paystack_reference: None, // Wallet payments don't have Paystack reference
        items: order_items,
        escrow_release_type: req.escrow_release_type.clone(),
        escrow_release_date: req.escrow_release_date,
    };

    let order_result = OrderService::create_order_from_payment(&mut tx, order_data).await;
    let order = match order_result {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error creating order: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Payment successful but failed to create order. Please contact support.",
            ));
        }
    };

    // Create escrow if needed (for on_delivery or custom_date)
    if escrow_created {
        use crate::services::escrow_service::{CreateEscrowData, EscrowService};
        let escrow_data = CreateEscrowData {
            order_id: order.id,
            buyer_id,
            seller_id,
            amount: req.total_amount,
            release_type: escrow_release_type.to_string(),
            release_date: req.escrow_release_date,
        };

        let escrow_result = EscrowService::create_escrow(&mut tx, escrow_data).await;
        if let Err(e) = escrow_result {
            eprintln!("Error creating escrow: {e}");
            let _ = tx.rollback().await;
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Payment successful but failed to create escrow. Please contact support.",
            ));
        }

        // Send WebSocket notification to seller about escrow creation
        if escrow_release_type != "instant" {
            wallet_event_service
                .broadcast_escrow_created(
                    &seller_id.to_string(),
                    &order.id.to_string(),
                    req.total_amount,
                    escrow_release_type,
                    req.escrow_release_date,
                )
                .await;
        }
    }

    let _ = tx.commit().await;

    // Broadcast balance updates via WebSocket
    if let (Ok(buyer_tx), Ok(seller_tx)) = (&buyer_tx_result, &seller_tx_result) {
        let buyer_tx_id: uuid::Uuid = buyer_tx.get("id");
        wallet_event_service
            .broadcast_transfer(
                &buyer_wallet.user_id.to_string(),
                &seller_wallet.user_id.to_string(),
                buyer_wallet.balance,
                seller_wallet.balance,
                req.total_amount,
                &buyer_tx_id.to_string(),
            )
            .await;
    }

    HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "message": "Product payment successful",
            "reference": transaction_ref,
            "amount": req.total_amount,
            "product_id": item_id
        }),
        "Product payment successful",
    ))
}

/// Initialize Paystack payment for product purchase
pub async fn pay_product_with_card_handler(
    pool: web::Data<PgPool>,
    req: web::Json<ProductPaymentRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    if req.payment_method != "card" {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
            "Invalid payment method. Use 'card' for this endpoint",
        ));
    }

    // Resolve instant_product_id to catalog product_id when paying for an instant product
    let mut req = req.into_inner();
    if let Some(instant_product_id) = req.instant_product_id.take() {
        #[derive(sqlx::FromRow)]
        struct InstantProductRowCard {
            saved_product_id: Option<i32>,
            store_id: Uuid,
            price: f64,
            product_name: String,
            status: Option<String>,
        }
        let ip_row = match sqlx::query_as::<_, InstantProductRowCard>(
            r#"
            SELECT saved_product_id, store_id, price::float8 AS price, product_name, status
            FROM instant_product_messages
            WHERE id = $1
            "#,
        )
        .bind(instant_product_id)
        .fetch_optional(pool.get_ref())
        .await
        {
            Ok(Some(row)) => row,
            Ok(None) => {
                return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                    "Instant product not found or expired",
                ));
            }
            Err(e) => {
                eprintln!("Error fetching instant product: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Database error"));
            }
        };
        let saved_product_id = match ip_row.saved_product_id {
            Some(id) => id,
            None => {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                    "This instant product must be linked to a catalog product before payment",
                ));
            }
        };
        if ip_row.status.as_deref() == Some("expired") {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "This instant product offer has expired",
            ));
        }
        if (req.price - ip_row.price).abs() > 0.01 {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Price mismatch. Instant product price: {:.2}",
                ip_row.price
            )));
        }
        req.product_id = Some(saved_product_id);
        req.complimentary = None;
        req.extras = None;
        req.quantity = req.quantity.max(1);
    }

    let product_id = match req.product_id {
        Some(id) => id,
        None => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Either product_id or instant_product_id is required",
            ));
        }
    };

    // Calculate expected total amount
    let mut calculated_total = req.price * req.quantity as f64;

    // Add complimentary items
    if let Some(ref complimentary) = req.complimentary {
        for item in complimentary {
            calculated_total += item.price * item.quantity as f64;
        }
    }

    // Add extras
    if let Some(ref extras) = req.extras {
        for item in extras {
            calculated_total += item.price * item.quantity as f64;
        }
    }

    // Validate total amount matches calculated total (allow small rounding difference)
    let total_difference = (req.total_amount - calculated_total).abs();
    if total_difference > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Total amount mismatch. Expected: {:.2}, Provided: {:.2}",
            calculated_total, req.total_amount
        )));
    }

    let email = match &req.email {
        Some(e) => e.clone(),
        None => {
            // Try to get user's email
            let user_email_result =
                sqlx::query_scalar::<_, Option<String>>("SELECT email FROM users WHERE id = $1")
                    .bind(buyer_id)
                    .fetch_one(&**pool)
                    .await;

            match user_email_result {
                Ok(Some(email)) => email,
                Ok(None) => {
                    return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                        "Email is required for card payment. Please provide email in request.",
                    ));
                }
                Err(_) => {
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Database error"));
                }
            }
        }
    };

    // Collect all product IDs to validate
    let mut all_product_ids = vec![product_id];
    if let Some(ref complimentary) = req.complimentary {
        for item in complimentary {
            all_product_ids.push(item.product_id);
        }
    }
    if let Some(ref extras) = req.extras {
        for item in extras {
            all_product_ids.push(item.product_id);
        }
    }

    // Fetch all products
    let products_result = sqlx::query!(
        r#"
        SELECT p.id, p.store_id, p.product_name, p.price, p.quantity, p.status
        FROM products p
        WHERE p.id = ANY($1) AND p.status = 'Available'
        "#,
        &all_product_ids
    )
    .fetch_all(&**pool)
    .await;

    let products = match products_result {
        Ok(prods) => prods,
        Err(e) => {
            eprintln!("Error fetching products: {e}");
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

    // Validate main product exists and has sufficient quantity
    let main_product = match products_map.get(&product_id) {
        Some(p) => p,
        None => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Main product not found or unavailable",
            ))
        }
    };

    // Check if store is open based on store hours (for wallet payment)
    let config_for_hours = match http_req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let store_hours_service_wallet = StoreHoursService::new((**pool).clone(), config_for_hours);
    match store_hours_service_wallet
        .is_store_open_now(main_product.store_id)
        .await
    {
        Ok(false) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "Store is currently closed. Please try again during store hours.",
            ));
        }
        Err(e) => {
            // If there's an error checking hours, log it but continue (fail-safe)
            eprintln!(
                "Error checking store hours for store {}: {}",
                main_product.store_id, e
            );
        }
        Ok(true) => {
            // Store is open, continue with payment
        }
    }

    if main_product.quantity < req.quantity {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Insufficient quantity for main product. Available: {}, Requested: {}",
            main_product.quantity, req.quantity
        )));
    }

    // Validate price matches
    let price_diff = (main_product.price - req.price).abs();
    if price_diff > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Main product price mismatch. Expected: {:.2}, Provided: {:.2}",
            main_product.price, req.price
        )));
    }

    // Validate complimentary items
    if let Some(ref complimentary) = req.complimentary {
        for item in complimentary {
            let product = match products_map.get(&item.product_id) {
                Some(p) => p,
                None => {
                    return HttpResponse::NotFound().json(ApiResponse::<()>::error(&format!(
                        "Complimentary product {} not found or unavailable",
                        item.product_id
                    )));
                }
            };

            if product.quantity < item.quantity {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Insufficient quantity for complimentary product {}. Available: {}, Requested: {}",
                    item.product_id, product.quantity, item.quantity
                )));
            }

            let price_diff = (product.price - item.price).abs();
            if price_diff > 0.01 {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Complimentary product {} price mismatch. Expected: {:.2}, Provided: {:.2}",
                    item.product_id, product.price, item.price
                )));
            }
        }
    }

    // Validate extras
    if let Some(ref extras) = req.extras {
        for item in extras {
            let product = match products_map.get(&item.product_id) {
                Some(p) => p,
                None => {
                    return HttpResponse::NotFound().json(ApiResponse::<()>::error(&format!(
                        "Extra product {} not found or unavailable",
                        item.product_id
                    )));
                }
            };

            if product.quantity < item.quantity {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Insufficient quantity for extra product {}. Available: {}, Requested: {}",
                    item.product_id, product.quantity, item.quantity
                )));
            }

            let price_diff = (product.price - item.price).abs();
            if price_diff > 0.01 {
                return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                    "Extra product {} price mismatch. Expected: {:.2}, Provided: {:.2}",
                    item.product_id, product.price, item.price
                )));
            }
        }
    }

    // Get buyer wallet for account number
    let buyer_wallet = sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
        .bind(buyer_id)
        .fetch_optional(&**pool)
        .await;

    let account_number = match buyer_wallet {
        Ok(Some(w)) => w.account_number,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Wallet not found. Please create a wallet first",
            ));
        }
        Err(_) => {
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("DB error"))
        }
    };

    // Build items breakdown for metadata
    let mut items_breakdown = vec![serde_json::json!({
        "product_id": product_id,
        "product_name": main_product.product_name.clone(),
        "price": req.price,
        "quantity": req.quantity,
        "line_total": req.price * req.quantity as f64,
        "type": "main"
    })];

    if let Some(ref complimentary) = req.complimentary {
        for item in complimentary {
            let product = products_map.get(&item.product_id).unwrap();
            items_breakdown.push(serde_json::json!({
                "product_id": item.product_id,
                "product_name": product.product_name.clone(),
                "price": item.price,
                "quantity": item.quantity,
                "line_total": item.price * item.quantity as f64,
                "type": "complimentary"
            }));
        }
    }

    if let Some(ref extras) = req.extras {
        for item in extras {
            let product = products_map.get(&item.product_id).unwrap();
            items_breakdown.push(serde_json::json!({
                "product_id": item.product_id,
                "product_name": product.product_name.clone(),
                "price": item.price,
                "quantity": item.quantity,
                "line_total": item.price * item.quantity as f64,
                "type": "extra"
            }));
        }
    }

    // Initialize Paystack payment (amount in kobo)
    let amount_kobo = (req.total_amount * 100.0) as i64;

    // Get webhook URL from environment
    let webhook_url = std::env::var("PAYSTACK_WEBHOOK_URL")
        .ok()
        .or_else(|| std::env::var("WEBHOOK_URL").ok());

    // Initialize payment with product_id, items breakdown, address, and additional_note in metadata
    match crate::services::paystack::initialize_product_payment(
        email,
        amount_kobo,
        account_number,
        product_id,
        webhook_url,
        req.save_card,
        Some(serde_json::Value::Array(items_breakdown)),
        Some(req.address.clone()),
        req.additional_note.clone(),
    )
    .await
    {
        Ok(response) => {
            // Extract authorization_url from response
            let data = response.get("data").and_then(|d| d.as_object());
            let authorization_url = data
                .and_then(|d| d.get("authorization_url"))
                .and_then(|url| url.as_str())
                .unwrap_or("");

            let reference = data
                .and_then(|d| d.get("reference"))
                .and_then(|ref_val| ref_val.as_str())
                .unwrap_or("");

            // Store pending payment info in metadata or a separate table
            // For now, we'll handle it in the webhook

            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "authorization_url": authorization_url,
                    "reference": reference,
                    "amount": req.total_amount,
                    "product_id": product_id,
                    "message": "Redirect user to authorization_url to complete payment. Payment will be processed via webhook."
                }),
                "Payment initialized successfully. Redirect user to authorization_url to complete payment."
            ))
        }
        Err(e) => {
            eprintln!("Error initializing Paystack payment: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to initialize payment: {e}"
            )))
        }
    }
}

/// Fund wallet directly with card details (without redirect)
pub async fn fund_wallet_direct_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<FundWalletDirectRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract user_id from AuthenticatedUser extension
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Validate amount
    if req.amount <= 0 {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Amount must be greater than 0"));
    }

    // Fetch wallet
    let wallet = match sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(&**pool)
        .await
    {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Wallet not found. Please create a wallet first",
            ))
        }
        Err(e) => {
            eprintln!("DB error fetching wallet: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Fetch user to get email
    let user = match sqlx::query_as::<_, crate::models::auth::user::User>(
        "SELECT * FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&**pool)
    .await
    {
        Ok(Some(u)) => u,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("User not found"))
        }
        Err(e) => {
            eprintln!("DB error fetching user: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Use user's email
    let email = user
        .email
        .clone()
        .unwrap_or_else(|| format!("user_{}@kudicall.com", user_id));

    // Charge card directly
    match charge_card_directly(
        email.clone(),
        req.amount,
        req.card_number.clone(),
        req.cvv.clone(),
        req.expiry_month.clone(),
        req.expiry_year.clone(),
        wallet.account_number.clone(),
        req.pin.clone(),
    )
    .await
    {
        Ok(response) => {
            let status = response
                .get("data")
                .and_then(|d| d.get("status"))
                .and_then(|s| s.as_str())
                .unwrap_or("failed");

            // Extract reference for multi-step verification
            let reference = response
                .get("data")
                .and_then(|d| d.get("reference"))
                .and_then(|r| r.as_str())
                .unwrap_or("");

            // Handle different statuses
            match status {
                "success" => {
                    // Transaction successful, credit wallet immediately via webhook handling
                    HttpResponse::Ok().json(ApiResponse::success(
                        serde_json::json!({
                            "status": "success",
                            "message": "Payment successful. Wallet will be credited shortly.",
                            "reference": reference,
                            "amount": req.amount
                        }),
                        "Payment successful",
                    ))
                }
                "send_pin" => {
                    // PIN is required
                    HttpResponse::Ok().json(ApiResponse::success(
                        serde_json::json!({
                            "status": "send_pin",
                            "message": "Card PIN is required to complete payment",
                            "reference": reference
                        }),
                        "PIN required",
                    ))
                }
                "send_otp" => {
                    // OTP is required
                    HttpResponse::Ok().json(ApiResponse::success(
                        serde_json::json!({
                            "status": "send_otp",
                            "message": "OTP has been sent to your phone",
                            "reference": reference
                        }),
                        "OTP required",
                    ))
                }
                _ => {
                    // Other statuses (send_phone, send_birthday, open_url, etc.)
                    HttpResponse::Ok().json(ApiResponse::success(
                        serde_json::json!({
                            "status": status,
                            "message": format!("Additional information required: {}", status),
                            "reference": reference
                        }),
                        "Additional information required",
                    ))
                }
            }
        }
        Err(e) => {
            eprintln!("Error charging card: {e}");
            HttpResponse::InternalServerError().json(ApiResponse::<()>::error(&format!(
                "Failed to charge card: {e}"
            )))
        }
    }
}

#[derive(Deserialize)]
pub struct SubmitPinOrOtpRequest {
    pub reference: String,
    pub pin: Option<String>,
    pub otp: Option<String>,
}

/// Submit PIN or OTP to complete a charge
pub async fn submit_pin_or_otp_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<SubmitPinOrOtpRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    // Extract user_id
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let user_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Fetch wallet to verify user owns it
    let wallet = match sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(&**pool)
        .await
    {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("Wallet not found"))
        }
        Err(e) => {
            eprintln!("DB error: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Submit PIN or OTP
    let response = if let Some(pin) = &req.pin {
        submit_pin(req.reference.clone(), pin.clone()).await
    } else if let Some(otp) = &req.otp {
        submit_otp(req.reference.clone(), otp.clone()).await
    } else {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Either pin or otp is required"));
    };

    match response {
        Ok(resp) => {
            let status = resp
                .get("data")
                .and_then(|d| d.get("status"))
                .and_then(|s| s.as_str())
                .unwrap_or("failed");

            match status {
                "success" => HttpResponse::Ok().json(ApiResponse::success(
                    serde_json::json!({
                        "status": "success",
                        "message": "Payment successful. Wallet will be credited shortly.",
                        "amount": wallet.balance
                    }),
                    "Payment successful",
                )),
                "send_otp" => HttpResponse::Ok().json(ApiResponse::success(
                    serde_json::json!({
                        "status": "send_otp",
                        "message": "OTP has been sent to your phone",
                        "reference": req.reference
                    }),
                    "OTP required",
                )),
                _ => HttpResponse::Ok().json(ApiResponse::success(
                    serde_json::json!({
                        "status": status,
                        "message": format!("Additional information required: {}", status),
                        "reference": req.reference
                    }),
                    "Additional information required",
                )),
            }
        }
        Err(e) => {
            eprintln!("Error submitting PIN/OTP: {e}");
            HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error(&format!("Failed to submit: {e}")))
        }
    }
}


/// Combined endpoint: Checkout cart and pay in one step
/// POST /v1/wallets/cart/pay
#[derive(Debug, Deserialize)]
pub struct PayCartRequest {
    pub store_id: Uuid,
    pub transaction_pin: String,
}

pub async fn pay_cart_from_wallet_handler(
    pool: web::Data<PgPool>,
    redis: web::Data<RedisClient>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<PayCartRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_id = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Get config for auth service
    let config = match http_req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };

    // Verify transaction PIN first (fail fast)
    let auth_service = crate::services::auth_service::AuthService::new((**pool).clone(), config.clone());
    match auth_service
        .verify_transaction_pin(buyer_id, req.transaction_pin.clone())
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }

    // Step 1: Checkout cart (validate and create payment_request)
    let payment_request_id = match crate::services::cart_service::CartService::checkout_cart(
        &pool,
        buyer_id,
        req.store_id,
    )
    .await
    {
        Ok(id_str) => match Uuid::parse_str(&id_str) {
            Ok(uuid) => uuid,
            Err(e) => {
                return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                    &format!("Invalid payment request ID format: {e}"),
                ));
            }
        },
        Err(e) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error(&format!("Checkout failed: {e}")));
        }
    };

    // Step 2: Fetch the payment request
    let pr = match sqlx::query_as::<_, PaymentRequest>(
        "SELECT * FROM payment_requests WHERE id = $1 AND buyer_id = $2 AND status = 'pending'",
    )
    .bind(payment_request_id)
    .bind(buyer_id)
    .fetch_optional(pool.get_ref())
    .await
    {
        Ok(Some(pr)) => pr,
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error(
                "Payment request not found or already processed",
            ))
        }
        Err(e) => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error(&format!("DB error: {e}")))
        }
    };

    // Step 3: Execute payment
    let notification_service = NotificationService::new(
        (**pool).clone(),
        Arc::new(redis.get_ref().clone()),
        config.clone(),
    );

    match WalletService::execute_payment_request_approval(
        pool.get_ref(),
        &pr,
        wallet_event_service.get_ref(),
        &notification_service,
    )
    .await
    {
        Ok(()) => {
            // Fetch order details if created
            let order_id = match sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM orders WHERE payment_request_id = $1 ORDER BY created_at DESC LIMIT 1"
            )
            .bind(payment_request_id)
            .fetch_optional(pool.get_ref())
            .await
            {
                Ok(Some(id)) => Some(id),
                _ => None,
            };

            HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "transaction_id": payment_request_id.to_string(),
                    "payment_request_id": payment_request_id.to_string(),
                    "order_id": order_id.map(|id| id.to_string()),
                    "amount": pr.amount,
                    "store_id": req.store_id.to_string(),
                }),
                "Payment successful",
            ))
        }
        Err(e) => {
            let (status, msg) = match e {
                crate::errors::AppError::NotFoundError(m) => {
                    (actix_web::http::StatusCode::NOT_FOUND, m)
                }
                crate::errors::AppError::BadRequestError(m) => {
                    (actix_web::http::StatusCode::BAD_REQUEST, m)
                }
                _ => (
                    actix_web::http::StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to process payment".to_string(),
                ),
            };
            HttpResponse::build(status).json(ApiResponse::<()>::error(&msg))
        }
    }
}

/// Pay for product or service using polymorphic payment (client-side cart architecture)
pub async fn pay_item_polymorphic_handler(
    pool: web::Data<PgPool>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    req: web::Json<PolymorphicPaymentRequest>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let user = extensions.get::<AuthenticatedUser>();
    let buyer_uuid = match user {
        Some(u) => u.user_id,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("User not authenticated"));
        }
    };

    // Validate item_type
    if req.item_type != "product" && req.item_type != "service" {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
            "item_type must be 'product' or 'service'",
        ));
    }

    // Verify transaction PIN
    let config = match http_req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let auth_service = crate::services::auth_service::AuthService::new((**pool).clone(), config);
    match auth_service
        .verify_transaction_pin(buyer_uuid, req.transaction_pin.clone())
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return HttpResponse::BadRequest()
                .json(ApiResponse::<()>::error("Invalid transaction pin"));
        }
        Err(e) => {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Pin verification failed: {e}"
            )));
        }
    }

    // Get item details and validate price
    let (actual_price, store_id, vendor_id, item_name): (f64, Uuid, Uuid, String) = match req.item_type.as_str() {
        "product" => {
            // Product payment - use catalog price
            let product = match sqlx::query!(
                r#"
                SELECT p.id, p.product_name as name, p.price, p.store_id, s.owner_id as vendor_id
                FROM products p
                JOIN stores s ON p.store_id = s.id
                WHERE p.id = $1 AND p.status = 'Available'
                "#,
                req.item_id
            )
            .fetch_optional(pool.get_ref())
            .await
            {
                Ok(Some(p)) => p,
                Ok(None) => {
                    return HttpResponse::NotFound()
                        .json(ApiResponse::<()>::error("Product not found or unavailable"));
                }
                Err(e) => {
                    eprintln!("Error fetching product: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Database error"));
                }
            };

            // Convert Decimal to f64
            let price_f64 = product.price.to_string().parse::<f64>().unwrap_or(0.0);
            (price_f64, product.store_id, product.vendor_id, product.name)
        }
        "service" => {
            // Service payment - check pricing type
            let service = match sqlx::query!(
                r#"
                SELECT s.id, s.service_name as name, s.base_price, s.pricing_type, s.store_id, st.owner_id as vendor_id
                FROM services s
                JOIN stores st ON s.store_id = st.id
                WHERE s.id = $1 AND s.status = 'Available'
                "#,
                req.item_id
            )
            .fetch_optional(pool.get_ref())
            .await
            {
                Ok(Some(s)) => s,
                Ok(None) => {
                    return HttpResponse::NotFound()
                        .json(ApiResponse::<()>::error("Service not found or unavailable"));
                }
                Err(e) => {
                    eprintln!("Error fetching service: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Database error"));
                }
            };

            // Check pricing type
            match service.pricing_type.as_str() {
                "fixed_price" => {
                    // Fixed price service - use base_price as the fixed catalog price
                    let price_f64 = service.base_price
                        .map(|p| p.to_string().parse::<f64>().unwrap_or(0.0))
                        .unwrap_or(0.0);
                    (price_f64, service.store_id, service.vendor_id, service.name)
                }
                "hourly" | "range" => {
                    // Hourly/Range service - must have quote
                    let quote = match sqlx::query!(
                        r#"
                        SELECT final_price, service_id
                        FROM service_quotes
                        WHERE cart_item_id = $1 AND customer_id = $2 AND store_id = $3
                        ORDER BY updated_at DESC
                        LIMIT 1
                        "#,
                        req.item_id,
                        buyer_uuid,
                        service.store_id
                    )
                    .fetch_optional(pool.get_ref())
                    .await
                    {
                        Ok(Some(q)) => q,
                        Ok(None) => {
                            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                                "No quote found for this service. Please wait for vendor to provide a quote.",
                            ));
                        }
                        Err(e) => {
                            eprintln!("Error fetching service quote: {e}");
                            return HttpResponse::InternalServerError()
                                .json(ApiResponse::<()>::error("Database error"));
                        }
                    };

                    let price_f64 = quote.final_price.to_string().parse::<f64>().unwrap_or(0.0);
                    (price_f64, service.store_id, service.vendor_id, service.name)
                }
                _ => {
                    return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                        "Invalid service pricing type",
                    ));
                }
            }
        }
        _ => unreachable!(),
    };

    // Validate amount matches actual price
    let price_diff = (actual_price - req.amount).abs();
    if price_diff > 0.01 {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Amount mismatch. Expected: {:.2}, Provided: {:.2}",
            actual_price, req.amount
        )));
    }

    let quantity = req.quantity.unwrap_or(1).max(1);
    let total_amount = actual_price * quantity as f64;

    // Start database transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            eprintln!("Failed to start transaction: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Check buyer wallet balance
    let buyer_wallet = match sqlx::query!(
        "SELECT balance FROM wallets WHERE user_id = $1",
        buyer_uuid
    )
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(Some(w)) => w,
        Ok(None) => {
            return HttpResponse::NotFound()
                .json(ApiResponse::<()>::error("Buyer wallet not found"));
        }
        Err(e) => {
            eprintln!("Error fetching buyer wallet: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    if buyer_wallet.balance < total_amount {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
            "Insufficient wallet balance. Available: {:.2}, Required: {:.2}",
            buyer_wallet.balance, total_amount
        )));
    }

    // Deduct from buyer wallet
    if let Err(e) = sqlx::query!(
        "UPDATE wallets SET balance = balance - $1 WHERE user_id = $2",
        total_amount,
        buyer_uuid
    )
    .execute(&mut *tx)
    .await
    {
        eprintln!("Error deducting from buyer wallet: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to process payment"));
    }

    // Credit vendor wallet
    if let Err(e) = sqlx::query!(
        "UPDATE wallets SET balance = balance + $1 WHERE user_id = $2",
        total_amount,
        vendor_id
    )
    .execute(&mut *tx)
    .await
    {
        eprintln!("Error crediting vendor wallet: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to process payment"));
    }

    // Create order record
    let order_id = Uuid::new_v4();
    let order_data = CreateOrderFromPaymentData {
        buyer_id: buyer_uuid,
        store_id,
        store_name: "".to_string(), // We don't have store name here, could fetch if needed
        store_image: None,
        delivery_address: req.address.clone(),
        additional_notes: req.additional_note.clone(),
        total_amount,
        paystack_reference: None, // Wallet payment doesn't use Paystack
        items: vec![OrderItemData {
            product_id: if req.item_type == "product" { Some(req.item_id) } else { None },
            service_id: if req.item_type == "service" { Some(req.item_id) } else { None },
            product_name: item_name.clone(),
            price: actual_price,
            quantity,
            line_total: total_amount,
            item_type: "main".to_string(),
        }],
        escrow_release_type: None, // Immediate payment, no escrow
        escrow_release_date: None,
    };

    let order = match OrderService::create_order_from_payment(&mut tx, order_data).await {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error creating order: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to create order"));
        }
    };

    // Clean up quote if it's a service payment
    if req.item_type == "service" {
        let _ = sqlx::query!(
            "DELETE FROM service_quotes WHERE cart_item_id = $1 AND customer_id = $2 AND store_id = $3",
            req.item_id,
            buyer_uuid,
            store_id
        )
        .execute(&mut *tx)
        .await;

        log::info!(
            "Deleted service quote for cart_item_id: {} after successful payment",
            req.item_id
        );
    }

    // Commit transaction
    if let Err(e) = tx.commit().await {
        eprintln!("Failed to commit transaction: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to complete payment"));
    }

    // Send wallet events (optional, ignore errors)
    // Note: Adjust this based on your WalletEventService API
    // let _ = wallet_event_service.get_ref()
    //     .send_payment_notification(buyer_uuid, total_amount, &item_name, &transaction_ref)
    //     .await;

    let response = PolymorphicPaymentResponse {
        success: true,
        transaction_id: order.id.to_string(),
        order_id: Some(order.id.to_string()),
        amount: format!("{:.2}", total_amount),
        item_type: req.item_type.clone(),
        message: format!("Payment for {} successful", item_name),
    };

    HttpResponse::Ok().json(ApiResponse::success(response, "Payment successful"))
}

// src/services/wallet_service.rs
use crate::errors::AppError;
use crate::models::store::notification::NotificationCreateRequest;
use crate::models::wallet::{PaymentRequest, Wallet};
use crate::services::paystack;
use crate::services::monnify::MonnifyService;
use crate::config::Config;
use crate::services::wallet_event_service::WalletEventService;
use crate::services::NotificationService;
use serde_json::json;
use sqlx::{PgPool, Row};
use std::sync::Arc;
use uuid::Uuid;

pub struct WalletService;

impl WalletService {
    pub async fn create_wallet_with_id(
        pool: &PgPool,
        user_id: Uuid,
        id_type: String,
        id_number: String,
        date_of_birth: String,
        config: &Config,
    ) -> Result<Wallet, anyhow::Error> {
        // Fetch user info
        let total_users = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users").fetch_one(pool).await.unwrap_or(-1);
        log::info!("[WalletService] DEBUG: Total users in DB: {}. Attempting to fetch user from DB with ID: '{}'", total_users, user_id);
        let user = match sqlx::query_as::<_, crate::models::auth::user::User>(
            "SELECT * FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_one(pool)
        .await {
            Ok(u) => u,
            Err(e) => {
                log::error!("[WalletService] Failed to fetch user {}: {}", user_id, e);
                return Err(anyhow::anyhow!("User record not found in database: {}. Please log out and log in again.", e));
            }
        };

        let wallet_provider = std::env::var("WALLET_PROVIDER").unwrap_or_else(|_| "monnify".to_string());
        log::info!("[WalletService] Provider resolved to: '{}'", wallet_provider);

        let (account_number, bank_name, account_name, account_reference) = if wallet_provider.trim().to_lowercase() == "monnify" {
            let email = user.email.clone().unwrap_or_else(|| format!("{}@kudicall.app", user_id));
            let first_name = user.first_name.clone().unwrap_or_else(|| "User".to_string());
            let last_name = user.last_name.clone().unwrap_or_else(|| user_id.to_string());

            let monnify_service = MonnifyService::new(config.monnify.clone());

            // For Monnify, the reference must be unique per wallet
            let reference = format!("WAL_{}_{}", user_id, chrono::Utc::now().timestamp());
            let name = format!("KudiCall-{}", first_name);

            let monnify_wallet_result = monnify_service.create_wallet(
                reference.clone(), // Clone reference for use in tuple
                name,
                format!("{} {}", first_name, last_name),
                email.clone(),
                id_number.clone(),
                id_type.clone(),
            ).await;

            let (monnify_wallet, recovered_reference) = match monnify_wallet_result {
                Ok(w) => (w, reference),
                Err(e) if e.to_string().contains("You cannot reserve more than 1 account(s) for a customer") => {
                    println!("TRACE: Duplicate detected. Starting recovery flow...");
                    log::info!("[WalletService] Customer already has a reserved account on Monnify. Attempting to recover details for email: {}", email);
                    println!("TRACE: Calling get_customer_reserved_accounts for email: {}", email);
                    let accounts = monnify_service.get_customer_reserved_accounts(&email).await?;
                    println!("TRACE: Accounts received. Count: {}", accounts.len());
                    let existing_wallet = accounts.first().ok_or_else(|| {
                        println!("TRACE: Error: Monnify said account exists, but none were found.");
                        anyhow::anyhow!("Monnify said account exists, but none were found for email: {}", email)
                    })?;
                    
                    let details = existing_wallet.top_up_account_details.as_ref().ok_or_else(|| {
                        anyhow::anyhow!("No bank account details found in existing Monnify wallet")
                    })?;

                    (
                        crate::services::monnify::AccountDetails {
                            bank_code: details.bank_code.clone(),
                            bank_name: details.bank_name.clone(),
                            account_number: details.account_number.clone(),
                            account_name: Some(details.account_name.clone()),
                        },
                        existing_wallet.wallet_reference.clone()
                    )
                }
                Err(e) => return Err(e),
            };

            (
                monnify_wallet.account_number, 
                monnify_wallet.bank_name, 
                monnify_wallet.account_name,
                Some(recovered_reference)
            )
        } else {
            // Paystack path: requires email, first_name, last_name
            let email = user.email.clone().ok_or_else(|| {
                anyhow::anyhow!("User email is required for Paystack account creation")
            })?;
            let first_name = user.first_name.clone().ok_or_else(|| {
                anyhow::anyhow!("User first_name is required for Paystack account creation")
            })?;
            let last_name = user.last_name.clone().ok_or_else(|| {
                anyhow::anyhow!("User last_name is required for Paystack account creation")
            })?;
            let phone_number = user.phone_number.clone();

            // Call Paystack to create a dedicated account
            let account = paystack::create_dedicated_account(email, first_name, last_name, phone_number).await?;
            (account.account_number, account.bank.name, Some(account.account_name), None)
        };

        // Insert wallet into DB with id_type and id_number
        log::info!("[WalletService] Inserting wallet for user_id: {}", user_id);
        let wallet = match sqlx::query_as::<_, Wallet>(
            r#"
            INSERT INTO wallets (user_id, account_number, bank_name, account_name, id_type, id_number, account_reference)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING *
            "#
        )
        .bind(user_id)
        .bind(account_number)
        .bind(bank_name)
        .bind(account_name)
        .bind(id_type)
        .bind(id_number)
        .bind(account_reference)
        .fetch_one(pool)
        .await {
            Ok(w) => w,
            Err(e) => {
                log::error!("[WalletService] Failed to insert wallet for user {}: {}", user_id, e);
                return Err(anyhow::anyhow!("Failed to save wallet to database: {}", e));
            }
        };

        Ok(wallet)
    }

    /// Returns the wallet for the given user or error if not found.
    pub async fn get_wallet_by_user_id(pool: &PgPool, user_id: Uuid) -> Result<Wallet, AppError> {
        let wallet = sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;
        wallet.ok_or_else(|| AppError::NotFoundError("Wallet not found".to_string()))
    }

    pub async fn sync_wallet_with_monnify(
        pool: &PgPool,
        user_id: Uuid,
        config: &Config,
    ) -> Result<Wallet, anyhow::Error> {
        let mut wallet = Self::get_wallet_by_user_id(pool, user_id).await
            .map_err(|e| anyhow::anyhow!("Failed to fetch wallet: {}", e))?;

        let monnify_service = MonnifyService::new(config.monnify.clone());

        // If reference is missing, attempt to recover it from Monnify using user email
        if wallet.account_reference.is_none() || wallet.account_reference.as_ref().unwrap().is_empty() {
            log::info!("[WalletService] account_reference missing for user {}. Attempting recovery...", user_id);
            
            // Fetch user email
            let email = sqlx::query_scalar::<_, Option<String>>("SELECT email FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(pool)
                .await?
                .ok_or_else(|| anyhow::anyhow!("User email not found. Cannot recover Monnify reference."))?;

            let accounts = monnify_service.get_customer_reserved_accounts(&email).await?;
            let existing = accounts.first().ok_or_else(|| {
                anyhow::anyhow!("No existing Monnify accounts found for email {}. Please create a wallet first.", email)
            })?;

            log::info!("[WalletService] Recovered reference {} for user {}", existing.wallet_reference, user_id);
            
            // Update DB with recovered reference
            wallet = sqlx::query_as::<_, Wallet>(
                "UPDATE wallets SET account_reference = $1, updated_at = NOW() WHERE id = $2 RETURNING *"
            )
            .bind(&existing.wallet_reference)
            .bind(wallet.id)
            .fetch_one(pool)
            .await?;
        }

        let reference = wallet.account_reference.as_ref().unwrap();
        let details = monnify_service.get_reserved_account_details(reference).await?;

        // Use the first account returned
        let account = details.accounts.first()
            .ok_or_else(|| anyhow::anyhow!("No bank accounts returned by Monnify for this reference"))?;

        // Update wallet in DB with latest info from Monnify
        let updated_wallet = sqlx::query_as::<_, Wallet>(
            r#"
            UPDATE wallets 
            SET account_number = $1, bank_name = $2, account_name = $3, updated_at = NOW()
            WHERE id = $4
            RETURNING *
            "#
        )
        .bind(&account.account_number)
        .bind(&account.bank_name)
        .bind(&account.account_name)
        .bind(wallet.id)
        .fetch_one(pool)
        .await?;

        Ok(updated_wallet)
    }

    /// Executes the transfer for an approved payment request: debit buyer, credit seller,
    /// record wallet_transactions, update payment_requests status, broadcast balance updates.
    /// Caller must have already verified the buyer's PIN.
    pub async fn execute_payment_request_approval(
        pool: &PgPool,
        pr: &PaymentRequest,
        wallet_event_service: &Arc<WalletEventService>,
        notification_service: &NotificationService,
    ) -> Result<(), AppError> {
        let mut tx = pool
            .begin()
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let mut buyer_wallet =
            sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
                .bind(pr.buyer_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| AppError::DatabaseError(e.to_string()))?
                .ok_or_else(|| AppError::NotFoundError("Buyer wallet not found".to_string()))?;

        let mut seller_wallet =
            sqlx::query_as::<_, Wallet>("SELECT * FROM wallets WHERE user_id = $1 FOR UPDATE")
                .bind(pr.seller_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| AppError::DatabaseError(e.to_string()))?
                .ok_or_else(|| AppError::NotFoundError("Seller wallet not found".to_string()))?;

        if buyer_wallet.balance < pr.amount {
            return Err(AppError::BadRequestError(
                "Insufficient balance".to_string(),
            ));
        }

        buyer_wallet.balance -= pr.amount;
        sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
            .bind(&buyer_wallet.balance)
            .bind(&buyer_wallet.id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        seller_wallet.balance += pr.amount;
        sqlx::query("UPDATE wallets SET balance = $1 WHERE id = $2")
            .bind(&seller_wallet.balance)
            .bind(&seller_wallet.id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let buyer_tx_result = sqlx::query(
            "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(&buyer_wallet.user_id)
        .bind("debit")
        .bind(&pr.amount)
        .bind("success")
        .bind("")
        .bind(&pr.metadata)
        .bind("wallet_balance")
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let _seller_tx = sqlx::query(
            "INSERT INTO wallet_transactions (user_id, type, amount, status, reference, metadata, source) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(&seller_wallet.user_id)
        .bind("credit")
        .bind(&pr.amount)
        .bind("success")
        .bind("")
        .bind(&pr.metadata)
        .bind("wallet_balance")
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        sqlx::query(
            "UPDATE payment_requests SET status = 'approved', updated_at = NOW() WHERE id = $1",
        )
        .bind(pr.id)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let buyer_tx_id: Uuid = buyer_tx_result.get("id");
        wallet_event_service
            .broadcast_transfer(
                &buyer_wallet.user_id.to_string(),
                &seller_wallet.user_id.to_string(),
                buyer_wallet.balance,
                seller_wallet.balance,
                pr.amount,
                &buyer_tx_id.to_string(),
            )
            .await;

        // --- Persistent Notifications ---

        // Fetch sender and receiver names for user-friendly notifications
        let sender_name = sqlx::query_scalar::<_, Option<String>>(
            "SELECT COALESCE(first_name || ' ' || last_name, phone_number) FROM users WHERE id = $1"
        )
        .bind(pr.buyer_id)
        .fetch_one(pool)
        .await
        .unwrap_or(None)
        .unwrap_or_else(|| "User".to_string());

        let receiver_name = sqlx::query_scalar::<_, Option<String>>(
            "SELECT COALESCE(first_name || ' ' || last_name, phone_number) FROM users WHERE id = $1"
        )
        .bind(pr.seller_id)
        .fetch_one(pool)
        .await
        .unwrap_or(None)
        .unwrap_or_else(|| "Vendor".to_string());

        // 1. Notify Sender (Buyer)
        let sender_notif = NotificationCreateRequest {
            user_id: pr.buyer_id,
            store_id: None,
            notification_type: "WALLET_TRANSFER_SENT".to_string(),
            title: "Transfer Sent".to_string(),
            message: format!("You sent ₦{:.2} to {}", pr.amount, receiver_name),
            metadata: Some(json!({
                "transaction_id": buyer_tx_id,
                "amount": pr.amount,
                "recipient_name": receiver_name
            })),
        };
        let _ = notification_service.create_notification(sender_notif).await;

        // 2. Notify Receiver (Seller)
        let receiver_notif = NotificationCreateRequest {
            user_id: pr.seller_id,
            store_id: None,
            notification_type: "WALLET_TRANSFER_RECEIVED".to_string(),
            title: "Transfer Received".to_string(),
            message: format!("You received ₦{:.2} from {}", pr.amount, sender_name),
            metadata: Some(json!({
                "transaction_id": buyer_tx_id, // Using same tx ID for reference
                "amount": pr.amount,
                "sender_name": sender_name
            })),
        };
        let _ = notification_service
            .create_notification(receiver_notif)
            .await;

        Ok(())
    }
}

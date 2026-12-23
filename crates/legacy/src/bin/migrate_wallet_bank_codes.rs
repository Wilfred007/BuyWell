use anyhow::Result;
use dotenv::dotenv;
use kudicall_backend::db::establish_connection_pool;
use kudicall_backend::services::paystack::create_dedicated_account;
use std::env;
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<()> {
    // Load .env so DATABASE_URL is available
    dotenv().ok();

    // Connect to the database using DATABASE_URL only (no need for full Config/REDIS_URL, etc.)
    let database_url =
        env::var("DATABASE_URL").expect("DATABASE_URL must be set for migration script");
    let pool = establish_connection_pool(&database_url).await?;

    // Fetch wallets that don't have a bank_code yet
    // Join with users so we have enough info to create a Paystack customer + DVA
    let rows = sqlx::query!(
        r#"
        SELECT
            w.id          AS wallet_id,
            w.user_id     AS user_id,
            u.first_name  AS first_name,
            u.last_name   AS last_name,
            u.phone_number AS phone_number,
            u.email       AS email
        FROM wallets w
        JOIN users u ON u.id = w.user_id
        WHERE w.bank_code IS NULL OR w.bank_code = ''
        "#
    )
    .fetch_all(&pool)
    .await?;

    if rows.is_empty() {
        println!("No wallets without bank_code found. Nothing to migrate.");
        return Ok(());
    }

    println!(
        "Found {} wallet(s) without bank_code. Starting migration...",
        rows.len()
    );

    for row in rows {
        let wallet_id: Uuid = row.wallet_id;
        let user_id: Uuid = row.user_id;

        let phone_number = row.phone_number;
        // Fallbacks for optional fields
        let first_name = row.first_name.unwrap_or_else(|| "User".to_string());
        let last_name = row.last_name.unwrap_or_default();
        let email = row
            .email
            .unwrap_or_else(|| format!("user_{}@kudicall.test", user_id));

        println!(
            "Migrating wallet {} for user {} (email={}, phone={})",
            wallet_id, user_id, email, phone_number
        );

        // create_dedicated_account handles:
        // - creating / updating Paystack customer
        // - creating a dedicated virtual account (DVA)
        let dva = match create_dedicated_account(
            email.clone(),
            first_name.clone(),
            last_name.clone(),
            phone_number.clone(),
        )
        .await
        {
            Ok(data) => data,
            Err(e) => {
                eprintln!(
                    "Failed to create dedicated account for wallet {} (user {}): {}",
                    wallet_id, user_id, e
                );
                continue;
            }
        };

        // Extract bank info and account number from the DVA response
        let account_number = dva.account_number;
        let bank_name = dva.bank.name;
        // In test mode (preferred_bank = "test-bank"), Paystack sometimes doesn't include a numeric bank code.
        // For those cases, fall back to the bank slug (e.g. "test-bank") so we still have a stable identifier.
        let bank_code = dva
            .bank
            .code
            .or_else(|| dva.bank.slug.clone())
            .unwrap_or_else(|| "test-bank".to_string());

        // Update the wallet row with real Paystack DVA details
        if let Err(e) = sqlx::query!(
            r#"
            UPDATE wallets
            SET account_number = $1,
                bank_name      = $2,
                bank_code      = $3
            WHERE id = $4
            "#,
            account_number,
            bank_name,
            bank_code,
            wallet_id
        )
        .execute(&pool)
        .await
        {
            eprintln!(
                "Failed to update wallet {} with DVA details for user {}: {}",
                wallet_id, user_id, e
            );
        } else {
            println!(
                "Successfully updated wallet {} with DVA account_number and bank_code",
                wallet_id
            );
        }
    }

    println!("Wallet bank_code migration complete.");
    Ok(())
}

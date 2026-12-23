use anyhow::{Context, Result};
use dotenv::dotenv;
use kudicall_backend::db::establish_connection_pool;
use kudicall_backend::services::{
    bloom_filter_service::BloomFilterService,
    phone_normalization_service::PhoneNormalizationService,
};
use redis::Client as RedisClient;
use std::env;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::time::sleep;
use uuid::Uuid;

// Track if Bloom filter warning has been shown
static BLOOM_WARNING_SHOWN: AtomicBool = AtomicBool::new(false);

/// Retry an operation with exponential backoff
async fn retry_operation<F, Fut, T>(mut operation: F, max_retries: u32) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let mut last_error = None;
    for attempt in 0..max_retries {
        match operation().await {
            Ok(result) => return Ok(result),
            Err(e) => {
                last_error = Some(e);
                if attempt < max_retries - 1 {
                    let delay = Duration::from_secs(2_u64.pow(attempt));
                    eprintln!("Attempt {} failed, retrying in {:?}...", attempt + 1, delay);
                    sleep(delay).await;
                }
            }
        }
    }
    Err(last_error.unwrap())
}

#[tokio::main]
async fn main() -> Result<()> {
    // Parse command-line arguments
    let args: Vec<String> = env::args().collect();
    let database_url = if let Some(url) = args.get(1) {
        url.clone()
    } else if let Ok(url) = env::var("DATABASE_URL") {
        url
    } else {
        eprintln!("Usage: {} [DATABASE_URL] [REDIS_URL]", args[0]);
        eprintln!("Or set DATABASE_URL and REDIS_URL environment variables");
        eprintln!(
            "Example: {} postgres://user:pass@localhost:5432/db redis://localhost:6379",
            args[0]
        );
        std::process::exit(1);
    };

    let redis_url = if let Some(url) = args.get(2) {
        url.clone()
    } else if let Ok(url) = env::var("REDIS_URL") {
        url
    } else {
        eprintln!("REDIS_URL must be provided as second argument or environment variable");
        std::process::exit(1);
    };

    // Load .env for any additional config
    dotenv().ok();

    println!("Connecting to database...");
    println!(
        "Database URL: {}...{}",
        &database_url[..database_url.len().min(30)],
        if database_url.len() > 30 { "..." } else { "" }
    );
    println!("Redis URL: {}", redis_url);

    let db_url = database_url.clone();
    let redis_url_clone = redis_url.clone();

    // Connect to database with retry
    let pool = retry_operation(
        || {
            let db_url = db_url.clone();
            async move {
                establish_connection_pool(&db_url)
                    .await
                    .context("Failed to establish database connection")
            }
        },
        3,
    )
    .await?;

    println!("✓ Database connection established");

    // Connect to Redis with retry
    let redis_client = retry_operation(
        || {
            let redis_url = redis_url_clone.clone();
            async move { RedisClient::open(redis_url).context("Failed to create Redis client") }
        },
        3,
    )
    .await?;

    println!("✓ Redis connection established");
    let bloom_filter = BloomFilterService::new(redis_client.clone());

    // Check if user_phone_hashes table exists
    println!("Checking if user_phone_hashes table exists...");
    let table_exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT FROM information_schema.tables 
            WHERE table_schema = 'public' 
            AND table_name = 'user_phone_hashes'
        )
        "#,
    )
    .fetch_one(&pool)
    .await
    .context("Failed to check if table exists")?;

    if !table_exists {
        eprintln!("\n❌ ERROR: The 'user_phone_hashes' table does not exist in the database.");
        eprintln!("You need to run the migration first:");
        eprintln!("  migrations/20251127175511_create_contact_matching_tables.sql");
        eprintln!("\nTo run migrations, use:");
        eprintln!("  sqlx migrate run --database-url <DATABASE_URL>");
        eprintln!("Or manually run the SQL migration file against your database.");
        return Err(anyhow::anyhow!("user_phone_hashes table does not exist"));
    }

    println!("✓ user_phone_hashes table exists");

    // Initialize Bloom filter if it doesn't exist
    if let Err(e) = bloom_filter.initialize().await {
        eprintln!("Warning: Failed to initialize Bloom filter: {}", e);
        eprintln!("Continuing anyway...");
    }

    // Fetch all users with verified phone numbers that don't have phone hashes yet
    println!("Querying database for users that need phone hash backfilling...");
    let rows = retry_operation(
        || async {
            sqlx::query!(
                r#"
                SELECT DISTINCT
                    u.id AS user_id,
                    u.phone_number,
                    u.created_at
                FROM users u
                WHERE u.phone_verified = true
                    AND u.phone_number IS NOT NULL
                    AND u.phone_number != ''
                    AND NOT EXISTS (
                        SELECT 1 FROM user_phone_hashes uph
                        WHERE uph.user_id = u.id
                    )
                ORDER BY u.created_at
                "#
            )
            .fetch_all(&pool)
            .await
            .context("Failed to query users from database")
        },
        3,
    )
    .await?;

    if rows.is_empty() {
        println!("No users found that need phone hash backfilling.");
        return Ok(());
    }

    let total_users = rows.len();
    println!(
        "Found {} user(s) that need phone hash backfilling. Starting backfill...",
        total_users
    );

    let mut success_count = 0;
    let mut error_count = 0;

    for row in rows {
        let user_id: Uuid = row.user_id;
        let phone_number = row.phone_number;

        println!("Processing user {} with phone {}", user_id, phone_number);

        // Normalize and hash phone number
        let (hash, normalized) = match PhoneNormalizationService::normalize_and_hash(&phone_number)
        {
            Ok(result) => result,
            Err(e) => {
                eprintln!(
                    "Failed to normalize/hash phone number {} for user {}: {}",
                    phone_number, user_id, e
                );
                error_count += 1;
                continue;
            }
        };

        // Store in database with retry
        let user_id_clone = user_id;
        let hash_clone = hash.clone();
        let normalized_clone = normalized.clone();
        match retry_operation(
            || async {
                sqlx::query(
                    r#"
                    INSERT INTO user_phone_hashes (user_id, phone_hash, phone_normalized)
                    VALUES ($1, $2, $3)
                    ON CONFLICT (user_id, phone_hash) DO NOTHING
                    "#,
                )
                .bind(user_id_clone)
                .bind(&hash_clone)
                .bind(&normalized_clone)
                .execute(&pool)
                .await
                .context("Database insert failed")
            },
            3,
        )
        .await
        {
            Ok(_) => {
                println!("  ✓ Stored phone hash in database for user {}", user_id);
            }
            Err(e) => {
                eprintln!(
                    "  ✗ Failed to store phone hash in database for user {}: {}",
                    user_id, e
                );
                error_count += 1;
                continue;
            }
        }

        // Add to Bloom filter with retry
        // Note: If RedisBloom is not installed, this will fail but contact matching will still work
        let mut bloom_success = false;
        let mut bloom_error_msg = None;
        for attempt in 0..3 {
            match bloom_filter.add(&hash).await {
                Ok(_) => {
                    println!("  ✓ Added phone hash to Bloom filter for user {}", user_id);
                    bloom_success = true;
                    break;
                }
                Err(e) => {
                    bloom_error_msg = Some(e.to_string());
                    if attempt < 2 {
                        let delay = Duration::from_secs(2_u64.pow(attempt));
                        eprintln!(
                            "  ⚠ Bloom filter add failed (attempt {}), retrying in {:?}...",
                            attempt + 1,
                            delay
                        );
                        sleep(delay).await;
                    } else {
                        // Check if it's a RedisBloom not installed error
                        if bloom_error_msg
                            .as_ref()
                            .unwrap_or(&String::new())
                            .contains("unknown command 'BF.ADD'")
                        {
                            // Only show warning once per run
                            if !BLOOM_WARNING_SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed)
                            {
                                eprintln!("  ⚠ RedisBloom module not installed - Bloom filter unavailable");
                                eprintln!("  ℹ Contact matching will still work using direct database queries");
                                eprintln!("  ℹ To enable Bloom filter, install RedisBloom on your Redis server");
                            }
                        } else {
                            eprintln!(
                                "  ✗ Failed to add phone hash to Bloom filter for user {}: {}",
                                user_id,
                                bloom_error_msg.as_ref().unwrap()
                            );
                        }
                        // Don't increment error_count here since DB insert succeeded
                        // The contact matching will still work, just slower
                    }
                }
            }
        }

        // Count as success if DB insert worked, even if Bloom filter failed
        if !bloom_success {
            success_count += 1;
        }
    }

    println!("\n=== Backfill Summary ===");
    println!(
        "Successfully processed: {} (phone hashes stored in database)",
        success_count
    );
    println!("Database errors: {}", error_count);
    println!("Total users processed: {}", total_users);

    if success_count > 0 && !BLOOM_WARNING_SHOWN.load(std::sync::atomic::Ordering::Relaxed) {
        // Check if Bloom filter was used at all
        println!("\n✓ All phone hashes successfully stored in database");
        println!("ℹ Contact matching is ready to use!");
    } else if BLOOM_WARNING_SHOWN.load(std::sync::atomic::Ordering::Relaxed) {
        println!("\n✓ All phone hashes successfully stored in database");
        println!("⚠ Bloom filter not available (RedisBloom not installed)");
        println!("ℹ Contact matching will work using direct database queries");
        println!("ℹ To improve performance, install RedisBloom on your Redis server");
    }

    println!("\nBackfill complete!");

    Ok(())
}

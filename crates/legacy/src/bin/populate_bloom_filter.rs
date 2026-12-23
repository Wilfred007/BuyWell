use anyhow::{Context, Result};
use dotenv::dotenv;
use kudicall_backend::db::establish_connection_pool;
use kudicall_backend::services::bloom_filter_service::BloomFilterService;
use redis::Client as RedisClient;
use std::env;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::time::sleep;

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

    let database_url = database_url.as_str();
    let redis_url = redis_url.as_str();

    // Connect to database with retry
    let pool = retry_operation(
        || async {
            establish_connection_pool(database_url)
                .await
                .context("Failed to establish database connection")
        },
        3,
    )
    .await?;

    println!("✓ Database connection established");

    // Connect to Redis with retry
    let redis_client = retry_operation(
        || async { RedisClient::open(redis_url).context("Failed to create Redis client") },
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

    // Fetch all existing phone hashes from database
    println!("Querying database for existing phone hashes...");
    let rows = retry_operation(
        || async {
            sqlx::query!(
                r#"
                SELECT DISTINCT phone_hash, created_at
                FROM user_phone_hashes
                ORDER BY created_at
                "#
            )
            .fetch_all(&pool)
            .await
            .context("Failed to query phone hashes from database")
        },
        3,
    )
    .await?;

    if rows.is_empty() {
        println!("No phone hashes found in database.");
        return Ok(());
    }

    println!(
        "Found {} phone hash(es) in database. Populating Bloom filter...",
        rows.len()
    );

    let mut success_count = 0;
    let mut error_count = 0;

    // Add all hashes to Bloom filter in batch
    let hashes: Vec<String> = rows.into_iter().map(|r| r.phone_hash).collect();

    // Try batch add with retry
    let mut batch_success = false;
    let mut is_redisbloom_missing = false;

    for attempt in 0..3 {
        match bloom_filter.add_batch(&hashes).await {
            Ok(_) => {
                success_count = hashes.len();
                println!(
                    "✓ Successfully added all {} hashes to Bloom filter",
                    success_count
                );
                batch_success = true;
                break;
            }
            Err(e) => {
                if attempt < 2 {
                    let delay = Duration::from_secs(2_u64.pow(attempt));
                    eprintln!(
                        "Batch add failed (attempt {}), retrying in {:?}...",
                        attempt + 1,
                        delay
                    );
                    sleep(delay).await;
                } else {
                    let error_msg = e.to_string();
                    // Check if RedisBloom is missing
                    if error_msg.contains("unknown command 'BF.MADD'")
                        || error_msg.contains("Protocol error")
                    {
                        is_redisbloom_missing = true;
                        if !BLOOM_WARNING_SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
                            eprintln!(
                                "\n⚠ RedisBloom module is not installed on your Redis server"
                            );
                            eprintln!(
                                "ℹ Contact matching will still work using direct database queries"
                            );
                            eprintln!("ℹ To enable Bloom filter for better performance:");
                            eprintln!(
                                "   - Use redis/redis-stack-server image (includes RedisBloom)"
                            );
                            eprintln!("   - Or install RedisBloom module on your Redis server");
                        }
                        break; // Don't try individual adds if module is missing
                    }

                    eprintln!("✗ Failed to add hashes to Bloom filter in batch: {}", e);
                    eprintln!("Attempting to add hashes one by one...");

                    // Fallback: try adding one by one with retry
                    for hash in &hashes {
                        let mut added = false;
                        for retry_attempt in 0..3 {
                            match bloom_filter.add(hash).await {
                                Ok(_) => {
                                    success_count += 1;
                                    added = true;
                                    if success_count % 10 == 0 || success_count == 1 {
                                        println!("  ✓ Added {} hashes so far...", success_count);
                                    }
                                    break;
                                }
                                Err(e) => {
                                    let err_msg = e.to_string();
                                    if err_msg.contains("unknown command 'BF.ADD'") {
                                        is_redisbloom_missing = true;
                                        if !BLOOM_WARNING_SHOWN
                                            .swap(true, std::sync::atomic::Ordering::Relaxed)
                                        {
                                            eprintln!("\n⚠ RedisBloom module is not installed on your Redis server");
                                            eprintln!("ℹ Contact matching will still work using direct database queries");
                                            eprintln!(
                                                "ℹ To enable Bloom filter for better performance:"
                                            );
                                            eprintln!("   - Use redis/redis-stack-server image (includes RedisBloom)");
                                            eprintln!("   - Or install RedisBloom module on your Redis server");
                                        }
                                        break; // Stop trying if module is missing
                                    }
                                    if retry_attempt < 2 {
                                        let delay = Duration::from_secs(1);
                                        sleep(delay).await;
                                    } else {
                                        eprintln!("  ✗ Failed to add hash {}: {}", &hash[..16], e);
                                        error_count += 1;
                                    }
                                }
                            }
                        }
                        if is_redisbloom_missing {
                            break; // Exit loop if module is missing
                        }
                    }
                }
            }
        }
    }

    println!("\n=== Summary ===");
    if is_redisbloom_missing {
        println!("⚠ RedisBloom not available - Bloom filter population skipped");
        println!(
            "✓ All {} phone hashes are stored in the database",
            hashes.len()
        );
        println!("ℹ Contact matching will work using direct database queries");
    } else {
        println!("Successfully added: {}", success_count);
        println!("Errors: {}", error_count);
        println!("Total hashes: {}", hashes.len());
    }
    println!("\nBloom filter population complete!");

    Ok(())
}

// Emergency schema fixer - runs the migration SQL directly
// Usage: cargo run --bin fix_schema

use sqlx::postgres::PgPoolOptions;
use std::env;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("🔧 Emergency Schema Fixer");
    println!("========================\n");

    // Get database URL from environment
    let database_url = env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set");

    println!("Connecting to database...");
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await?;

    println!("✅ Connected to database\n");

    // Check current schema
    println!("📋 Checking current schema...");
    let check_column: Option<(String,)> = sqlx::query_as(
        "SELECT column_name FROM information_schema.columns 
         WHERE table_name = 'user_devices' AND column_name = 'device_identifier'"
    )
    .fetch_optional(&pool)
    .await?;

    if check_column.is_some() {
        println!("✅ device_identifier column already exists");
    } else {
        println!("❌ device_identifier column is MISSING");
        println!("🔨 Adding device_identifier column...");
        
        sqlx::query("ALTER TABLE user_devices ADD COLUMN IF NOT EXISTS device_identifier TEXT")
            .execute(&pool)
            .await?;
        
        println!("✅ Added device_identifier column");
    }

    // Backfill existing rows
    println!("\n🔄 Backfilling device_identifier from voip_token...");
    let result = sqlx::query(
        "UPDATE user_devices 
         SET device_identifier = voip_token 
         WHERE device_identifier IS NULL AND voip_token IS NOT NULL"
    )
    .execute(&pool)
    .await?;
    
    println!("✅ Backfilled {} rows", result.rows_affected());

    // Check primary key
    println!("\n🔍 Checking primary key...");
    let pk_count: Option<(i64,)> = sqlx::query_as(
        "SELECT COUNT(*) FROM information_schema.key_column_usage
         WHERE table_name = 'user_devices' AND constraint_name = 'user_devices_pkey'"
    )
    .fetch_optional(&pool)
    .await?;

    let needs_pk_update = match pk_count {
        Some((1,)) => {
            println!("❌ Old single-column primary key detected");
            true
        }
        Some((2,)) => {
            println!("✅ Composite primary key already exists");
            false
        }
        None => {
            println!("❌ No primary key found");
            true
        }
        _ => {
            println!("⚠️  Unexpected primary key structure");
            false
        }
    };

    if needs_pk_update {
        println!("🔨 Dropping old primary key...");
        sqlx::query("ALTER TABLE user_devices DROP CONSTRAINT IF EXISTS user_devices_pkey")
            .execute(&pool)
            .await?;
        println!("✅ Dropped old primary key");

        println!("🔨 Creating composite primary key...");
        sqlx::query("ALTER TABLE user_devices ADD PRIMARY KEY (user_id, device_identifier)")
            .execute(&pool)
            .await?;
        println!("✅ Created composite primary key");
    }

    // Create indexes
    println!("\n🔨 Creating indexes...");
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_user_devices_user_id ON user_devices(user_id)")
        .execute(&pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_user_devices_updated_at ON user_devices(updated_at)")
        .execute(&pool)
        .await?;
    println!("✅ Indexes created");

    // Verify final schema
    println!("\n📋 Final verification...");
    let columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT column_name, data_type, is_nullable 
         FROM information_schema.columns 
         WHERE table_name = 'user_devices' 
         ORDER BY ordinal_position"
    )
    .fetch_all(&pool)
    .await?;

    println!("\nuser_devices table columns:");
    for (name, dtype, nullable) in columns {
        println!("  - {}: {} (nullable: {})", name, dtype, nullable);
    }

    println!("\n✅ Schema fix complete!");
    println!("🎉 VoIP token registration should now work\n");

    Ok(())
}

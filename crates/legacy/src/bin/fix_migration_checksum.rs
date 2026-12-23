//! Fix migration checksum mismatch in SQLx, or insert a row so a migration is treated as applied.
//!
//! SQLx uses SHA384 (48 bytes) for migration checksums. If a migration file is modified
//! after being applied, run this tool to update the stored checksum.
//!
//! If the migration never recorded success (e.g. `cargo sqlx migrate run` failed mid-way but
//! the DDL is already in the database), this tool **inserts** a row so `migrate run` skips it.
//!
//! Usage: cargo run --bin fix_migration_checksum <migration_version>
//! Example: cargo run --bin fix_migration_checksum 20260116115309

use sha2::{Digest, Sha384};
use std::env;
use std::fs;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenv::dotenv().ok();

    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: cargo run --bin fix_migration_checksum <migration_version>");
        eprintln!("Example: cargo run --bin fix_migration_checksum 20260116115309");
        std::process::exit(1);
    }

    let migration_version: i64 = args[1].parse().expect("Invalid migration version");
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");

    let pool = sqlx::PgPool::connect(&database_url).await?;

    // Find the migration file
    let migrations_dir = std::path::Path::new("migrations");
    let prefix = format!("{}_", migration_version);
    let migration_file = fs::read_dir(migrations_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(&prefix))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("Migration file not found for version {}", migration_version))?;

    let file_name = migration_file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid migration file name")?;
    // Same convention as SQLx: "{version}_{description}.sql"
    let description = file_name
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix(".sql"))
        .ok_or("Migration file must be named {version}_{description}.sql")?;

    println!("Found migration file: {:?}", migration_file);

    // Read the migration file and calculate its SHA384 checksum
    let file_content = fs::read_to_string(&migration_file)?;
    let mut hasher = Sha384::new();
    hasher.update(file_content.as_bytes());
    let file_checksum = hasher.finalize();
    let file_checksum_hex = format!("{:x}", file_checksum);
    let checksum_bytes: Vec<u8> = file_checksum.to_vec();

    let rows_affected = sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time)
         VALUES ($1, $2, NOW(), true, $3::bytea, 0)
         ON CONFLICT (version) DO UPDATE SET
           success = true,
           checksum = EXCLUDED.checksum,
           description = EXCLUDED.description",
    )
    .bind(migration_version)
    .bind(description)
    .bind(&checksum_bytes[..])
    .execute(&pool)
    .await?;

    println!("✅ Upserted migration row in database (using SHA384)");
    println!("   Migration version: {}", migration_version);
    println!("   Description: {}", description);
    println!("   Checksum (SHA384, 48 bytes): {}", file_checksum_hex);
    println!("   Rows affected: {}", rows_affected.rows_affected());

    Ok(())
}

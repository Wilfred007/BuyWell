// Emergency migration endpoint - secured with admin secret
use actix_web::{web, HttpRequest, HttpResponse};
use log::{info, error};
use sqlx::{Pool, Postgres};
use crate::errors::AppError;
use crate::models::response::ApiResponse;
use serde::Serialize;

#[derive(Serialize)]
pub struct MigrationResult {
    pub success: bool,
    pub message: String,
    pub steps: Vec<String>,
}

/// Emergency endpoint to fix user_devices schema
/// Call with: POST /admin/fix-schema
/// Header: X-Admin-Secret: <your-secret>
pub async fn fix_user_devices_schema(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
) -> Result<HttpResponse, AppError> {
    // Security: Check admin secret
    let admin_secret = std::env::var("ADMIN_SECRET")
        .unwrap_or_else(|_| "change-me-in-production".to_string());
    
    let provided_secret = req
        .headers()
        .get("X-Admin-Secret")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");

    if provided_secret != admin_secret {
        error!("Unauthorized schema fix attempt");
        return Err(AppError::AuthenticationError("Unauthorized".to_string()));
    }

    info!("🔧 Starting emergency schema fix...");
    let mut steps = Vec::new();

    // Step 1: Check if device_identifier column exists
    let check_column: Option<(String,)> = sqlx::query_as(
        "SELECT column_name FROM information_schema.columns 
         WHERE table_name = 'user_devices' AND column_name = 'device_identifier'"
    )
    .fetch_optional(pool.get_ref())
    .await?;

    if check_column.is_some() {
        steps.push("✅ device_identifier column already exists".to_string());
    } else {
        steps.push("❌ device_identifier column is MISSING - adding it...".to_string());
        
        sqlx::query("ALTER TABLE user_devices ADD COLUMN device_identifier TEXT")
            .execute(pool.get_ref())
            .await?;
        
        steps.push("✅ Added device_identifier column".to_string());
    }

    // Step 2: Backfill existing rows
    let result = sqlx::query(
        "UPDATE user_devices 
         SET device_identifier = COALESCE(voip_token, apns_token, fcm_token, id::text)
         WHERE device_identifier IS NULL"
    )
    .execute(pool.get_ref())
    .await?;
    
    steps.push(format!("✅ Backfilled {} rows", result.rows_affected()));

    // Step 3: Check primary key
    let pk_count: Option<(i64,)> = sqlx::query_as(
        "SELECT COUNT(*) FROM information_schema.key_column_usage
         WHERE table_name = 'user_devices' AND constraint_name = 'user_devices_pkey'"
    )
    .fetch_optional(pool.get_ref())
    .await?;

    let needs_pk_update = match pk_count {
        Some((1,)) => {
            steps.push("❌ Old single-column primary key detected".to_string());
            true
        }
        Some((2,)) => {
            steps.push("✅ Composite primary key already exists".to_string());
            false
        }
        None => {
            steps.push("❌ No primary key found".to_string());
            true
        }
        _ => {
            steps.push("⚠️  Unexpected primary key structure".to_string());
            false
        }
    };

    if needs_pk_update {
        // Drop old primary key
        sqlx::query("ALTER TABLE user_devices DROP CONSTRAINT IF EXISTS user_devices_pkey")
            .execute(pool.get_ref())
            .await?;
        steps.push("✅ Dropped old primary key".to_string());

        // Create composite primary key
        sqlx::query("ALTER TABLE user_devices ADD PRIMARY KEY (user_id, device_identifier)")
            .execute(pool.get_ref())
            .await?;
        steps.push("✅ Created composite primary key".to_string());
    }

    // Step 4: Create indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_user_devices_user_id ON user_devices(user_id)")
        .execute(pool.get_ref())
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_user_devices_updated_at ON user_devices(updated_at)")
        .execute(pool.get_ref())
        .await?;
    steps.push("✅ Indexes created".to_string());

    info!("✅ Schema fix complete!");

    let result = MigrationResult {
        success: true,
        message: "Schema fix completed successfully".to_string(),
        steps,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(result, "Migration successful")))
}

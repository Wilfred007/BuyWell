use crate::models::response::ApiResponse;
use actix_web::{web, HttpResponse};
use log::{error, info};
use redis::Client as RedisClient;
use serde::Serialize;
use sqlx::{Pool, Postgres};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize)]
struct HealthResponse {
    status: String,
    timestamp: u64,
    version: String,
    services: ServiceHealth,
    message: Option<String>,
}

#[derive(Serialize)]
struct ServiceHealth {
    server: ServerHealth,
    database: DatabaseHealth,
    redis: RedisHealth,
}

#[derive(Serialize)]
struct ServerHealth {
    status: String,
    uptime_seconds: u64,
}

#[derive(Serialize)]
struct DatabaseHealth {
    status: String,
    connected: bool,
    message: Option<String>,
}

#[derive(Serialize)]
struct RedisHealth {
    status: String,
    connected: bool,
    message: Option<String>,
}

// Global start time for server uptime calculation
static mut SERVER_START_TIME: Option<SystemTime> = None;

// Initialize server start time
pub fn init_server_start_time() {
    unsafe {
        SERVER_START_TIME = Some(SystemTime::now());
    }
}

// Get server uptime in seconds
fn get_server_uptime() -> u64 {
    unsafe {
        match SERVER_START_TIME {
            Some(start_time) => start_time.elapsed().unwrap_or_default().as_secs(),
            None => 0,
        }
    }
}

pub async fn health_check(
    db_pool: web::Data<Pool<Postgres>>,
    redis_client: web::Data<RedisClient>,
) -> HttpResponse {
    let mut postgres_ok = false;
    let mut postgres_message = None;
    let mut redis_ok = false;
    let mut redis_message = None;

    // Check PostgreSQL connection
    match sqlx::query("SELECT 1").execute(db_pool.get_ref()).await {
        Ok(_) => {
            postgres_ok = true;
            info!("PostgreSQL connection successful");
        }
        Err(e) => {
            error!("PostgreSQL query failed: {}", e);
            postgres_message = Some(format!("PostgreSQL query failed: {}", e));
        }
    }

    // Check Redis connection
    match redis_client.get_connection() {
        Ok(mut conn) => match redis::cmd("PING").query::<String>(&mut conn) {
            Ok(response) => {
                if response == "PONG" {
                    redis_ok = true;
                    info!("Redis connection successful");
                } else {
                    error!("Redis returned unexpected response: {}", response);
                    redis_message =
                        Some(format!("Redis returned unexpected response: {}", response));
                }
            }
            Err(e) => {
                error!("Redis ping failed: {}", e);
                redis_message = Some(format!("Redis ping failed: {}", e));
            }
        },
        Err(e) => {
            error!("Failed to get Redis connection: {}", e);
            redis_message = Some(format!("Failed to get Redis connection: {}", e));
        }
    }

    // Get current timestamp
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Determine overall status
    let overall_status = if postgres_ok && redis_ok {
        "healthy"
    } else {
        "unhealthy"
    };

    // Create response
    let health_data = HealthResponse {
        status: overall_status.to_string(),
        timestamp,
        version: env!("CARGO_PKG_VERSION").to_string(),
        services: ServiceHealth {
            server: ServerHealth {
                status: "healthy".to_string(),
                uptime_seconds: get_server_uptime(),
            },
            database: DatabaseHealth {
                status: if postgres_ok { "healthy" } else { "unhealthy" }.to_string(),
                connected: postgres_ok,
                message: postgres_message,
            },
            redis: RedisHealth {
                status: if redis_ok { "healthy" } else { "unhealthy" }.to_string(),
                connected: redis_ok,
                message: redis_message,
            },
        },
        message: None,
    };

    // Wrap in ApiResponse format
    let api_response =
        ApiResponse::success(health_data, &format!("System status: {}", overall_status));

    if overall_status == "healthy" {
        HttpResponse::Ok().json(api_response)
    } else {
        HttpResponse::ServiceUnavailable().json(api_response)
    }
}

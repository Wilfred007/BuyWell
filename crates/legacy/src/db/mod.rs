use log::info;
use sqlx::postgres::{PgPool, PgPoolOptions};
use std::time::Duration;

pub type DbPool = PgPool;

pub async fn establish_connection_pool(database_url: &str) -> Result<DbPool, sqlx::Error> {
    info!("Creating database connection pool with SQLx");
    PgPoolOptions::new()
        .max_connections(200)
        .acquire_timeout(Duration::from_secs(3))
        .connect(database_url)
        .await
}

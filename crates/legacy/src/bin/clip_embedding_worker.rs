// Standalone worker: runs the scheduled CLIP-embedding + Vision-label loop
// outside the HTTP server process. Requires --features clip.
// Usage: cargo run -p kudicall-backend --bin clip-embedding-worker --features clip

use kudicall_backend::config::Config;
use kudicall_backend::db;
use kudicall_backend::jobs::image_processing_worker::ImageProcessingWorker;
use std::env;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    dotenv::dotenv().ok();
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));

    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = db::establish_connection_pool(&database_url)
        .await
        .expect("Failed to create database connection pool");
    let pool_arc = Arc::new(pool);

    let config = Config::from_env();

    let worker = ImageProcessingWorker::new(pool_arc, config)
        .await
        .expect("Failed to initialize image processing worker");

    worker
        .start_scheduler()
        .await
        .expect("Failed to start image processing scheduler");

    log::info!("clip-embedding-worker running");
    // start_scheduler() spawns the cron job and returns immediately -- unlike
    // main.rs, there's no web server keeping this process alive afterward.
    std::future::pending::<()>().await;
}

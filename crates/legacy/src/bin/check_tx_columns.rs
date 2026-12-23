use sqlx::postgres::PgPoolOptions;
use std::env;
use dotenv::dotenv;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenv().ok();
    let database_url = env::var("DATABASE_URL")?;
    
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await?;
        
    println!("Checking columns in 'wallet_transactions' table...");
    let rows = sqlx::query(
        "SELECT column_name, data_type FROM information_schema.columns WHERE table_name = 'wallet_transactions'"
    )
    .fetch_all(&pool)
    .await?;
    
    println!("Columns:");
    for row in rows {
        use sqlx::Row;
        let name: String = row.get("column_name");
        let dtype: String = row.get("data_type");
        println!("- {} ({})", name, dtype);
    }
    
    Ok(())
}

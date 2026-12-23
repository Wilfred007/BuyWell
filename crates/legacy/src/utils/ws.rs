use crate::db::DbPool;
use crate::errors::AppError;
use actix_web::web;
use sqlx::Row;
use uuid::Uuid;

pub async fn get_store_owner_id(
    db_pool: web::Data<DbPool>,
    store_id: &str,
) -> Result<String, String> {
    let owner_id_result: Result<Option<uuid::Uuid>, sqlx::Error> =
        sqlx::query_scalar("SELECT owner_id FROM stores WHERE id::text = $1 AND status = 'active'")
            .bind(store_id)
            .fetch_optional(&**db_pool)
            .await;

    match owner_id_result {
        Ok(Some(owner_id)) => Ok(owner_id.to_string()),
        Ok(None) => Err(format!("Store not found or inactive: {}", store_id)),
        Err(e) => Err(format!("Database error: {}", e)),
    }
}

/// Get store owner_id from store_id (Uuid) - returns Uuid directly
pub async fn get_store_owner_id_from_uuid(
    db: &sqlx::PgPool,
    store_id: Uuid,
) -> Result<Uuid, AppError> {
    let owner_id: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM stores WHERE id = $1 AND status = 'active'")
            .bind(store_id)
            .fetch_optional(db)
            .await?;

    owner_id.ok_or_else(|| {
        AppError::NotFoundError(format!("Store not found or inactive: {}", store_id))
    })
}

// Helper function to get product owner_id from product_id (via store)
pub async fn get_product_owner_id(
    db_pool: web::Data<DbPool>,
    product_id: i32,
) -> Result<String, String> {
    let owner_id_result: Result<Option<uuid::Uuid>, sqlx::Error> = sqlx::query_scalar(
        r#"
        SELECT s.owner_id 
        FROM products p
        JOIN stores s ON p.store_id = s.id
        WHERE p.id = $1 AND s.status = 'active'
        "#,
    )
    .bind(product_id)
    .fetch_optional(&**db_pool)
    .await;

    match owner_id_result {
        Ok(Some(owner_id)) => Ok(owner_id.to_string()),
        Ok(None) => Err(format!(
            "Product not found or store inactive: {}",
            product_id
        )),
        Err(e) => Err(format!("Database error: {}", e)),
    }
}

// Helper function to get both store_id and owner_id from product_id
pub async fn get_product_store_id_and_owner_id(
    db_pool: web::Data<DbPool>,
    product_id: i32,
) -> Result<(String, String), String> {
    let result: Result<Option<sqlx::postgres::PgRow>, sqlx::Error> = sqlx::query(
        r#"
        SELECT s.id::text as store_id, s.owner_id::text as owner_id
        FROM products p
        JOIN stores s ON p.store_id = s.id
        WHERE p.id = $1 AND s.status = 'active'
        LIMIT 1
        "#,
    )
    .bind(product_id)
    .fetch_optional(&**db_pool)
    .await;

    match result {
        Ok(Some(row)) => {
            let store_id: String = row.get("store_id");
            let owner_id: String = row.get("owner_id");
            Ok((store_id, owner_id))
        }
        Ok(None) => Err(format!(
            "Product not found or store inactive: {}",
            product_id
        )),
        Err(e) => Err(format!("Database error: {}", e)),
    }
}

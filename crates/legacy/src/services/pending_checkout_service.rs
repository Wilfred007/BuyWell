use crate::config::Config;
use anyhow::Result;
use redis::{AsyncCommands, Client as RedisClient};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Pending checkout stored temporarily in Redis before Paystack confirms payment.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PendingCheckoutUser {
    pub user_id: Uuid,
    pub email: String,
    pub buyer_account_number: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PendingOrderItem {
    pub product_id: i32,
    pub product_name: String,
    pub price: f64,
    pub quantity: i32,
    pub line_total: f64,
    pub category_id: i32,
    pub category_name: String,
    pub description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PendingStoreOrder {
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    pub store_total_amount: f64,
    pub items: Vec<PendingOrderItem>,
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date"
    pub escrow_release_date: Option<chrono::DateTime<chrono::Utc>>, // for custom_date
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PendingCheckout {
    pub checkout_id: Uuid,
    pub user: PendingCheckoutUser,
    pub delivery_address: String,
    pub additional_notes: Option<String>,
    pub currency: String,
    pub total_amount: f64,
    pub stores: Vec<PendingStoreOrder>,
}

/// Repository for reading/writing PendingCheckout objects in Redis.
pub struct PendingCheckoutRepository {
    redis_client: RedisClient,
}

impl PendingCheckoutRepository {
    pub fn new(config: &Config) -> Result<Self> {
        let client = RedisClient::open(config.redis.url.as_str())?;
        Ok(Self {
            redis_client: client,
        })
    }

    fn key(checkout_id: &Uuid) -> String {
        format!("checkout:{}", checkout_id)
    }

    /// Save a pending checkout to Redis with a TTL (in seconds).
    pub async fn save_pending_checkout(
        &self,
        checkout: &PendingCheckout,
        ttl_secs: usize,
    ) -> Result<()> {
        let mut conn = self.redis_client.get_async_connection().await?;
        let key = Self::key(&checkout.checkout_id);
        let value = serde_json::to_string(checkout)?;
        // SET key value EX ttl
        let _: () = redis::cmd("SET")
            .arg(&key)
            .arg(value)
            .arg("EX")
            .arg(ttl_secs)
            .query_async(&mut conn)
            .await?;
        Ok(())
    }

    /// Get a pending checkout by checkout_id, if it exists.
    pub async fn get_pending_checkout(
        &self,
        checkout_id: &Uuid,
    ) -> Result<Option<PendingCheckout>> {
        let mut conn = self.redis_client.get_async_connection().await?;
        let key = Self::key(checkout_id);
        let value: Option<String> = conn.get(key).await?;
        if let Some(json) = value {
            let checkout: PendingCheckout = serde_json::from_str(&json)?;
            Ok(Some(checkout))
        } else {
            Ok(None)
        }
    }

    /// Delete a pending checkout (e.g. after successful payment or expiry handling).
    pub async fn delete_pending_checkout(&self, checkout_id: &Uuid) -> Result<()> {
        let mut conn = self.redis_client.get_async_connection().await?;
        let key = Self::key(checkout_id);
        let _: () = conn.del(key).await?;
        Ok(())
    }
}

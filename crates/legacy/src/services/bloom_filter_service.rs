use crate::errors::AppError;
use redis::Client as RedisClient;
use std::env;

/// Service for managing Redis Bloom Filter
///
/// This service wraps Redis Bloom Filter commands (requires RedisBloom module).
/// If RedisBloom is not available, the service will gracefully degrade.
pub struct BloomFilterService {
    redis: RedisClient,
    filter_name: String,
    error_rate: f64,
    capacity: u64,
}

impl BloomFilterService {
    pub fn new(redis: RedisClient) -> Self {
        let filter_name = "phone_hashes".to_string();
        let error_rate = env::var("BLOOM_FILTER_ERROR_RATE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.01); // 1% false positive rate
        let capacity = env::var("BLOOM_FILTER_CAPACITY")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1_000_000); // 1 million capacity

        Self {
            redis,
            filter_name,
            error_rate,
            capacity,
        }
    }

    /// Initialize the Bloom filter if it doesn't exist
    /// This should be called once on application startup
    pub async fn initialize(&self) -> Result<(), AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        // Try to create the Bloom filter
        // If it already exists, this will return an error, which we ignore
        let _: Result<(), _> = redis::cmd("BF.RESERVE")
            .arg(&self.filter_name)
            .arg(self.error_rate)
            .arg(self.capacity)
            .query(&mut conn);

        Ok(())
    }

    /// Add a phone hash to the Bloom filter
    pub async fn add(&self, phone_hash: &str) -> Result<(), AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        // If Bloom filter doesn't exist, create it first
        let _: Result<(), _> = redis::cmd("BF.RESERVE")
            .arg(&self.filter_name)
            .arg(self.error_rate)
            .arg(self.capacity)
            .query(&mut conn);

        // Add the hash
        redis::cmd("BF.ADD")
            .arg(&self.filter_name)
            .arg(phone_hash)
            .query::<()>(&mut conn)
            .map_err(|e| {
                AppError::RedisError(format!("Failed to add phone hash to Bloom filter: {}", e))
            })?;

        Ok(())
    }

    /// Check if a phone hash might exist in the Bloom filter
    /// Returns true if it might exist (could be false positive)
    /// Returns false if it definitely doesn't exist
    pub async fn might_contain(&self, phone_hash: &str) -> Result<bool, AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        // If Bloom filter doesn't exist, return false (no matches)
        let exists: Result<i32, _> = redis::cmd("BF.EXISTS")
            .arg(&self.filter_name)
            .arg(phone_hash)
            .query(&mut conn);

        match exists {
            Ok(1) => Ok(true),
            Ok(0) => Ok(false),
            Ok(_) => Ok(false), // Any other value is treated as false
            Err(e) => {
                // If command fails (e.g., Bloom filter doesn't exist), return false
                // This allows graceful degradation
                log::warn!("Bloom filter check failed (filter may not exist): {}", e);
                Ok(false)
            }
        }
    }

    /// Batch check multiple phone hashes
    /// More efficient than calling might_contain multiple times
    pub async fn might_contain_batch(
        &self,
        phone_hashes: &[String],
    ) -> Result<Vec<bool>, AppError> {
        if phone_hashes.is_empty() {
            return Ok(Vec::new());
        }

        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        let mut cmd = redis::cmd("BF.MEXISTS");
        cmd.arg(&self.filter_name);
        for hash in phone_hashes {
            cmd.arg(hash);
        }

        let results: Result<Vec<i32>, _> = cmd.query(&mut conn);

        match results {
            Ok(values) => Ok(values.into_iter().map(|v| v == 1).collect()),
            Err(e) => {
                // If command fails, return all false (graceful degradation)
                log::warn!(
                    "Bloom filter batch check failed (filter may not exist): {}",
                    e
                );
                Ok(vec![false; phone_hashes.len()])
            }
        }
    }

    /// Add multiple phone hashes in batch
    pub async fn add_batch(&self, phone_hashes: &[String]) -> Result<(), AppError> {
        if phone_hashes.is_empty() {
            return Ok(());
        }

        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        // Ensure filter exists
        let _: Result<(), _> = redis::cmd("BF.RESERVE")
            .arg(&self.filter_name)
            .arg(self.error_rate)
            .arg(self.capacity)
            .query(&mut conn);

        let mut cmd = redis::cmd("BF.MADD");
        cmd.arg(&self.filter_name);
        for hash in phone_hashes {
            cmd.arg(hash);
        }

        cmd.query::<()>(&mut conn).map_err(|e| {
            AppError::RedisError(format!("Failed to add phone hashes to Bloom filter: {}", e))
        })?;

        Ok(())
    }
}

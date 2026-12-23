use crate::config::Config;
use crate::errors::AppError;
use crate::models::contact::{
    CheckContactResponse, ContactInput, ContactMatchResponse, ContactSettings, MatchedContact,
    UpdateContactSettingsRequest,
};
use crate::services::bloom_filter_service::BloomFilterService;
use crate::services::phone_normalization_service::PhoneNormalizationService;
use chrono::Utc;
use log::{info, warn};
use redis::Client as RedisClient;
use sqlx::{Pool, Postgres, Row};
use std::env;
use uuid::Uuid;

/// Service for matching user contacts against registered users
pub struct ContactMatchingService {
    db: Pool<Postgres>,
    redis: RedisClient,
    bloom_filter: BloomFilterService,
}

impl ContactMatchingService {
    pub fn new(db: Pool<Postgres>, redis: RedisClient) -> Self {
        let bloom_filter = BloomFilterService::new(redis.clone());
        Self {
            db,
            redis,
            bloom_filter,
        }
    }

    /// Initialize the service (call on startup)
    pub async fn initialize(&self) -> Result<(), AppError> {
        self.bloom_filter.initialize().await?;
        info!("Contact matching service initialized");
        Ok(())
    }

    /// Helper function to construct Cloudflare image URL
    fn get_image_url(image_id: &str) -> String {
        let config = Config::from_env();
        format!("{}/{}/public", config.cloudflare.delivery_url, image_id)
    }

    /// Store user's phone hash when they register or verify phone
    /// This should be called from auth service
    pub async fn store_user_phone_hash(
        &self,
        user_id: Uuid,
        phone_number: &str,
    ) -> Result<(), AppError> {
        let (hash, normalized) = PhoneNormalizationService::normalize_and_hash(phone_number)?;

        // Store in database
        sqlx::query(
            r#"
            INSERT INTO user_phone_hashes (user_id, phone_hash, phone_normalized)
            VALUES ($1, $2, $3)
            ON CONFLICT (user_id, phone_hash) DO NOTHING
            "#,
        )
        .bind(user_id)
        .bind(&hash)
        .bind(&normalized)
        .execute(&self.db)
        .await?;

        // Add to Bloom filter
        if let Err(e) = self.bloom_filter.add(&hash).await {
            warn!("Failed to add phone hash to Bloom filter: {}", e);
            // Don't fail the whole operation if Bloom filter fails
        }

        Ok(())
    }

    /// Check rate limit for contact sync
    fn get_rate_limit_key(user_id: Uuid) -> String {
        format!("contact_sync_rate_limit:{}", user_id)
    }

    fn get_rate_limit_ttl() -> u64 {
        env::var("CONTACT_SYNC_RATE_LIMIT_TTL")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(3600) // 1 hour default
    }

    fn get_rate_limit_max() -> u64 {
        env::var("CONTACT_SYNC_RATE_LIMIT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10808) // 1 request per hour default
    }

    /// Check if user has exceeded rate limit
    async fn check_rate_limit(&self, user_id: Uuid) -> Result<bool, AppError> {
        let key = Self::get_rate_limit_key(user_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        let count: Option<u64> = redis::cmd("GET").arg(&key).query(&mut conn).unwrap_or(None);

        let max_requests = Self::get_rate_limit_max();
        if let Some(count) = count {
            if count >= max_requests {
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Increment rate limit counter
    async fn increment_rate_limit(&self, user_id: Uuid) -> Result<(), AppError> {
        let key = Self::get_rate_limit_key(user_id);
        let ttl = Self::get_rate_limit_ttl();
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        let count: u64 = redis::cmd("INCR").arg(&key).query(&mut conn).unwrap_or(0);

        if count == 1 {
            // Set expiration on first increment
            let _: Result<(), _> = redis::cmd("EXPIRE").arg(&key).arg(ttl).query(&mut conn);
        }

        Ok(())
    }

    /// Generate cache key for contact sync results
    fn generate_cache_key(user_id: Uuid, contacts: &[ContactInput]) -> String {
        // Create a hash of the sorted phone numbers for cache key
        use sha2::{Digest, Sha256};
        let mut phone_numbers: Vec<String> =
            contacts.iter().map(|c| c.phone_number.clone()).collect();
        phone_numbers.sort();
        let combined = phone_numbers.join(",");
        let mut hasher = Sha256::new();
        hasher.update(combined.as_bytes());
        let hash = format!("{:x}", hasher.finalize());
        format!("contact_sync:{}:{}", user_id, &hash[..16])
    }

    /// Get cached contact sync results
    async fn get_cached_results(
        &self,
        cache_key: &str,
    ) -> Result<Option<ContactMatchResponse>, AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        let cached: Option<String> = redis::cmd("GET")
            .arg(cache_key)
            .query(&mut conn)
            .unwrap_or(None);

        if let Some(cached_str) = cached {
            match serde_json::from_str::<ContactMatchResponse>(&cached_str) {
                Ok(response) => {
                    info!("Cache hit for contact sync");
                    return Ok(Some(response));
                }
                Err(e) => {
                    warn!("Failed to deserialize cached contact sync result: {}", e);
                }
            }
        }

        Ok(None)
    }

    /// Cache contact sync results
    async fn cache_results(
        &self,
        cache_key: &str,
        response: &ContactMatchResponse,
    ) -> Result<(), AppError> {
        // A cache entry is keyed by the uploaded contact list, not by the
        // matched users, so it goes stale the moment a matched user finishes
        // signup or changes their name/photo while the caller's contact list
        // stays the same. 24h let that staleness sit for up to a day (the
        // "Mike" -> "John Mike" bug); 5 minutes still saves repeat syncs
        // their DB round trip without holding onto wrong names for long.
        let ttl = env::var("CONTACT_CACHE_TTL")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(300); // 5 minutes default

        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

        let serialized = serde_json::to_string(response)
            .map_err(|e| AppError::SerializationError(e.to_string()))?;

        redis::cmd("SETEX")
            .arg(cache_key)
            .arg(ttl)
            .arg(serialized)
            .query::<()>(&mut conn)
            .map_err(|e| {
                AppError::RedisError(format!("Failed to cache contact sync result: {}", e))
            })?;

        Ok(())
    }

    /// Main method to sync contacts and find matches
    pub async fn sync_contacts(
        &self,
        user_id: Uuid,
        contacts: Vec<ContactInput>,
    ) -> Result<ContactMatchResponse, AppError> {
        // Check rate limit
        if !self.check_rate_limit(user_id).await? {
            return Err(AppError::RateLimitExceededError(
                "Contact sync rate limit exceeded. Please try again later.".to_string(),
            ));
        }

        // Check cache
        let cache_key = Self::generate_cache_key(user_id, &contacts);
        if let Some(cached) = self.get_cached_results(&cache_key).await? {
            return Ok(cached);
        }

        // Normalize and hash all contacts
        let mut hashed_contacts: Vec<(String, String, ContactInput)> = Vec::new();
        for contact in contacts {
            match PhoneNormalizationService::normalize_and_hash(&contact.phone_number) {
                Ok((hash, normalized)) => {
                    hashed_contacts.push((hash, normalized, contact));
                }
                Err(e) => {
                    warn!(
                        "Failed to normalize phone number {}: {}",
                        contact.phone_number, e
                    );
                    // Skip invalid phone numbers
                }
            }
        }

        if hashed_contacts.is_empty() {
            return Ok(ContactMatchResponse::empty());
        }

        // Extract hashes for Bloom filter check
        let hashes: Vec<String> = hashed_contacts.iter().map(|(h, _, _)| h.clone()).collect();

        info!(
            "Contact sync for user {}: checking {} hashed contacts",
            user_id,
            hashes.len()
        );
        if !hashes.is_empty() {
            info!("First hash sample: {}...", &hashes[0][..16]);
        }

        // Check Bloom filter (pre-filtering)
        // Note: might_contain_batch returns Ok with all false if RedisBloom is not available
        let bloom_results = self.bloom_filter.might_contain_batch(&hashes).await?;

        // Check if Bloom filter is actually working by seeing if any results are true
        // If all are false and we have hashes in the database, Bloom filter might not be working
        let bloom_filter_working = bloom_results.iter().any(|&result| result);

        info!(
            "Bloom filter results: {} true out of {} checks",
            bloom_results.iter().filter(|&&r| r).count(),
            bloom_results.len()
        );

        // Filter to only candidates that passed Bloom filter
        // If Bloom filter isn't working (all false), we'll query all contacts as fallback
        let candidate_hashes: Vec<(String, String, ContactInput)> = if bloom_filter_working {
            // Bloom filter is working - use its results
            hashed_contacts
                .into_iter()
                .zip(bloom_results.into_iter())
                .filter_map(|((hash, normalized, contact), might_exist)| {
                    if might_exist {
                        Some((hash, normalized, contact))
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            // Bloom filter not working (likely RedisBloom not installed)
            // Fallback: query database for all contacts
            warn!(
                "Bloom filter appears to be unavailable (all results false). Falling back to direct database query for all {} contacts.",
                hashes.len()
            );
            hashed_contacts
        };

        info!(
            "Bloom filter filtered {} contacts down to {} candidates (Bloom filter working: {})",
            hashes.len(),
            candidate_hashes.len(),
            bloom_filter_working
        );

        // Query database only for candidates
        let matches = if candidate_hashes.is_empty() {
            Vec::new()
        } else {
            let candidate_hashes_only: Vec<String> =
                candidate_hashes.iter().map(|(h, _, _)| h.clone()).collect();

            info!(
                "Querying database for {} candidate hashes (excluding user_id: {})",
                candidate_hashes_only.len(),
                user_id
            );

            let rows = sqlx::query(
                r#"
                SELECT DISTINCT
                    u.id,
                    u.first_name,
                    u.last_name,
                    u.profile_image_id,
                    uph.phone_hash
                FROM user_phone_hashes uph
                INNER JOIN users u ON u.id = uph.user_id
                WHERE uph.phone_hash = ANY($1::text[])
                    AND u.status = 'active'
                    -- transaction_pin_hash is only ever set by complete_user_signup,
                    -- so this doubles as "did they actually finish onboarding" —
                    -- the same completed-signup gate check_contact applies below.
                    -- A phone-verified-only signup must not appear as a contact.
                    AND u.transaction_pin_hash IS NOT NULL
                    AND u.discoverable_by_phone = true
                    AND u.id != $2
                "#,
            )
            .bind(&candidate_hashes_only)
            .bind(user_id)
            .fetch_all(&self.db)
            .await?;

            info!("Database query returned {} matching rows", rows.len());

            // Build matched contacts
            let mut matched_map = std::collections::HashMap::new();
            for row in rows {
                let user_id: Uuid = row.try_get("id")?;
                let first_name: Option<String> = row.try_get("first_name")?;
                let last_name: Option<String> = row.try_get("last_name")?;
                let profile_image_id: Option<String> = row.try_get("profile_image_id")?;
                let phone_hash: String = row.try_get("phone_hash")?;

                let full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                matched_map.insert(
                    phone_hash,
                    MatchedContact {
                        user_id,
                        // Filled in below, once this row is joined back to the
                        // original ContactInput that produced its hash — this
                        // map is keyed by phone_hash, not by the uploaded
                        // phone number, so it isn't known yet at this point.
                        matched_phone_number: String::new(),
                        name: full_name.clone(),
                        first_name: first_name.clone(),
                        last_name: last_name.clone(),
                        profile_image_url: profile_image_id.map(|id| Self::get_image_url(&id)),
                        is_friend: None, // Can be implemented later
                    },
                );
            }

            // Match back to original contacts
            candidate_hashes
                .into_iter()
                .filter_map(|(hash, _, contact)| {
                    matched_map.get(&hash).map(|matched| {
                        let mut matched = matched.clone();
                        // The client correlates a match back to its local
                        // contact list by this field — matched_contacts is a
                        // filtered subset of what was uploaded, so it must be
                        // the phone number exactly as the client sent it.
                        matched.matched_phone_number = contact.phone_number.clone();
                        // Use contact name if available and user name is not
                        if matched.name.is_none() {
                            matched.name = contact.name.clone();
                        }
                        matched
                    })
                })
                .collect()
        };

        // Update last sync time
        sqlx::query(
            r#"
            UPDATE users
            SET last_contact_sync_at = $1, contact_sync_enabled = true
            WHERE id = $2
            "#,
        )
        .bind(Utc::now())
        .bind(user_id)
        .execute(&self.db)
        .await
        .ok(); // Don't fail if this update fails

        // Increment rate limit
        self.increment_rate_limit(user_id).await.ok();

        // Cache results
        let response = ContactMatchResponse {
            matched_contacts: matches.clone(),
            total_matched: matches.len(),
            total_uploaded: hashes.len(),
        };

        self.cache_results(&cache_key, &response).await.ok();

        Ok(response)
    }

    /// Check if a single contact is registered
    pub async fn check_contact(
        &self,
        user_id: Uuid,
        phone_number: &str,
    ) -> Result<CheckContactResponse, AppError> {
        let (hash, _) = PhoneNormalizationService::normalize_and_hash(phone_number)?;

        // No Bloom pre-filter here: unlike `sync_contacts`, a single check has
        // no batch to cross-check for "bloom filter unavailable" against, so a
        // false from `might_contain` (which also means "filter missing/Redis
        // error", not just "not present") can't be told apart from a real
        // miss — trusting it silently reported every registered number as
        // unregistered whenever RedisBloom was unavailable. Go straight to
        // the database; the query is a single indexed lookup.

        // Query database
        let row = sqlx::query(
            r#"
            SELECT
                u.id,
                u.first_name,
                u.last_name,
                u.profile_image_id
            FROM user_phone_hashes uph
            INNER JOIN users u ON u.id = uph.user_id
            WHERE uph.phone_hash = $1
                AND u.status = 'active'
                AND u.transaction_pin_hash IS NOT NULL
                AND u.discoverable_by_phone = true
                AND u.id != $2
            LIMIT 1
            "#,
        )
        .bind(&hash)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;

        if let Some(row) = row {
            let user_id: Uuid = row.try_get("id")?;
            let first_name: Option<String> = row.try_get("first_name")?;
            let last_name: Option<String> = row.try_get("last_name")?;
            let profile_image_id: Option<String> = row.try_get("profile_image_id")?;

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            Ok(CheckContactResponse {
                is_registered: true,
                user: Some(MatchedContact {
                    user_id,
                    matched_phone_number: phone_number.to_string(),
                    name: full_name.clone(),
                    first_name: first_name.clone(),
                    last_name: last_name.clone(),
                    profile_image_url: profile_image_id.map(|id| Self::get_image_url(&id)),
                    is_friend: None,
                }),
            })
        } else {
            Ok(CheckContactResponse {
                is_registered: false,
                user: None,
            })
        }
    }

    /// Get user's contact settings
    pub async fn get_contact_settings(&self, user_id: Uuid) -> Result<ContactSettings, AppError> {
        let row = sqlx::query(
            r#"
            SELECT discoverable_by_phone, contact_sync_enabled, last_contact_sync_at
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?;

        if let Some(row) = row {
            Ok(ContactSettings {
                discoverable_by_phone: row.try_get("discoverable_by_phone")?,
                contact_sync_enabled: row.try_get("contact_sync_enabled")?,
                last_contact_sync_at: row.try_get("last_contact_sync_at")?,
            })
        } else {
            Err(AppError::NotFoundError("User not found".to_string()))
        }
    }

    /// Update user's contact settings
    pub async fn update_contact_settings(
        &self,
        user_id: Uuid,
        request: UpdateContactSettingsRequest,
    ) -> Result<ContactSettings, AppError> {
        // Update discoverable_by_phone if provided
        if let Some(discoverable) = request.discoverable_by_phone {
            sqlx::query(
                r#"
                UPDATE users
                SET discoverable_by_phone = $1
                WHERE id = $2
                "#,
            )
            .bind(discoverable)
            .bind(user_id)
            .execute(&self.db)
            .await?;
        }

        // Update contact_sync_enabled if provided
        if let Some(sync_enabled) = request.contact_sync_enabled {
            sqlx::query(
                r#"
                UPDATE users
                SET contact_sync_enabled = $1
                WHERE id = $2
                "#,
            )
            .bind(sync_enabled)
            .bind(user_id)
            .execute(&self.db)
            .await?;
        }

        self.get_contact_settings(user_id).await
    }
}

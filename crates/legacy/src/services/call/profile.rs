use crate::config::Config;
use crate::db::DbPool;
use crate::models::auth::User;
use crate::models::call::ParticipantProfile;
use log::{error, warn};
use sqlx::Row;
use std::sync::Arc;

/// Service for fetching participant profiles (users and stores)
pub struct CallProfileService {
    db_pool: DbPool,
    config: Arc<Config>,
}

impl CallProfileService {
    pub fn new(db_pool: DbPool, config: Arc<Config>) -> Self {
        Self { db_pool, config }
    }

    /// Fetch user profile information
    pub async fn fetch_user_profile(
        &self,
        user_id: &str,
    ) -> Result<ParticipantProfile, Box<dyn std::error::Error + Send + Sync>> {
        let user: User = sqlx::query_as::<_, User>(
            "SELECT * FROM users WHERE id::text = $1 AND status = 'active' LIMIT 1",
        )
        .bind(user_id)
        .fetch_optional(&self.db_pool)
        .await?
        .ok_or("User not found")?;

        let full_name = match (&user.first_name, &user.last_name) {
            (Some(first), Some(last)) => format!("{} {}", first, last),
            (Some(first), None) => first.clone(),
            (None, Some(last)) => last.clone(),
            (None, None) => "Unknown".to_string(),
        };

        let name = user
            .first_name
            .clone()
            .or(user.last_name.clone())
            .unwrap_or_else(|| "Unknown".to_string());

        let profile_image_url = user.profile_image_id.as_ref().map(|image_id| {
            format!(
                "{}/{}/public",
                self.config.cloudflare.delivery_url, image_id
            )
        });

        Ok(ParticipantProfile {
            user_id: user_id.to_string(),
            name: Some(name),
            full_name: Some(full_name),
            profile_image_url,
            store_id: None,
        })
    }

    /// Fetch store profile information
    pub async fn fetch_store_profile(
        &self,
        store_id: &str,
        user_id: &str,
    ) -> Result<ParticipantProfile, Box<dyn std::error::Error + Send + Sync>> {
        let store_result: Option<(String, Option<String>)> = sqlx::query(
            r#"
            SELECT id::text as store_id, logo_image_id
            FROM stores
            WHERE id::text = $1 AND status = 'active'
            LIMIT 1
            "#,
        )
        .bind(store_id)
        .map(|row: sqlx::postgres::PgRow| {
            let store_id: String = row.get("store_id");
            let logo_image_id: Option<String> = row.get("logo_image_id");
            (store_id, logo_image_id)
        })
        .fetch_optional(&self.db_pool)
        .await?;

        let (store_id, logo_image_id) = store_result.ok_or("Store not found")?;

        let store_name: String =
            sqlx::query_scalar("SELECT name FROM stores WHERE id::text = $1 AND status = 'active'")
                .bind(&store_id)
                .fetch_one(&self.db_pool)
                .await?;

        let store_image_url = logo_image_id.as_ref().map(|image_id| {
            format!(
                "{}/{}/public",
                self.config.cloudflare.delivery_url, image_id
            )
        });

        Ok(ParticipantProfile {
            user_id: user_id.to_string(),
            name: Some(store_name.clone()),
            full_name: Some(store_name),
            profile_image_url: store_image_url,
            store_id: Some(store_id),
        })
    }

    /// Fetch profile for a participant, checking if they should use store or user profile
    pub async fn fetch_participant_profile(
        &self,
        user_id: &str,
        store_id: Option<&str>,
    ) -> ParticipantProfile {
        // If store_id is provided, try to fetch store profile first
        if let Some(sid) = store_id {
            match self.fetch_store_profile(sid, user_id).await {
                Ok(profile) => return profile,
                Err(e) => {
                    warn!(
                        "Failed to fetch store profile for store {} (user {}): {}",
                        sid, user_id, e
                    );
                    // Fall through to user profile
                }
            }
        }

        // Fetch user profile (fallback or default)
        match self.fetch_user_profile(user_id).await {
            Ok(profile) => profile,
            Err(e) => {
                error!("Failed to fetch user profile for user {}: {}", user_id, e);
                // Return minimal profile
                ParticipantProfile {
                    user_id: user_id.to_string(),
                    name: None,
                    full_name: None,
                    profile_image_url: None,
                    store_id: store_id.map(|s| s.to_string()),
                }
            }
        }
    }

    /// Fetch profiles for multiple participants
    pub async fn fetch_multiple_profiles(
        &self,
        participants: &[(String, Option<String>)], // (user_id, store_id)
    ) -> Vec<ParticipantProfile> {
        let mut profiles = Vec::new();

        for (user_id, store_id) in participants {
            let profile = self
                .fetch_participant_profile(user_id, store_id.as_deref())
                .await;
            profiles.push(profile);
        }

        profiles
    }

    /// Extract caller information (name, full_name, profile_image_url)
    pub async fn get_caller_info(
        &self,
        caller_id: &str,
    ) -> (Option<String>, Option<String>, Option<String>) {
        match self.fetch_user_profile(caller_id).await {
            Ok(profile) => (profile.name, profile.full_name, profile.profile_image_url),
            Err(e) => {
                error!("Failed to fetch caller info for {}: {}", caller_id, e);
                (None, None, None)
            }
        }
    }
}

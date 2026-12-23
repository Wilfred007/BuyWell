use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Input DTO for a single contact from user's phone
#[derive(Debug, Deserialize, Clone)]
pub struct ContactInput {
    pub phone_number: String,
    pub name: Option<String>,
}

/// Response DTO for a matched contact
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MatchedContact {
    pub user_id: Uuid,
    /// The phone number this match was found for, exactly as the client
    /// sent it in the sync/check request. Required so the client can
    /// correlate a match back to which of its local contacts it belongs to
    /// — matched_contacts is a filtered subset of the uploaded list, so
    /// array position/order is not a safe correlation key.
    pub matched_phone_number: String,
    pub name: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub profile_image_url: Option<String>,
    pub is_friend: Option<bool>, // Can be used for future friend system
}

/// Request wrapper for contact sync
#[derive(Debug, Deserialize)]
pub struct ContactSyncRequest {
    pub contacts: Vec<ContactInput>,
}

/// Response wrapper for contact matching
#[derive(Debug, Serialize, Deserialize)]
pub struct ContactMatchResponse {
    pub matched_contacts: Vec<MatchedContact>,
    pub total_matched: usize,
    pub total_uploaded: usize,
}

impl ContactMatchResponse {
    pub fn empty() -> Self {
        Self {
            matched_contacts: Vec::new(),
            total_matched: 0,
            total_uploaded: 0,
        }
    }
}

/// Request for single contact check
#[derive(Debug, Deserialize)]
pub struct CheckContactRequest {
    pub phone_number: String,
}

/// Response for single contact check
#[derive(Debug, Serialize)]
pub struct CheckContactResponse {
    pub is_registered: bool,
    pub user: Option<MatchedContact>,
}

/// User privacy settings for contact matching
#[derive(Debug, Serialize, Deserialize)]
pub struct ContactSettings {
    pub discoverable_by_phone: bool,
    pub contact_sync_enabled: bool,
    pub last_contact_sync_at: Option<DateTime<Utc>>,
}

/// Request to update contact settings
#[derive(Debug, Deserialize)]
pub struct UpdateContactSettingsRequest {
    pub discoverable_by_phone: Option<bool>,
    pub contact_sync_enabled: Option<bool>,
}

/// Database model for user phone hash
#[derive(Debug, Clone, FromRow)]
pub struct UserPhoneHash {
    pub id: Uuid,
    pub user_id: Uuid,
    pub phone_hash: String,
    pub phone_normalized: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test for a real production bug (2026-08-24): the mobile
    /// client's contact-import correlates each match in `matched_contacts`
    /// back to the local contact it came from via this exact JSON key —
    /// `matched_contacts` is a filtered subset of what was uploaded, so
    /// array position isn't a safe correlation key. A field rename here
    /// silently breaks contact import client-side with no compiler error.
    #[test]
    fn matched_contact_serializes_matched_phone_number_by_that_exact_key() {
        let matched = MatchedContact {
            user_id: Uuid::nil(),
            matched_phone_number: "+2348012345678".to_string(),
            name: None,
            first_name: None,
            last_name: None,
            profile_image_url: None,
            is_friend: None,
        };

        let json = serde_json::to_value(&matched).expect("serializes");
        assert_eq!(
            json.get("matched_phone_number").and_then(|v| v.as_str()),
            Some("+2348012345678"),
        );
    }
}

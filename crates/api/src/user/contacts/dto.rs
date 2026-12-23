//! DTOs for the phone-contact discovery endpoints (`/v1/contacts/*`).

use crate::image_url::ImageUrls;
use kudicall_app::contacts::check_contact::CheckedContact;
use kudicall_app::contacts::sync_contacts::{SyncedMatch, UploadedContact};
use kudicall_app::contacts::update_contact_settings::UpdateContactSettingsCommand;
use kudicall_common::UserId;
use kudicall_domain::contacts::{ContactDiscoveryProfile, MatchedUser};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// One phone contact from the caller's device address book.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct ContactInput {
    /// Raw phone number as stored on the device — may be invalid; invalid
    /// entries are silently skipped, not rejected.
    #[schema(example = "+2348012345678")]
    pub phone_number: String,
    /// The device-local contact name, if any.
    #[schema(example = "Ada L.")]
    pub name: Option<String>,
}

/// A batch of device contacts to sync.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SyncContactsRequest {
    /// Capped at 1000 per request.
    #[validate(length(max = 1000))]
    pub contacts: Vec<ContactInput>,
}

/// One contact that matched a discoverable registered user.
#[derive(Debug, Serialize, ToSchema)]
pub struct MatchedContactResponse {
    /// The matched user's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    /// The normalized (E.164) phone number from the request that produced this
    /// match. Always present. Use it, not the name, to tie the match back to a
    /// device contact.
    #[schema(example = "+2348012345678")]
    pub matched_phone_number: String,
    #[schema(example = "Ada")]
    pub first_name: Option<String>,
    #[schema(example = "Lovelace")]
    pub last_name: Option<String>,
    /// The user's profile image id, or `null` if they have none. An id, not a
    /// URL, the same as the profile endpoint returns.
    #[schema(example = "8f1c2a4e-3b5d-4c6f-9a7b-1d2e3f405162")]
    pub profile_image_id: Option<String>,
    /// A loadable URL for the user's profile image, or `null` if they have
    /// none. The key is always present.
    #[schema(
        example = "https://imagedelivery.net/acct/8f1c2a4e-3b5d-4c6f-9a7b-1d2e3f405162/public"
    )]
    pub profile_image_url: Option<String>,
}

impl MatchedContactResponse {
    fn new(user: MatchedUser, matched_phone_number: String, images: &ImageUrls) -> Self {
        Self {
            user_id: user.user_id.to_string(),
            matched_phone_number,
            first_name: user.first_name,
            last_name: user.last_name,
            profile_image_url: images.profile_image(user.profile_image_id.as_deref()),
            profile_image_id: user.profile_image_id,
        }
    }

    /// Build the response for a single-number check.
    pub fn from_checked(c: CheckedContact, images: &ImageUrls) -> Self {
        Self::new(c.user, c.matched_phone_number, images)
    }
}

/// The result of a contact sync.
#[derive(Debug, Serialize, ToSchema)]
pub struct SyncContactsResponse {
    /// The matched, discoverable registered users: one entry per distinct
    /// uploaded number that belongs to one. A phone number belongs to at most
    /// one user, so a number never matches two users. If the same number is
    /// uploaded twice it is reported once. Numbers that fail to parse are
    /// skipped and only counted in `total_uploaded`.
    pub matched: Vec<MatchedContactResponse>,
    /// How many uploaded contacts matched.
    #[schema(example = 3)]
    pub total_matched: usize,
    /// How many contacts were uploaded (including invalid ones skipped).
    #[schema(example = 50)]
    pub total_uploaded: usize,
}

/// Check a single phone number.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CheckContactRequest {
    #[validate(length(min = 1))]
    #[schema(example = "+2348012345678")]
    pub phone_number: String,
}

/// Whether a single phone number belongs to a discoverable registered user.
#[derive(Debug, Serialize, ToSchema)]
pub struct CheckContactResponse {
    pub is_registered: bool,
    pub user: Option<MatchedContactResponse>,
}

/// The caller's own contact-discovery settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct ContactSettingsResponse {
    pub discoverable_by_phone: bool,
    pub contact_sync_enabled: bool,
    /// RFC 3339 timestamp, or `null` if never synced.
    #[schema(example = "2026-08-04T12:00:00Z")]
    pub last_synced_at: Option<String>,
}

impl From<ContactDiscoveryProfile> for ContactSettingsResponse {
    fn from(p: ContactDiscoveryProfile) -> Self {
        Self {
            discoverable_by_phone: p.discoverable_by_phone,
            contact_sync_enabled: p.contact_sync_enabled,
            last_synced_at: p.last_synced_at.map(|t| t.to_rfc3339()),
        }
    }
}

/// Partial update of the caller's contact-discovery settings. Omitted
/// fields are left unchanged.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateContactSettingsRequest {
    pub discoverable_by_phone: Option<bool>,
    pub contact_sync_enabled: Option<bool>,
}

/// Flattens the request DTO into the use-case's plain `Vec<UploadedContact>`.
pub fn to_uploaded_contacts(req: SyncContactsRequest) -> Vec<UploadedContact> {
    req.contacts
        .into_iter()
        .map(|c| UploadedContact {
            phone_number: c.phone_number,
            name: c.name,
        })
        .collect()
}

/// Builds the sync response, preferring the matched user's own name and
/// falling back to the device-local contact name only when the user has
/// neither a first nor last name on file (mirrors legacy's own preference
/// order).
pub fn to_sync_response(
    matches: Vec<SyncedMatch>,
    total_uploaded: usize,
    images: &ImageUrls,
) -> SyncContactsResponse {
    let total_matched = matches.len();
    let matched = matches
        .into_iter()
        .map(
            |SyncedMatch {
                 user,
                 display_name,
                 matched_phone_number,
             }| {
                let mut resp = MatchedContactResponse::new(user, matched_phone_number, images);
                if resp.first_name.is_none() && resp.last_name.is_none() {
                    resp.first_name = display_name;
                }
                resp
            },
        )
        .collect();
    SyncContactsResponse {
        matched,
        total_matched,
        total_uploaded,
    }
}

/// Converts the update DTO into the use-case command, given the caller's
/// own id (never taken from the request body).
pub fn to_update_settings_command(
    req: UpdateContactSettingsRequest,
    user_id: UserId,
) -> UpdateContactSettingsCommand {
    UpdateContactSettingsCommand {
        user_id,
        discoverable_by_phone: req.discoverable_by_phone,
        contact_sync_enabled: req.contact_sync_enabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::contacts::PhoneHash;
    use kudicall_domain::identity::PhoneNumber;

    #[test]
    fn to_sync_response_falls_back_to_device_name_only_when_user_has_no_name() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let with_name = SyncedMatch {
            user: MatchedUser {
                user_id: UserId::generate(),
                first_name: Some("Ada".to_string()),
                last_name: None,
                profile_image_id: None,
                matched_hash: hash.clone(),
            },
            display_name: Some("Device Name".to_string()),
            matched_phone_number: "+2348012345678".to_string(),
        };
        let without_name = SyncedMatch {
            user: MatchedUser {
                user_id: UserId::generate(),
                first_name: None,
                last_name: None,
                profile_image_id: Some("img-1".to_string()),
                matched_hash: hash,
            },
            display_name: Some("Device Name".to_string()),
            matched_phone_number: "+2348099999999".to_string(),
        };
        let resp = to_sync_response(
            vec![with_name, without_name],
            2,
            &ImageUrls::new("https://imagedelivery.net/test"),
        );
        assert_eq!(resp.matched[0].first_name, Some("Ada".to_string()));
        assert_eq!(resp.matched[1].first_name, Some("Device Name".to_string()));
        // Every entry carries the number it matched on, and the image id passes through.
        assert_eq!(resp.matched[0].matched_phone_number, "+2348012345678");
        assert_eq!(resp.matched[1].matched_phone_number, "+2348099999999");
        assert_eq!(resp.matched[1].profile_image_id, Some("img-1".to_string()));
        assert_eq!(resp.total_matched, 2);
        assert_eq!(resp.total_uploaded, 2);
    }
}

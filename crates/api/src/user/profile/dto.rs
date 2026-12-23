//! DTOs for the user profile endpoints. Never domain entities directly —
//! converted via `From`/a dedicated conversion function (blocks mass-
//! assignment, OWASP API3).

use kudicall_domain::identity::{Email, Url, User};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};
use crate::image_url::ImageUrls;
use kudicall_app::identity::update_profile::UpdateProfileCommand;
use kudicall_common::UserId;

/// The caller's own profile, read from the database.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileResponse {
    /// The user's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// The registered phone number. Read-only here — not editable via this
    /// endpoint.
    #[schema(example = "+2348012345678")]
    pub phone_number: String,
    /// Given name.
    #[schema(example = "Ada")]
    pub first_name: Option<String>,
    /// Family name.
    #[schema(example = "Lovelace")]
    pub last_name: Option<String>,
    /// Contact email.
    #[schema(example = "ada@example.com")]
    pub email: Option<String>,
    /// Free-text country name.
    #[schema(example = "Nigeria")]
    pub country: Option<String>,
    /// Free-text state/region name.
    #[schema(example = "Lagos")]
    pub state: Option<String>,
    /// Free-text city name.
    #[schema(example = "Ikeja")]
    pub city: Option<String>,
    /// Personal or business website.
    #[schema(example = "https://example.com")]
    pub website: Option<String>,
    /// ISO 8601 date, `YYYY-MM-DD`.
    #[schema(example = "1995-06-15")]
    pub date_of_birth: Option<String>,
    /// Opaque reference to a stored profile image.
    #[schema(example = "img_9f8e7d6c")]
    pub profile_image_id: Option<String>,
    /// A loadable URL for the profile image, or `null` if there is none. The
    /// key is always present. Display this; send `profile_image_id` on update.
    #[schema(example = "https://imagedelivery.net/acct/img_9f8e7d6c/public")]
    pub profile_image_url: Option<String>,
}

impl ProfileResponse {
    /// Map a user to the response, turning the stored image id into a URL.
    pub fn from_user(user: User, images: &ImageUrls) -> Self {
        Self {
            id: user.id.to_string(),
            phone_number: user.phone.as_str().to_string(),
            first_name: user.profile.first_name,
            last_name: user.profile.last_name,
            email: user.profile.email.map(|e| e.as_str().to_string()),
            country: user.profile.country,
            state: user.profile.state,
            city: user.profile.city,
            website: user.profile.website.map(|w| w.as_str().to_string()),
            date_of_birth: user.profile.date_of_birth.map(|d| d.to_string()),
            profile_image_url: images.profile_image(user.profile.profile_image_id.as_deref()),
            profile_image_id: user.profile.profile_image_id,
        }
    }
}

/// Partial update of the caller's own profile. Omitted fields are left
/// unchanged; there is no way to explicitly clear a field to empty in this
/// version.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateProfileRequest {
    /// Given name.
    #[schema(example = "Ada")]
    #[validate(length(min = 1, max = 100))]
    pub first_name: Option<String>,
    /// Family name.
    #[schema(example = "Lovelace")]
    #[validate(length(min = 1, max = 100))]
    pub last_name: Option<String>,
    /// Contact email. Parsed and normalised via the domain `Email` value
    /// object, not serde-level validation — see [`to_update_profile_command`].
    #[schema(example = "ada@example.com")]
    pub email: Option<String>,
    /// Free-text country name.
    #[schema(example = "Nigeria")]
    #[validate(length(max = 100))]
    pub country: Option<String>,
    /// Free-text state/region name.
    #[schema(example = "Lagos")]
    #[validate(length(max = 100))]
    pub state: Option<String>,
    /// Free-text city name.
    #[schema(example = "Ikeja")]
    #[validate(length(max = 100))]
    pub city: Option<String>,
    /// Personal or business website. Parsed via the domain `Url` value
    /// object.
    #[schema(example = "https://example.com")]
    pub website: Option<String>,
    /// ISO 8601 date, `YYYY-MM-DD`. Rejected here if unparseable; rejected in
    /// the use case if it's a valid date that's in the future (needs a
    /// `Clock`, which this layer does not have).
    #[schema(example = "1995-06-15")]
    pub date_of_birth: Option<String>,
    /// Opaque reference to a stored profile image.
    #[schema(example = "img_9f8e7d6c")]
    #[validate(length(max = 256))]
    pub profile_image_id: Option<String>,
}

/// Converts a validated request into a command, given the acting user's id
/// (taken from the authenticated actor, never from the request body — a
/// client must not be able to name an arbitrary `user_id`).
pub fn to_update_profile_command(
    req: UpdateProfileRequest,
    user_id: UserId,
) -> Result<UpdateProfileCommand, ApiError> {
    let email = req
        .email
        .map(|e| Email::parse(&e))
        .transpose()
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "email".to_string(),
                message: "must be a valid email address".to_string(),
            }])
        })?;
    let website = req
        .website
        .map(|w| Url::parse(&w))
        .transpose()
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "website".to_string(),
                message: "must be a valid http(s) URL".to_string(),
            }])
        })?;
    let date_of_birth = req
        .date_of_birth
        .map(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d"))
        .transpose()
        .map_err(|_| {
            ApiError::validation(vec![FieldError {
                field: "date_of_birth".to_string(),
                message: "must be a valid date in YYYY-MM-DD format".to_string(),
            }])
        })?;

    Ok(UpdateProfileCommand {
        user_id,
        first_name: req.first_name,
        last_name: req.last_name,
        email,
        country: req.country,
        state: req.state,
        city: req.city,
        website,
        date_of_birth,
        profile_image_id: req.profile_image_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;
    use chrono::{TimeZone, Utc};
    use kudicall_domain::identity::{PhoneNumber, User as DomainUser};

    fn a_user() -> DomainUser {
        DomainUser::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
    }

    #[test]
    fn profile_response_maps_an_empty_profile_to_all_none() {
        let resp = ProfileResponse::from_user(a_user(), &ImageUrls::new("https://cdn.test/acct"));
        assert_eq!(resp.first_name, None);
        assert_eq!(resp.email, None);
        assert_eq!(resp.profile_image_url, None);
    }

    #[test]
    fn profile_response_builds_the_image_url_from_the_stored_id() {
        let mut user = a_user();
        user.profile.profile_image_id = Some("img_1".to_string());
        let resp = ProfileResponse::from_user(user, &ImageUrls::new("https://cdn.test/acct"));
        assert_eq!(resp.profile_image_id.as_deref(), Some("img_1"));
        assert_eq!(
            resp.profile_image_url.as_deref(),
            Some("https://cdn.test/acct/img_1/public")
        );
    }

    #[test]
    fn conversion_rejects_an_invalid_email() {
        let req = UpdateProfileRequest {
            first_name: None,
            last_name: None,
            email: Some("not-an-email".to_string()),
            country: None,
            state: None,
            city: None,
            website: None,
            date_of_birth: None,
            profile_image_id: None,
        };
        let result = to_update_profile_command(req, UserId::generate());
        let err = match result {
            Ok(_) => panic!("expected a validation error for an invalid email"),
            Err(e) => e,
        };
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn conversion_rejects_an_invalid_date_format() {
        let req = UpdateProfileRequest {
            first_name: None,
            last_name: None,
            email: None,
            country: None,
            state: None,
            city: None,
            website: None,
            date_of_birth: Some("15-06-1995".to_string()),
            profile_image_id: None,
        };
        let result = to_update_profile_command(req, UserId::generate());
        let err = match result {
            Ok(_) => panic!("expected a validation error for an invalid date format"),
            Err(e) => e,
        };
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn conversion_succeeds_with_valid_fields() {
        let req = UpdateProfileRequest {
            first_name: Some("Ada".to_string()),
            last_name: None,
            email: Some("ada@example.com".to_string()),
            country: None,
            state: None,
            city: None,
            website: Some("https://example.com".to_string()),
            date_of_birth: Some("1995-06-15".to_string()),
            profile_image_id: None,
        };
        let cmd = to_update_profile_command(req, UserId::generate()).unwrap();
        assert_eq!(cmd.first_name, Some("Ada".to_string()));
        assert!(cmd.email.is_some());
        assert!(cmd.website.is_some());
        assert!(cmd.date_of_birth.is_some());
    }
}

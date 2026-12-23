//! DTOs for the address-book endpoints (`/v1/addresses/*`).

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::geo::create_address::CreateAddressCommand;
use kudicall_app::geo::update_address::UpdateAddressCommand;
use kudicall_common::{AddressId, UserId};
use kudicall_domain::geo::Address;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

/// A plausible-enough phone number check: an optional leading `+`, then
/// 10-15 ASCII digits. Mirrors legacy's own pragmatic pattern
/// (`crates/legacy/src/utils/validation.rs`) without pulling in the `regex`
/// crate for one call site.
fn is_plausible_phone_number(raw: &str) -> bool {
    let digits = raw.strip_prefix('+').unwrap_or(raw);
    (10..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

fn validate_phone_field(field: &'static str, value: &str) -> Result<(), ApiError> {
    if is_plausible_phone_number(value) {
        Ok(())
    } else {
        Err(ApiError::validation(vec![FieldError {
            field: field.to_string(),
            message: "must be 10-15 digits, with an optional leading +".to_string(),
        }]))
    }
}

/// A new saved delivery address.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateAddressRequest {
    /// The delivery recipient's name.
    #[validate(length(min = 1, max = 100))]
    #[schema(example = "Ada Lovelace")]
    pub full_name: String,
    /// The delivery recipient's contact phone number.
    #[schema(example = "+2348012345678")]
    pub phone_number: String,
    /// The free-text street address.
    #[validate(length(min = 1, max = 500))]
    #[schema(example = "12 Herbert Macaulay Way")]
    pub address_line: String,
    /// Free-text state/region name.
    #[validate(length(min = 1, max = 100))]
    #[schema(example = "Lagos")]
    pub state: String,
    /// Free-text city name.
    #[validate(length(min = 1, max = 100))]
    #[schema(example = "Ikeja")]
    pub city: String,
    /// Whether to mark this address as the default. Not implied by being the
    /// first address created.
    #[serde(default)]
    #[schema(example = false)]
    pub is_default: bool,
}

/// One of the caller's saved delivery addresses.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddressResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Ada Lovelace")]
    pub full_name: String,
    #[schema(example = "+2348012345678")]
    pub phone_number: String,
    #[schema(example = "12 Herbert Macaulay Way")]
    pub address_line: String,
    #[schema(example = "Lagos")]
    pub state: String,
    #[schema(example = "Ikeja")]
    pub city: String,
    pub is_default: bool,
}

impl From<Address> for AddressResponse {
    fn from(a: Address) -> Self {
        Self {
            id: a.id.to_string(),
            full_name: a.full_name,
            phone_number: a.phone_number,
            address_line: a.address_line,
            state: a.state,
            city: a.city,
            is_default: a.is_default,
        }
    }
}

/// Wraps [`AddressResponse`] for the create endpoint only, which responds
/// **201 Created** — the address was just persisted, distinct from the
/// plain `200` every other address route returns. Returning a concrete
/// Responder (not a bare `HttpResponse`) keeps the handler signature typed
///, mirroring `AdminLoginResponse`'s own dedicated-status
/// wrapper.
pub struct AddressCreated(pub AddressResponse);

impl Responder for AddressCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// The caller's saved delivery addresses.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListAddressesResponse {
    pub addresses: Vec<AddressResponse>,
}

/// A partial update to one of the caller's saved addresses. Omitted fields
/// are left unchanged. Does not carry `is_default` — use
/// `POST /v1/addresses/{id}/default` for that.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateAddressRequest {
    #[validate(length(min = 1, max = 100))]
    pub full_name: Option<String>,
    pub phone_number: Option<String>,
    #[validate(length(min = 1, max = 500))]
    pub address_line: Option<String>,
    #[validate(length(min = 1, max = 100))]
    pub state: Option<String>,
    #[validate(length(min = 1, max = 100))]
    pub city: Option<String>,
}

/// Acknowledges an address was deleted.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeleteAddressResponse {
    pub deleted: bool,
}

/// Converts the create-address DTO into the use-case command, given the
/// caller's own id.
pub fn to_create_address_command(
    req: CreateAddressRequest,
    user_id: UserId,
) -> Result<CreateAddressCommand, ApiError> {
    validate_phone_field("phone_number", &req.phone_number)?;
    Ok(CreateAddressCommand {
        user_id,
        full_name: req.full_name,
        phone_number: req.phone_number,
        address_line: req.address_line,
        state: req.state,
        city: req.city,
        is_default: req.is_default,
    })
}

/// Converts the update-address DTO into the use-case command, given the
/// caller's own id and the address being updated.
pub fn to_update_address_command(
    req: UpdateAddressRequest,
    user_id: UserId,
    id: AddressId,
) -> Result<UpdateAddressCommand, ApiError> {
    if let Some(phone_number) = &req.phone_number {
        validate_phone_field("phone_number", phone_number)?;
    }
    Ok(UpdateAddressCommand {
        user_id,
        id,
        full_name: req.full_name,
        phone_number: req.phone_number,
        address_line: req.address_line,
        state: req.state,
        city: req.city,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    #[test]
    fn to_create_address_command_rejects_a_malformed_phone_number() {
        let req = CreateAddressRequest {
            full_name: "Ada Lovelace".to_string(),
            phone_number: "abc".to_string(),
            address_line: "12 Herbert Macaulay Way".to_string(),
            state: "Lagos".to_string(),
            city: "Ikeja".to_string(),
            is_default: false,
        };
        let err = to_create_address_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn to_create_address_command_accepts_a_plausible_phone_number() {
        let req = CreateAddressRequest {
            full_name: "Ada Lovelace".to_string(),
            phone_number: "+2348012345678".to_string(),
            address_line: "12 Herbert Macaulay Way".to_string(),
            state: "Lagos".to_string(),
            city: "Ikeja".to_string(),
            is_default: true,
        };
        let user_id = UserId::generate();
        let cmd = to_create_address_command(req, user_id).unwrap();
        assert_eq!(cmd.user_id, user_id);
        assert!(cmd.is_default);
    }

    #[test]
    fn to_update_address_command_carries_the_partial_fields() {
        let req = UpdateAddressRequest {
            full_name: None,
            phone_number: None,
            address_line: None,
            state: None,
            city: Some("Abuja".to_string()),
        };
        let user_id = UserId::generate();
        let id = AddressId::generate();
        let cmd = to_update_address_command(req, user_id, id).unwrap();
        assert_eq!(cmd.user_id, user_id);
        assert_eq!(cmd.id, id);
        assert_eq!(cmd.city, Some("Abuja".to_string()));
        assert_eq!(cmd.full_name, None);
    }

    #[test]
    fn to_update_address_command_rejects_a_malformed_phone_number_when_present() {
        let req = UpdateAddressRequest {
            full_name: None,
            phone_number: Some("abc".to_string()),
            address_line: None,
            state: None,
            city: None,
        };
        let err =
            to_update_address_command(req, UserId::generate(), AddressId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

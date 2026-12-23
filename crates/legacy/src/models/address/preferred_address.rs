use crate::utils::validation::validate_phone_number;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::{Validate, ValidationError};

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct PreferredAddress {
    pub id: i32,
    pub user_id: Uuid,
    pub full_name: String,
    pub phone_number: String,
    pub address: String,
    pub state: String,
    pub city: String,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn validate_name(name: &str) -> Result<(), ValidationError> {
    if name.trim().is_empty() {
        return Err(ValidationError::new("Name cannot be empty"));
    }

    // Check if name contains only letters, spaces, apostrophes, and hyphens
    if !name
        .chars()
        .all(|c| c.is_alphabetic() || c.is_whitespace() || c == '\'' || c == '-')
    {
        return Err(ValidationError::new(
            "Name can only contain letters, spaces, apostrophes, and hyphens",
        ));
    }

    Ok(())
}

fn validate_phone(phone: &str) -> Result<(), ValidationError> {
    if !validate_phone_number(phone) {
        return Err(ValidationError::new("Invalid phone number format"));
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct CreatePreferredAddressRequest {
    #[validate(
        length(
            min = 2,
            max = 255,
            message = "Full name must be between 2 and 255 characters"
        ),
        custom = "validate_name"
    )]
    pub full_name: String,

    #[validate(
        length(
            min = 10,
            max = 20,
            message = "Phone number must be between 10 and 20 characters"
        ),
        custom = "validate_phone"
    )]
    pub phone_number: String,

    #[validate(length(
        min = 10,
        max = 500,
        message = "Address must be between 10 and 500 characters"
    ))]
    pub address: String,

    #[validate(
        length(
            min = 2,
            max = 100,
            message = "State must be between 2 and 100 characters"
        ),
        custom = "validate_name"
    )]
    pub state: String,

    #[validate(
        length(
            min = 2,
            max = 100,
            message = "City must be between 2 and 100 characters"
        ),
        custom = "validate_name"
    )]
    pub city: String,

    pub is_default: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct UpdatePreferredAddressRequest {
    #[validate(
        length(
            min = 2,
            max = 255,
            message = "Full name must be between 2 and 255 characters"
        ),
        custom = "validate_name"
    )]
    pub full_name: Option<String>,

    #[validate(
        length(
            min = 10,
            max = 20,
            message = "Phone number must be between 10 and 20 characters"
        ),
        custom = "validate_phone"
    )]
    pub phone_number: Option<String>,

    #[validate(length(
        min = 10,
        max = 500,
        message = "Address must be between 10 and 500 characters"
    ))]
    pub address: Option<String>,

    #[validate(
        length(
            min = 2,
            max = 100,
            message = "State must be between 2 and 100 characters"
        ),
        custom = "validate_name"
    )]
    pub state: Option<String>,

    #[validate(
        length(
            min = 2,
            max = 100,
            message = "City must be between 2 and 100 characters"
        ),
        custom = "validate_name"
    )]
    pub city: Option<String>,

    pub is_default: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreferredAddressResponse {
    pub id: i32,
    pub full_name: String,
    pub phone_number: String,
    pub address: String,
    pub state: String,
    pub city: String,
    pub is_default: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<PreferredAddress> for PreferredAddressResponse {
    fn from(address: PreferredAddress) -> Self {
        Self {
            id: address.id,
            full_name: address.full_name,
            phone_number: address.phone_number,
            address: address.address,
            state: address.state,
            city: address.city,
            is_default: address.is_default,
            created_at: address.created_at,
            updated_at: address.updated_at,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreferredAddressListResponse {
    pub addresses: Vec<PreferredAddressResponse>,
    pub total: i64,
}

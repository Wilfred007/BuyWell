use crate::errors::AppError;
use bcrypt::{hash, DEFAULT_COST};
use regex::Regex;

pub fn validate_phone_number(phone: &str) -> bool {
    // Basic phone number validation
    // This is a simple implementation - consider using a more robust library for production
    let re = Regex::new(r"^\+?[0-9]{10,15}$").unwrap();
    re.is_match(phone)
}

pub fn validate_email(email: &str) -> bool {
    // Basic email validation
    let re = Regex::new(
        r"^([a-z0-9_+]([a-z0-9_+.]*[a-z0-9_+])?)@([a-z0-9]+(\.[a-z0-9]+)*\.[a-z]{2,6})$",
    )
    .unwrap();
    re.is_match(&email.to_lowercase())
}

pub fn validate_password(password: &str) -> (bool, Option<String>) {
    if password.len() < 8 {
        return (
            false,
            Some("Password must be at least 8 characters long".to_string()),
        );
    }

    let has_uppercase = password.chars().any(|c| c.is_uppercase());
    let has_lowercase = password.chars().any(|c| c.is_lowercase());
    let has_digit = password.chars().any(|c| c.is_digit(10));
    let has_special = password.chars().any(|c| !c.is_alphanumeric());

    if !has_uppercase || !has_lowercase || !has_digit || !has_special {
        return (
            false,
            Some(
                "Password must contain at least one uppercase letter, one lowercase letter, one digit, and one special character"
                    .to_string(),
            ),
        );
    }

    (true, None)
}

pub fn validate_transaction_pin(pin: &str) -> (bool, Option<String>) {
    if !pin.chars().all(char::is_numeric) {
        return (false, Some("PIN must contain only digits".to_string()));
    }

    if pin.len() < 4 || pin.len() > 6 {
        return (
            false,
            Some("PIN must be between 4 and 6 digits long".to_string()),
        );
    }

    (true, None)
}

pub fn validate_otp(otp: &str) -> (bool, Option<String>) {
    if !otp.chars().all(char::is_numeric) {
        return (false, Some("OTP must contain only digits".to_string()));
    }

    if otp.len() != 6 {
        return (false, Some("OTP must be exactly 6 digits long".to_string()));
    }

    (true, None)
}

pub fn hash_pin(pin: &str) -> Result<String, AppError> {
    hash(pin, DEFAULT_COST)
        .map_err(|e| AppError::InternalServerError(format!("Failed to hash PIN: {}", e)))
}

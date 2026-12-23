use crate::errors::AppError;
use sha2::{Digest, Sha256};

/// Service for normalizing and hashing phone numbers
pub struct PhoneNormalizationService;

impl PhoneNormalizationService {
    /// Normalize phone number to a standard format
    /// Removes all non-digit characters except leading +
    /// Example: "+1 (234) 567-8900" -> "+12345678900"
    pub fn normalize(phone: &str) -> Result<String, AppError> {
        // Remove all whitespace, dashes, parentheses, and other formatting
        let cleaned: String = phone
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '+')
            .collect();

        if cleaned.is_empty() {
            return Err(AppError::ValidationError(
                "Phone number cannot be empty".to_string(),
            ));
        }

        // If it doesn't start with +, we assume it's a local number
        // In production, you might want to add country code detection here
        let normalized = if cleaned.starts_with('+') {
            cleaned
        } else {
            // For now, we'll keep it as is
            // In production, you'd detect country code based on user's location
            cleaned
        };

        // Validate minimum length
        let digits_only: String = normalized.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits_only.len() < 10 {
            return Err(AppError::ValidationError(
                "Phone number is too short".to_string(),
            ));
        }

        Ok(normalized)
    }

    /// Hash phone number using SHA-256 with salt
    /// Returns hex string (64 characters)
    pub fn hash_phone(phone: &str, salt: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(phone.as_bytes());
        hasher.update(salt.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Get salt from environment variable or use default
    pub fn get_salt() -> String {
        std::env::var("PHONE_HASH_SALT")
            .unwrap_or_else(|_| "kudicall-phone-hash-salt-change-in-production".to_string())
    }

    /// Normalize and hash phone number in one step
    pub fn normalize_and_hash(phone: &str) -> Result<(String, String), AppError> {
        let normalized = Self::normalize(phone)?;
        let salt = Self::get_salt();
        let hash = Self::hash_phone(&normalized, &salt);
        Ok((hash, normalized))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_phone() {
        assert_eq!(
            PhoneNormalizationService::normalize("+1 (234) 567-8900").unwrap(),
            "+12345678900"
        );
        assert_eq!(
            PhoneNormalizationService::normalize("1234567890").unwrap(),
            "1234567890"
        );

        // Test with the provided phone number
        assert_eq!(
            PhoneNormalizationService::normalize("+2347060713184").unwrap(),
            "+2347060713184"
        );

        // Test with formatted version
        assert_eq!(
            PhoneNormalizationService::normalize("+234 706 071 3184").unwrap(),
            "+2347060713184"
        );

        // Test with dashes
        assert_eq!(
            PhoneNormalizationService::normalize("+234-706-071-3184").unwrap(),
            "+2347060713184"
        );
    }

    #[test]
    fn test_normalize_phone_errors() {
        // Test empty phone
        assert!(PhoneNormalizationService::normalize("").is_err());

        // Test too short
        assert!(PhoneNormalizationService::normalize("123").is_err());
    }

    #[test]
    fn test_hash_phone() {
        let hash1 = PhoneNormalizationService::hash_phone("1234567890", "salt");
        let hash2 = PhoneNormalizationService::hash_phone("1234567890", "salt");
        assert_eq!(hash1, hash2); // Same input should produce same hash

        let hash3 = PhoneNormalizationService::hash_phone("1234567890", "different_salt");
        assert_ne!(hash1, hash3); // Different salt should produce different hash

        // Test with provided phone number
        let phone = "+2347060713184";
        let hash1 = PhoneNormalizationService::hash_phone(phone, "test_salt");
        let hash2 = PhoneNormalizationService::hash_phone(phone, "test_salt");
        assert_eq!(hash1, hash2);
        assert_eq!(hash1.len(), 64); // SHA-256 produces 64 char hex string
    }

    #[test]
    fn test_normalize_and_hash() {
        let phone = "+2347060713184";
        let (hash, normalized) = PhoneNormalizationService::normalize_and_hash(phone).unwrap();

        assert_eq!(normalized, "+2347060713184");
        assert_eq!(hash.len(), 64);

        // Same phone should produce same hash
        let (hash2, normalized2) = PhoneNormalizationService::normalize_and_hash(phone).unwrap();
        assert_eq!(hash, hash2);
        assert_eq!(normalized, normalized2);
    }
}

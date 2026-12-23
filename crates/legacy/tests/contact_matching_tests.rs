// Integration tests for contact matching feature
// Run with: cargo test --test contact_matching_tests

use kudicall_backend::services::PhoneNormalizationService;

#[test]
fn test_phone_normalization_with_provided_numbers() {
    // Test with the phone numbers provided by user
    let phone1 = "+2347060713184";
    let phone2 = "+2347060713184"; // Same number

    // Test normalization
    let normalized1 = PhoneNormalizationService::normalize(phone1).unwrap();
    let normalized2 = PhoneNormalizationService::normalize(phone2).unwrap();

    assert_eq!(normalized1, "+2347060713184");
    assert_eq!(normalized2, "+2347060713184");
    assert_eq!(normalized1, normalized2);

    // Test with different formatting
    let formatted = "+234 706 071 3184";
    let normalized_formatted = PhoneNormalizationService::normalize(formatted).unwrap();
    assert_eq!(normalized_formatted, "+2347060713184");

    // Test with dashes
    let with_dashes = "+234-706-071-3184";
    let normalized_dashes = PhoneNormalizationService::normalize(with_dashes).unwrap();
    assert_eq!(normalized_dashes, "+2347060713184");
}

#[test]
fn test_phone_hashing_with_provided_numbers() {
    let phone = "+2347060713184";

    // Test hashing
    let (hash1, normalized1) = PhoneNormalizationService::normalize_and_hash(phone).unwrap();
    let (hash2, normalized2) = PhoneNormalizationService::normalize_and_hash(phone).unwrap();

    // Same input should produce same hash
    assert_eq!(hash1, hash2);
    assert_eq!(normalized1, normalized2);
    assert_eq!(normalized1, "+2347060713184");

    // Hash should be 64 characters (SHA-256 hex)
    assert_eq!(hash1.len(), 64);

    // Hash should be consistent
    let (hash3, _) = PhoneNormalizationService::normalize_and_hash("+2347060713184").unwrap();
    assert_eq!(hash1, hash3);
}

#[test]
fn test_phone_normalization_edge_cases() {
    // Test empty string
    assert!(PhoneNormalizationService::normalize("").is_err());

    // Test too short
    assert!(PhoneNormalizationService::normalize("123").is_err());

    // Test with spaces and formatting
    let formatted = "+234 706 071 3184";
    let normalized = PhoneNormalizationService::normalize(formatted).unwrap();
    assert_eq!(normalized, "+2347060713184");

    // Test without country code (should still work if >= 10 digits)
    let local = "2347060713184";
    let normalized_local = PhoneNormalizationService::normalize(local).unwrap();
    assert_eq!(normalized_local, "2347060713184");
}

#[test]
fn test_hash_consistency() {
    let phone = "+2347060713184";
    let salt = "test_salt";

    let hash1 = PhoneNormalizationService::hash_phone(phone, salt);
    let hash2 = PhoneNormalizationService::hash_phone(phone, salt);

    // Same phone and salt should produce same hash
    assert_eq!(hash1, hash2);

    // Different salt should produce different hash
    let hash3 = PhoneNormalizationService::hash_phone(phone, "different_salt");
    assert_ne!(hash1, hash3);

    // Different phone should produce different hash
    let hash4 = PhoneNormalizationService::hash_phone("+2348123456789", salt);
    assert_ne!(hash1, hash4);
}

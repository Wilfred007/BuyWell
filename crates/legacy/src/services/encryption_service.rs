use crate::errors::AppError;
use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose, Engine as _};

/// Encryption service for end-to-end message encryption
/// Uses AES-256-GCM for symmetric encryption
pub struct EncryptionService;

impl EncryptionService {
    /// Generate a new encryption key for a conversation
    /// Returns a 32-byte key suitable for AES-256-GCM
    pub fn generate_key() -> Vec<u8> {
        Aes256Gcm::generate_key(&mut OsRng).to_vec()
    }

    /// Encrypt a message with a key
    /// Returns (encrypted_message_base64, nonce_base64)
    pub fn encrypt_message(message: &str, key: &[u8]) -> Result<(String, String), AppError> {
        // Validate key length (AES-256-GCM requires 32 bytes)
        if key.len() != 32 {
            return Err(AppError::InternalServerError(format!(
                "Invalid key length: expected 32 bytes, got {} bytes",
                key.len()
            )));
        }

        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| {
            AppError::InternalServerError(format!("Failed to initialize cipher: {}", e))
        })?;

        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);

        let ciphertext = cipher
            .encrypt(&nonce, message.as_bytes())
            .map_err(|e| AppError::InternalServerError(format!("Encryption failed: {}", e)))?;

        // Return (encrypted_message_base64, nonce_base64)
        Ok((
            general_purpose::STANDARD.encode(&ciphertext),
            general_purpose::STANDARD.encode(&nonce),
        ))
    }

    /// Decrypt a message with a key and nonce
    pub fn decrypt_message(
        encrypted_message: &str,
        nonce_str: &str,
        key: &[u8],
    ) -> Result<String, AppError> {
        // Validate key length
        if key.len() != 32 {
            return Err(AppError::InternalServerError(format!(
                "Invalid key length: expected 32 bytes, got {} bytes",
                key.len()
            )));
        }

        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| {
            AppError::InternalServerError(format!("Failed to initialize cipher: {}", e))
        })?;

        let ciphertext = general_purpose::STANDARD
            .decode(encrypted_message)
            .map_err(|e| {
                AppError::InternalServerError(format!("Failed to decode encrypted message: {}", e))
            })?;

        let nonce_bytes = general_purpose::STANDARD
            .decode(nonce_str)
            .map_err(|e| AppError::InternalServerError(format!("Failed to decode nonce: {}", e)))?;

        let nonce = Nonce::from_slice(&nonce_bytes);

        let plaintext = cipher
            .decrypt(nonce, ciphertext.as_ref())
            .map_err(|e| AppError::InternalServerError(format!("Decryption failed: {}", e)))?;

        String::from_utf8(plaintext).map_err(|e| {
            AppError::InternalServerError(format!(
                "Failed to convert decrypted bytes to UTF-8: {}",
                e
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_generation() {
        let key = EncryptionService::generate_key();
        assert_eq!(key.len(), 32, "Key should be 32 bytes for AES-256");
    }

    #[test]
    fn test_encrypt_decrypt() {
        let key = EncryptionService::generate_key();
        let message = "Hello, this is a test message!";

        // Encrypt
        let (encrypted, nonce) =
            EncryptionService::encrypt_message(message, &key).expect("Encryption should succeed");

        // Decrypt
        let decrypted = EncryptionService::decrypt_message(&encrypted, &nonce, &key)
            .expect("Decryption should succeed");

        assert_eq!(
            message, decrypted,
            "Decrypted message should match original"
        );
    }

    #[test]
    fn test_encrypt_decrypt_empty_message() {
        let key = EncryptionService::generate_key();
        let message = "";

        let (encrypted, nonce) =
            EncryptionService::encrypt_message(message, &key).expect("Encryption should succeed");

        let decrypted = EncryptionService::decrypt_message(&encrypted, &nonce, &key)
            .expect("Decryption should succeed");

        assert_eq!(message, decrypted);
    }

    #[test]
    fn test_encrypt_decrypt_long_message() {
        let key = EncryptionService::generate_key();
        let message = "A".repeat(10000); // 10KB message

        let (encrypted, nonce) = EncryptionService::encrypt_message(message.as_str(), &key)
            .expect("Encryption should succeed");

        let decrypted = EncryptionService::decrypt_message(&encrypted, &nonce, &key)
            .expect("Decryption should succeed");

        assert_eq!(message, decrypted);
    }

    #[test]
    fn test_invalid_key_length() {
        let invalid_key = vec![0u8; 16]; // Wrong length
        let message = "Test message";

        let result = EncryptionService::encrypt_message(message, &invalid_key);
        assert!(result.is_err(), "Should fail with invalid key length");
    }

    #[test]
    fn test_decrypt_with_wrong_key() {
        let key1 = EncryptionService::generate_key();
        let key2 = EncryptionService::generate_key();
        let message = "Test message";

        let (encrypted, nonce) =
            EncryptionService::encrypt_message(message, &key1).expect("Encryption should succeed");

        let result = EncryptionService::decrypt_message(&encrypted, &nonce, &key2);
        assert!(result.is_err(), "Should fail with wrong key");
    }

    #[test]
    fn test_decrypt_with_wrong_nonce() {
        let key = EncryptionService::generate_key();
        let message = "Test message";

        let (encrypted, _nonce) =
            EncryptionService::encrypt_message(message, &key).expect("Encryption should succeed");

        // Create a wrong nonce (12 bytes for AES-256-GCM)
        let wrong_nonce_bytes = vec![0u8; 12];
        let wrong_nonce = general_purpose::STANDARD.encode(&wrong_nonce_bytes);

        let result = EncryptionService::decrypt_message(&encrypted, &wrong_nonce, &key);
        assert!(result.is_err(), "Should fail with wrong nonce");
    }
}

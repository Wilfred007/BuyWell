use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, TokenData, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::errors::AppError;

// JWT claims
#[derive(Debug, Serialize, Deserialize)]
pub struct TokenClaims {
    pub sub: String,  // Subject (user/admin ID)
    pub role: String, // Role (user/admin)
    pub iat: i64,     // Issued at (timestamp)
    pub exp: i64,     // Expiration time (timestamp)
}

// Token service for handling JWT operations
pub struct TokenService {
    jwt_secret: String,
    session_duration_hours: u32,
}

impl TokenService {
    pub fn new(jwt_secret: String, session_duration_hours: u32) -> Self {
        Self {
            jwt_secret,
            session_duration_hours,
        }
    }

    // Generate a JWT token for a user
    pub fn generate_user_token(&self, user_id: Uuid) -> Result<String, AppError> {
        let now = Utc::now();
        let expiry = now + Duration::hours(self.session_duration_hours as i64);

        let claims = TokenClaims {
            sub: user_id.to_string(),
            role: "user".to_string(),
            iat: now.timestamp(),
            exp: expiry.timestamp(),
        };

        jsonwebtoken::encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.jwt_secret.as_bytes()),
        )
        .map_err(|e| AppError::InternalServerError(format!("Failed to generate token: {}", e)))
    }

    // Generate a JWT token for an admin
    pub fn generate_admin_token(&self, admin_id: Uuid) -> Result<String, AppError> {
        let now = Utc::now();
        let expiry = now + Duration::hours(self.session_duration_hours as i64);

        let claims = TokenClaims {
            sub: admin_id.to_string(),
            role: "admin".to_string(),
            iat: now.timestamp(),
            exp: expiry.timestamp(),
        };

        jsonwebtoken::encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.jwt_secret.as_bytes()),
        )
        .map_err(|e| AppError::InternalServerError(format!("Failed to generate token: {}", e)))
    }

    // Validate a JWT token
    pub fn validate_token(&self, token: &str) -> Result<TokenData<TokenClaims>, AppError> {
        // Pin the algorithm explicitly to HS256 rather than relying on the
        // library default, so a token presented with a different `alg` — or with
        // `alg: none` — is always rejected, even if the default changes on a
 // future upgrade. `Validation::new` validates `exp`.
        jsonwebtoken::decode::<TokenClaims>(
            token,
            &DecodingKey::from_secret(self.jwt_secret.as_bytes()),
            &Validation::new(Algorithm::HS256),
        )
        .map_err(|e| AppError::AuthenticationError(format!("Invalid token: {}", e)))
    }
}

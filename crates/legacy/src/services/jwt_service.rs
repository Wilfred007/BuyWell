use crate::errors::AppError;
use chrono::{DateTime, Duration, TimeZone, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, TokenData, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// JWT claims structure
#[derive(Debug, Serialize, Deserialize)]
pub struct TokenClaims {
    pub sub: String,  // Subject (user/admin ID)
    pub role: String, // Role (user/admin)
    pub iat: i64,     // Issued at (timestamp)
    pub exp: i64,     // Expiration time (timestamp)
}

// JWT service for handling token operations
pub struct JwtService {
    jwt_secret: String,
    token_duration_hours: u32,
}

impl JwtService {
    pub fn new(jwt_secret: String, token_duration_hours: u32) -> Self {
        Self {
            jwt_secret,
            token_duration_hours,
        }
    }

    // Generate a JWT token for a user
    pub fn generate_user_token(&self, user_id: Uuid) -> Result<String, AppError> {
        let now = Utc::now();
        let expiry = now + Duration::hours(self.token_duration_hours as i64);

        let claims = TokenClaims {
            sub: user_id.to_string(),
            role: "user".to_string(),
            iat: now.timestamp(),
            exp: expiry.timestamp(),
        };

        self.generate_token(claims)
    }

    // Generate a JWT token for an admin
    pub fn generate_admin_token(&self, admin_id: Uuid) -> Result<String, AppError> {
        let now = Utc::now();
        let expiry = now + Duration::hours(self.token_duration_hours as i64);

        let claims = TokenClaims {
            sub: admin_id.to_string(),
            role: "admin".to_string(),
            iat: now.timestamp(),
            exp: expiry.timestamp(),
        };

        self.generate_token(claims)
    }

    // Generate JWT token from claims
    fn generate_token(&self, claims: TokenClaims) -> Result<String, AppError> {
        jsonwebtoken::encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(self.jwt_secret.as_bytes()),
        )
        .map_err(|e| AppError::InternalServerError(format!("Failed to generate token: {}", e)))
    }

    // Validate a JWT token
    pub fn validate_token(&self, token: &str) -> Result<TokenData<TokenClaims>, AppError> {
        jsonwebtoken::decode::<TokenClaims>(
            token,
            &DecodingKey::from_secret(self.jwt_secret.as_bytes()),
            &Validation::default(),
        )
        .map_err(|e| AppError::AuthenticationError(format!("Invalid token: {}", e)))
    }

    // Extract claims from a token without validation (useful for debugging)
    pub fn extract_claims(&self, token: &str) -> Result<TokenClaims, AppError> {
        let token_data = self.validate_token(token)?;
        Ok(token_data.claims)
    }

    // Verify a token belongs to a user
    pub fn verify_user_token(&self, token: &str, user_id: &Uuid) -> Result<bool, AppError> {
        let claims = self.extract_claims(token)?;

        if claims.role != "user" {
            return Ok(false);
        }

        match Uuid::parse_str(&claims.sub) {
            Ok(sub_id) => Ok(sub_id == *user_id),
            Err(_) => Err(AppError::AuthenticationError(
                "Invalid token subject".to_string(),
            )),
        }
    }

    // Verify a token belongs to an admin
    pub fn verify_admin_token(&self, token: &str, admin_id: &Uuid) -> Result<bool, AppError> {
        let claims = self.extract_claims(token)?;

        if claims.role != "admin" {
            return Ok(false);
        }

        match Uuid::parse_str(&claims.sub) {
            Ok(sub_id) => Ok(sub_id == *admin_id),
            Err(_) => Err(AppError::AuthenticationError(
                "Invalid token subject".to_string(),
            )),
        }
    }

    // Check if token is expired
    pub fn is_token_expired(&self, token: &str) -> Result<bool, AppError> {
        let claims = self.extract_claims(token)?;
        let now = Utc::now().timestamp();
        Ok(claims.exp < now)
    }

    // Get expiration time from token
    pub fn get_token_expiry(&self, token: &str) -> Result<DateTime<Utc>, AppError> {
        let claims = self.extract_claims(token)?;
        Ok(Utc.timestamp_opt(claims.exp, 0).unwrap())
    }

    // Extract user ID from token
    pub fn get_user_id_from_token(&self, token: &str) -> Result<Uuid, AppError> {
        let claims = self.extract_claims(token)?;

        if claims.role != "user" {
            return Err(AppError::AuthenticationError(
                "Token is not a user token".to_string(),
            ));
        }

        Uuid::parse_str(&claims.sub)
            .map_err(|_| AppError::AuthenticationError("Invalid token subject".to_string()))
    }

    // Extract admin ID from token
    pub fn get_admin_id_from_token(&self, token: &str) -> Result<Uuid, AppError> {
        let claims = self.extract_claims(token)?;

        if claims.role != "admin" {
            return Err(AppError::AuthenticationError(
                "Token is not an admin token".to_string(),
            ));
        }

        Uuid::parse_str(&claims.sub)
            .map_err(|_| AppError::AuthenticationError("Invalid token subject".to_string()))
    }
}

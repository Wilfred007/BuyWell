use crate::errors::AppError;
use actix_web::HttpRequest;

/// Extracts the JWT token from the Authorization header
pub fn extract_token_from_header(req: &HttpRequest) -> Result<String, AppError> {
    // Get the Authorization header
    let auth_header = req
        .headers()
        .get("Authorization")
        .ok_or_else(|| AppError::AuthenticationError("Missing Authorization header".to_string()))?;

    // Convert to string and check format
    let auth_str = auth_header.to_str().map_err(|_| {
        AppError::AuthenticationError("Invalid Authorization header format".to_string())
    })?;

    // Check for Bearer prefix
    if !auth_str.starts_with("Bearer ") {
        return Err(AppError::AuthenticationError(
            "Authorization header must start with 'Bearer '".to_string(),
        ));
    }

    // Extract and return the token
    Ok(auth_str[7..].to_string())
}

/// Validates the format of a JWT token (basic checks only)
pub fn validate_token_format(token: &str) -> Result<(), AppError> {
    // Split token by dots - JWT should have 3 parts
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err(AppError::AuthenticationError(
            "Invalid JWT format".to_string(),
        ));
    }

    // Check that each part is not empty
    for part in parts {
        if part.is_empty() {
            return Err(AppError::AuthenticationError(
                "Invalid JWT format: empty segment".to_string(),
            ));
        }
    }

    Ok(())
}

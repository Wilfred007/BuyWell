// src/handlers/user.rs (or src/handlers/auth.rs)
use crate::services::cloudflare_service::{CloudflareService, ImageOwnerType, ImageType};
use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    models::{
        auth::{
            CompleteAccountRecoveryRequest, CompleteSignupRequest, InitiateAccountRecoveryRequest,
            ProfileImageDetails, ResetPinRequest, SignupWithImageResponse,
            UpdatePhoneNumberRequest, User, UserDto, UserRegistrationRequest,
            VerifyNewPhoneOtpRequest, VerifyPinRequest, VerifyPinResetRequest,
            VerifyPinResetResponse, VerifyPinResponse, VerifyRecoveryEmailOtpRequest,
        },
        response::ApiResponse,
    },
    services::{AuthService, FirebaseService, JwtService},
};
use serde::{Deserialize, Serialize};
use actix_multipart::Multipart;
use actix_web::{body::None, web, HttpMessage, HttpRequest, HttpResponse};
use bytes::BytesMut;
use futures::{StreamExt, TryStreamExt};
use log::{error, info, warn};
use serde_json::Value as JsonValue;
use sqlx::{Pool, Postgres};

#[derive(Debug, Deserialize)]
pub struct SetTransactionPinRequest {
    pub pin: String,
}

#[derive(Debug, Deserialize)]
pub struct AddEmailRequest {
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct UsernameAvailabilityRequest {
    pub username: String,
}

#[derive(Debug, Serialize)]
pub struct UsernameAvailabilityResponse {
    pub available: bool,
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    // pub username: Option<String>,
    pub email: Option<String>,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub website: Option<String>,
    pub profile_image_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UserSearchRequest {
    pub search: String,
}

#[derive(Debug, Deserialize)]
pub struct BlockUnblockUserRequest {
    pub user_id: uuid::Uuid,
}

#[derive(Debug, Deserialize)]
pub struct ProfileImageRequest {
    pub image_id: String,
}

#[derive(Debug, Serialize)]
pub struct DirectUploadResponse {
    pub upload_url: String,
    pub image_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ImageUploadQuery {
    pub include_config: Option<bool>,
    pub provider: Option<String>,
    pub expiry: Option<String>,
}

#[derive(Serialize)]
struct ProfileImageUploadResponse {
    user: UserDto,
    image: ImageDetails,
}

#[derive(Serialize)]
struct ImageDetails {
    id: String,
    url: String,
    filename: String,
}

pub async fn search_users(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<UserSearchRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let users = auth_service.search_users(payload.search.clone()).await?;
    let user_dtos: Vec<UserDto> = users.into_iter().map(UserDto::from).collect();
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        user_dtos,
        "Users retrieved successfully",
    )))
}

pub async fn update_user(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<UpdateUserRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create services
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Get current user to check if they already have a profile image
    let current_user = auth_service.get_user_by_id(user_id).await?;

    // Handle profile image update if provided
    if let Some(image_id) = &payload.profile_image_id {
        // Validate the image exists in Cloudflare
        // match cloudflare_service.get_image_details(image_id).await {
        //     Ok(_) => {
        //         info!("Verified image exists in Cloudflare: {}", image_id);
        //     },
        //     Err(e) => {
        //         error!("Unable to verify image in Cloudflare: {}", e);
        //         return Err(AppError::ValidationError(format!("Invalid image ID: {}", image_id)));
        //     }
        // }

        // Tag the image with user metadata
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "user_id".to_string(),
            serde_json::Value::String(user_id.to_string()),
        );
        metadata.insert(
            "purpose".to_string(),
            serde_json::Value::String("profile".to_string()),
        );

        // Don't fail if metadata update fails - it's not critical
        let _ = cloudflare_service
            .update_image(image_id, Some(serde_json::Value::Object(metadata)))
            .await;

        // If user already has a profile image, delete it from Cloudflare
        if let Some(old_image_id) = &current_user.profile_image_id {
            // Only delete if it's different from the new one
            if old_image_id != image_id {
                // Attempt to delete but don't fail if deletion fails
                match cloudflare_service.delete_image(old_image_id).await {
                    Ok(_) => info!("Successfully deleted old profile image: {}", old_image_id),
                    Err(e) => warn!("Failed to delete old profile image {}: {}", old_image_id, e),
                }
            }
        }
    }

    // Update user with all provided fields
    let user_dto = auth_service
        .update_user(user_id, payload.into_inner())
        .await?;

    // Get image details if user has a profile image
    let image_details = if let Some(image_id) = &user_dto.profile_image_id {
        // Get the image URL
        let image_url = cloudflare_service.get_image_url(image_id);

        // Try to get additional details from Cloudflare
        let filename = match cloudflare_service.get_image_details(image_id).await {
            Ok(details) => details.filename,
            Err(_) => format!("profile_{}.jpg", image_id), // Fallback filename
        };

        Some(ProfileImageDetails {
            id: image_id.clone(),
            url: image_url,
            filename,
        })
    } else {
        None
    };

    // Create response with both user and image details
    let response = SignupWithImageResponse {
        user: user_dto,
        image: image_details,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(response, "User updated successfully")))
}

pub async fn complete_signup(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    signup_request: web::Json<CompleteSignupRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Received signup completion request for user_id: {}",
        user_id
    );

    // Instantiate the service
    // Consider creating a UserService for user profile related actions
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Call the service method
    let user_dto = auth_service
        .complete_user_signup(user_id, signup_request.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        user_dto,
        "User signup completed successfully",
    )))
}

/// Complete signup with profile image upload in one request
pub async fn complete_signup_with_image(
    req: HttpRequest,
    mut payload: Multipart,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user ID from middleware
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Received signup completion with image request for user_id: {}",
        user_id
    );

    // Create services
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Process multipart form data
    let mut user_data: Option<CompleteSignupRequest> = None;
    let mut filename = String::new();
    let mut content_type = String::new();
    let mut image_bytes = BytesMut::new();

    // Read the multipart form data
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;

        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "user_data" {
            // Parse JSON data for user signup
            let mut data = BytesMut::new();
            while let Some(chunk) = field.next().await {
                let chunk = chunk.map_err(|e| {
                    AppError::ValidationError(format!("Error reading user data: {}", e))
                })?;
                data.extend_from_slice(&chunk);
            }

            // Parse the JSON data
            user_data = Some(
                serde_json::from_slice::<CompleteSignupRequest>(&data).map_err(|e| {
                    AppError::ValidationError(format!("Invalid user data JSON: {}", e))
                })?,
            );
        } else if field_name == "profile_image" {
            // Process the image file
            filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("profile_image_{}.jpg", uuid::Uuid::new_v4()));

            content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());

            // Read the file content
            while let Some(chunk) = field.next().await {
                let data = chunk.map_err(|e| {
                    error!("Error reading image chunk: {}", e);
                    AppError::ValidationError(format!("Error reading file: {}", e))
                })?;
                image_bytes.extend_from_slice(&data);

                // Check size limit (10MB)
                if image_bytes.len() > 10_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 10MB)".to_string(),
                    ));
                }
            }
        }
    }

    // Ensure we have the required data
    let user_data = user_data
        .ok_or_else(|| AppError::ValidationError("Missing user_data field".to_string()))?;

    // Process and respond based on whether we have an image
    let mut image_details: Option<ProfileImageDetails> = None;
    let mut profile_image_id: Option<String> = None;

    // Upload image if provided
    if !image_bytes.is_empty() {
        info!(
            "Uploading profile image: {} ({} bytes)",
            filename,
            image_bytes.len()
        );

        // Create metadata for the image
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "user_id".to_string(),
            JsonValue::String(user_id.to_string()),
        );
        metadata.insert(
            "purpose".to_string(),
            JsonValue::String("profile".to_string()),
        );

        // Upload the image
        let cloudflare_result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                image_bytes.freeze(),
                &content_type,
                ImageOwnerType::User,
                ImageType::Profile,
                Some(JsonValue::Object(metadata.clone())),
                2, // max retries — keep worst-case (attempts * 10s timeout + backoff) under the client's 60s request timeout
            )
            .await?;

        // Set the image ID and prepare details for response
        profile_image_id = Some(cloudflare_result.id.clone());
        let image_url = cloudflare_service.get_image_url(&cloudflare_result.id);

        image_details = Some(ProfileImageDetails {
            id: cloudflare_result.id,
            url: image_url,
            filename,
        });
    }

    // Create a modified request with the image ID if available
    let mut signup_data = user_data;
    if let Some(id) = profile_image_id {
        signup_data.profile_image_id = Some(id);
    }

    // Complete the signup
    let user_dto = auth_service
        .complete_user_signup(user_id, signup_data)
        .await?;

    // Create the response
    let response = SignupWithImageResponse {
        user: user_dto,
        image: image_details,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "User signup completed successfully",
    )))
}

pub async fn set_transaction_pin(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<SetTransactionPinRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    auth_service
        .set_transaction_pin(user_id, payload.pin.clone())
        .await?;
    info!("Transaction pin set for user_id: {}", user_id);
    Ok(HttpResponse::Ok().json(ApiResponse::<None>::message_only(
        "Transaction pin set successfully",
    )))
}

pub async fn add_email(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<AddEmailRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let user_dto = auth_service
        .add_email(user_id, payload.email.clone())
        .await?;
    info!("Email added for user_id: {}", user_id);
    Ok(HttpResponse::Ok().json(ApiResponse::success(user_dto, "Email added successfully")))
}

pub async fn check_username_availability(
    pool: web::Data<Pool<Postgres>>,
    payload: web::Json<UsernameAvailabilityRequest>,
) -> Result<HttpResponse, AppError> {
    let username = payload.username.trim();
    if username.is_empty() {
        info!("Username is empty");
        return Ok(
            HttpResponse::BadRequest().json(ApiResponse::<()>::error("Username cannot be empty"))
        );
    }
    let auth_service = AuthService::new(pool.get_ref().clone(), Config::from_env());
    let available = auth_service.is_username_available(username).await?;
    info!("Username '{}' availability: {}", username, available);
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        UsernameAvailabilityResponse { available },
        "Username availability checked successfully",
    )))
}

pub async fn get_current_user(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Get the user
    let user = auth_service.get_user_by_id(user_id).await?;
    let user_dto = UserDto::from_user_with_store(user.clone(), pool.get_ref()).await?;

    // Add image details if user has a profile image
    let image_details = if let Some(image_id) = &user.profile_image_id {
        // Get the image URL
        let image_url = cloudflare_service.get_image_url(image_id);

        // Try to get additional details from Cloudflare
        // If we can't get details, just use what we have
        let filename = match cloudflare_service.get_image_details(image_id).await {
            Ok(details) => details.filename,
            Err(_) => format!("profile_{}.jpg", image_id), // Fallback filename
        };

        Some(ProfileImageDetails {
            id: image_id.clone(),
            url: image_url,
            filename,
        })
    } else {
        None
    };

    // Create response with both user and image details
    let response = SignupWithImageResponse {
        user: user_dto,
        image: image_details,
    };

    info!("User retrieved for user_id: {}", user_id);
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Current user retrieved successfully",
    )))
}

pub async fn init_reset_pin(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<UserRegistrationRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    // This will send a 6-digit code to the user's phone and return pin_id
    let otp_response = auth_service
        .initiate_pin_reset(request.phone_number.clone())
        .await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(otp_response, "success")))
}

pub async fn verify_pin_reset(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    redis_client: web::Data<redis::Client>,
    req: web::Json<VerifyPinResetRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let user_id = auth_service
        .verify_pin_reset(req.pin_id.clone(), req.code.clone())
        .await?;

    // Get user data
    let user = auth_service.get_user_by_id(user_id).await?;
    let user_dto = UserDto::from_user_with_store(user, pool.get_ref()).await?;

    // Generate JWT token
    let jwt_service = JwtService::new(
        config.auth.jwt_secret.clone(),
        config.auth.session_duration_hours,
    );
    let token = jwt_service.generate_user_token(user_id)?;

    // Store verification state in Redis for security (5 minutes expiration)
    let redis_key = format!("pin_reset_verified:{}", user_id);
    let mut conn = redis_client
        .get_connection()
        .map_err(|e| AppError::RedisError(e.to_string()))?;

    let _: () = redis::cmd("SET")
        .arg(&redis_key)
        .arg("1")
        .arg("EX")
        .arg(300) // 5 minutes in seconds
        .query(&mut conn)
        .map_err(|e| AppError::RedisError(e.to_string()))?;

    let response = VerifyPinResetResponse {
        verified: true,
        message: "PIN reset verification successful. You can now reset your PIN.".to_string(),
        user: user_dto,
        token,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(response, "Verification successful")))
}

pub async fn reset_transaction_pin(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    redis_client: web::Data<redis::Client>,
    payload: web::Json<ResetPinRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from middleware
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    // Check Redis for verification state - user must verify first
    let redis_key = format!("pin_reset_verified:{}", user.user_id);
    let mut conn = redis_client
        .get_connection()
        .map_err(|e| AppError::RedisError(e.to_string()))?;

    let verification_exists: Option<String> = redis::cmd("GET")
        .arg(&redis_key)
        .query(&mut conn)
        .map_err(|e| AppError::RedisError(e.to_string()))?;

    if verification_exists.is_none() {
        return Err(AppError::BadRequestError(
            "PIN reset verification required. Please verify your identity first.".to_string(),
        ));
    }

    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    auth_service
        .reset_transaction_pin(user.user_id, payload.pin.clone())
        .await?;

    // Clear verification state from Redis after successful reset
    let _: () = redis::cmd("DEL")
        .arg(&redis_key)
        .query(&mut conn)
        .map_err(|e| AppError::RedisError(e.to_string()))?;

    Ok(HttpResponse::Ok().json(ApiResponse::<Option<()>>::success(
        None,
        "Transaction pin reset successfully",
    )))
}

pub async fn generate_profile_image_upload_url(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<ImageUploadQuery>,
) -> Result<HttpResponse, AppError> {
    // Check if client wants to use Firebase
    let provider = query.provider.clone().unwrap_or_else(|| "cloudflare".to_string());
    
    if provider.to_lowercase() == "firebase" {
        return generate_firebase_upload_url(req, config, query).await;
    }

    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Check if client wants validation config included
    let include_config = query.include_config.unwrap_or(false);

    // Generate upload URL with optional config
    let upload_response = cloudflare_service
        .generate_upload_url_with_config(include_config)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        upload_response,
        "Upload URL generated successfully",
    )))
}

pub async fn generate_firebase_upload_url(
    req: HttpRequest,
    config: web::Data<Config>,
    query: web::Query<ImageUploadQuery>,
) -> Result<HttpResponse, AppError> {
    let firebase_service = FirebaseService::new(config.get_ref());
    
    // Attempt to get authenticated user, but don't fail if not present (allows signup flow)
    let extensions = req.extensions();
    let user_id_str = extensions.get::<AuthenticatedUser>()
        .map(|u| u.user_id.to_string())
        .unwrap_or_else(|| "temp".to_string());
    
    let file_path = format!("profiles/{}/profile_{}.jpg", user_id_str, uuid::Uuid::new_v4());
    let content_type = "image/jpeg";
    
    let signed_url = firebase_service.generate_signed_upload_url(&file_path, content_type).await?;
    
    #[derive(Serialize)]
    struct FirebaseUploadResponse {
        upload_url: String,
        file_path: String,
        content_type: String,
        storage_bucket: String,
    }
    
    let response = FirebaseUploadResponse {
        upload_url: signed_url,
        file_path,
        content_type: content_type.to_string(),
        storage_bucket: firebase_service.storage_bucket.clone(),
    };
    
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Firebase upload URL generated successfully",
    )))
}

// Update user's profile image
pub async fn update_profile_image(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<ProfileImageRequest>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create auth service
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get current user to check if they already have a profile image
    let current_user = auth_service.get_user_by_id(user_id).await?;

    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Validate the image exists in Cloudflare
    let image_id = &payload.image_id;
    match cloudflare_service.get_image_details(image_id).await {
        Ok(_) => {
            info!("Verified image exists in Cloudflare: {}", image_id);
        }
        Err(e) => {
            error!("Unable to verify image in Cloudflare: {}", e);
            return Err(AppError::ValidationError(format!(
                "Invalid image ID: {}",
                image_id
            )));
        }
    }

    // Tag the image with user metadata
    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "user_id".to_string(),
        serde_json::Value::String(user_id.to_string()),
    );
    metadata.insert(
        "purpose".to_string(),
        serde_json::Value::String("profile".to_string()),
    );

    // Don't fail if metadata update fails - it's not critical
    let _ = cloudflare_service
        .update_image(image_id, Some(serde_json::Value::Object(metadata)))
        .await;

    // If user already has a profile image, delete it from Cloudflare
    if let Some(old_image_id) = &current_user.profile_image_id {
        // Only delete if it's different from the new one
        if old_image_id != image_id {
            // Attempt to delete but don't fail if deletion fails
            match cloudflare_service.delete_image(old_image_id).await {
                Ok(_) => info!("Successfully deleted old profile image: {}", old_image_id),
                Err(e) => warn!("Failed to delete old profile image {}: {}", old_image_id, e),
            }
        }
    }

    // Update user's profile_image_id
    let updated_user = sqlx::query_as::<_, User>(
        "UPDATE users SET profile_image_id = $1, updated_at = NOW() WHERE id = $2 RETURNING *",
    )
    .bind(image_id)
    .bind(user_id)
    .fetch_one(pool.get_ref())
    .await?;

    let user_dto = UserDto::from_user_with_store(updated_user, pool.get_ref()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        user_dto,
        "Profile image updated successfully",
    )))
}

pub async fn delete_profile_image(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create auth service
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get current user to check if they have a profile image
    let current_user = auth_service.get_user_by_id(user_id).await?;

    // If user has a profile image, delete it from Cloudflare
    if let Some(image_id) = current_user.profile_image_id {
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());

        // Attempt to delete from Cloudflare
        match cloudflare_service.delete_image(&image_id).await {
            Ok(_) => info!(
                "Successfully deleted profile image from Cloudflare: {}",
                image_id
            ),
            Err(e) => {
                // Log error but continue - we still want to remove the reference from the user
                warn!("Failed to delete profile image from Cloudflare: {}", e);
            }
        }
    } else {
        info!("User {} has no profile image to delete", user_id);
    }

    // Update user's profile_image_id to NULL
    let updated_user = sqlx::query_as::<_, User>(
        "UPDATE users SET profile_image_id = NULL, updated_at = NOW() WHERE id = $1 RETURNING *",
    )
    .bind(user_id)
    .fetch_one(pool.get_ref())
    .await?;

    let user_dto = UserDto::from_user_with_store(updated_user, pool.get_ref()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        user_dto,
        "Profile image deleted successfully",
    )))
}

pub async fn delete_account(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("Account deletion request received for user_id: {}", user_id);

    // Extract IP address and user agent for logging
    let ip_address = req
        .connection_info()
        .realip_remote_addr()
        .map(|s| s.to_string())
        .or_else(|| {
            req.headers()
                .get("x-forwarded-for")
                .and_then(|h| h.to_str().ok())
                .map(|s| s.split(',').next().unwrap_or("").trim().to_string())
        })
        .or_else(|| {
            req.headers()
                .get("x-real-ip")
                .and_then(|h| h.to_str().ok())
                .map(|s| s.to_string())
        });

    let user_agent = req
        .headers()
        .get("user-agent")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());

    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let existing_user = auth_service.get_user_by_id(user_id).await?;
    let profile_image_id = existing_user.profile_image_id.clone();

    // Prepare metadata for deletion log
    let mut metadata = serde_json::Map::new();
    if let Some(ref email) = existing_user.email {
        metadata.insert(
            "email".to_string(),
            serde_json::Value::String(email.clone()),
        );
    }
    metadata.insert(
        "phone_number".to_string(),
        serde_json::Value::String(existing_user.phone_number.clone()),
    );
    metadata.insert(
        "role".to_string(),
        serde_json::Value::String(existing_user.role.to_string()),
    );
    if let Some(ref profile_image_id) = profile_image_id {
        metadata.insert(
            "profile_image_id".to_string(),
            serde_json::Value::String(profile_image_id.clone()),
        );
    }

    // Record the account deletion in the logs BEFORE deletion
    // This ensures we capture all user data before it's soft-deleted
    let ip_address_str = ip_address.as_deref();
    if let Err(e) = sqlx::query(
        r#"
        INSERT INTO account_deletion_logs (
            user_id, ip_address, user_agent, metadata, deleted_at
        ) VALUES ($1, $2::inet, $3, $4, NOW())
        "#,
    )
    .bind(user_id)
    .bind(ip_address_str)
    .bind(user_agent.as_deref())
    .bind(serde_json::Value::Object(metadata))
    .execute(pool.get_ref())
    .await
    {
        // Log the error but don't fail the deletion - logging is important but not critical
        error!("Failed to log account deletion for user {}: {}", user_id, e);
        warn!("Continuing with account deletion despite logging failure");
    } else {
        info!("Account deletion logged for user_id: {}", user_id);
    }

    // Delete profile image from Cloudflare if it exists
    if let Some(image_id) = profile_image_id {
        info!(
            "Deleting profile image {} from Cloudflare for user {}",
            image_id, user_id
        );
        let cloudflare_service = CloudflareService::new(config.get_ref().clone());
        if let Err(err) = cloudflare_service.delete_image(&image_id).await {
            warn!(
                "Failed to delete profile image {} from Cloudflare during account deletion: {}",
                image_id, err
            );
            // Continue with account deletion even if image deletion fails
        } else {
            info!(
                "Successfully deleted profile image {} from Cloudflare",
                image_id
            );
        }
    }

    // Delete the user account (this will also clean up wallets, transactions, and stores)
    auth_service.delete_user_account(user_id).await?;

    info!(
        "Account deletion completed successfully for user_id: {} (logged with IP: {:?}, UA: {:?})",
        user_id, ip_address, user_agent
    );
    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Account deleted successfully",
    )))
}

pub async fn upload_profile_image(
    req: HttpRequest,
    mut payload: Multipart,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Create Cloudflare service
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Create auth service
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Get current user to check if they already have a profile image
    let current_user = auth_service.get_user_by_id(user_id).await?;

    // Process the multipart form data
    let mut filename = String::new();
    let mut content_type = String::new();
    let mut bytes = BytesMut::new();

    // Read the file from the multipart payload
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;

        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "file" {
            filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("profile_image_{}.jpg", uuid::Uuid::new_v4()));

            content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "image/jpeg".to_string());

            // Read the file content chunk by chunk
            while let Some(chunk) = field.next().await {
                let data = chunk.map_err(|e| {
                    error!("Error reading file chunk: {}", e);
                    AppError::ValidationError(format!("Error reading file: {}", e))
                })?;
                bytes.extend_from_slice(&data);

                // Check for reasonable size limits to prevent memory issues
                if bytes.len() > 10_000_000 {
                    // 10MB limit
                    return Err(AppError::ValidationError("File too large".to_string()));
                }
            }
        }
    }

    if bytes.is_empty() {
        return Err(AppError::ValidationError("No file provided".to_string()));
    }

    info!(
        "Uploading profile image: {} ({} bytes)",
        filename,
        bytes.len()
    );

    // Optional metadata with user information
    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "user_id".to_string(),
        serde_json::Value::String(user_id.to_string()),
    );
    metadata.insert(
        "purpose".to_string(),
        serde_json::Value::String("profile".to_string()),
    );

    // Upload the image with retry logic (3 retries)
    let cloudflare_result = cloudflare_service
        .upload_image_with_retry(
            &filename,
            bytes.freeze(),
            &content_type,
            ImageOwnerType::User,
            ImageType::Profile,
            Some(serde_json::Value::Object(metadata.clone())),
            3, // max_retries
        )
        .await?;

    // Get the image ID from the result
    let image_id = cloudflare_result.id;

    // If user already has a profile image, delete it from Cloudflare
    if let Some(old_image_id) = &current_user.profile_image_id {
        // Only delete if it's different from the new one
        if old_image_id != &image_id {
            // Attempt to delete but don't fail if deletion fails
            match cloudflare_service.delete_image(old_image_id).await {
                Ok(_) => info!("Successfully deleted old profile image: {}", old_image_id),
                Err(e) => warn!("Failed to delete old profile image {}: {}", old_image_id, e),
            }
        }
    }

    // Update user's profile_image_id
    let updated_user = sqlx::query_as::<_, User>(
        "UPDATE users SET profile_image_id = $1, updated_at = NOW() WHERE id = $2 RETURNING *",
    )
    .bind(&image_id)
    .bind(user_id)
    .fetch_one(pool.get_ref())
    .await?;

    let user_dto = UserDto::from_user_with_store(updated_user, pool.get_ref()).await?;

    // Get the public URL for the image
    let image_url = cloudflare_service.get_image_url(&image_id);

    let response = ProfileImageUploadResponse {
        user: user_dto,
        image: ImageDetails {
            id: image_id,
            url: image_url,
            filename,
        },
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Profile image uploaded successfully",
    )))
}

pub async fn verify_transaction_pin(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<VerifyPinRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let is_valid = auth_service
        .verify_transaction_pin(user_id, payload.pin.clone())
        .await?;

    info!(
        "Transaction pin verification for user_id: {}, result: {}",
        user_id, is_valid
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        VerifyPinResponse { is_valid },
        if is_valid {
            "PIN verification successful"
        } else {
            "Invalid PIN"
        },
    )))
}

// Account recovery handlers
pub async fn initiate_account_recovery(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<InitiateAccountRecoveryRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .initiate_account_recovery(payload.email.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Recovery process initiated successfully",
    )))
}

pub async fn verify_recovery_email_otp(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<VerifyRecoveryEmailOtpRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .verify_recovery_email_otp(payload.email.clone(), payload.otp_code.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Email OTP verified successfully",
    )))
}

pub async fn update_phone_number_for_recovery(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<UpdatePhoneNumberRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .update_phone_number_for_recovery(
            payload.recovery_session_id.clone(),
            payload.new_phone_number.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "OTP sent to new phone number",
    )))
}

pub async fn verify_new_phone_otp(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<VerifyNewPhoneOtpRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .verify_new_phone_otp(
            payload.recovery_session_id.clone(),
            payload.otp_code.clone(),
            payload.pin_id.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Phone number verified successfully",
    )))
}

pub async fn complete_account_recovery(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<CompleteAccountRecoveryRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .complete_account_recovery(
            payload.recovery_session_id.clone(),
            payload.new_transaction_pin.clone(),
        )
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Account recovery completed successfully",
    )))
}

// Email verification handlers
pub async fn send_email_verification(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<crate::models::auth::user::SendEmailVerificationRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .send_email_verification(payload.email.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Verification code sent to your email",
    )))
}

pub async fn verify_email(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<crate::models::auth::user::VerifyEmailRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());
    let response = auth_service
        .verify_email(payload.email.clone(), payload.otp_code.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Email verified successfully",
    )))
}

#[derive(Debug, Deserialize)]
pub struct UpdateDeviceTokenRequest {
    pub device_token: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateVoipTokenRequest {
    pub voip_token: String,
    #[serde(default)]
    pub device_identifier: Option<String>, // Optional unique device ID
}

#[derive(Debug, Deserialize)]
pub struct UpdatePushTokensRequest {
    pub apns_token: Option<String>,
    pub fcm_token: Option<String>,
    pub platform: String, // "ios" or "android"
}

/// Update user's device token for push notifications
pub async fn update_device_token(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    body: web::Json<UpdateDeviceTokenRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Validate device token is not empty
    if body.device_token.trim().is_empty() {
        return Err(AppError::ValidationError(
            "Device token cannot be empty".to_string(),
        ));
    }

    // Update device token in database
    sqlx::query("UPDATE users SET device_token = $1, updated_at = NOW() WHERE id = $2")
        .bind(&body.device_token)
        .bind(user_id)
        .execute(pool.get_ref())
        .await?;

    info!("Device token updated for user_id: {}", user_id);

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        (),
        "Device token updated successfully",
    )))
}

/// Update user's VoIP token for iOS push notifications
/// Supports multiple devices - appends token instead of replacing
pub async fn update_voip_token(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    body: web::Json<UpdateVoipTokenRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Validate VoIP token is not empty
    if body.voip_token.trim().is_empty() {
        return Err(AppError::ValidationError(
            "VoIP token cannot be empty".to_string(),
        ));
    }

    // Generate device_identifier from token or use provided value
    let device_identifier = body.device_identifier
        .clone()
        .unwrap_or_else(|| body.voip_token.clone());

    // INSERT new device token (multi-device support)
    // ON CONFLICT updates if same device re-registers (idempotent)
    // This allows multiple devices per user
    let result = sqlx::query(
        r#"
        INSERT INTO user_devices (user_id, voip_token, device_identifier, platform, updated_at)
        VALUES ($1, $2, $3, 'ios', NOW())
        ON CONFLICT (user_id, device_identifier)
        DO UPDATE SET 
            voip_token = $2,
            updated_at = NOW()
        "#,
    )
    .bind(user_id)
    .bind(&body.voip_token)
    .bind(&device_identifier)
    .execute(pool.get_ref())
    .await?;

    info!(
        "VoIP token registered for user_id: {} (device: {}, affected rows: {})",
        user_id,
        device_identifier,
        result.rows_affected()
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "VoIP token registered successfully")))
}

/// Delete a specific VoIP token (for logout/device removal)
pub async fn delete_voip_token(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    body: web::Json<UpdateVoipTokenRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Delete the specific device token
    let result = sqlx::query(
        r#"
        DELETE FROM user_devices
        WHERE user_id = $1 AND voip_token = $2
        "#,
    )
    .bind(user_id)
    .bind(&body.voip_token)
    .execute(pool.get_ref())
    .await?;

    info!(
        "VoIP token deleted for user_id: {} (affected rows: {})",
        user_id,
        result.rows_affected()
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "VoIP token deleted successfully")))
}

/// Update user's push notification tokens (APNS for iOS, FCM for Android)
/// This endpoint handles both iOS (apns_token) and Android (fcm_token) registration
/// Supports multiple devices per user
pub async fn update_push_tokens(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    body: web::Json<UpdatePushTokensRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Validate platform
    if body.platform != "ios" && body.platform != "android" {
        return Err(AppError::ValidationError(
            "Platform must be 'ios' or 'android'".to_string(),
        ));
    }

    // Generate device_identifier from the provided token (similar to update_voip_token)
    // Use apns_token for iOS, fcm_token for Android
    let device_identifier = if body.platform == "ios" {
        body.apns_token.clone()
            .ok_or_else(|| AppError::ValidationError("apns_token required for iOS platform".to_string()))?
    } else {
        body.fcm_token.clone()
            .ok_or_else(|| AppError::ValidationError("fcm_token required for Android platform".to_string()))?
    };

    // UPSERT: Insert or update the user device record (multi-device support)
    // ON CONFLICT with the new composite primary key (user_id, device_identifier)
    let result = sqlx::query(
        r#"
        INSERT INTO user_devices (user_id, apns_token, fcm_token, device_identifier, platform, updated_at)
        VALUES ($1, $2, $3, $4, $5, NOW())
        ON CONFLICT (user_id, device_identifier)
        DO UPDATE SET 
            apns_token = COALESCE($2, user_devices.apns_token),
            fcm_token = COALESCE($3, user_devices.fcm_token),
            platform = $5,
            updated_at = NOW()
        "#,
    )
    .bind(user_id)
    .bind(&body.apns_token)
    .bind(&body.fcm_token)
    .bind(&device_identifier)
    .bind(&body.platform)
    .execute(pool.get_ref())
    .await?;

    info!(
        "Push tokens updated for user_id: {} (device: {}, platform: {}, apns: {}, fcm: {}, affected rows: {})",
        user_id,
        device_identifier,
        body.platform,
        body.apns_token.is_some(),
        body.fcm_token.is_some(),
        result.rows_affected()
    );

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        (),
        "Push tokens updated successfully",
    )))
}

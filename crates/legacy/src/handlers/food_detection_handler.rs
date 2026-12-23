use crate::config::Config;
use crate::errors::AppError;
use crate::models::food_detection::{
    FoodDetectionData, FoodDetectionResponse, ProcessedFoodDetectionRequest,
};
use crate::services::{
    cloudflare_service::{CloudflareService, ImageOwnerType, ImageType},
    GeminiService,
};
use actix_multipart::Multipart;
use actix_web::{web, HttpResponse, Result};
use bytes::Bytes;
use futures_util::TryStreamExt;
use uuid::Uuid;

pub struct FoodDetectionHandler {
    gemini_service: GeminiService,
    cloudflare_service: CloudflareService,
}

impl FoodDetectionHandler {
    pub fn new(config: &Config) -> Result<Self, AppError> {
        let gemini_service = GeminiService::new(&config.google)?;
        let cloudflare_service = CloudflareService::new(config.clone());

        Ok(Self {
            gemini_service,
            cloudflare_service,
        })
    }

    pub async fn detect_food(&self, mut payload: Multipart) -> Result<HttpResponse, AppError> {
        // Extract image from multipart form data
        let processed_request = self.extract_image_from_multipart(&mut payload).await?;

        // Validate image type
        if !processed_request.is_valid_image_type() {
            return Ok(
                HttpResponse::BadRequest().json(FoodDetectionResponse::error(format!(
                    "Unsupported image type: {}. Supported types: JPEG, PNG, WebP, GIF",
                    processed_request.mime_type
                ))),
            );
        }

        // Validate image size (max 10MB)
        const MAX_SIZE: usize = 10 * 1024 * 1024; // 10MB
        if processed_request.image_data.len() > MAX_SIZE {
            return Ok(
                HttpResponse::BadRequest().json(FoodDetectionResponse::error(
                    "Image size too large. Maximum size is 10MB".to_string(),
                )),
            );
        }

        // Generate unique image ID
        let image_id = Uuid::new_v4().to_string();
        let file_extension = processed_request.get_file_extension();
        let filename = format!("{}.{}", image_id, file_extension);

        // Upload image to Cloudflare in parallel with Gemini processing
        let cloudflare_future = self.cloudflare_service.upload_image(
            &filename,
            Bytes::from(processed_request.image_data.clone()),
            &processed_request.mime_type,
            ImageOwnerType::User,
            ImageType::Product,
            None,
        );

        let gemini_future = self
            .gemini_service
            .detect_food_from_image(&processed_request.image_data, &processed_request.mime_type);

        // Execute both operations concurrently
        let (cloudflare_result, gemini_result) =
            tokio::try_join!(cloudflare_future, gemini_future)?;

        // Create response data
        let image_url = self.cloudflare_service.get_image_url(&cloudflare_result.id);
        let food_data = FoodDetectionData::new(gemini_result, image_url, image_id);

        Ok(HttpResponse::Ok().json(FoodDetectionResponse::success(food_data)))
    }

    async fn extract_image_from_multipart(
        &self,
        payload: &mut Multipart,
    ) -> Result<ProcessedFoodDetectionRequest, AppError> {
        let mut image_data = Vec::new();
        let mut mime_type = String::new();
        let mut filename: Option<String> = None;
        let mut found_image = false;

        while let Some(mut field) = payload.try_next().await.map_err(|e| {
            AppError::ValidationError(format!("Failed to read multipart field: {}", e))
        })? {
            let content_disposition = field.content_disposition();

            // Check if this field contains an image
            if let Some(cd) = content_disposition {
                if let Some(field_name) = cd.get_name() {
                    if field_name == "image" || field_name == "file" {
                        // Get content type
                        if let Some(content_type) = field.content_type() {
                            mime_type = content_type.to_string();
                        } else {
                            mime_type = "image/jpeg".to_string(); // Default fallback
                        }

                        // Get filename if available
                        if let Some(fname) = cd.get_filename() {
                            filename = Some(fname.to_string());
                        }

                        // Read image data
                        while let Some(chunk) = field.try_next().await.map_err(|e| {
                            AppError::ValidationError(format!("Failed to read image chunk: {}", e))
                        })? {
                            image_data.extend_from_slice(&chunk);
                        }

                        found_image = true;
                        break;
                    }
                }
            }
        }

        if !found_image || image_data.is_empty() {
            return Err(AppError::ValidationError(
                "No image found in request. Please provide an image file in the 'image' or 'file' field".to_string()
            ));
        }

        Ok(ProcessedFoodDetectionRequest::new(
            image_data, mime_type, filename,
        ))
    }
}

// Handler function for the endpoint
pub async fn detect_food_handler(
    config: web::Data<Config>,
    payload: Multipart,
) -> Result<HttpResponse, AppError> {
    let handler = FoodDetectionHandler::new(&config)?;
    handler.detect_food(payload).await
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct FoodDetectionResponse {
    pub success: bool,
    pub message: String,
    pub data: Option<FoodDetectionData>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FoodDetectionData {
    pub food_description: String,
    pub image_url: String,
    pub image_id: String,
    pub detected_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FoodDetectionRequest {
    // This will be handled via multipart form data
    // The actual image will be extracted from the multipart stream
}

#[derive(Debug)]
pub struct ProcessedFoodDetectionRequest {
    pub image_data: Vec<u8>,
    pub mime_type: String,
    pub filename: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FoodDetectionError {
    pub success: bool,
    pub message: String,
    pub error_code: Option<String>,
}

impl FoodDetectionResponse {
    pub fn success(data: FoodDetectionData) -> Self {
        Self {
            success: true,
            message: "Food detection completed successfully".to_string(),
            data: Some(data),
        }
    }

    pub fn error(message: String) -> Self {
        Self {
            success: false,
            message,
            data: None,
        }
    }
}

impl FoodDetectionData {
    pub fn new(food_description: String, image_url: String, image_id: String) -> Self {
        Self {
            food_description,
            image_url,
            image_id,
            detected_at: chrono::Utc::now(),
        }
    }
}

impl ProcessedFoodDetectionRequest {
    pub fn new(image_data: Vec<u8>, mime_type: String, filename: Option<String>) -> Self {
        Self {
            image_data,
            mime_type,
            filename,
        }
    }

    pub fn is_valid_image_type(&self) -> bool {
        matches!(
            self.mime_type.as_str(),
            "image/jpeg" | "image/jpg" | "image/png" | "image/webp" | "image/gif"
        )
    }

    pub fn get_file_extension(&self) -> String {
        match self.mime_type.as_str() {
            "image/jpeg" | "image/jpg" => "jpg".to_string(),
            "image/png" => "png".to_string(),
            "image/webp" => "webp".to_string(),
            "image/gif" => "gif".to_string(),
            _ => "jpg".to_string(), // Default fallback
        }
    }
}

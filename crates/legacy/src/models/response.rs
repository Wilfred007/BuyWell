use serde::{Deserialize, Serialize};

/// ApiResponse is a standardized response format for all API endpoints
/// that matches the frontend's expected structure.
#[derive(Debug, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub success: bool,
    pub message: String,
    pub data: Option<T>,
}

impl<T> ApiResponse<T> {
    /// Creates a success response with the given data and message
    pub fn success(data: T, message: &str) -> Self {
        Self {
            success: true,
            message: message.to_string(),
            data: Some(data),
        }
    }

    /// Creates an error response with the given message and no data
    pub fn error(message: &str) -> Self {
        Self {
            success: false,
            message: message.to_string(),
            data: None,
        }
    }

    /// Creates a success response with only a message and no data
    pub fn message_only(message: &str) -> ApiResponse<()> {
        ApiResponse {
            success: true,
            message: message.to_string(),
            data: None,
        }
    }

    /// Create a failure response with a message and data
    pub fn message_and_data(data: T, message: &str) -> Self {
        Self {
            success: false,
            message: message.to_string(),
            data: Some(data),
        }
    }
}

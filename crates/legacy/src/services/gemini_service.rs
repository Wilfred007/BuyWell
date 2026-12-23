use crate::config::GoogleConfig;
use crate::errors::AppError;
use base64::{engine::general_purpose, Engine as _};
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct GeminiService {
    client: Client,
    api_key: String,
    base_url: String,
}

#[derive(Debug, Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
}

#[derive(Debug, Serialize)]
struct GeminiContent {
    parts: Vec<GeminiPart>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum GeminiPart {
    Text { text: String },
    InlineData { inline_data: InlineData },
}

#[derive(Debug, Serialize)]
struct InlineData {
    mime_type: String,
    data: String,
}

#[derive(Debug, Deserialize)]
struct GeminiResponse {
    candidates: Vec<GeminiCandidate>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidate {
    content: GeminiResponseContent,
}

#[derive(Debug, Deserialize)]
struct GeminiResponseContent {
    parts: Vec<GeminiResponsePart>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponsePart {
    text: String,
}

#[derive(Debug, Deserialize)]
struct GeminiError {
    error: GeminiErrorDetails,
}

#[derive(Debug, Deserialize)]
struct GeminiErrorDetails {
    code: i32,
    message: String,
    status: String,
}

impl GeminiService {
    pub fn new(config: &GoogleConfig) -> Result<Self, AppError> {
        let api_key = config
            .gemini_api_key
            .as_ref()
            .ok_or_else(|| {
                AppError::ConfigurationError("GOOGLE_GEMINI_API_KEY not configured".to_string())
            })?
            .clone();

        let client = Client::new();
        let base_url = "https://generativelanguage.googleapis.com/v1beta/models".to_string();

        Ok(Self {
            client,
            api_key,
            base_url,
        })
    }

    pub async fn detect_food_from_image(
        &self,
        image_data: &[u8],
        mime_type: &str,
    ) -> Result<String, AppError> {
        // Encode image to base64
        let base64_image = general_purpose::STANDARD.encode(image_data);

        // Create the request payload
        let request = GeminiRequest {
            contents: vec![GeminiContent {
                parts: vec![
                    GeminiPart::Text {
                        text: "Analyze this image and identify the type of food or item shown. Provide a brief, clear description of the food or items you can see. Focus on the main food type or item and be concise.".to_string(),
                    },
                    GeminiPart::InlineData {
                        inline_data: InlineData {
                            mime_type: mime_type.to_string(),
                            data: base64_image,
                        },
                    },
                ],
            }],
        };

        // Make the API request
        let url = format!(
            "{}/gemini-2.5-flash:generateContent?key={}",
            self.base_url, self.api_key
        );

        let response = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Gemini API request failed: {}", e))
            })?;

        let status = response.status();
        let response_text = response.text().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to read Gemini response: {}", e))
        })?;

        if !status.is_success() {
            // Try to parse error response
            if let Ok(error_response) = serde_json::from_str::<GeminiError>(&response_text) {
                return Err(AppError::ExternalServiceError(format!(
                    "Gemini API error: {} - {}",
                    error_response.error.code, error_response.error.message
                )));
            } else {
                return Err(AppError::ExternalServiceError(format!(
                    "Gemini API error: {} - {}",
                    status, response_text
                )));
            }
        }

        // Parse successful response
        let gemini_response: GeminiResponse =
            serde_json::from_str(&response_text).map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to parse Gemini response: {}", e))
            })?;

        // Extract the text from the first candidate
        let food_description = gemini_response
            .candidates
            .first()
            .and_then(|candidate| candidate.content.parts.first())
            .map(|part| part.text.clone())
            .ok_or_else(|| {
                AppError::ExternalServiceError(
                    "No food description found in Gemini response".to_string(),
                )
            })?;

        Ok(food_description)
    }

    pub async fn detect_food_from_url(&self, image_url: &str) -> Result<String, AppError> {
        // Download the image
        let response = self.client.get(image_url).send().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to download image: {}", e))
        })?;

        if !response.status().is_success() {
            return Err(AppError::ExternalServiceError(format!(
                "Failed to download image: HTTP {}",
                response.status()
            )));
        }

        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|ct| ct.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();

        let image_data = response.bytes().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to read image data: {}", e))
        })?;

        self.detect_food_from_image(&image_data, &content_type)
            .await
    }

    /// Translate natural language query to Typesense search parameters
    pub async fn translate_natural_query_to_typesense(
        &self,
        natural_query: &str,
    ) -> Result<TypesenseQuery, AppError> {
        let prompt = format!(
            r#"You are a search query translator. Convert the following natural language query into structured Typesense search parameters.

Natural language query: "{}"

You must respond with ONLY a valid JSON object in this exact format:
{{
  "q": "search terms for product names and descriptions",
  "filter_by": "optional filter conditions (e.g., price:>=10 && price:<=50, category_id:1)",
  "sort_by": "optional sort field (e.g., price:asc, price:desc)"
}}

Rules:
1. Extract main search terms for the "q" field - focus on product names, food items, descriptions
2. Convert price ranges, categories, or other filters to "filter_by" syntax
3. Identify sorting preferences for "sort_by" field
4. Use empty string "" for fields that don't apply
5. For price filters, use format: price:>=min && price:<=max
6. For category filters, use format: category_id:number
7. For store filters, use format: store_id:"store_id_value"
8. Respond with ONLY the JSON object, no explanations

Examples:
- "cheap rice under 20 dollars" → {{"q": "rice", "filter_by": "price:<=20", "sort_by": "price:asc"}}
- "expensive goose meat" → {{"q": "goose meat", "filter_by": "", "sort_by": "price:desc"}}
- "mala sauce between 10 and 30 dollars" → {{"q": "mala sauce", "filter_by": "price:>=10 && price:<=30", "sort_by": ""}}
"#,
            natural_query
        );

        let request = GeminiRequest {
            contents: vec![GeminiContent {
                parts: vec![GeminiPart::Text { text: prompt }],
            }],
        };

        let url = format!(
            "{}/gemini-1.5-flash:generateContent?key={}",
            self.base_url, self.api_key
        );

        let response = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Gemini API request failed: {}", e))
            })?;

        if !response.status().is_success() {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(AppError::ExternalServiceError(format!(
                "Gemini API error: {}",
                error_text
            )));
        }

        let gemini_response: GeminiResponse = response.json().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to parse Gemini response: {}", e))
        })?;

        if gemini_response.candidates.is_empty() {
            return Err(AppError::ExternalServiceError(
                "No response from Gemini".to_string(),
            ));
        }

        let response_text = &gemini_response.candidates[0].content.parts[0].text;

        // Extract JSON from markdown code blocks if present
        let json_text = if response_text.contains("```json") {
            // Extract content between ```json and ```
            response_text
                .split("```json")
                .nth(1)
                .and_then(|s| s.split("```").next())
                .unwrap_or(response_text)
                .trim()
        } else {
            response_text.trim()
        };

        // Parse the JSON response from Gemini
        let typesense_query: TypesenseQuery = serde_json::from_str(json_text).map_err(|e| {
            AppError::ExternalServiceError(format!(
                "Failed to parse Typesense query from Gemini response: {}. Response was: {}",
                e, json_text
            ))
        })?;

        Ok(typesense_query)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TypesenseQuery {
    pub q: String,
    pub filter_by: String,
    pub sort_by: String,
}

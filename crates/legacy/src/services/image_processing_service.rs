use crate::config::Config;
use crate::errors::AppError;
#[cfg(feature = "clip")]
use crate::services::clip_service::ClipService;
use crate::services::cloudflare_service::CloudflareService;
use crate::services::qdrant_service::QdrantService;
use log::{debug, error, info, warn};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;

// Google Cloud Vision API response structures
#[derive(Debug, Serialize, Deserialize)]
pub struct GoogleVisionResponse {
    pub responses: Vec<AnnotateImageResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AnnotateImageResponse {
    #[serde(default)]
    pub label_annotations: Vec<EntityAnnotation>,
    #[serde(default)]
    pub error: Option<Status>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EntityAnnotation {
    pub mid: String,
    pub description: String,
    pub score: f32,
    pub topicality: f32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Status {
    pub code: i32,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GoogleVisionRequest {
    pub requests: Vec<AnnotateImageRequest>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AnnotateImageRequest {
    pub image: Image,
    pub features: Vec<Feature>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Image {
    pub source: ImageSource,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ImageSource {
    pub image_uri: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Feature {
    #[serde(rename = "type")]
    pub feature_type: String,
    pub max_results: i32,
}

#[derive(Debug)]
pub struct ImageProcessingService {
    db: Arc<PgPool>,
    config: Config,
    http_client: Client,
    cloudflare_service: CloudflareService,
    #[cfg(feature = "clip")]
    clip_service: Option<ClipService>,
    qdrant_service: QdrantService,
}

/// Structure to hold queue item data
#[derive(Debug)]
struct ImageQueueItem {
    pub id: i32,
    pub product_image_id: i32,
    pub image_id: String,
    pub status: String,
    pub attempts: i32,
    pub last_attempt_at: Option<chrono::DateTime<chrono::Utc>>,
    pub error_message: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl ImageProcessingService {
    pub async fn new(db: Arc<PgPool>, config: Config) -> Result<Self, AppError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| Client::new());

        let cloudflare_service = CloudflareService::new(config.clone());

        #[cfg(feature = "clip")]
        let clip_service = if config.clip.install_enabled {
            match ClipService::new(config.clip.clone()) {
                Ok(service) => Some(service),
                Err(e) => {
                    warn!("Failed to initialize CLIP service: {}", e);
                    warn!("Image processing will continue without CLIP embedding capabilities");
                    None
                }
            }
        } else {
            info!(
                "CLIP install disabled via configuration - image processing will skip embeddings"
            );
            None
        };

        let qdrant_service = match &config.qdrant.api_key {
            Some(api_key) => QdrantService::new_with_api_key(
                &config.qdrant.url,
                api_key,
                config.qdrant.collection_name.clone(),
            )
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!(
                    "Failed to initialize Qdrant service with API key: {}",
                    e
                ))
            })?,
            None => QdrantService::new(&config.qdrant.url, config.qdrant.collection_name.clone())
                .await
                .map_err(|e| {
                    AppError::ExternalServiceError(format!(
                        "Failed to initialize Qdrant service: {}",
                        e
                    ))
                })?,
        };

        Ok(Self {
            db,
            config,
            http_client: client,
            cloudflare_service,
            #[cfg(feature = "clip")]
            clip_service,
            qdrant_service,
        })
    }

    pub async fn initialize(&self) -> Result<(), AppError> {
        info!("Initializing image processing service");

        #[cfg(feature = "clip")]
        if let Some(clip_service) = &self.clip_service {
            clip_service.initialize().await?;
            info!("CLIP service initialized for image processing");
        } else {
            info!("CLIP service is disabled - skipping CLIP initialization");
        }

        info!("Image processing service initialized");
        Ok(())
    }

    /// Process the next batch of images in the queue
    pub async fn process_next_batch(&self, batch_size: i32) -> Result<i32, AppError> {
        // Get the next batch of pending images
        let images = self.get_next_batch(batch_size).await?;

        if images.is_empty() {
            return Ok(0);
        }

        info!("Processing {} images from queue", images.len());

        let mut processed_count = 0;

        for image in images {
            match self
                .process_single_image(image.id, &image.image_id, image.product_image_id)
                .await
            {
                Ok(_) => {
                    processed_count += 1;
                }
                Err(e) => {
                    error!("Error processing image {}: {}", image.image_id, e);
                    self.update_image_status(image.id, "failed", Some(e.to_string()))
                        .await?;
                }
            }
        }

        Ok(processed_count)
    }

    /// Get the next batch of pending images from the queue
    async fn get_next_batch(&self, limit: i32) -> Result<Vec<ImageQueueItem>, AppError> {
        info!("Fetching next batch of pending images from queue");
        let images = sqlx::query_as!(ImageQueueItem,
            r#"UPDATE image_processing_queue 
               SET status = 'processing', 
                   last_attempt_at = NOW(), 
                   attempts = attempts + 1 
               WHERE id IN (
                   SELECT id FROM image_processing_queue 
                   WHERE status = 'pending' 
                   ORDER BY created_at ASC 
                   LIMIT $1
               )
               RETURNING id, product_image_id, image_id, status, attempts, last_attempt_at, error_message, created_at, updated_at"#,
          limit as i64
        )
        .fetch_all(&*self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch pending images: {}", e)))?;

        info!("Fetched {} images from queue", images.len());

        Ok(images)
    }

    /// Process a single image from the queue
    async fn process_single_image(
        &self,
        queue_id: i32,
        image_id: &str,
        product_image_id: i32,
    ) -> Result<(), AppError> {
        info!("Processing image {} (queue ID: {})", image_id, queue_id);

        // 1. Get the image URL from Cloudflare
        let image_url = self.cloudflare_service.get_image_url(image_id);
        info!("Image URL: {}", image_url);

        // 2. Call Google Cloud Vision API to extract labels
        let keywords = self.extract_labels_from_image(&image_url).await?;
        info!("Keywords: {:?}", keywords);

        // 3. Generate Clip embeddings (if CLIP service is available)
        #[cfg(feature = "clip")]
        if let Some(clip_service) = &self.clip_service {
            match clip_service.generate_image_embedding(&image_url).await {
                Ok(clip_embeddings) => {
                    info!(
                        "Generated Clip embeddings with dimension: {}",
                        clip_embeddings.len()
                    );
                    if let Err(e) = self
                        .store_embedding(product_image_id, clip_embeddings)
                        .await
                    {
                        error!("Failed to store CLIP embeddings: {}", e);
                        // Don't fail the entire process if embedding storage fails
                    }
                }
                Err(e) => {
                    error!("Failed to generate CLIP embeddings: {}", e);
                    // Don't fail the entire process if CLIP embedding generation fails
                }
            }
        } else {
            info!("CLIP service is disabled - skipping embedding generation");
        }

        if keywords.is_empty() {
            warn!("No keywords extracted from image {}", image_id);
        } else {
            info!(
                "Extracted {} keywords from image {}",
                keywords.len(),
                image_id
            );

            // 4. Store keywords in the database
            self.store_labels(product_image_id, keywords).await?;
        }
        // 4. Update the queue status to completed
        self.update_image_status(queue_id, "completed", None)
            .await?;

        Ok(())
    }

    /// Call Google Cloud Vision API to extract labels from an image
    async fn extract_labels_from_image(&self, image_url: &str) -> Result<Vec<String>, AppError> {
        let api_key = self.config.google.vision_api_key.clone().ok_or_else(|| {
            AppError::ConfigurationError("Google Vision API key not configured".to_string())
        })?;

        let request = GoogleVisionRequest {
            requests: vec![AnnotateImageRequest {
                image: Image {
                    source: ImageSource {
                        image_uri: image_url.to_string(),
                    },
                },
                features: vec![Feature {
                    feature_type: "LABEL_DETECTION".to_string(),
                    max_results: 10,
                }],
            }],
        };

        let url = format!(
            "https://vision.googleapis.com/v1/images:annotate?key={}",
            api_key
        );
        info!("Sending Google Vision API request: {:?}", request);

        let response = self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to call Google Vision API: {}", e))
            })?;

        let status = response.status();
        let response_text = response.text().await.unwrap_or_default();
        debug!("Google Vision API raw response: {}", response_text);

        if !status.is_success() {
            return Err(AppError::ExternalServiceError(format!(
                "Google Vision API error: {}",
                response_text
            )));
        }

        // Parse JSON as a generic Value to inspect structure
        let raw_json: serde_json::Value = serde_json::from_str(&response_text).map_err(|e| {
            error!("Raw JSON parsing error: {}", e);
            AppError::SerializationError(format!("Failed to parse raw JSON: {}", e))
        })?;
        debug!("Raw JSON structure: {:?}", raw_json);
        // Log specifically the labelAnnotations field
        let label_annotations = raw_json["responses"][0]["labelAnnotations"].clone();
        debug!("Raw labelAnnotations: {:?}", label_annotations);

        let vision_response: GoogleVisionResponse =
            serde_json::from_str(&response_text).map_err(|e| {
                error!("Deserialization error: {}", e);
                AppError::SerializationError(format!(
                    "Failed to parse Google Vision API response: {}",
                    e
                ))
            })?;

        debug!("Deserialized response: {:?}", vision_response);

        if vision_response.responses.is_empty() {
            info!("No responses in Google Vision API response");
            return Ok(vec![]);
        }

        let first_response = &vision_response.responses[0];

        if let Some(error) = &first_response.error {
            return Err(AppError::ExternalServiceError(format!(
                "Google Vision API error: {}",
                error.message
            )));
        }

        info!(
            "Number of labels detected: {}",
            first_response.label_annotations.len()
        );
        for annotation in &first_response.label_annotations {
            info!(
                "Label: {}, score: {}",
                annotation.description, annotation.score
            );
        }

        let min_score = 0.9; // Confirming your setting
        let keywords: Vec<String> = label_annotations
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .filter(|annotation| annotation["score"].as_f64().unwrap_or(0.0) >= min_score as f64)
            .map(|annotation| annotation["description"].as_str().unwrap_or("").to_string())
            .collect();

        info!("Labels: {:?}", keywords);
        Ok(keywords)
    }

    /// Store extracted labels in the database
    async fn store_labels(
        &self,
        product_image_id: i32,
        keywords: Vec<String>,
    ) -> Result<(), AppError> {
        info!(
            "Storing {} labels for product_image_id: {}",
            keywords.len(),
            product_image_id
        );

        // Start a transaction
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(format!("Failed to start transaction: {}", e))
        })?;

        for label in keywords {
            info!("Processing label: {}", label);

            // 1. Insert or get label ID
            let label_id = sqlx::query!(
                r#"
             INSERT INTO labels (label_text) 
             VALUES ($1) 
             ON CONFLICT (label_text) DO UPDATE 
             SET updated_at = NOW() 
             RETURNING id
             "#,
                label
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to insert label '{}': {}", label, e);
                AppError::DatabaseError(format!("Failed to insert label: {}", e))
            })?
            .id;
            info!("Inserted label '{}' with ID: {}", label, label_id);

            // 2. Link label to product image
            sqlx::query!(
                r#"
             INSERT INTO product_image_labels (product_image_id, label_id) 
             VALUES ($1, $2) 
             ON CONFLICT (product_image_id, label_id) DO NOTHING
             "#,
                product_image_id,
                label_id
            )
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!(
                    "Failed to link label_id {} to product_image_id {}: {}",
                    label_id, product_image_id, e
                );
                AppError::DatabaseError(format!("Failed to link label to image: {}", e))
            })?;
            info!(
                "Linked label_id {} to product_image_id {}",
                label_id, product_image_id
            );

            // 3. Get product_id from product_image_id
            let product_id = sqlx::query!(
                r#"
             SELECT product_id FROM product_images WHERE id = $1
             "#,
                product_image_id
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                error!(
                    "Failed to get product_id for product_image_id {}: {}",
                    product_image_id, e
                );
                AppError::DatabaseError(format!("Failed to get product_id: {}", e))
            })?
            .product_id;
            info!(
                "Retrieved product_id: {} for product_image_id: {}",
                product_id, product_image_id
            );

            // 4. Link label to product
            sqlx::query!(
                r#"
             INSERT INTO product_labels (product_id, label_id) 
             VALUES ($1, $2) 
             ON CONFLICT (product_id, label_id) DO NOTHING
             "#,
                product_id,
                label_id
            )
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!(
                    "Failed to link label_id {} to product_id {}: {}",
                    label_id, product_id, e
                );
                AppError::DatabaseError(format!("Failed to link label to product: {}", e))
            })?;
            info!("Linked label_id {} to product_id {}", label_id, product_id);
        }

        // Commit the transaction
        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(format!("Failed to commit transaction: {}", e))
        })?;
        info!(
            "Transaction committed successfully for product_image_id: {}",
            product_image_id
        );

        Ok(())
    }

    /// Update the status of an image in the queue
    async fn update_image_status(
        &self,
        queue_id: i32,
        status: &str,
        error_message: Option<String>,
    ) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            UPDATE image_processing_queue 
            SET status = $1, 
                updated_at = NOW(), 
                error_message = $2 
            WHERE id = $3
            "#,
            status,
            error_message,
            queue_id
        )
        .execute(&*self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to update image status: {}", e)))?;

        Ok(())
    }

    async fn store_embedding(
        &self,
        product_image_id: i32,
        embedding: Vec<f32>,
    ) -> Result<(), AppError> {
        info!(
            "Storing CLIP embedding for product_image_id: {} in Qdrant",
            product_image_id
        );

        // Create metadata for the embedding
        let mut metadata = std::collections::HashMap::new();
        metadata.insert(
            "product_image_id".to_string(),
            serde_json::Value::Number(serde_json::Number::from(product_image_id)),
        );
        metadata.insert(
            "created_at".to_string(),
            serde_json::Value::String(chrono::Utc::now().to_rfc3339()),
        );

        // Use product_image_id as the unique identifier for Qdrant
        let id = format!("product_image_{}", product_image_id);

        self.qdrant_service
            .upsert_embedding(id, embedding, metadata)
            .await
            .map_err(|e| {
                error!(
                    "Failed to store embedding for product_image_id {} in Qdrant: {}",
                    product_image_id, e
                );
                AppError::ExternalServiceError(format!(
                    "Failed to store embedding in Qdrant: {}",
                    e
                ))
            })?;

        info!(
            "Successfully stored CLIP embedding for product_image_id: {} in Qdrant",
            product_image_id
        );
        Ok(())
    }
    pub async fn queue_image_for_processing(
        &self,
        product_image_id: i32,
        image_id: &str,
    ) -> Result<(), AppError> {
        info!(
            "Queueing image {} for processing (product_image_id: {})",
            image_id, product_image_id
        );

        sqlx::query!(
            r#"INSERT INTO image_processing_queue (product_image_id, image_id, status) 
               VALUES ($1, $2, 'pending')
               ON CONFLICT (product_image_id) DO NOTHING"#,
            product_image_id,
            image_id
        )
        .execute(&*self.db)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to queue image for processing: {}", e))
        })?;

        info!("Successfully queued image {} for processing", image_id);
        Ok(())
    }
}

use crate::errors::AppError;
use crate::services::cloudflare_service::CloudflareService;
use crate::services::image_processing_service::ImageProcessingService;
use bytes::Bytes;
use log::{error, info, warn};
use sqlx::PgPool;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct ImageUploadTask {
    pub product_id: i32,
    pub file_name: String,
    pub image_data: Bytes,
    pub content_type: String,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone)]
pub struct BackgroundImageProcessor {
    sender: mpsc::UnboundedSender<ImageUploadTask>,
}

impl BackgroundImageProcessor {
    pub fn new(
        db: PgPool,
        cloudflare_service: Arc<CloudflareService>,
        image_processing_service: Arc<ImageProcessingService>,
    ) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();

        // Spawn background worker
        tokio::spawn(Self::worker(
            receiver,
            db,
            cloudflare_service,
            image_processing_service,
        ));

        Self { sender }
    }

    pub fn queue_image_upload(&self, task: ImageUploadTask) -> Result<(), AppError> {
        self.sender.send(task).map_err(|_| {
            AppError::InternalServerError("Failed to queue image upload task".to_string())
        })?;
        Ok(())
    }

    async fn worker(
        mut receiver: mpsc::UnboundedReceiver<ImageUploadTask>,
        db: PgPool,
        cloudflare_service: Arc<CloudflareService>,
        image_processing_service: Arc<ImageProcessingService>,
    ) {
        info!("Background image processor worker started");

        while let Some(task) = receiver.recv().await {
            if let Err(e) = Self::process_image_upload(
                &task,
                &db,
                &cloudflare_service,
                &image_processing_service,
            )
            .await
            {
                error!(
                    "Failed to process image upload for product {}: {}",
                    task.product_id, e
                );
            }
        }

        warn!("Background image processor worker stopped");
    }

    async fn process_image_upload(
        task: &ImageUploadTask,
        db: &PgPool,
        cloudflare_service: &CloudflareService,
        image_processing_service: &ImageProcessingService,
    ) -> Result<(), AppError> {
        info!(
            "Processing background image upload for product {}",
            task.product_id
        );

        // Get batch token
        let batch_token = cloudflare_service.get_batch_token().await?;

        // Upload to Cloudflare
        let cloudflare_result = cloudflare_service
            .upload_image_to_batch(
                &batch_token,
                &task.file_name,
                task.image_data.clone(),
                &task.content_type,
                task.metadata.clone(),
            )
            .await?;

        // Insert into database
        let image_id = cloudflare_result.id.clone();

        let result = sqlx::query!(
            r#"
            INSERT INTO product_images (product_id, image_id, display_order, created_at, updated_at)
            VALUES ($1, $2, $3, NOW(), NOW())
            RETURNING id
            "#,
            task.product_id,
            image_id,
            0 // display_order
        )
        .fetch_one(db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to insert product image: {}", e)))?;

        let product_image_id = result.id;

        // Queue for image processing
        image_processing_service
            .queue_image_for_processing(product_image_id, &image_id)
            .await?;

        info!(
            "Successfully processed background image upload for product {}",
            task.product_id
        );
        Ok(())
    }
}

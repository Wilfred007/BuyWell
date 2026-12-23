use crate::config::Config;
use crate::services::image_processing_service::ImageProcessingService;
use log::{error, info};
use sqlx::PgPool;
use std::sync::Arc;
use tokio_cron_scheduler::{Job, JobScheduler};

pub struct ImageProcessingWorker {
    service: Arc<ImageProcessingService>,
    batch_size: i32,
}

impl ImageProcessingWorker {
    pub async fn new(db: Arc<PgPool>, config: Config) -> Result<Self, crate::errors::AppError> {
        let service = ImageProcessingService::new(db, config).await?;
        Ok(Self {
            service: Arc::new(service),
            batch_size: 10, // Process 10 images at a time
        })
    }

    pub async fn initialize(&self) -> Result<(), crate::errors::AppError> {
        info!("Initializing image processing worker");
        self.service.initialize().await?;
        info!("Image processing worker initialized successfully");
        Ok(())
    }

    pub async fn process_batch(&self) -> Result<i32, crate::errors::AppError> {
        info!("Starting image processing batch");
        let processed = self.service.process_next_batch(self.batch_size).await?;
        info!("Processed {} images", processed);
        Ok(processed)
    }

    pub async fn start_scheduler(self) -> Result<(), Box<dyn std::error::Error>> {
        self.initialize().await?;
        let scheduler = JobScheduler::new().await?;

        // Process images every minute
        // Cron expression format: "second minute hour day_of_month month day_of_week"
        // Examples:
        // "0 */5 * * * *" - Run every 5 minutes
        // "0 0 * * * *" - Run every hour
        // "0 0 0 * * *" - Run every day at midnight
        // "0 0 12 * * *" - Run every day at noon
        // "0 0 0 * * 0" - Run every Sunday at midnight
        // "0 30 9 * * 1-5" - Run at 9:30 AM every weekday
        let job = Job::new_async("0 * * * * *", move |_uuid, _l| {
            let worker = self.clone();
            Box::pin(async move {
                match worker.process_batch().await {
                    Ok(count) => {
                        if count > 0 {
                            info!("Successfully processed {} images", count);
                        }
                    }
                    Err(e) => {
                        error!("Error processing image batch: {}", e);
                    }
                }
            })
        })?;
        scheduler.add(job).await?;
        scheduler.start().await?;

        Ok(())
    }
}

impl Clone for ImageProcessingWorker {
    fn clone(&self) -> Self {
        Self {
            service: Arc::clone(&self.service),
            batch_size: self.batch_size,
        }
    }
}

use crate::config::ClipConfig;
use crate::errors::AppError;
use candle_core::utils::cuda_is_available;
use candle_core::{Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::clip::text_model::{Activation, ClipTextConfig};
use candle_transformers::models::clip::vision_model::ClipVisionConfig;
use candle_transformers::models::clip::{ClipConfig as CandleClipConfig, ClipModel};
use hf_hub::api::sync::Api;
use image::{ImageBuffer, Rgb};
use log::info;
use reqwest::Client;
use serde_json;
use std::sync::Arc;
use tokenizers::Tokenizer;
use tokio::sync::Mutex;

#[derive(Clone, Debug)]
pub struct ClipService {
    model: Arc<Mutex<Option<ClipModel>>>,
    tokenizer: Arc<Mutex<Option<Tokenizer>>>,
    device: Device,
    config: ClipConfig,
    http_client: Client,
}

impl ClipService {
    pub fn new(config: ClipConfig) -> Result<Self, AppError> {
        let device = if config.device == "cuda" && cuda_is_available() {
            Device::new_cuda(0).map_err(|e| {
                AppError::ConfigurationError(format!("Failed to initialize CUDA device: {}", e))
            })?
        } else {
            Device::Cpu
        };

        let http_client = Client::new();

        Ok(Self {
            model: Arc::new(Mutex::new(None)),
            tokenizer: Arc::new(Mutex::new(None)),
            device,
            config,
            http_client,
        })
    }

    pub async fn initialize(&self) -> Result<(), AppError> {
        // Skip initialization when installation is disabled via config
        if !self.config.install_enabled {
            info!("CLIP install disabled via configuration. Skipping initialization.");
            return Ok(());
        }
        info!("Initializing CLIP model: {}", self.config.model_name);

        let api = Api::new().map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to create HF API client: {}", e))
        })?;
        let repo = api.model(self.config.model_name.clone());

        // Try to get model.safetensors first, fallback to pytorch_model.bin
        let model_file = repo
            .get("model.safetensors")
            .or_else(|_| {
                info!("model.safetensors not found, trying pytorch_model.bin");
                repo.get("pytorch_model.bin")
            })
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to download model file: {}", e))
            })?;

        let config_file = repo.get("config.json").map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to download config file: {}", e))
        })?;
        let tokenizer_file = repo.get("tokenizer.json").map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to download tokenizer file: {}", e))
        })?;

        let config_content = std::fs::read_to_string(&config_file).map_err(|e| {
            AppError::ConfigurationError(format!("Failed to read config file: {}", e))
        })?;

        // Parse as generic JSON first, then convert to the config we need
        let config_json: serde_json::Value =
            serde_json::from_str(&config_content).map_err(|e| {
                AppError::ConfigurationError(format!("Failed to parse model config: {}", e))
            })?;

        // Create a basic config using SigLIP configs which are available
        let model_config = CandleClipConfig {
            text_config: ClipTextConfig {
                vocab_size: config_json["text_config"]["vocab_size"]
                    .as_u64()
                    .unwrap_or(32000) as usize,
                intermediate_size: config_json["text_config"]["intermediate_size"]
                    .as_u64()
                    .unwrap_or(2048) as usize,
                num_hidden_layers: config_json["text_config"]["num_hidden_layers"]
                    .as_u64()
                    .unwrap_or(12) as usize,
                num_attention_heads: config_json["text_config"]["num_attention_heads"]
                    .as_u64()
                    .unwrap_or(8) as usize,
                max_position_embeddings: config_json["text_config"]["max_position_embeddings"]
                    .as_u64()
                    .unwrap_or(77) as usize,
                // Fix: Use text_config.hidden_size instead of vision_config.embed_dim
                embed_dim: config_json["text_config"]["hidden_size"]
                    .as_u64()
                    .unwrap_or(768) as usize,
                // Fix: Use text_config.projection_dim or fallback to vision_config.projection_dim
                projection_dim: config_json["text_config"]["projection_dim"]
                    .as_u64()
                    .or_else(|| config_json["vision_config"]["projection_dim"].as_u64())
                    .unwrap_or(512) as usize,
                activation: Activation::QuickGelu,
                pad_with: None,
            },
            vision_config: ClipVisionConfig {
                intermediate_size: config_json["vision_config"]["intermediate_size"]
                    .as_u64()
                    .unwrap_or(3072) as usize,
                num_hidden_layers: config_json["vision_config"]["num_hidden_layers"]
                    .as_u64()
                    .unwrap_or(12) as usize,
                num_attention_heads: config_json["vision_config"]["num_attention_heads"]
                    .as_u64()
                    .unwrap_or(12) as usize,
                image_size: config_json["vision_config"]["image_size"]
                    .as_u64()
                    .unwrap_or(224) as usize,
                patch_size: config_json["vision_config"]["patch_size"]
                    .as_u64()
                    .unwrap_or(32) as usize,
                num_channels: config_json["vision_config"]["num_channels"]
                    .as_u64()
                    .unwrap_or(3) as usize,
                activation: Activation::QuickGelu,
                embed_dim: config_json["vision_config"]["embed_dim"]
                    .as_u64()
                    .unwrap_or(768) as usize,
                projection_dim: config_json["vision_config"]["projection_dim"]
                    .as_u64()
                    .unwrap_or(512) as usize,
            },
            image_size: config_json["vision_config"]["image_size"]
                .as_u64()
                .unwrap_or(224) as usize,
            logit_scale_init_value: config_json["logit_scale_init_value"]
                .as_f64()
                .unwrap_or(2.6592) as f32,
        };

        let vb = unsafe {
            VarBuilder::from_mmaped_safetensors(
                &[model_file],
                candle_core::DType::F32,
                &self.device,
            )?
        };

        let model = ClipModel::new(vb, &model_config)?;

        let tokenizer = Tokenizer::from_file(tokenizer_file).map_err(|e| {
            AppError::ConfigurationError(format!("Failed to load tokenizer: {}", e))
        })?;

        *self.model.lock().await = Some(model);
        *self.tokenizer.lock().await = Some(tokenizer);

        info!("CLIP model initialized successfully");
        Ok(())
    }

    pub async fn generate_image_embedding(&self, image_url: &str) -> Result<Vec<f32>, AppError> {
        let image_data = self.download_image(image_url).await?;
        let image = self.preprocess_image(image_data)?;
        let embedding = self.encode_image(image).await?;
        Ok(embedding)
    }

    pub async fn generate_image_embedding_from_bytes(
        &self,
        image_data: Vec<u8>,
    ) -> Result<Vec<f32>, AppError> {
        let image = self.preprocess_image(image_data)?;
        let embedding = self.encode_image(image).await?;
        Ok(embedding)
    }

    pub async fn generate_text_embedding(&self, text: &str) -> Result<Vec<f32>, AppError> {
        let embedding = self.encode_text(text).await?;
        Ok(embedding)
    }

    async fn download_image(&self, url: &str) -> Result<Vec<u8>, AppError> {
        let response = self.http_client.get(url).send().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to download image: {}", e))
        })?;

        if !response.status().is_success() {
            return Err(AppError::ExternalServiceError(format!(
                "Failed to download image: HTTP {}",
                response.status()
            )));
        }

        let bytes = response.bytes().await.map_err(|e| {
            AppError::ExternalServiceError(format!("Failed to read image bytes: {}", e))
        })?;
        Ok(bytes.to_vec())
    }

    fn preprocess_image(&self, image_data: Vec<u8>) -> Result<Tensor, AppError> {
        let img = image::load_from_memory(&image_data)
            .map_err(|e| AppError::ProcessingError(format!("Failed to load image: {}", e)))?
            .to_rgb8();
        let img = image::imageops::resize(&img, 224, 224, image::imageops::FilterType::Lanczos3);
        let img_tensor = self.image_to_tensor(img)?;
        Ok(img_tensor)
    }

    fn image_to_tensor(&self, img: ImageBuffer<Rgb<u8>, Vec<u8>>) -> Result<Tensor, AppError> {
        let (width, height) = img.dimensions();
        let img_data: Vec<f32> = img
            .pixels()
            .flat_map(|pixel| {
                let r = (pixel[0] as f32 / 255.0 - 0.485) / 0.229;
                let g = (pixel[1] as f32 / 255.0 - 0.456) / 0.224;
                let b = (pixel[2] as f32 / 255.0 - 0.406) / 0.225;
                [r, g, b]
            })
            .collect();

        let tensor =
            Tensor::from_vec(img_data, (height as usize, width as usize, 3), &self.device)?
                .permute((2, 0, 1))?
                .unsqueeze(0)?;
        Ok(tensor)
    }

    async fn encode_image(&self, image: Tensor) -> Result<Vec<f32>, AppError> {
        let model_guard = self.model.lock().await;
        let model = model_guard.as_ref().ok_or_else(|| {
            AppError::ConfigurationError("CLIP model not initialized".to_string())
        })?;

        // Use the correct method name for image encoding
        let embedding = model.get_image_features(&image)?;

        let embedding = embedding.squeeze(0)?;
        let norm = embedding.sqr()?.sum_keepdim(0)?.sqrt()?;
        let normalized = embedding.broadcast_div(&norm)?;

        let embedding_vec = normalized.to_vec1::<f32>()?;
        Ok(embedding_vec)
    }

    async fn encode_text(&self, text: &str) -> Result<Vec<f32>, AppError> {
        let tokenizer_guard = self.tokenizer.lock().await;
        let tokenizer = tokenizer_guard
            .as_ref()
            .ok_or_else(|| AppError::ConfigurationError("Tokenizer not initialized".to_string()))?;

        let model_guard = self.model.lock().await;
        let model = model_guard.as_ref().ok_or_else(|| {
            AppError::ConfigurationError("CLIP model not initialized".to_string())
        })?;

        let encoding = tokenizer
            .encode(text, true)
            .map_err(|e| AppError::ProcessingError(format!("Failed to tokenize text: {}", e)))?;

        let tokens = encoding.get_ids();
        let _attention_mask = encoding.get_attention_mask();

        let token_tensor = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;

        // Use the correct method for text encoding
        let embedding = model.get_text_features(&token_tensor)?;

        let embedding = embedding.squeeze(0)?;
        let norm = embedding.sqr()?.sum_keepdim(0)?.sqrt()?;
        let normalized = embedding.broadcast_div(&norm)?;

        let embedding_vec = normalized.to_vec1::<f32>()?;
        Ok(embedding_vec)
    }
}

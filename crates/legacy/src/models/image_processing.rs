use serde::{Deserialize, Serialize};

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

#[derive(Debug, Serialize, Deserialize)]
pub struct GoogleVisionResponse {
    pub responses: Vec<AnnotateImageResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AnnotateImageResponse {
    #[serde(rename = "labelAnnotations")]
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
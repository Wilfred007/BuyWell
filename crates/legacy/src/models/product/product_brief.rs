use crate::models::product::ProductImageDetails;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProductBrief {
    pub id: i32,
    pub product_name: String,
    pub images: Vec<ProductImageDetails>,
    pub price: f64,
    pub category_name: String,
    pub status: String,
    pub description: Option<String>,
}

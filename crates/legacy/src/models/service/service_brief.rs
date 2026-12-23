use crate::models::service::ServiceImageDetails;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServiceBrief {
    pub id: i32,
    pub service_name: String,
    pub images: Vec<ServiceImageDetails>,
    pub pricing_type: String,
    pub category_name: String,
    pub status: String,
}

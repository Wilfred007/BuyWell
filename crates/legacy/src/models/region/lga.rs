use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Lga {
    pub id: i32,
    pub state_id: i32,
    pub name: String,
    pub slug: Option<String>,
    pub code: Option<String>,
    pub state_name: Option<String>,
    pub external_id: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LgaResponse {
    pub id: i32,
    pub state_id: i32,
    pub name: String,
    pub slug: Option<String>,
    pub code: Option<String>,
    pub state_name: Option<String>,
}

impl From<Lga> for LgaResponse {
    fn from(lga: Lga) -> Self {
        LgaResponse {
            id: lga.id,
            state_id: lga.state_id,
            name: lga.name,
            slug: lga.slug,
            code: lga.code,
            state_name: lga.state_name,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LgaWithCities {
    #[serde(flatten)]
    pub lga: LgaResponse,
    pub cities: Vec<super::city::CityResponse>,
}

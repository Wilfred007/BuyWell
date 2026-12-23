use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Region {
    pub id: i32,
    pub name: String,
    pub code: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RegionResponse {
    pub id: i32,
    pub name: String,
    pub code: String,
}

impl From<Region> for RegionResponse {
    fn from(region: Region) -> Self {
        RegionResponse {
            id: region.id,
            name: region.name,
            code: region.code,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RegionWithStates {
    #[serde(flatten)]
    pub region: RegionResponse,
    pub states: Vec<super::state::StateResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteStateData {
    #[serde(flatten)]
    pub state: super::state::StateResponse,
    pub lgas: Vec<super::lga::LgaWithCities>,
    pub cities: Vec<super::city::CityResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteRegionData {
    #[serde(flatten)]
    pub region: RegionResponse,
    pub states: Vec<CompleteStateData>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteNigeriaData {
    pub regions: Vec<CompleteRegionData>,
}

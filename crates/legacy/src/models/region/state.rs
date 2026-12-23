use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct State {
    pub id: i32,
    pub region_id: i32,
    pub name: String,
    pub iso2: String,
    pub country_code: String,
    pub latitude: Option<BigDecimal>,
    pub longitude: Option<BigDecimal>,
    pub external_id: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StateResponse {
    pub id: i32,
    pub region_id: i32,
    pub name: String,
    pub iso2: String,
    pub country_code: String,
    pub latitude: Option<BigDecimal>,
    pub longitude: Option<BigDecimal>,
}

impl From<State> for StateResponse {
    fn from(state: State) -> Self {
        StateResponse {
            id: state.id,
            region_id: state.region_id,
            name: state.name,
            iso2: state.iso2,
            country_code: state.country_code,
            latitude: state.latitude,
            longitude: state.longitude,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StateWithLgas {
    #[serde(flatten)]
    pub state: StateResponse,
    pub lgas: Vec<super::lga::LgaResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StateWithCities {
    #[serde(flatten)]
    pub state: StateResponse,
    pub cities: Vec<super::city::CityResponse>,
}

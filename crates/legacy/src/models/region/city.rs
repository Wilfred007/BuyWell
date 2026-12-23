use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct City {
    pub id: i32,
    pub lga_id: Option<i32>,
    pub state_id: i32,
    pub name: String,
    pub latitude: Option<BigDecimal>,
    pub longitude: Option<BigDecimal>,
    pub external_id: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct CityResponse {
    pub id: i32,
    pub lga_id: Option<i32>,
    pub state_id: i32,
    pub name: String,
    pub latitude: Option<BigDecimal>,
    pub longitude: Option<BigDecimal>,
}

impl From<City> for CityResponse {
    fn from(city: City) -> Self {
        CityResponse {
            id: city.id,
            lga_id: city.lga_id,
            state_id: city.state_id,
            name: city.name,
            latitude: city.latitude,
            longitude: city.longitude,
        }
    }
}

use crate::errors::AppError;
use crate::models::region::*;
use log::{debug, info, warn};
use redis::Client as RedisClient;
use redis::Commands;
use serde_json;
use sqlx::PgPool;
use std::collections::HashMap;

pub struct RegionService;

impl RegionService {
    /// Get all regions
    pub async fn get_all_regions(db: &PgPool) -> Result<Vec<RegionResponse>, AppError> {
        let regions = sqlx::query_as!(Region, "SELECT * FROM regions ORDER BY name")
            .fetch_all(db)
            .await?;

        Ok(regions.into_iter().map(RegionResponse::from).collect())
    }

    /// Get a region by ID
    pub async fn get_region_by_id(db: &PgPool, region_id: i32) -> Result<RegionResponse, AppError> {
        let region = sqlx::query_as!(Region, "SELECT * FROM regions WHERE id = $1", region_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("Region not found".to_string()))?;

        Ok(RegionResponse::from(region))
    }

    /// Get a region with all its states
    pub async fn get_region_with_states(
        db: &PgPool,
        region_id: i32,
    ) -> Result<RegionWithStates, AppError> {
        let region = sqlx::query_as!(Region, "SELECT * FROM regions WHERE id = $1", region_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("Region not found".to_string()))?;

        let states = sqlx::query_as!(
            State,
            "SELECT * FROM states WHERE region_id = $1 ORDER BY name",
            region_id
        )
        .fetch_all(db)
        .await?;

        Ok(RegionWithStates {
            region: RegionResponse::from(region),
            states: states.into_iter().map(StateResponse::from).collect(),
        })
    }

    /// Get all states
    pub async fn get_all_states(db: &PgPool) -> Result<Vec<StateResponse>, AppError> {
        let states = sqlx::query_as!(State, "SELECT * FROM states ORDER BY name")
            .fetch_all(db)
            .await?;

        Ok(states.into_iter().map(StateResponse::from).collect())
    }

    /// Get states by region ID
    pub async fn get_states_by_region(
        db: &PgPool,
        region_id: i32,
    ) -> Result<Vec<StateResponse>, AppError> {
        let states = sqlx::query_as!(
            State,
            "SELECT * FROM states WHERE region_id = $1 ORDER BY name",
            region_id
        )
        .fetch_all(db)
        .await?;

        Ok(states.into_iter().map(StateResponse::from).collect())
    }

    /// Get a state by ID
    pub async fn get_state_by_id(db: &PgPool, state_id: i32) -> Result<StateResponse, AppError> {
        let state = sqlx::query_as!(State, "SELECT * FROM states WHERE id = $1", state_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("State not found".to_string()))?;

        Ok(StateResponse::from(state))
    }

    /// Get a state by ISO2 code
    pub async fn get_state_by_iso2(db: &PgPool, iso2: &str) -> Result<StateResponse, AppError> {
        let state = sqlx::query_as!(State, "SELECT * FROM states WHERE iso2 = $1", iso2)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("State not found".to_string()))?;

        Ok(StateResponse::from(state))
    }

    /// Get a state with all its LGAs
    pub async fn get_state_with_lgas(
        db: &PgPool,
        state_id: i32,
    ) -> Result<StateWithLgas, AppError> {
        let state = sqlx::query_as!(State, "SELECT * FROM states WHERE id = $1", state_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("State not found".to_string()))?;

        let lgas = sqlx::query_as!(
            Lga,
            "SELECT * FROM lgas WHERE state_id = $1 ORDER BY name",
            state_id
        )
        .fetch_all(db)
        .await?;

        Ok(StateWithLgas {
            state: StateResponse::from(state),
            lgas: lgas.into_iter().map(LgaResponse::from).collect(),
        })
    }

    /// Get a state with all its cities
    pub async fn get_state_with_cities(
        db: &PgPool,
        state_id: i32,
    ) -> Result<StateWithCities, AppError> {
        let state = sqlx::query_as!(State, "SELECT * FROM states WHERE id = $1", state_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("State not found".to_string()))?;

        let cities = sqlx::query_as!(
            City,
            "SELECT * FROM cities WHERE state_id = $1 ORDER BY name",
            state_id
        )
        .fetch_all(db)
        .await?;

        Ok(StateWithCities {
            state: StateResponse::from(state),
            cities: cities.into_iter().map(CityResponse::from).collect(),
        })
    }

    /// Get all LGAs
    pub async fn get_all_lgas(db: &PgPool) -> Result<Vec<LgaResponse>, AppError> {
        let lgas = sqlx::query_as!(Lga, "SELECT * FROM lgas ORDER BY name")
            .fetch_all(db)
            .await?;

        Ok(lgas.into_iter().map(LgaResponse::from).collect())
    }

    /// Get LGAs by state ID
    pub async fn get_lgas_by_state(
        db: &PgPool,
        state_id: i32,
    ) -> Result<Vec<LgaResponse>, AppError> {
        let lgas = sqlx::query_as!(
            Lga,
            "SELECT * FROM lgas WHERE state_id = $1 ORDER BY name",
            state_id
        )
        .fetch_all(db)
        .await?;

        Ok(lgas.into_iter().map(LgaResponse::from).collect())
    }

    /// Get an LGA by ID
    pub async fn get_lga_by_id(db: &PgPool, lga_id: i32) -> Result<LgaResponse, AppError> {
        let lga = sqlx::query_as!(Lga, "SELECT * FROM lgas WHERE id = $1", lga_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("LGA not found".to_string()))?;

        Ok(LgaResponse::from(lga))
    }

    /// Get an LGA with all its cities
    pub async fn get_lga_with_cities(db: &PgPool, lga_id: i32) -> Result<LgaWithCities, AppError> {
        let lga = sqlx::query_as!(Lga, "SELECT * FROM lgas WHERE id = $1", lga_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("LGA not found".to_string()))?;

        let cities = sqlx::query_as!(
            City,
            "SELECT * FROM cities WHERE lga_id = $1 ORDER BY name",
            lga_id
        )
        .fetch_all(db)
        .await?;

        Ok(LgaWithCities {
            lga: LgaResponse::from(lga),
            cities: cities.into_iter().map(CityResponse::from).collect(),
        })
    }

    /// Get all cities
    pub async fn get_all_cities(db: &PgPool) -> Result<Vec<CityResponse>, AppError> {
        let cities = sqlx::query_as!(City, "SELECT * FROM cities ORDER BY name")
            .fetch_all(db)
            .await?;

        Ok(cities.into_iter().map(CityResponse::from).collect())
    }

    /// Get cities by state ID
    pub async fn get_cities_by_state(
        db: &PgPool,
        state_id: i32,
    ) -> Result<Vec<CityResponse>, AppError> {
        let cities = sqlx::query_as!(
            City,
            "SELECT * FROM cities WHERE state_id = $1 ORDER BY name",
            state_id
        )
        .fetch_all(db)
        .await?;

        Ok(cities.into_iter().map(CityResponse::from).collect())
    }

    /// Get cities by LGA ID
    pub async fn get_cities_by_lga(
        db: &PgPool,
        lga_id: i32,
    ) -> Result<Vec<CityResponse>, AppError> {
        let cities = sqlx::query_as!(
            City,
            "SELECT * FROM cities WHERE lga_id = $1 ORDER BY name",
            lga_id
        )
        .fetch_all(db)
        .await?;

        Ok(cities.into_iter().map(CityResponse::from).collect())
    }

    /// Get a city by ID
    pub async fn get_city_by_id(db: &PgPool, city_id: i32) -> Result<CityResponse, AppError> {
        let city = sqlx::query_as!(City, "SELECT * FROM cities WHERE id = $1", city_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("City not found".to_string()))?;

        Ok(CityResponse::from(city))
    }

    /// Get complete Nigeria data hierarchy: all regions with states, LGAs, and cities
    /// Uses optimized batch queries and Redis caching
    pub async fn get_complete_nigeria_data(
        db: &PgPool,
        redis_client: Option<&RedisClient>,
    ) -> Result<crate::models::region::CompleteNigeriaData, AppError> {
        // Check Redis cache first
        if let Some(redis) = redis_client {
            let cache_key = "regions:complete:nigeria";
            if let Ok(mut conn) = redis.get_connection() {
                if let Ok(cached_data) = conn.get::<_, String>(cache_key) {
                    debug!("Cache hit for complete Nigeria data");
                    let data: crate::models::region::CompleteNigeriaData =
                        serde_json::from_str(&cached_data).map_err(|e| {
                            AppError::InternalServerError(format!(
                                "Cache deserialization error: {}",
                                e
                            ))
                        })?;
                    return Ok(data);
                }
            }
        }

        info!("Cache miss - fetching complete Nigeria data from database");

        // Optimized: Fetch all data in 4 queries instead of 850+
        // 1. Get all regions
        let regions = sqlx::query_as!(Region, "SELECT * FROM regions ORDER BY name")
            .fetch_all(db)
            .await?;

        // 2. Get all states at once
        let all_states = sqlx::query_as!(State, "SELECT * FROM states ORDER BY name")
            .fetch_all(db)
            .await?;

        // 3. Get all LGAs at once
        let all_lgas = sqlx::query_as!(Lga, "SELECT * FROM lgas ORDER BY name")
            .fetch_all(db)
            .await?;

        // 4. Get all cities at once
        let all_cities = sqlx::query_as!(City, "SELECT * FROM cities ORDER BY name")
            .fetch_all(db)
            .await?;

        // Build maps for efficient lookup
        let mut states_by_region: HashMap<i32, Vec<State>> = HashMap::new();
        for state in all_states {
            states_by_region
                .entry(state.region_id)
                .or_insert_with(Vec::new)
                .push(state);
        }

        let mut lgas_by_state: HashMap<i32, Vec<Lga>> = HashMap::new();
        for lga in all_lgas {
            lgas_by_state
                .entry(lga.state_id)
                .or_insert_with(Vec::new)
                .push(lga);
        }

        let mut cities_by_state: HashMap<i32, Vec<City>> = HashMap::new();
        let mut cities_by_lga: HashMap<i32, Vec<City>> = HashMap::new();
        for city in all_cities {
            cities_by_state
                .entry(city.state_id)
                .or_insert_with(Vec::new)
                .push(city.clone());

            if let Some(lga_id) = city.lga_id {
                cities_by_lga
                    .entry(lga_id)
                    .or_insert_with(Vec::new)
                    .push(city);
            }
        }

        // Build the hierarchy
        let mut complete_regions = Vec::new();

        for region in regions {
            let region_id = region.id;
            let region_states = states_by_region
                .get(&region_id)
                .cloned()
                .unwrap_or_default();

            let mut complete_states = Vec::new();

            for state in region_states {
                let state_id = state.id;
                let state_lgas = lgas_by_state.get(&state_id).cloned().unwrap_or_default();
                let state_cities = cities_by_state.get(&state_id).cloned().unwrap_or_default();

                // Build LGAs with their cities
                let mut lgas_with_cities = Vec::new();
                for lga in state_lgas {
                    let lga_id = lga.id;
                    let lga_cities = cities_by_lga
                        .get(&lga_id)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(crate::models::region::CityResponse::from)
                        .collect();

                    lgas_with_cities.push(crate::models::region::LgaWithCities {
                        lga: crate::models::region::LgaResponse::from(lga),
                        cities: lga_cities,
                    });
                }

                complete_states.push(crate::models::region::CompleteStateData {
                    state: crate::models::region::StateResponse::from(state),
                    lgas: lgas_with_cities,
                    cities: state_cities
                        .into_iter()
                        .map(crate::models::region::CityResponse::from)
                        .collect(),
                });
            }

            complete_regions.push(crate::models::region::CompleteRegionData {
                region: crate::models::region::RegionResponse::from(region),
                states: complete_states,
            });
        }

        let result = crate::models::region::CompleteNigeriaData {
            regions: complete_regions,
        };

        // Cache the result in Redis (24 hours TTL)
        if let Some(redis) = redis_client {
            if let Ok(mut conn) = redis.get_connection() {
                let cache_key = "regions:complete:nigeria";
                if let Ok(json_data) = serde_json::to_string(&result) {
                    let _: () = conn
                        .set_ex(cache_key, json_data, 86400) // 24 hours
                        .unwrap_or_else(|e| {
                            warn!("Failed to cache regions data: {}", e);
                        });
                    info!("Cached complete Nigeria data in Redis");
                }
            }
        }

        Ok(result)
    }

    /// Get regions with optional includes (states, lgas, cities)
    pub async fn get_regions_with_includes(
        db: &PgPool,
        redis_client: Option<&RedisClient>,
        include_states: bool,
        include_lgas: bool,
        include_cities: bool,
    ) -> Result<Vec<crate::models::region::CompleteRegionData>, AppError> {
        // Build cache key based on includes
        let cache_key = format!(
            "regions:include:states_{}:lgas_{}:cities_{}",
            include_states, include_lgas, include_cities
        );

        // Check Redis cache first
        if let Some(redis) = redis_client {
            if let Ok(mut conn) = redis.get_connection() {
                if let Ok(cached_data) = conn.get::<_, String>(&cache_key) {
                    debug!("Cache hit for regions with includes: {}", cache_key);
                    let data: Vec<crate::models::region::CompleteRegionData> =
                        serde_json::from_str(&cached_data).map_err(|e| {
                            AppError::InternalServerError(format!(
                                "Cache deserialization error: {}",
                                e
                            ))
                        })?;
                    return Ok(data);
                }
            }
        }

        info!("Cache miss - fetching regions with includes from database");

        // Get all regions
        let regions = sqlx::query_as!(Region, "SELECT * FROM regions ORDER BY name")
            .fetch_all(db)
            .await?;

        if !include_states && !include_lgas && !include_cities {
            // Just return regions without any includes
            let result: Vec<crate::models::region::CompleteRegionData> = regions
                .into_iter()
                .map(|r| crate::models::region::CompleteRegionData {
                    region: crate::models::region::RegionResponse::from(r),
                    states: Vec::new(),
                })
                .collect();
            return Ok(result);
        }

        // Fetch all related data in batch queries
        let all_states = if include_states || include_lgas || include_cities {
            sqlx::query_as!(State, "SELECT * FROM states ORDER BY name")
                .fetch_all(db)
                .await?
        } else {
            Vec::new()
        };

        let all_lgas = if include_lgas || include_cities {
            sqlx::query_as!(Lga, "SELECT * FROM lgas ORDER BY name")
                .fetch_all(db)
                .await?
        } else {
            Vec::new()
        };

        let all_cities = if include_cities {
            sqlx::query_as!(City, "SELECT * FROM cities ORDER BY name")
                .fetch_all(db)
                .await?
        } else {
            Vec::new()
        };

        // Build maps for efficient lookup
        let mut states_by_region: HashMap<i32, Vec<State>> = HashMap::new();
        for state in all_states {
            states_by_region
                .entry(state.region_id)
                .or_insert_with(Vec::new)
                .push(state);
        }

        let mut lgas_by_state: HashMap<i32, Vec<Lga>> = HashMap::new();
        for lga in all_lgas {
            lgas_by_state
                .entry(lga.state_id)
                .or_insert_with(Vec::new)
                .push(lga);
        }

        let mut cities_by_state: HashMap<i32, Vec<City>> = HashMap::new();
        let mut cities_by_lga: HashMap<i32, Vec<City>> = HashMap::new();
        for city in all_cities {
            cities_by_state
                .entry(city.state_id)
                .or_insert_with(Vec::new)
                .push(city.clone());

            if let Some(lga_id) = city.lga_id {
                cities_by_lga
                    .entry(lga_id)
                    .or_insert_with(Vec::new)
                    .push(city);
            }
        }

        // Build the hierarchy
        let mut complete_regions = Vec::new();

        for region in regions {
            let region_id = region.id;
            let region_states = if include_states || include_lgas || include_cities {
                states_by_region
                    .get(&region_id)
                    .cloned()
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            let mut complete_states = Vec::new();

            for state in region_states {
                let state_id = state.id;

                let state_lgas = if include_lgas || include_cities {
                    lgas_by_state.get(&state_id).cloned().unwrap_or_default()
                } else {
                    Vec::new()
                };

                let state_cities = if include_cities {
                    cities_by_state.get(&state_id).cloned().unwrap_or_default()
                } else {
                    Vec::new()
                };

                // Build LGAs with their cities
                let mut lgas_with_cities = Vec::new();
                for lga in state_lgas {
                    let lga_id = lga.id;
                    let lga_cities = if include_cities {
                        cities_by_lga
                            .get(&lga_id)
                            .cloned()
                            .unwrap_or_default()
                            .into_iter()
                            .map(crate::models::region::CityResponse::from)
                            .collect()
                    } else {
                        Vec::new()
                    };

                    lgas_with_cities.push(crate::models::region::LgaWithCities {
                        lga: crate::models::region::LgaResponse::from(lga),
                        cities: lga_cities,
                    });
                }

                complete_states.push(crate::models::region::CompleteStateData {
                    state: crate::models::region::StateResponse::from(state),
                    lgas: lgas_with_cities,
                    cities: state_cities
                        .into_iter()
                        .map(crate::models::region::CityResponse::from)
                        .collect(),
                });
            }

            complete_regions.push(crate::models::region::CompleteRegionData {
                region: crate::models::region::RegionResponse::from(region),
                states: complete_states,
            });
        }

        let result = complete_regions;

        // Cache the result in Redis (24 hours TTL)
        if let Some(redis) = redis_client {
            if let Ok(mut conn) = redis.get_connection() {
                if let Ok(json_data) = serde_json::to_string(&result) {
                    let _: () = conn
                        .set_ex(&cache_key, json_data, 86400) // 24 hours
                        .unwrap_or_else(|e| {
                            warn!("Failed to cache regions data: {}", e);
                        });
                    info!("Cached regions with includes in Redis");
                }
            }
        }

        Ok(result)
    }
}

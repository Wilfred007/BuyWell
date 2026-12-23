use crate::errors::AppError;
use crate::models::response::ApiResponse;
use crate::services::region_service::RegionService;
use actix_web::{web, HttpResponse};
use redis::Client as RedisClient;
use serde::Deserialize;
use sqlx::PgPool;

#[derive(Debug, Deserialize)]
pub struct RegionQueryParams {
    pub r#type: Option<String>,
    pub region_id: Option<i32>,
    pub state_id: Option<i32>,
    pub lga_id: Option<i32>,
    pub city_id: Option<i32>,
    pub iso2: Option<String>,
    pub include: Option<String>,
}

/// Unified endpoint to fetch regions, states, LGAs, and cities
/// Query parameters:
/// - type: "all" | "regions" | "states" | "lgas" | "cities" (default: "regions")
/// - region_id: Filter states by region
/// - state_id: Filter LGAs/cities by state
/// - lga_id: Filter cities by LGA
/// - iso2: Get state by ISO2 code
/// - include: Include related data (e.g., "states", "states,lgas", "states,lgas,cities" for regions)
pub async fn get_regions_data(
    db: web::Data<PgPool>,
    redis: web::Data<RedisClient>,
    query: web::Query<RegionQueryParams>,
) -> Result<HttpResponse, AppError> {
    let params = query.into_inner();
    let data_type = params.r#type.as_deref().unwrap_or("regions");

    match data_type {
        "all" => handle_all_data_request(&db, Some(redis.get_ref())).await,
        "regions" => handle_regions_request(&db, Some(redis.get_ref()), &params).await,
        "states" => handle_states_request(&db, &params).await,
        "lgas" => handle_lgas_request(&db, &params).await,
        "cities" => handle_cities_request(&db, &params).await,
        _ => Err(AppError::ValidationError(format!(
            "Invalid type parameter. Must be one of: all, regions, states, lgas, cities"
        ))),
    }
}

async fn handle_all_data_request(
    db: &PgPool,
    redis: Option<&RedisClient>,
) -> Result<HttpResponse, AppError> {
    let complete_data = RegionService::get_complete_nigeria_data(db, redis).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        complete_data,
        "Complete Nigeria regions data retrieved successfully",
    )))
}

async fn handle_regions_request(
    db: &PgPool,
    redis: Option<&RedisClient>,
    params: &RegionQueryParams,
) -> Result<HttpResponse, AppError> {
    // Check if include parameter is provided
    let include_str = params.include.as_deref().unwrap_or("");
    let include_states = include_str.contains("states");
    let include_lgas = include_str.contains("lgas");
    let include_cities = include_str.contains("cities");

    // If specific region_id is requested
    if let Some(region_id) = params.region_id {
        if include_states || include_lgas || include_cities {
            // Get region with includes
            let regions = RegionService::get_regions_with_includes(
                db,
                redis,
                include_states,
                include_lgas,
                include_cities,
            )
            .await?;

            // Find the specific region
            if let Some(region) = regions.into_iter().find(|r| r.region.id == region_id) {
                return Ok(HttpResponse::Ok().json(ApiResponse::success(
                    region,
                    "Region with includes retrieved successfully",
                )));
            } else {
                return Err(AppError::NotFoundError("Region not found".to_string()));
            }
        } else {
            // Just get region with states (default behavior)
            let region = RegionService::get_region_with_states(db, region_id).await?;
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                region,
                "Region with states retrieved successfully",
            )));
        }
    }

    // If includes are requested, use the optimized method
    if include_states || include_lgas || include_cities {
        let regions = RegionService::get_regions_with_includes(
            db,
            redis,
            include_states,
            include_lgas,
            include_cities,
        )
        .await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            regions,
            "Regions with includes retrieved successfully",
        )));
    }

    // Default: just get all regions without includes
    let regions = RegionService::get_all_regions(db).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        regions,
        "Regions retrieved successfully",
    )))
}

async fn handle_states_request(
    db: &PgPool,
    params: &RegionQueryParams,
) -> Result<HttpResponse, AppError> {
    // Get state by ISO2 code
    if let Some(iso2) = &params.iso2 {
        let state = RegionService::get_state_by_iso2(db, iso2).await?;
        return Ok(
            HttpResponse::Ok().json(ApiResponse::success(state, "State retrieved successfully"))
        );
    }

    // Get specific state with optional related data
    if let Some(state_id) = params.state_id {
        return handle_state_by_id(db, state_id, &params.include).await;
    }

    // Get states by region or all states
    if let Some(region_id) = params.region_id {
        let states = RegionService::get_states_by_region(db, region_id).await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            states,
            "States retrieved successfully",
        )));
    }

    let states = RegionService::get_all_states(db).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        states,
        "States retrieved successfully",
    )))
}

async fn handle_state_by_id(
    db: &PgPool,
    state_id: i32,
    include: &Option<String>,
) -> Result<HttpResponse, AppError> {
    let include_str = include.as_deref().unwrap_or("");
    let include_lgas = include_str.contains("lgas");
    let include_cities = include_str.contains("cities");

    match (include_lgas, include_cities) {
        (true, true) => {
            let state_with_lgas = RegionService::get_state_with_lgas(db, state_id).await?;
            let state_with_cities = RegionService::get_state_with_cities(db, state_id).await?;

            let response = serde_json::json!({
                "id": state_with_lgas.state.id,
                "region_id": state_with_lgas.state.region_id,
                "name": state_with_lgas.state.name,
                "iso2": state_with_lgas.state.iso2,
                "country_code": state_with_lgas.state.country_code,
                "latitude": state_with_lgas.state.latitude,
                "longitude": state_with_lgas.state.longitude,
                "lgas": state_with_lgas.lgas,
                "cities": state_with_cities.cities,
            });

            Ok(HttpResponse::Ok().json(ApiResponse::success(
                response,
                "State with LGAs and cities retrieved successfully",
            )))
        }
        (true, false) => {
            let state = RegionService::get_state_with_lgas(db, state_id).await?;
            Ok(HttpResponse::Ok().json(ApiResponse::success(
                state,
                "State with LGAs retrieved successfully",
            )))
        }
        (false, true) => {
            let state = RegionService::get_state_with_cities(db, state_id).await?;
            Ok(HttpResponse::Ok().json(ApiResponse::success(
                state,
                "State with cities retrieved successfully",
            )))
        }
        (false, false) => {
            let state = RegionService::get_state_by_id(db, state_id).await?;
            Ok(
                HttpResponse::Ok()
                    .json(ApiResponse::success(state, "State retrieved successfully")),
            )
        }
    }
}

async fn handle_lgas_request(
    db: &PgPool,
    params: &RegionQueryParams,
) -> Result<HttpResponse, AppError> {
    // Get specific LGA with optional cities
    if let Some(lga_id) = params.lga_id {
        let include_cities = params
            .include
            .as_deref()
            .map(|s| s.contains("cities"))
            .unwrap_or(false);

        if include_cities {
            let lga = RegionService::get_lga_with_cities(db, lga_id).await?;
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                lga,
                "LGA with cities retrieved successfully",
            )));
        }

        let lga = RegionService::get_lga_by_id(db, lga_id).await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(lga, "LGA retrieved successfully")));
    }

    // Get LGAs by state or all LGAs
    if let Some(state_id) = params.state_id {
        let lgas = RegionService::get_lgas_by_state(db, state_id).await?;
        return Ok(
            HttpResponse::Ok().json(ApiResponse::success(lgas, "LGAs retrieved successfully"))
        );
    }

    let lgas = RegionService::get_all_lgas(db).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(lgas, "LGAs retrieved successfully")))
}

async fn handle_cities_request(
    db: &PgPool,
    params: &RegionQueryParams,
) -> Result<HttpResponse, AppError> {
    // Get specific city by ID
    if let Some(city_id) = params.city_id {
        let city = RegionService::get_city_by_id(db, city_id).await?;
        return Ok(
            HttpResponse::Ok().json(ApiResponse::success(city, "City retrieved successfully"))
        );
    }

    // Get cities by LGA
    if let Some(lga_id) = params.lga_id {
        let cities = RegionService::get_cities_by_lga(db, lga_id).await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            cities,
            "Cities retrieved successfully",
        )));
    }

    // Get cities by state
    if let Some(state_id) = params.state_id {
        let cities = RegionService::get_cities_by_state(db, state_id).await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            cities,
            "Cities retrieved successfully",
        )));
    }

    // Get all cities
    let cities = RegionService::get_all_cities(db).await?;
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        cities,
        "Cities retrieved successfully",
    )))
}

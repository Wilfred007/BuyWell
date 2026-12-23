//! Public HTTP query surface for versioned Nigeria reference data.

use std::sync::Arc;

use actix_web::body::BoxBody;
use actix_web::http::header::{CACHE_CONTROL, ETAG};
use actix_web::{web, HttpRequest, HttpResponse, Responder};
use kudicall_app::geo::reference::RegionReference;
use kudicall_domain::geo::{City, Lga, Page, PageRequest, Region, State, REGION_DATASET_VERSION};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;
use validator::{Validate, ValidationError, ValidationErrors};

use crate::error::ApiError;
use crate::extractor::ValidatedQuery;
use crate::openapi::tags;

const DEFAULT_PAGE: u32 = 1;
const DEFAULT_PER_PAGE: u32 = 50;
const REFERENCE_CACHE_CONTROL: &str = "public, max-age=86400";

const fn default_page() -> u32 {
    DEFAULT_PAGE
}

const fn default_per_page() -> u32 {
    DEFAULT_PER_PAGE
}

/// Typed operations supported by `GET /v1/regions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegionReferenceMode {
    /// List geopolitical regions.
    Regions,
    /// Fetch one region by id.
    Region,
    /// List all states and the Federal Capital Territory.
    States,
    /// List states in one geopolitical region.
    StatesByRegion,
    /// Fetch one state by id.
    State,
    /// Fetch one state by its two-character source code.
    StateByIso2,
    /// List all local government areas.
    Lgas,
    /// List local government areas in one state.
    LgasByState,
    /// Fetch one local government area by id.
    Lga,
    /// List all cities and settlements.
    Cities,
    /// List cities and settlements in one state.
    CitiesByState,
    /// List cities associated with one local government area.
    CitiesByLga,
    /// Fetch one city or settlement by id.
    City,
}

/// A type-safe reference-data query.
///
/// Serde selects exactly one variant from `mode`; unknown or irrelevant
/// selector fields are rejected instead of being silently ignored.
#[derive(Debug)]
pub enum RegionReferenceQuery {
    /// List geopolitical regions.
    Regions {
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// Fetch one geopolitical region.
    Region {
        /// Dataset identifier of the region.
        id: i32,
    },
    /// List all states and the Federal Capital Territory.
    States {
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// List states in one geopolitical region.
    StatesByRegion {
        /// Dataset identifier of the containing region.
        region_id: i32,
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// Fetch one state by id.
    State {
        /// Dataset identifier of the state.
        id: i32,
    },
    /// Fetch one state by its source code.
    StateByIso2 {
        /// Two-character state code, matched case-insensitively.
        iso2: String,
    },
    /// List all local government areas.
    Lgas {
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// List local government areas in one state.
    LgasByState {
        /// Dataset identifier of the containing state.
        state_id: i32,
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// Fetch one local government area by id.
    Lga {
        /// Dataset identifier of the local government area.
        id: i32,
    },
    /// List all cities and settlements.
    Cities {
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// List cities and settlements in one state.
    CitiesByState {
        /// Dataset identifier of the containing state.
        state_id: i32,
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// List cities associated with one local government area.
    CitiesByLga {
        /// Dataset identifier of the associated local government area.
        lga_id: i32,
        /// One-based page number.
        page: u32,
        /// Maximum rows returned, from 1 through 100.
        per_page: u32,
    },
    /// Fetch one city or settlement by id.
    City {
        /// Dataset identifier of the city or settlement.
        id: i32,
    },
}

impl<'de> Deserialize<'de> for RegionReferenceQuery {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawQuery {
            mode: RegionReferenceMode,
            id: Option<i32>,
            region_id: Option<i32>,
            state_id: Option<i32>,
            lga_id: Option<i32>,
            iso2: Option<String>,
            page: Option<u32>,
            per_page: Option<u32>,
        }

        fn reject_unexpected<E>(raw: &RawQuery, allowed: &[&str]) -> Result<(), E>
        where
            E: serde::de::Error,
        {
            let present = [
                ("id", raw.id.is_some()),
                ("region_id", raw.region_id.is_some()),
                ("state_id", raw.state_id.is_some()),
                ("lga_id", raw.lga_id.is_some()),
                ("iso2", raw.iso2.is_some()),
                ("page", raw.page.is_some()),
                ("per_page", raw.per_page.is_some()),
            ];
            if let Some((field, _)) = present
                .into_iter()
                .find(|(field, is_present)| *is_present && !allowed.contains(field))
            {
                return Err(E::custom(format!(
                    "field `{field}` is not valid for this query mode"
                )));
            }
            Ok(())
        }

        fn required<E, T>(value: Option<T>, field: &str) -> Result<T, E>
        where
            E: serde::de::Error,
        {
            value.ok_or_else(|| {
                E::custom(format!("field `{field}` is required for this query mode"))
            })
        }

        let raw = RawQuery::deserialize(deserializer)?;
        let page = raw.page.unwrap_or_else(default_page);
        let per_page = raw.per_page.unwrap_or_else(default_per_page);

        match raw.mode {
            RegionReferenceMode::Regions => {
                reject_unexpected::<D::Error>(&raw, &["page", "per_page"])?;
                Ok(Self::Regions { page, per_page })
            }
            RegionReferenceMode::Region => {
                reject_unexpected::<D::Error>(&raw, &["id"])?;
                Ok(Self::Region {
                    id: required::<D::Error, _>(raw.id, "id")?,
                })
            }
            RegionReferenceMode::States => {
                reject_unexpected::<D::Error>(&raw, &["page", "per_page"])?;
                Ok(Self::States { page, per_page })
            }
            RegionReferenceMode::StatesByRegion => {
                reject_unexpected::<D::Error>(&raw, &["region_id", "page", "per_page"])?;
                Ok(Self::StatesByRegion {
                    region_id: required::<D::Error, _>(raw.region_id, "region_id")?,
                    page,
                    per_page,
                })
            }
            RegionReferenceMode::State => {
                reject_unexpected::<D::Error>(&raw, &["id"])?;
                Ok(Self::State {
                    id: required::<D::Error, _>(raw.id, "id")?,
                })
            }
            RegionReferenceMode::StateByIso2 => {
                reject_unexpected::<D::Error>(&raw, &["iso2"])?;
                Ok(Self::StateByIso2 {
                    iso2: required::<D::Error, _>(raw.iso2, "iso2")?,
                })
            }
            RegionReferenceMode::Lgas => {
                reject_unexpected::<D::Error>(&raw, &["page", "per_page"])?;
                Ok(Self::Lgas { page, per_page })
            }
            RegionReferenceMode::LgasByState => {
                reject_unexpected::<D::Error>(&raw, &["state_id", "page", "per_page"])?;
                Ok(Self::LgasByState {
                    state_id: required::<D::Error, _>(raw.state_id, "state_id")?,
                    page,
                    per_page,
                })
            }
            RegionReferenceMode::Lga => {
                reject_unexpected::<D::Error>(&raw, &["id"])?;
                Ok(Self::Lga {
                    id: required::<D::Error, _>(raw.id, "id")?,
                })
            }
            RegionReferenceMode::Cities => {
                reject_unexpected::<D::Error>(&raw, &["page", "per_page"])?;
                Ok(Self::Cities { page, per_page })
            }
            RegionReferenceMode::CitiesByState => {
                reject_unexpected::<D::Error>(&raw, &["state_id", "page", "per_page"])?;
                Ok(Self::CitiesByState {
                    state_id: required::<D::Error, _>(raw.state_id, "state_id")?,
                    page,
                    per_page,
                })
            }
            RegionReferenceMode::CitiesByLga => {
                reject_unexpected::<D::Error>(&raw, &["lga_id", "page", "per_page"])?;
                Ok(Self::CitiesByLga {
                    lga_id: required::<D::Error, _>(raw.lga_id, "lga_id")?,
                    page,
                    per_page,
                })
            }
            RegionReferenceMode::City => {
                reject_unexpected::<D::Error>(&raw, &["id"])?;
                Ok(Self::City {
                    id: required::<D::Error, _>(raw.id, "id")?,
                })
            }
        }
    }
}

impl Validate for RegionReferenceQuery {
    fn validate(&self) -> Result<(), ValidationErrors> {
        fn require_positive(errors: &mut ValidationErrors, field: &'static str, value: i64) {
            if value < 1 {
                errors.add(field, ValidationError::new("range"));
            }
        }

        fn require_page(errors: &mut ValidationErrors, page: u32, per_page: u32) {
            require_positive(errors, "page", i64::from(page));
            if !(1..=100).contains(&per_page) {
                errors.add("per_page", ValidationError::new("range"));
            }
        }

        let mut errors = ValidationErrors::new();

        match self {
            Self::Regions { page, per_page }
            | Self::States { page, per_page }
            | Self::Lgas { page, per_page }
            | Self::Cities { page, per_page } => require_page(&mut errors, *page, *per_page),
            Self::StatesByRegion {
                region_id,
                page,
                per_page,
            } => {
                require_positive(&mut errors, "region_id", i64::from(*region_id));
                require_page(&mut errors, *page, *per_page);
            }
            Self::LgasByState {
                state_id,
                page,
                per_page,
            }
            | Self::CitiesByState {
                state_id,
                page,
                per_page,
            } => {
                require_positive(&mut errors, "state_id", i64::from(*state_id));
                require_page(&mut errors, *page, *per_page);
            }
            Self::CitiesByLga {
                lga_id,
                page,
                per_page,
            } => {
                require_positive(&mut errors, "lga_id", i64::from(*lga_id));
                require_page(&mut errors, *page, *per_page);
            }
            Self::Region { id } | Self::State { id } | Self::Lga { id } | Self::City { id } => {
                require_positive(&mut errors, "id", i64::from(*id));
            }
            Self::StateByIso2 { iso2 } => {
                if iso2.len() != 2 || !iso2.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                    errors.add("iso2", ValidationError::new("length"));
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// A Nigerian geopolitical region.
#[derive(Debug, Serialize, ToSchema)]
pub struct RegionResponse {
    /// Stable identifier in this dataset version.
    #[schema(example = 1)]
    pub id: i32,
    /// Government geopolitical-region name.
    #[schema(example = "North Central")]
    pub name: String,
    /// Stable uppercase region code.
    #[schema(example = "NORTH_CENTRAL")]
    pub code: String,
}

impl From<Region> for RegionResponse {
    fn from(value: Region) -> Self {
        Self {
            id: value.id,
            name: value.name,
            code: value.code,
        }
    }
}

/// A Nigerian state or the Federal Capital Territory.
#[derive(Debug, Serialize, ToSchema)]
pub struct StateResponse {
    /// Stable identifier in this dataset version.
    #[schema(example = 306)]
    pub id: i32,
    /// Identifier of the containing geopolitical region.
    #[schema(example = 6)]
    pub region_id: i32,
    /// State name from the source snapshot.
    #[schema(example = "Lagos")]
    pub name: String,
    /// Two-character source code.
    #[schema(example = "LA")]
    pub iso2: String,
    /// ISO 3166 country code.
    #[schema(example = "NG")]
    pub country_code: String,
    /// Source latitude represented exactly as a decimal string.
    #[schema(example = "6.45407")]
    pub latitude: Option<String>,
    /// Source longitude represented exactly as a decimal string.
    #[schema(example = "3.39467")]
    pub longitude: Option<String>,
}

impl From<State> for StateResponse {
    fn from(value: State) -> Self {
        Self {
            id: value.id,
            region_id: value.region_id,
            name: value.name,
            iso2: value.iso2,
            country_code: value.country_code,
            latitude: value.latitude.map(|coordinate| coordinate.to_string()),
            longitude: value.longitude.map(|coordinate| coordinate.to_string()),
        }
    }
}

/// A Nigerian local government area.
#[derive(Debug, Serialize, ToSchema)]
pub struct LgaResponse {
    /// Stable identifier in this dataset version.
    #[schema(example = 442)]
    pub id: i32,
    /// Identifier of the containing state.
    #[schema(example = 306)]
    pub state_id: i32,
    /// LGA name from the source snapshot.
    #[schema(example = "Ikeja")]
    pub name: String,
    /// URL-safe source slug, when supplied.
    #[schema(example = "ikeja")]
    pub slug: Option<String>,
    /// Short source code, when supplied.
    #[schema(example = "IKJ")]
    pub code: Option<String>,
    /// Source state label retained for legacy parity.
    #[schema(example = "Lagos")]
    pub state_name: Option<String>,
}

impl From<Lga> for LgaResponse {
    fn from(value: Lga) -> Self {
        Self {
            id: value.id,
            state_id: value.state_id,
            name: value.name,
            slug: value.slug,
            code: value.code,
            state_name: value.state_name,
        }
    }
}

/// A Nigerian city or settlement.
#[derive(Debug, Serialize, ToSchema)]
pub struct CityResponse {
    /// Stable identifier in this dataset version.
    #[schema(example = 77006)]
    pub id: i32,
    /// Associated LGA identifier when supplied by the source.
    #[schema(example = 442)]
    pub lga_id: Option<i32>,
    /// Identifier of the containing state.
    #[schema(example = 306)]
    pub state_id: i32,
    /// City or settlement name from the source snapshot.
    #[schema(example = "Lagos")]
    pub name: String,
    /// Source latitude represented exactly as a decimal string.
    #[schema(example = "6.45407")]
    pub latitude: Option<String>,
    /// Source longitude represented exactly as a decimal string.
    #[schema(example = "3.39467")]
    pub longitude: Option<String>,
}

impl From<City> for CityResponse {
    fn from(value: City) -> Self {
        Self {
            id: value.id,
            lga_id: value.lga_id,
            state_id: value.state_id,
            name: value.name,
            latitude: value.latitude.map(|coordinate| coordinate.to_string()),
            longitude: value.longitude.map(|coordinate| coordinate.to_string()),
        }
    }
}

macro_rules! page_response {
    ($name:ident, $item:ty, $description:literal) => {
        #[doc = $description]
        #[derive(Debug, Serialize, ToSchema)]
        pub struct $name {
            /// Dataset version that owns every returned identifier.
            #[schema(example = "legacy-ce08ef1f-2025-11-22")]
            pub dataset_version: &'static str,
            /// Rows on this page, ordered by name then identifier.
            pub items: Vec<$item>,
            /// One-based page number.
            #[schema(example = 1)]
            pub page: u32,
            /// Maximum rows requested for this page.
            #[schema(example = 50)]
            pub per_page: u32,
            /// Total rows matching this typed query.
            #[schema(example = 36)]
            pub total: u64,
        }
    };
}

page_response!(RegionListResponse, RegionResponse, "A page of regions.");
page_response!(StateListResponse, StateResponse, "A page of states.");
page_response!(
    LgaListResponse,
    LgaResponse,
    "A page of local government areas."
);
page_response!(
    CityListResponse,
    CityResponse,
    "A page of cities and settlements."
);

macro_rules! item_response {
    ($name:ident, $item:ty, $description:literal) => {
        #[doc = $description]
        #[derive(Debug, Serialize, ToSchema)]
        pub struct $name {
            /// Dataset version that owns the returned identifier.
            #[schema(example = "legacy-ce08ef1f-2025-11-22")]
            pub dataset_version: &'static str,
            /// The requested reference-data row.
            pub item: $item,
        }
    };
}

item_response!(RegionItemResponse, RegionResponse, "One region.");
item_response!(StateItemResponse, StateResponse, "One state.");
item_response!(LgaItemResponse, LgaResponse, "One local government area.");
item_response!(CityItemResponse, CityResponse, "One city or settlement.");

/// Successful result of one typed reference-data query.
#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub enum RegionReferenceResponse {
    /// A page of regions.
    Regions(RegionListResponse),
    /// One region.
    Region(RegionItemResponse),
    /// A page of states.
    States(StateListResponse),
    /// One state.
    State(StateItemResponse),
    /// A page of local government areas.
    Lgas(LgaListResponse),
    /// One local government area.
    Lga(LgaItemResponse),
    /// A page of cities or settlements.
    Cities(CityListResponse),
    /// One city or settlement.
    City(CityItemResponse),
}

impl Responder for RegionReferenceResponse {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok()
            .insert_header((CACHE_CONTROL, REFERENCE_CACHE_CONTROL))
            .insert_header((ETAG, format!("\"{REGION_DATASET_VERSION}\"")))
            .json(self)
    }
}

fn page_request(page: u32, per_page: u32) -> Result<PageRequest, ApiError> {
    PageRequest::new(page, per_page)
        .map_err(|error| kudicall_app::error::UseCaseError::Domain(error).into())
}

fn regions_response(page: Page<Region>) -> RegionReferenceResponse {
    RegionReferenceResponse::Regions(RegionListResponse {
        dataset_version: REGION_DATASET_VERSION,
        items: page.items.into_iter().map(Into::into).collect(),
        page: page.page,
        per_page: page.per_page,
        total: page.total,
    })
}

fn states_response(page: Page<State>) -> RegionReferenceResponse {
    RegionReferenceResponse::States(StateListResponse {
        dataset_version: REGION_DATASET_VERSION,
        items: page.items.into_iter().map(Into::into).collect(),
        page: page.page,
        per_page: page.per_page,
        total: page.total,
    })
}

fn lgas_response(page: Page<Lga>) -> RegionReferenceResponse {
    RegionReferenceResponse::Lgas(LgaListResponse {
        dataset_version: REGION_DATASET_VERSION,
        items: page.items.into_iter().map(Into::into).collect(),
        page: page.page,
        per_page: page.per_page,
        total: page.total,
    })
}

fn cities_response(page: Page<City>) -> RegionReferenceResponse {
    RegionReferenceResponse::Cities(CityListResponse {
        dataset_version: REGION_DATASET_VERSION,
        items: page.items.into_iter().map(Into::into).collect(),
        page: page.page,
        per_page: page.per_page,
        total: page.total,
    })
}

/// Query the versioned Nigeria region, state, LGA, and city dataset.
#[utoipa::path(
    get,
    path = "/v1/regions",
    tag = tags::REGIONS,
    params(
        ("mode" = RegionReferenceMode, Query, description = "Typed lookup or collection operation"),
        ("id" = Option<i32>, Query, description = "Identifier required by singular modes"),
        ("region_id" = Option<i32>, Query, description = "Containing region for states_by_region"),
        ("state_id" = Option<i32>, Query, description = "Containing state for lgas_by_state or cities_by_state"),
        ("lga_id" = Option<i32>, Query, description = "Associated LGA for cities_by_lga"),
        ("iso2" = Option<String>, Query, description = "Two-character code for state_by_iso2"),
        ("page" = Option<u32>, Query, description = "One-based collection page; defaults to 1"),
        ("per_page" = Option<u32>, Query, description = "Collection page size from 1 through 100; defaults to 50"),
    ),
    responses(
        (status = 200, description = "The requested versioned reference data", body = RegionReferenceResponse),
        (status = 400, description = "The typed query mode or its fields could not be parsed", body = ApiError),
        (status = 404, description = "The requested singular reference row does not exist", body = ApiError),
        (status = 422, description = "A selector or pagination value failed validation", body = ApiError),
        (status = 500, description = "Reference data could not be read", body = ApiError),
    ),
)]
pub async fn region_reference_handler(
    query: ValidatedQuery<RegionReferenceQuery>,
    uc: web::Data<Arc<RegionReference>>,
) -> Result<RegionReferenceResponse, ApiError> {
    let response = match query.into_inner() {
        RegionReferenceQuery::Regions { page, per_page } => {
            regions_response(uc.list_regions(page_request(page, per_page)?).await?)
        }
        RegionReferenceQuery::Region { id } => {
            RegionReferenceResponse::Region(RegionItemResponse {
                dataset_version: REGION_DATASET_VERSION,
                item: uc.get_region(id).await?.into(),
            })
        }
        RegionReferenceQuery::States { page, per_page } => {
            states_response(uc.list_states(page_request(page, per_page)?).await?)
        }
        RegionReferenceQuery::StatesByRegion {
            region_id,
            page,
            per_page,
        } => states_response(
            uc.list_states_by_region(region_id, page_request(page, per_page)?)
                .await?,
        ),
        RegionReferenceQuery::State { id } => RegionReferenceResponse::State(StateItemResponse {
            dataset_version: REGION_DATASET_VERSION,
            item: uc.get_state(id).await?.into(),
        }),
        RegionReferenceQuery::StateByIso2 { iso2 } => {
            RegionReferenceResponse::State(StateItemResponse {
                dataset_version: REGION_DATASET_VERSION,
                item: uc.get_state_by_iso2(&iso2).await?.into(),
            })
        }
        RegionReferenceQuery::Lgas { page, per_page } => {
            lgas_response(uc.list_lgas(page_request(page, per_page)?).await?)
        }
        RegionReferenceQuery::LgasByState {
            state_id,
            page,
            per_page,
        } => lgas_response(
            uc.list_lgas_by_state(state_id, page_request(page, per_page)?)
                .await?,
        ),
        RegionReferenceQuery::Lga { id } => RegionReferenceResponse::Lga(LgaItemResponse {
            dataset_version: REGION_DATASET_VERSION,
            item: uc.get_lga(id).await?.into(),
        }),
        RegionReferenceQuery::Cities { page, per_page } => {
            cities_response(uc.list_cities(page_request(page, per_page)?).await?)
        }
        RegionReferenceQuery::CitiesByState {
            state_id,
            page,
            per_page,
        } => cities_response(
            uc.list_cities_by_state(state_id, page_request(page, per_page)?)
                .await?,
        ),
        RegionReferenceQuery::CitiesByLga {
            lga_id,
            page,
            per_page,
        } => cities_response(
            uc.list_cities_by_lga(lga_id, page_request(page, per_page)?)
                .await?,
        ),
        RegionReferenceQuery::City { id } => RegionReferenceResponse::City(CityItemResponse {
            dataset_version: REGION_DATASET_VERSION,
            item: uc.get_city(id).await?.into(),
        }),
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::geo::RegionReferenceQueries;

    use super::*;

    struct FixtureQueries;

    fn empty_page<T>(page: PageRequest) -> Page<T> {
        Page {
            items: Vec::new(),
            page: page.page(),
            per_page: page.per_page(),
            total: 0,
        }
    }

    #[async_trait]
    impl RegionReferenceQueries for FixtureQueries {
        async fn list_regions(&self, page: PageRequest) -> Result<Page<Region>, DomainError> {
            Ok(empty_page(page))
        }
        async fn find_region(&self, _id: i32) -> Result<Option<Region>, DomainError> {
            Ok(None)
        }
        async fn list_states(&self, page: PageRequest) -> Result<Page<State>, DomainError> {
            Ok(empty_page(page))
        }
        async fn list_states_by_region(
            &self,
            region_id: i32,
            page: PageRequest,
        ) -> Result<Page<State>, DomainError> {
            Ok(Page {
                items: vec![State {
                    id: 306,
                    region_id,
                    name: "Lagos".to_string(),
                    iso2: "LA".to_string(),
                    country_code: "NG".to_string(),
                    latitude: None,
                    longitude: None,
                }],
                page: page.page(),
                per_page: page.per_page(),
                total: 1,
            })
        }
        async fn find_state(&self, _id: i32) -> Result<Option<State>, DomainError> {
            Ok(None)
        }
        async fn find_state_by_iso2(&self, _iso2: &str) -> Result<Option<State>, DomainError> {
            Ok(None)
        }
        async fn list_lgas(&self, page: PageRequest) -> Result<Page<Lga>, DomainError> {
            Ok(empty_page(page))
        }
        async fn list_lgas_by_state(
            &self,
            _state_id: i32,
            page: PageRequest,
        ) -> Result<Page<Lga>, DomainError> {
            Ok(empty_page(page))
        }
        async fn find_lga(&self, _id: i32) -> Result<Option<Lga>, DomainError> {
            Ok(None)
        }
        async fn list_cities(&self, page: PageRequest) -> Result<Page<City>, DomainError> {
            Ok(empty_page(page))
        }
        async fn list_cities_by_state(
            &self,
            _state_id: i32,
            page: PageRequest,
        ) -> Result<Page<City>, DomainError> {
            Ok(empty_page(page))
        }
        async fn list_cities_by_lga(
            &self,
            _lga_id: i32,
            page: PageRequest,
        ) -> Result<Page<City>, DomainError> {
            Ok(empty_page(page))
        }
        async fn find_city(&self, _id: i32) -> Result<Option<City>, DomainError> {
            Ok(None)
        }
    }

    #[actix_web::test]
    async fn typed_states_by_region_mode_returns_only_that_projection() {
        let app = actix_web::test::init_service(
            actix_web::App::new()
                .app_data(web::Data::new(Arc::new(RegionReference::new(Arc::new(
                    FixtureQueries,
                )))))
                .route("/v1/regions", web::get().to(region_reference_handler)),
        )
        .await;
        let request = actix_web::test::TestRequest::get()
            .uri("/v1/regions?mode=states_by_region&region_id=6&page=2&per_page=5")
            .to_request();
        let response = actix_web::test::call_service(&app, request).await;

        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        let body: serde_json::Value = actix_web::test::read_body_json(response).await;
        assert_eq!(body["dataset_version"], REGION_DATASET_VERSION);
        assert_eq!(body["page"], 2);
        assert_eq!(body["per_page"], 5);
        assert_eq!(body["items"][0]["name"], "Lagos");
        assert_eq!(body["items"][0]["region_id"], 6);
    }

    #[actix_web::test]
    async fn collection_responses_publish_the_versioned_cache_policy() {
        let app = actix_web::test::init_service(
            actix_web::App::new()
                .app_data(web::Data::new(Arc::new(RegionReference::new(Arc::new(
                    FixtureQueries,
                )))))
                .route("/v1/regions", web::get().to(region_reference_handler)),
        )
        .await;
        let request = actix_web::test::TestRequest::get()
            .uri("/v1/regions?mode=regions")
            .to_request();
        let response = actix_web::test::call_service(&app, request).await;

        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        assert_eq!(
            response.headers().get(CACHE_CONTROL).unwrap(),
            REFERENCE_CACHE_CONTROL
        );
        assert_eq!(
            response.headers().get(ETAG).unwrap().to_str().unwrap(),
            format!("\"{REGION_DATASET_VERSION}\"")
        );
    }

    #[actix_web::test]
    async fn typed_modes_reject_irrelevant_selector_fields() {
        let app = actix_web::test::init_service(
            actix_web::App::new()
                .app_data(web::Data::new(Arc::new(RegionReference::new(Arc::new(
                    FixtureQueries,
                )))))
                .route("/v1/regions", web::get().to(region_reference_handler)),
        )
        .await;
        let request = actix_web::test::TestRequest::get()
            .uri("/v1/regions?mode=region&id=1&state_id=306")
            .to_request();
        let response = actix_web::test::call_service(&app, request).await;

        assert_eq!(response.status(), actix_web::http::StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn invalid_pagination_is_a_validation_error() {
        let app = actix_web::test::init_service(
            actix_web::App::new()
                .app_data(web::Data::new(Arc::new(RegionReference::new(Arc::new(
                    FixtureQueries,
                )))))
                .route("/v1/regions", web::get().to(region_reference_handler)),
        )
        .await;
        let request = actix_web::test::TestRequest::get()
            .uri("/v1/regions?mode=cities&page=1&per_page=101")
            .to_request();
        let response = actix_web::test::call_service(&app, request).await;

        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

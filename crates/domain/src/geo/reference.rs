//! Nigeria region reference-data query types.

use crate::error::DomainError;
use async_trait::async_trait;
use rust_decimal::Decimal;

/// Dataset version imported by D20: the legacy snapshot fetched on
/// 2025-11-22 and committed as `nigeria_regions_data.json` in `ce08ef1f`.
pub const REGION_DATASET_VERSION: &str = "legacy-ce08ef1f-2025-11-22";

/// A Nigerian geopolitical region from the legacy `ce08ef1f` snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// Stable identifier within the seeded reference dataset.
    pub id: i32,
    /// Government geopolitical-region name.
    pub name: String,
    /// Stable uppercase region code.
    pub code: String,
}

/// A Nigerian state or the Federal Capital Territory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Stable source identifier from the seeded legacy snapshot.
    pub id: i32,
    /// Region containing this state.
    pub region_id: i32,
    /// State name as recorded by the source snapshot.
    pub name: String,
    /// Two-character state code used by the legacy API.
    pub iso2: String,
    /// ISO 3166 country code; `NG` for this dataset.
    pub country_code: String,
    /// Latitude recorded by the source, when present.
    pub latitude: Option<Decimal>,
    /// Longitude recorded by the source, when present.
    pub longitude: Option<Decimal>,
}

/// A Nigerian local government area (LGA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lga {
    /// Stable source identifier from the seeded legacy snapshot.
    pub id: i32,
    /// State containing this LGA.
    pub state_id: i32,
    /// LGA name as recorded by the source snapshot.
    pub name: String,
    /// URL-safe source slug, when present.
    pub slug: Option<String>,
    /// Short source code, when present.
    pub code: Option<String>,
    /// Source state label retained for legacy response parity.
    pub state_name: Option<String>,
}

/// A city or settlement in a Nigerian state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct City {
    /// Stable source identifier from the seeded legacy snapshot.
    pub id: i32,
    /// LGA containing this city, when the source supplied an association.
    pub lga_id: Option<i32>,
    /// State containing this city.
    pub state_id: i32,
    /// City name as recorded by the source snapshot.
    pub name: String,
    /// Latitude recorded by the source, when present.
    pub latitude: Option<Decimal>,
    /// Longitude recorded by the source, when present.
    pub longitude: Option<Decimal>,
}

/// One deterministic page of reference-data results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// Rows on this page, ordered by name then identifier.
    pub items: Vec<T>,
    /// One-based page number.
    pub page: u32,
    /// Maximum rows requested for the page.
    pub per_page: u32,
    /// Total rows matching the typed query.
    pub total: u64,
}

/// A validated, one-based page request for reference-data collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    page: u32,
    per_page: u32,
}

impl PageRequest {
    /// Validate and construct a page request.
    pub fn new(page: u32, per_page: u32) -> Result<Self, DomainError> {
        if page == 0 || per_page == 0 || per_page > 100 {
            return Err(DomainError::InvalidReferencePagination);
        }
        Ok(Self { page, per_page })
    }

    /// The one-based page number.
    pub const fn page(self) -> u32 {
        self.page
    }

    /// The maximum number of rows returned on this page.
    pub const fn per_page(self) -> u32 {
        self.per_page
    }

    /// The zero-based row offset used by persistence adapters.
    pub const fn offset(self) -> u32 {
        self.page.saturating_sub(1).saturating_mul(self.per_page)
    }
}

/// Read-only query boundary for the versioned Nigeria reference dataset.
///
/// The legacy `nigeria_regions_data.json` snapshot from commit `ce08ef1f`,
/// fetched at `2025-11-22T23:02:08.522408+00:00`, is the provisional source of
/// truth until the owner selects a replacement dataset and versioning policy.
#[async_trait]
pub trait RegionReferenceQueries: Send + Sync {
    /// List geopolitical regions.
    async fn list_regions(&self, page: PageRequest) -> Result<Page<Region>, DomainError>;

    /// Find a geopolitical region by its dataset identifier.
    async fn find_region(&self, id: i32) -> Result<Option<Region>, DomainError>;

    /// List every state and the Federal Capital Territory.
    async fn list_states(&self, page: PageRequest) -> Result<Page<State>, DomainError>;

    /// List states within one geopolitical region.
    async fn list_states_by_region(
        &self,
        region_id: i32,
        page: PageRequest,
    ) -> Result<Page<State>, DomainError>;

    /// Find a state by its dataset identifier.
    async fn find_state(&self, id: i32) -> Result<Option<State>, DomainError>;

    /// Find a state by its canonical two-character source code.
    async fn find_state_by_iso2(&self, iso2: &str) -> Result<Option<State>, DomainError>;

    /// List every local government area.
    async fn list_lgas(&self, page: PageRequest) -> Result<Page<Lga>, DomainError>;

    /// List local government areas within one state.
    async fn list_lgas_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<Lga>, DomainError>;

    /// Find a local government area by its dataset identifier.
    async fn find_lga(&self, id: i32) -> Result<Option<Lga>, DomainError>;

    /// List every city or settlement.
    async fn list_cities(&self, page: PageRequest) -> Result<Page<City>, DomainError>;

    /// List cities or settlements within one state.
    async fn list_cities_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, DomainError>;

    /// List cities associated with one local government area.
    async fn list_cities_by_lga(
        &self,
        lga_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, DomainError>;

    /// Find a city or settlement by its dataset identifier.
    async fn find_city(&self, id: i32) -> Result<Option<City>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_rejects_zero_and_more_than_one_hundred_rows() {
        assert!(PageRequest::new(0, 50).is_err());
        assert!(PageRequest::new(1, 0).is_err());
        assert!(PageRequest::new(1, 101).is_err());
    }

    #[test]
    fn pagination_computes_a_stable_offset() {
        let page = PageRequest::new(3, 25).unwrap();
        assert_eq!(page.offset(), 50);
    }

    #[test]
    fn pagination_offset_saturates_instead_of_panicking() {
        let page = PageRequest::new(u32::MAX, 100).unwrap();
        assert_eq!(page.offset(), u32::MAX);
    }
}

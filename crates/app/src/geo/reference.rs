//! Read-only orchestration for Nigeria region reference data.

use std::sync::Arc;

use kudicall_domain::error::DomainError;
use kudicall_domain::geo::{City, Lga, Page, PageRequest, Region, RegionReferenceQueries, State};

use crate::error::UseCaseError;

/// Serves typed, read-only queries over the versioned Nigeria dataset.
///
/// # Transaction boundary
///
/// Each method delegates one read projection to the injected query adapter.
/// No application transaction is opened because these near-static lists do
/// not coordinate writes or require a multi-query consistency boundary.
pub struct RegionReference {
    queries: Arc<dyn RegionReferenceQueries>,
}

impl RegionReference {
    /// Build the reference-data use case over its read adapter.
    pub fn new(queries: Arc<dyn RegionReferenceQueries>) -> Self {
        Self { queries }
    }

    /// List geopolitical regions.
    pub async fn list_regions(&self, page: PageRequest) -> Result<Page<Region>, UseCaseError> {
        Ok(self.queries.list_regions(page).await?)
    }

    /// Fetch one geopolitical region.
    pub async fn get_region(&self, id: i32) -> Result<Region, UseCaseError> {
        self.queries
            .find_region(id)
            .await?
            .ok_or(DomainError::RegionNotFound.into())
    }

    /// List all states and the Federal Capital Territory.
    pub async fn list_states(&self, page: PageRequest) -> Result<Page<State>, UseCaseError> {
        Ok(self.queries.list_states(page).await?)
    }

    /// List states within one geopolitical region.
    pub async fn list_states_by_region(
        &self,
        region_id: i32,
        page: PageRequest,
    ) -> Result<Page<State>, UseCaseError> {
        Ok(self.queries.list_states_by_region(region_id, page).await?)
    }

    /// Fetch one state by its dataset identifier.
    pub async fn get_state(&self, id: i32) -> Result<State, UseCaseError> {
        self.queries
            .find_state(id)
            .await?
            .ok_or(DomainError::StateNotFound.into())
    }

    /// Fetch one state by its canonical source code.
    pub async fn get_state_by_iso2(&self, iso2: &str) -> Result<State, UseCaseError> {
        self.queries
            .find_state_by_iso2(iso2)
            .await?
            .ok_or(DomainError::StateNotFound.into())
    }

    /// List all local government areas.
    pub async fn list_lgas(&self, page: PageRequest) -> Result<Page<Lga>, UseCaseError> {
        Ok(self.queries.list_lgas(page).await?)
    }

    /// List local government areas within one state.
    pub async fn list_lgas_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<Lga>, UseCaseError> {
        Ok(self.queries.list_lgas_by_state(state_id, page).await?)
    }

    /// Fetch one local government area.
    pub async fn get_lga(&self, id: i32) -> Result<Lga, UseCaseError> {
        self.queries
            .find_lga(id)
            .await?
            .ok_or(DomainError::LgaNotFound.into())
    }

    /// List all cities and settlements.
    pub async fn list_cities(&self, page: PageRequest) -> Result<Page<City>, UseCaseError> {
        Ok(self.queries.list_cities(page).await?)
    }

    /// List cities and settlements within one state.
    pub async fn list_cities_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, UseCaseError> {
        Ok(self.queries.list_cities_by_state(state_id, page).await?)
    }

    /// List cities associated with one local government area.
    pub async fn list_cities_by_lga(
        &self,
        lga_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, UseCaseError> {
        Ok(self.queries.list_cities_by_lga(lga_id, page).await?)
    }

    /// Fetch one city or settlement.
    pub async fn get_city(&self, id: i32) -> Result<City, UseCaseError> {
        self.queries
            .find_city(id)
            .await?
            .ok_or(DomainError::CityNotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;

    struct EmptyQueries;

    fn empty_page<T>(page: PageRequest) -> Page<T> {
        Page {
            items: Vec::new(),
            page: page.page(),
            per_page: page.per_page(),
            total: 0,
        }
    }

    #[async_trait]
    impl RegionReferenceQueries for EmptyQueries {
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
            _id: i32,
            page: PageRequest,
        ) -> Result<Page<State>, DomainError> {
            Ok(empty_page(page))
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
            _id: i32,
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
            _id: i32,
            page: PageRequest,
        ) -> Result<Page<City>, DomainError> {
            Ok(empty_page(page))
        }
        async fn list_cities_by_lga(
            &self,
            _id: i32,
            page: PageRequest,
        ) -> Result<Page<City>, DomainError> {
            Ok(empty_page(page))
        }
        async fn find_city(&self, _id: i32) -> Result<Option<City>, DomainError> {
            Ok(None)
        }
    }

    #[tokio::test]
    async fn missing_region_is_a_structured_region_not_found_error() {
        let use_case = RegionReference::new(Arc::new(EmptyQueries));
        let error = use_case.get_region(999).await.unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::RegionNotFound)
        ));
    }
}

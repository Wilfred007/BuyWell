//! Postgres read adapter for the versioned Nigeria reference dataset.

use async_trait::async_trait;
use kudicall_domain::error::DomainError;
use kudicall_domain::geo::{City, Lga, Page, PageRequest, Region, RegionReferenceQueries, State};
use rust_decimal::Decimal;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

#[derive(sqlx::FromRow)]
struct RegionRow {
    id: i16,
    name: String,
    code: String,
}

impl From<RegionRow> for Region {
    fn from(row: RegionRow) -> Self {
        Self {
            id: i32::from(row.id),
            name: row.name,
            code: row.code,
        }
    }
}

#[derive(sqlx::FromRow)]
struct StateRow {
    id: i32,
    region_id: i16,
    name: String,
    iso2: String,
    country_code: String,
    latitude: Option<Decimal>,
    longitude: Option<Decimal>,
}

impl From<StateRow> for State {
    fn from(row: StateRow) -> Self {
        Self {
            id: row.id,
            region_id: i32::from(row.region_id),
            name: row.name,
            iso2: row.iso2.trim_end().to_string(),
            country_code: row.country_code.trim_end().to_string(),
            latitude: row.latitude,
            longitude: row.longitude,
        }
    }
}

#[derive(sqlx::FromRow)]
struct LgaRow {
    id: i32,
    state_id: i32,
    name: String,
    slug: Option<String>,
    code: Option<String>,
    state_name: Option<String>,
}

impl From<LgaRow> for Lga {
    fn from(row: LgaRow) -> Self {
        Self {
            id: row.id,
            state_id: row.state_id,
            name: row.name,
            slug: row.slug,
            code: row.code,
            state_name: row.state_name,
        }
    }
}

#[derive(sqlx::FromRow)]
struct CityRow {
    id: i32,
    lga_id: Option<i32>,
    state_id: i32,
    name: String,
    latitude: Option<Decimal>,
    longitude: Option<Decimal>,
}

impl From<CityRow> for City {
    fn from(row: CityRow) -> Self {
        Self {
            id: row.id,
            lga_id: row.lga_id,
            state_id: row.state_id,
            name: row.name,
            latitude: row.latitude,
            longitude: row.longitude,
        }
    }
}

fn total_as_u64(total: i64) -> Result<u64, DomainError> {
    u64::try_from(total)
        .map_err(|_| DomainError::Storage("reference-data count was negative".to_string()))
}

/// Postgres-backed read projection for Nigeria region reference data.
///
/// Data is seeded from the legacy `ce08ef1f` snapshot; the migration records
/// its fetch timestamp and SHA-256 so a later owner-approved refresh is
/// auditable.
pub struct PgRegionReferenceQueries {
    pool: PgPool,
}

impl PgRegionReferenceQueries {
    /// Wrap a Postgres connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RegionReferenceQueries for PgRegionReferenceQueries {
    async fn list_regions(&self, page: PageRequest) -> Result<Page<Region>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_regions")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, RegionRow>(
            "SELECT id, name, code FROM geo_regions ORDER BY name, id LIMIT $1 OFFSET $2",
        )
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn find_region(&self, id: i32) -> Result<Option<Region>, DomainError> {
        let row =
            sqlx::query_as::<_, RegionRow>("SELECT id, name, code FROM geo_regions WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx)?;
        Ok(row.map(Into::into))
    }

    async fn list_states(&self, page: PageRequest) -> Result<Page<State>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_states")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, StateRow>(
            "SELECT id, region_id, name, iso2, country_code, latitude, longitude
             FROM geo_states ORDER BY name, id LIMIT $1 OFFSET $2",
        )
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn list_states_by_region(
        &self,
        region_id: i32,
        page: PageRequest,
    ) -> Result<Page<State>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_states WHERE region_id = $1")
            .bind(region_id)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, StateRow>(
            "SELECT id, region_id, name, iso2, country_code, latitude, longitude
             FROM geo_states WHERE region_id = $1
             ORDER BY name, id LIMIT $2 OFFSET $3",
        )
        .bind(region_id)
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn find_state(&self, id: i32) -> Result<Option<State>, DomainError> {
        let row = sqlx::query_as::<_, StateRow>(
            "SELECT id, region_id, name, iso2, country_code, latitude, longitude
             FROM geo_states WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(Into::into))
    }

    async fn find_state_by_iso2(&self, iso2: &str) -> Result<Option<State>, DomainError> {
        let row = sqlx::query_as::<_, StateRow>(
            "SELECT id, region_id, name, iso2, country_code, latitude, longitude
             FROM geo_states WHERE iso2 = upper($1)",
        )
        .bind(iso2)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(Into::into))
    }

    async fn list_lgas(&self, page: PageRequest) -> Result<Page<Lga>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_lgas")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, LgaRow>(
            "SELECT id, state_id, name, slug, code, state_name
             FROM geo_lgas ORDER BY name, id LIMIT $1 OFFSET $2",
        )
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn list_lgas_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<Lga>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_lgas WHERE state_id = $1")
            .bind(state_id)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, LgaRow>(
            "SELECT id, state_id, name, slug, code, state_name
             FROM geo_lgas WHERE state_id = $1
             ORDER BY name, id LIMIT $2 OFFSET $3",
        )
        .bind(state_id)
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn find_lga(&self, id: i32) -> Result<Option<Lga>, DomainError> {
        let row = sqlx::query_as::<_, LgaRow>(
            "SELECT id, state_id, name, slug, code, state_name FROM geo_lgas WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(Into::into))
    }

    async fn list_cities(&self, page: PageRequest) -> Result<Page<City>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_cities")
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, CityRow>(
            "SELECT id, lga_id, state_id, name, latitude, longitude
             FROM geo_cities ORDER BY name, id LIMIT $1 OFFSET $2",
        )
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn list_cities_by_state(
        &self,
        state_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_cities WHERE state_id = $1")
            .bind(state_id)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, CityRow>(
            "SELECT id, lga_id, state_id, name, latitude, longitude
             FROM geo_cities WHERE state_id = $1
             ORDER BY name, id LIMIT $2 OFFSET $3",
        )
        .bind(state_id)
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn list_cities_by_lga(
        &self,
        lga_id: i32,
        page: PageRequest,
    ) -> Result<Page<City>, DomainError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM geo_cities WHERE lga_id = $1")
            .bind(lga_id)
            .fetch_one(&self.pool)
            .await
            .map_err(map_sqlx)?;
        let rows = sqlx::query_as::<_, CityRow>(
            "SELECT id, lga_id, state_id, name, latitude, longitude
             FROM geo_cities WHERE lga_id = $1
             ORDER BY name, id LIMIT $2 OFFSET $3",
        )
        .bind(lga_id)
        .bind(i64::from(page.per_page()))
        .bind(i64::from(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(Page {
            items: rows.into_iter().map(Into::into).collect(),
            page: page.page(),
            per_page: page.per_page(),
            total: total_as_u64(total)?,
        })
    }

    async fn find_city(&self, id: i32) -> Result<Option<City>, DomainError> {
        let row = sqlx::query_as::<_, CityRow>(
            "SELECT id, lga_id, state_id, name, latitude, longitude FROM geo_cities WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(Into::into))
    }
}

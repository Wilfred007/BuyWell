//! Integration tests for the D20 seed and reference queries.

use kudicall_domain::geo::{PageRequest, RegionReferenceQueries, REGION_DATASET_VERSION};
use sqlx::PgPool;

use super::PgRegionReferenceQueries;

#[sqlx::test(migrations = "../../migrations")]
async fn seed_preserves_provenance_and_effective_legacy_counts(pool: PgPool) {
    let version: String =
        sqlx::query_scalar("SELECT version FROM geo_reference_datasets WHERE source_commit = $1")
            .bind("ce08ef1f")
            .fetch_one(&pool)
            .await
            .expect("seed provenance row");
    assert_eq!(version, REGION_DATASET_VERSION);

    let counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM geo_regions),
            (SELECT count(*) FROM geo_states),
            (SELECT count(*) FROM geo_lgas),
            (SELECT count(*) FROM geo_cities)",
    )
    .fetch_one(&pool)
    .await
    .expect("seeded table counts");
    assert_eq!(counts, (6, 36, 721, 461));

    let orphan_lgas: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM geo_lgas l LEFT JOIN geo_states s ON s.id = l.state_id WHERE s.id IS NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("LGA integrity query");
    let orphan_cities: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM geo_cities c LEFT JOIN geo_states s ON s.id = c.state_id WHERE s.id IS NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("city integrity query");
    assert_eq!(orphan_lgas, 0);
    assert_eq!(orphan_cities, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn typed_queries_filter_and_paginate_deterministically(pool: PgPool) {
    let queries = PgRegionReferenceQueries::new(pool);
    let first = queries
        .list_lgas_by_state(306, PageRequest::new(1, 5).unwrap())
        .await
        .unwrap();
    let second = queries
        .list_lgas_by_state(306, PageRequest::new(2, 5).unwrap())
        .await
        .unwrap();

    assert_eq!(first.total, 18);
    assert_eq!(first.items.len(), 5);
    assert_eq!(second.items.len(), 5);
    assert!(first.items.iter().all(|lga| lga.state_id == 306));
    assert_ne!(first.items[0].id, second.items[0].id);

    let lagos = queries
        .find_state_by_iso2("la")
        .await
        .unwrap()
        .expect("Lagos is seeded");
    assert_eq!(lagos.id, 306);
    assert_eq!(lagos.name, "Lagos");
}

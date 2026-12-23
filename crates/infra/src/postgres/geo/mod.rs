//! Postgres adapters for the geo bounded context: saved delivery addresses.

pub mod address_repository;
pub mod reference_queries;

#[cfg(test)]
mod reference_tests;

pub use address_repository::PgAddressRepository;
pub use reference_queries::PgRegionReferenceQueries;

//! Postgres adapters for the contacts context: discovery/matching and
//! contact circles.

pub mod circle_repository;
pub mod discovery_repository;

pub use circle_repository::PgContactCircleRepository;
pub use discovery_repository::PgContactDiscoveryRepository;

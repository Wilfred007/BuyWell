//! Postgres adapters for the media bounded context: owner-scoped uploads.

pub mod media_repository;

pub use media_repository::PgMediaRepository;

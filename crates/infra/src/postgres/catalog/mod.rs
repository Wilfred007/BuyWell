//! Postgres adapters for the catalog bounded context: keywords and a user's
//! favourites.

pub mod discovery_adapter;
pub mod keyword_favourite_repository;
pub mod keyword_repository;

pub use discovery_adapter::PgCatalogDiscoveryAdapter;
pub use keyword_favourite_repository::PgKeywordFavouriteRepository;
pub use keyword_repository::PgKeywordRepository;

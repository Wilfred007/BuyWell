//! Catalog ports: keyword persistence, favourites, and client discovery.

pub mod catalog_discovery_port;
pub mod keyword_favourite_repository;
pub mod keyword_repository;

pub use catalog_discovery_port::CatalogDiscoveryPort;
pub use keyword_favourite_repository::KeywordFavouriteRepository;
pub use keyword_repository::KeywordRepository;

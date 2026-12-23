//! The catalog bounded context: keywords, labels, and search/vector-index ports.
//!
//! Follows the entity/value_object/invariant/service/port layout; subfolders
//! are added as the context is built. Product search itself is out of scope
//! until the `commerce` (Store/Product) stack exists — see spec
//! `2026-08-05-catalog-keywords.md` §1.

pub mod discovery;
pub mod entity;
pub mod port;

pub use discovery::{
    FavouriteCategory, ImageSearchQuery, KeywordCategory, KeywordDetail, KeywordDetailQuery,
    KeywordFavouriteStatus, KeywordGroup, KeywordListQuery, KeywordPageQuery, KeywordSearchQuery,
    KeywordSuggestion, KeywordSummary, LocationFilter, OffsetPage, OffsetPageRequest, PageMeta,
    ProductDiscoveryItem, ProductSearchQuery, ProductSort, RecommendationKind, RecommendationQuery,
    ReviewDiscoveryItem, ServiceDiscoveryItem, StoreDiscoveryItem,
};
pub use entity::{Keyword, KeywordFavourite};
pub use port::{CatalogDiscoveryPort, KeywordFavouriteRepository, KeywordRepository};

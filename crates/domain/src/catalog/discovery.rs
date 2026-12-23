//! Client-facing catalog discovery read models and query value objects.

use chrono::{DateTime, Utc};
use kudicall_common::{
    KeywordId, Money, ProductId, ServiceId, StoreCategoryId, StoreId, StoreReviewId, UserId,
};
use rust_decimal::Decimal;

use super::Keyword;

/// A bounded one-based offset page request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetPageRequest {
    /// One-based page number.
    pub page: u32,
    /// Maximum rows returned on one page.
    pub limit: u32,
}

impl OffsetPageRequest {
    /// Build a page request, clamping the page to at least one and the limit to 1..=50.
    pub fn bounded(page: Option<u32>, limit: Option<u32>, default_limit: u32) -> Self {
        Self {
            page: page.unwrap_or(1).max(1),
            limit: limit.unwrap_or(default_limit).clamp(1, 50),
        }
    }

    /// Zero-based row offset for persistence adapters.
    pub fn offset(self) -> u64 {
        u64::from(self.page.saturating_sub(1)) * u64::from(self.limit)
    }
}

/// Page metadata returned with offset-paginated discovery results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageMeta {
    /// Current one-based page.
    pub current_page: u32,
    /// Final page, or zero when there are no rows.
    pub last_page: u32,
    /// Total matching rows.
    pub total: u64,
    /// Requested rows per page.
    pub per_page: u32,
}

impl PageMeta {
    /// Derive stable metadata without floating-point pagination arithmetic.
    pub fn new(page: OffsetPageRequest, total: u64) -> Self {
        let last_page = if total == 0 {
            0
        } else {
            u32::try_from(total.div_ceil(u64::from(page.limit))).unwrap_or(u32::MAX)
        };
        Self {
            current_page: page.page,
            last_page,
            total,
            per_page: page.limit,
        }
    }
}

/// A page of client-facing discovery rows.
#[derive(Debug, Clone, PartialEq)]
pub struct OffsetPage<T> {
    /// Rows on the current page.
    pub items: Vec<T>,
    /// Pagination metadata.
    pub meta: PageMeta,
}

/// Optional location constraint for discovery and recommendations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocationFilter {
    /// Latitude in degrees.
    pub latitude: Decimal,
    /// Longitude in degrees.
    pub longitude: Decimal,
    /// Maximum distance in kilometres.
    pub radius_km: Decimal,
}

/// A store-category projection attached to a keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordCategory {
    /// Category identifier.
    pub id: StoreCategoryId,
    /// Category display name.
    pub name: String,
}

/// A keyword plus discovery counts and ranking information.
#[derive(Debug, Clone, PartialEq)]
pub struct KeywordSummary {
    /// Canonical keyword record.
    pub keyword: Keyword,
    /// Optional store business category.
    pub category: Option<KeywordCategory>,
    /// Eligible stores assigned to the keyword.
    pub total_stores: u64,
    /// Active products assigned to the keyword.
    pub total_products: u64,
    /// Weighted thirty-day interaction score.
    pub popularity_score: Decimal,
}

/// A category group in the keyword browse response.
#[derive(Debug, Clone, PartialEq)]
pub struct KeywordGroup {
    /// Category, absent for uncategorized existing keywords.
    pub category: Option<KeywordCategory>,
    /// Keywords in this group.
    pub keywords: Vec<KeywordSummary>,
}

/// Filters for browsing the keyword taxonomy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordListQuery {
    /// Optional case-insensitive name or description search.
    pub search: Option<String>,
    /// Optional store-category filter.
    pub category_id: Option<StoreCategoryId>,
    /// Maximum keyword rows to return.
    pub limit: u32,
    /// Number of keyword rows to skip.
    pub offset: u32,
    /// Sort by eligible-store count instead of alphabetically.
    pub sort_by_stores: bool,
}

/// Filters shared by keyword detail tabs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeywordPageQuery {
    /// Requested offset page.
    pub page: OffsetPageRequest,
    /// Optional caller location.
    pub location: Option<LocationFilter>,
}

/// Independently paginated tabs on the combined keyword detail screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeywordDetailQuery {
    /// Store tab filters.
    pub stores: KeywordPageQuery,
    /// Product tab filters.
    pub products: KeywordPageQuery,
    /// Service tab filters.
    pub services: KeywordPageQuery,
    /// Review tab filters.
    pub reviews: KeywordPageQuery,
}

/// Product sorting supported by keyword and general product searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductSort {
    /// Newest listings first.
    Newest,
    /// Lowest price first.
    PriceAscending,
    /// Highest price first.
    PriceDescending,
    /// Most purchased first.
    Popularity,
}

/// A store returned by catalog discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreDiscoveryItem {
    /// Store identifier.
    pub id: StoreId,
    /// Owning user identifier.
    pub owner_user_id: UserId,
    /// Store display name.
    pub name: String,
    /// Optional store description.
    pub description: Option<String>,
    /// Whether the store is active.
    pub is_active: bool,
    /// Whole-star average represented exactly.
    pub rating: Option<Decimal>,
    /// Number of reviews contributing to the average.
    pub review_count: u64,
    /// Distance from the supplied location, in kilometres.
    pub distance_km: Option<Decimal>,
    /// Keyword labels assigned to the store.
    pub labels: Vec<String>,
    /// Number of active products in the store.
    pub product_count: u64,
    /// Average active-product price in NGN.
    pub average_price: Option<Money>,
    /// Store creation time.
    pub created_at: DateTime<Utc>,
}

/// A product returned by catalog discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductDiscoveryItem {
    /// Product identifier.
    pub id: ProductId,
    /// Store identifier.
    pub store_id: StoreId,
    /// Store display name.
    pub store_name: String,
    /// Product display name.
    pub name: String,
    /// Optional product description.
    pub description: Option<String>,
    /// Authoritative listing price.
    pub price: Money,
    /// Whether the product is active.
    pub is_active: bool,
    /// Product creation time.
    pub created_at: DateTime<Utc>,
    /// Distance from the supplied location, in kilometres.
    pub distance_km: Option<Decimal>,
    /// Number of completed order lines containing the product.
    pub purchase_count: u64,
}

/// A service returned by keyword discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceDiscoveryItem {
    /// Service identifier.
    pub id: ServiceId,
    /// Store identifier.
    pub store_id: StoreId,
    /// Store display name.
    pub store_name: String,
    /// Service display name.
    pub name: String,
    /// Optional service description.
    pub description: Option<String>,
    /// Authoritative listing price.
    pub price: Money,
    /// Whether the service is active.
    pub is_active: bool,
    /// Distance from the supplied location, in kilometres.
    pub distance_km: Option<Decimal>,
}

/// A store review returned by keyword discovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewDiscoveryItem {
    /// Review identifier.
    pub id: StoreReviewId,
    /// Reviewed store identifier.
    pub store_id: StoreId,
    /// Store display name.
    pub store_name: String,
    /// Whole-number star rating.
    pub rating: u8,
    /// Optional review text.
    pub comment: Option<String>,
    /// Review creation time.
    pub created_at: DateTime<Utc>,
}

/// The combined keyword discovery screen.
#[derive(Debug, Clone, PartialEq)]
pub struct KeywordDetail {
    /// Keyword and aggregate counts.
    pub keyword: KeywordSummary,
    /// Store tab.
    pub stores: OffsetPage<StoreDiscoveryItem>,
    /// Product tab.
    pub products: OffsetPage<ProductDiscoveryItem>,
    /// Service tab.
    pub services: OffsetPage<ServiceDiscoveryItem>,
    /// Review tab.
    pub reviews: OffsetPage<ReviewDiscoveryItem>,
}

/// A user-submitted keyword proposal awaiting curation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordSuggestion {
    /// Authenticated proposer.
    pub user_id: UserId,
    /// Proposed display name.
    pub name: String,
    /// Why the keyword would be useful.
    pub description: String,
    /// Store category the proposal belongs to.
    pub category_id: StoreCategoryId,
    /// Optional example vendors supplied by the proposer.
    pub suggested_vendors: Vec<StoreId>,
}

/// Filters for product discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductSearchQuery {
    /// Conventional text search terms.
    pub keyword: Option<String>,
    /// Natural-language search terms; used when non-empty.
    pub natural_query: Option<String>,
    /// Optional store business-category filter.
    pub category_id: Option<StoreCategoryId>,
    /// Optional store filter.
    pub store_id: Option<StoreId>,
    /// Optional minimum listing price.
    pub min_price: Option<Money>,
    /// Optional maximum listing price.
    pub max_price: Option<Money>,
    /// Optional caller location.
    pub location: Option<LocationFilter>,
    /// Requested page.
    pub page: OffsetPageRequest,
    /// Result ordering.
    pub sort: ProductSort,
}

/// Inputs for image-similarity product search.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageSearchQuery {
    /// Decoded image bytes supplied by the client.
    pub image: Vec<u8>,
    /// Optional store filter.
    pub store_id: Option<StoreId>,
    /// Optional caller location.
    pub location: Option<LocationFilter>,
    /// Maximum rows returned.
    pub limit: u32,
}

/// Filters for keyword-oriented store/product searches.
#[derive(Debug, Clone, PartialEq)]
pub struct KeywordSearchQuery {
    /// Required keyword text.
    pub keyword: String,
    /// Optional caller location.
    pub location: Option<LocationFilter>,
    /// Maximum rows returned.
    pub limit: u32,
}

/// Recommendation algorithms exposed to clients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecommendationKind {
    /// Stores carrying all supplied labels.
    Labels(Vec<String>),
    /// Nearest active stores.
    Nearby,
    /// Stores whose average product price is below a ceiling.
    UnderPrice,
    /// Stores with products created in the last thirty days.
    NewArrivals,
    /// Stores with the strongest recent completed-order signal.
    Trending,
    /// Stores with active promoted products.
    FlashSales,
    /// Stores with more than five completed product purchases.
    FastSelling,
    /// Highest-rated active stores.
    Spotlight,
    /// Stores related to the caller's favourites and purchase history.
    Personalized,
    /// Stores the caller has completed an order with before.
    BuyAgain,
}

/// Inputs shared by store recommendation algorithms.
#[derive(Debug, Clone, PartialEq)]
pub struct RecommendationQuery {
    /// Algorithm to execute.
    pub kind: RecommendationKind,
    /// Authenticated user for caller-specific algorithms.
    pub user_id: Option<UserId>,
    /// Optional caller location.
    pub location: Option<LocationFilter>,
    /// Optional average-price ceiling.
    pub max_price: Option<Money>,
    /// Requested page.
    pub page: OffsetPageRequest,
    /// Explicit legacy-compatible row offset.
    pub offset: u32,
}

/// Store-category favourite shown on the caller's discovery screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavouriteCategory {
    /// Category identifier.
    pub id: StoreCategoryId,
    /// Category display name.
    pub name: String,
    /// Optional category description.
    pub description: Option<String>,
    /// Optional public icon URL.
    pub icon_url: Option<String>,
    /// When the caller favourited it.
    pub favourited_at: DateTime<Utc>,
    /// Active assigned stores currently within their configured hours.
    pub available_store_count: u64,
    /// Every active store assigned to the category.
    pub total_store_count: u64,
}

/// A keyword identifier plus the current caller-specific favourite state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeywordFavouriteStatus {
    /// Keyword identifier.
    pub keyword_id: KeywordId,
    /// Whether the authenticated caller currently favourites it.
    pub is_favourited: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_metadata_uses_integer_ceiling_division() {
        let page = OffsetPageRequest::bounded(Some(2), Some(20), 10);
        assert_eq!(page.offset(), 20);
        assert_eq!(
            PageMeta::new(page, 41),
            PageMeta {
                current_page: 2,
                last_page: 3,
                total: 41,
                per_page: 20,
            }
        );
    }

    #[test]
    fn an_empty_page_reports_no_last_page() {
        let page = OffsetPageRequest::bounded(None, None, 20);
        assert_eq!(PageMeta::new(page, 0).last_page, 0);
    }
}

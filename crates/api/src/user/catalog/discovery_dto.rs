//! Transport DTOs for client keyword search and store recommendations.

use std::str::FromStr;

use kudicall_common::{Currency, Money};
use kudicall_domain::catalog::{
    FavouriteCategory, KeywordDetail, KeywordGroup, KeywordPageQuery, KeywordSearchQuery,
    KeywordSummary, LocationFilter, OffsetPage, OffsetPageRequest, ProductDiscoveryItem,
    ProductSearchQuery, ProductSort, RecommendationKind, RecommendationQuery, ReviewDiscoveryItem,
    ServiceDiscoveryItem, StoreDiscoveryItem,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, FieldError};

fn validation(field: &str, message: &str) -> ApiError {
    ApiError::validation(vec![FieldError {
        field: field.to_string(),
        message: message.to_string(),
    }])
}

fn decimal(value: &str, field: &str) -> Result<Decimal, ApiError> {
    Decimal::from_str(value.trim()).map_err(|_| validation(field, "must be a decimal number"))
}

pub(crate) fn parse_uuid(value: &str) -> Result<uuid::Uuid, ApiError> {
    uuid::Uuid::parse_str(value).map_err(|_| validation("id", "must be a UUID"))
}

fn optional_decimal(value: Option<&str>, field: &str) -> Result<Option<Decimal>, ApiError> {
    value.map(|value| decimal(value, field)).transpose()
}

fn money(value: Option<&str>, field: &str) -> Result<Option<Money>, ApiError> {
    optional_decimal(value, field)?
        .map(|amount| Money::new(amount, Currency::Ngn))
        .transpose()
        .map_err(|_| validation(field, "must be a valid NGN amount"))
}

fn location(
    latitude: Option<&str>,
    longitude: Option<&str>,
    radius_km: Option<&str>,
) -> Result<Option<LocationFilter>, ApiError> {
    match (latitude, longitude) {
        (None, None) => Ok(None),
        (Some(latitude), Some(longitude)) => {
            let latitude = decimal(latitude, "latitude")?;
            let longitude = decimal(longitude, "longitude")?;
            let radius_km =
                radius_km.map_or(Ok(Decimal::from(10)), |value| decimal(value, "radius_km"))?;
            if !(-Decimal::from(90)..=Decimal::from(90)).contains(&latitude) {
                return Err(validation("latitude", "must be between -90 and 90"));
            }
            if !(-Decimal::from(180)..=Decimal::from(180)).contains(&longitude) {
                return Err(validation("longitude", "must be between -180 and 180"));
            }
            if radius_km <= Decimal::ZERO || radius_km > Decimal::from(500) {
                return Err(validation(
                    "radius_km",
                    "must be greater than 0 and at most 500",
                ));
            }
            Ok(Some(LocationFilter {
                latitude,
                longitude,
                radius_km,
            }))
        }
        _ => Err(validation(
            "location",
            "latitude and longitude must be supplied together",
        )),
    }
}

/// Render an NGN amount padded to its minor-unit scale, matching the
/// convention in `user::wallet::dto::render_amount`.
fn amount(money: Money) -> String {
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

/// Keyword browse query parameters.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KeywordListRequest {
    /// Optional keyword text.
    #[serde(alias = "q")]
    #[validate(length(max = 100))]
    pub search: Option<String>,
    /// Optional store-category UUID.
    pub category_id: Option<String>,
    /// Maximum keyword rows.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
    /// Rows to skip.
    #[validate(range(max = 10000))]
    pub offset: Option<u32>,
    /// Sort by assigned active stores when true.
    pub sort_by_stores: Option<bool>,
    /// Legacy flag that explicitly requests every category group.
    pub all: Option<bool>,
}

/// Offset page and optional location query parameters.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DiscoveryPageRequest {
    /// One-based page.
    #[validate(range(min = 1))]
    pub page: Option<u32>,
    /// Rows per page.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
    /// Latitude as an exact decimal string.
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    pub radius_km: Option<String>,
}

impl DiscoveryPageRequest {
    pub(crate) fn domain(&self) -> Result<KeywordPageQuery, ApiError> {
        Ok(KeywordPageQuery {
            page: OffsetPageRequest::bounded(self.page, self.limit, 20),
            location: location(
                self.latitude.as_deref(),
                self.longitude.as_deref(),
                self.radius_km.as_deref(),
            )?,
        })
    }
}

/// Independently paginated tabs on the combined keyword detail screen.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KeywordDetailRequest {
    /// Store-tab page.
    #[validate(range(min = 1))]
    pub stores_page: Option<u32>,
    /// Product-tab page.
    #[validate(range(min = 1))]
    pub products_page: Option<u32>,
    /// Service-tab page.
    #[validate(range(min = 1))]
    pub services_page: Option<u32>,
    /// Review-tab page.
    #[validate(range(min = 1))]
    pub reviews_page: Option<u32>,
    /// Store-tab limit.
    #[validate(range(min = 1, max = 50))]
    pub stores_limit: Option<u32>,
    /// Product-tab limit.
    #[validate(range(min = 1, max = 50))]
    pub products_limit: Option<u32>,
    /// Service-tab limit.
    #[validate(range(min = 1, max = 50))]
    pub services_limit: Option<u32>,
    /// Review-tab limit.
    #[validate(range(min = 1, max = 50))]
    pub reviews_limit: Option<u32>,
    /// Latitude as an exact decimal string.
    #[serde(alias = "lat")]
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    #[serde(alias = "lng")]
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    #[serde(alias = "max_kilometer")]
    pub radius_km: Option<String>,
}

impl KeywordDetailRequest {
    pub(crate) fn domain(&self) -> Result<kudicall_domain::catalog::KeywordDetailQuery, ApiError> {
        let location = location(
            self.latitude.as_deref(),
            self.longitude.as_deref(),
            self.radius_km.as_deref(),
        )?;
        let tab = |page, limit| KeywordPageQuery {
            page: OffsetPageRequest::bounded(page, limit, 20),
            location,
        };
        Ok(kudicall_domain::catalog::KeywordDetailQuery {
            stores: tab(self.stores_page, self.stores_limit),
            products: tab(self.products_page, self.products_limit),
            services: tab(self.services_page, self.services_limit),
            reviews: tab(self.reviews_page, self.reviews_limit),
        })
    }
}

/// Text query for keyword-oriented store and product search.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KeywordSearchRequest {
    /// Required search text.
    #[validate(length(min = 1, max = 100))]
    pub keyword: String,
    /// Latitude as an exact decimal string.
    #[serde(alias = "lat")]
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    #[serde(alias = "lng")]
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    pub radius_km: Option<String>,
    /// Maximum matches.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
}

impl KeywordSearchRequest {
    pub(crate) fn domain(&self) -> Result<KeywordSearchQuery, ApiError> {
        Ok(KeywordSearchQuery {
            keyword: self.keyword.trim().to_string(),
            location: location(
                self.latitude.as_deref(),
                self.longitude.as_deref(),
                self.radius_km.as_deref(),
            )?,
            limit: self.limit.unwrap_or(20),
        })
    }
}

/// Request to propose a keyword for future curation.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SuggestKeywordRequest {
    /// Proposed display name.
    #[validate(length(min = 2, max = 100))]
    pub name: String,
    /// Reason the proposal is useful.
    #[validate(length(min = 3, max = 1000))]
    pub description: String,
    /// Related store category.
    pub category_id: String,
    /// Optional example stores.
    #[serde(default)]
    #[validate(length(max = 20))]
    pub suggested_vendor_ids: Vec<String>,
}

/// General product search query parameters.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProductSearchRequest {
    /// Conventional text query.
    #[validate(length(max = 200))]
    pub keyword: Option<String>,
    /// Natural-language query; takes precedence over `keyword`.
    #[validate(length(max = 500))]
    pub natural_query: Option<String>,
    /// Store-category filter.
    pub category_id: Option<String>,
    /// Store filter.
    pub store_id: Option<String>,
    /// Minimum NGN amount as a decimal string.
    pub min_price: Option<String>,
    /// Maximum NGN amount as a decimal string.
    pub max_price: Option<String>,
    /// `newest`, `price_asc`, `price_desc`, or `popularity`.
    pub sort: Option<String>,
    /// One-based page.
    #[validate(range(min = 1))]
    pub page: Option<u32>,
    /// Rows per page.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
    /// Latitude as an exact decimal string.
    #[serde(alias = "lat")]
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    #[serde(alias = "lng")]
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    pub radius_km: Option<String>,
}

impl ProductSearchRequest {
    pub(crate) fn domain(&self) -> Result<ProductSearchQuery, ApiError> {
        let sort = match self.sort.as_deref().unwrap_or("newest") {
            "newest" => ProductSort::Newest,
            "price_asc" => ProductSort::PriceAscending,
            "price_desc" => ProductSort::PriceDescending,
            "popularity" => ProductSort::Popularity,
            _ => {
                return Err(validation(
                    "sort",
                    "must be newest, price_asc, price_desc, or popularity",
                ))
            }
        };
        let min_price = money(self.min_price.as_deref(), "min_price")?;
        let max_price = money(self.max_price.as_deref(), "max_price")?;
        if min_price
            .as_ref()
            .zip(max_price.as_ref())
            .is_some_and(|(min, max)| min.amount() > max.amount())
        {
            return Err(validation("price", "min_price must not exceed max_price"));
        }
        Ok(ProductSearchQuery {
            keyword: self.keyword.clone(),
            natural_query: self.natural_query.clone(),
            category_id: self
                .category_id
                .as_deref()
                .map(parse_uuid)
                .transpose()?
                .map(kudicall_common::StoreCategoryId::from_uuid),
            store_id: self
                .store_id
                .as_deref()
                .map(parse_uuid)
                .transpose()?
                .map(kudicall_common::StoreId::from_uuid),
            min_price,
            max_price,
            location: location(
                self.latitude.as_deref(),
                self.longitude.as_deref(),
                self.radius_km.as_deref(),
            )?,
            page: OffsetPageRequest::bounded(self.page, self.limit, 20),
            sort,
        })
    }
}

/// JSON image-search request. Bytes are an array so validation happens before the handler.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ImageSearchRequest {
    /// Encoded image bytes, capped at ten megabytes.
    #[validate(length(min = 1, max = 10000000))]
    pub image_bytes: Vec<u8>,
    /// Optional store filter.
    pub store_id: Option<String>,
    /// Maximum matches.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
    /// Latitude as an exact decimal string.
    #[serde(alias = "lat")]
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    #[serde(alias = "lng")]
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    pub radius_km: Option<String>,
}

impl ImageSearchRequest {
    pub(crate) fn domain(&self) -> Result<kudicall_domain::catalog::ImageSearchQuery, ApiError> {
        Ok(kudicall_domain::catalog::ImageSearchQuery {
            image: self.image_bytes.clone(),
            store_id: self
                .store_id
                .as_deref()
                .map(parse_uuid)
                .transpose()?
                .map(kudicall_common::StoreId::from_uuid),
            location: location(
                self.latitude.as_deref(),
                self.longitude.as_deref(),
                self.radius_km.as_deref(),
            )?,
            limit: self.limit.unwrap_or(20),
        })
    }
}

/// Shared recommendation query parameters.
#[derive(Debug, Deserialize, Validate, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RecommendationRequest {
    /// Comma-separated keyword labels.
    #[validate(length(max = 500))]
    pub labels: Option<String>,
    /// Average-price ceiling in NGN.
    pub max_price: Option<String>,
    /// One-based page.
    #[validate(range(min = 1))]
    pub page: Option<u32>,
    /// Rows per page.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
    /// Zero-based row offset used by existing mobile clients.
    #[validate(range(max = 10000))]
    pub offset: Option<u32>,
    /// Latitude as an exact decimal string.
    #[serde(alias = "lat")]
    pub latitude: Option<String>,
    /// Longitude as an exact decimal string.
    #[serde(alias = "lng")]
    pub longitude: Option<String>,
    /// Search radius in kilometres.
    #[serde(alias = "max_distance_km")]
    pub radius_km: Option<String>,
}

impl RecommendationRequest {
    pub(crate) fn domain(
        &self,
        kind: RecommendationKind,
        user_id: Option<kudicall_common::UserId>,
    ) -> Result<RecommendationQuery, ApiError> {
        let mut max_price = money(self.max_price.as_deref(), "max_price")?;
        if matches!(kind, RecommendationKind::UnderPrice) && max_price.is_none() {
            max_price = Some(
                Money::new(Decimal::from(9999), Currency::Ngn)
                    .map_err(|_| validation("max_price", "must be a valid NGN amount"))?,
            );
        }
        let limit = self.limit.unwrap_or(20).clamp(1, 50);
        let inferred_page = self.offset.map(|offset| offset / limit + 1).unwrap_or(1);
        let page = OffsetPageRequest::bounded(self.page.or(Some(inferred_page)), Some(limit), 20);
        Ok(RecommendationQuery {
            kind,
            user_id,
            location: location(
                self.latitude.as_deref(),
                self.longitude.as_deref(),
                self.radius_km.as_deref(),
            )?,
            max_price,
            page,
            offset: self
                .offset
                .unwrap_or_else(|| u32::try_from(page.offset()).unwrap_or(u32::MAX)),
        })
    }
}

/// Pagination metadata.
#[derive(Debug, Serialize, ToSchema)]
pub struct PageMetaResponse {
    /// Current one-based page.
    pub current_page: u32,
    /// Final page, zero for no matches.
    pub last_page: u32,
    /// Total matches.
    pub total: u64,
    /// Rows requested per page.
    pub per_page: u32,
}

impl From<kudicall_domain::catalog::PageMeta> for PageMetaResponse {
    fn from(value: kudicall_domain::catalog::PageMeta) -> Self {
        Self {
            current_page: value.current_page,
            last_page: value.last_page,
            total: value.total,
            per_page: value.per_page,
        }
    }
}

/// Store discovery item.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreDiscoveryResponse {
    /// Store UUID.
    pub id: String,
    /// Owner UUID.
    pub owner_user_id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Active state.
    pub is_active: bool,
    /// Exact average rating string.
    pub rating: Option<String>,
    /// Review count.
    pub review_count: u64,
    /// Exact distance in kilometres.
    pub distance_km: Option<String>,
    /// Assigned labels.
    pub labels: Vec<String>,
    /// Active-product count.
    pub product_count: u64,
    /// Average NGN product price.
    pub average_price: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
}

impl From<StoreDiscoveryItem> for StoreDiscoveryResponse {
    fn from(value: StoreDiscoveryItem) -> Self {
        Self {
            id: value.id.to_string(),
            owner_user_id: value.owner_user_id.to_string(),
            name: value.name,
            description: value.description,
            is_active: value.is_active,
            rating: value.rating.map(|v| v.to_string()),
            review_count: value.review_count,
            distance_km: value.distance_km.map(|v| v.to_string()),
            labels: value.labels,
            product_count: value.product_count,
            average_price: value.average_price.map(amount),
            created_at: value.created_at.to_rfc3339(),
        }
    }
}

/// Product discovery item.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductDiscoveryResponse {
    /// Product UUID.
    pub id: String,
    /// Store UUID.
    pub store_id: String,
    /// Store display name.
    pub store_name: String,
    /// Product name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Exact NGN price string.
    pub price: String,
    /// Active state.
    pub is_active: bool,
    /// Creation timestamp.
    pub created_at: String,
    /// Exact distance in kilometres.
    pub distance_km: Option<String>,
    /// Completed purchase count.
    pub purchase_count: u64,
}

impl From<ProductDiscoveryItem> for ProductDiscoveryResponse {
    fn from(value: ProductDiscoveryItem) -> Self {
        Self {
            id: value.id.to_string(),
            store_id: value.store_id.to_string(),
            store_name: value.store_name,
            name: value.name,
            description: value.description,
            price: amount(value.price),
            is_active: value.is_active,
            created_at: value.created_at.to_rfc3339(),
            distance_km: value.distance_km.map(|v| v.to_string()),
            purchase_count: value.purchase_count,
        }
    }
}

/// Service discovery item.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceDiscoveryResponse {
    /// Service UUID.
    pub id: String,
    /// Store UUID.
    pub store_id: String,
    /// Store display name.
    pub store_name: String,
    /// Service name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Exact NGN price string.
    pub price: String,
    /// Active state.
    pub is_active: bool,
    /// Exact distance in kilometres.
    pub distance_km: Option<String>,
}

impl From<ServiceDiscoveryItem> for ServiceDiscoveryResponse {
    fn from(value: ServiceDiscoveryItem) -> Self {
        Self {
            id: value.id.to_string(),
            store_id: value.store_id.to_string(),
            store_name: value.store_name,
            name: value.name,
            description: value.description,
            price: amount(value.price),
            is_active: value.is_active,
            distance_km: value.distance_km.map(|v| v.to_string()),
        }
    }
}

/// Store-review discovery item.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewDiscoveryResponse {
    /// Review UUID.
    pub id: String,
    /// Store UUID.
    pub store_id: String,
    /// Store display name.
    pub store_name: String,
    /// Whole-star rating.
    pub rating: u8,
    /// Optional comment.
    pub comment: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
}

impl From<ReviewDiscoveryItem> for ReviewDiscoveryResponse {
    fn from(value: ReviewDiscoveryItem) -> Self {
        Self {
            id: value.id.to_string(),
            store_id: value.store_id.to_string(),
            store_name: value.store_name,
            rating: value.rating,
            comment: value.comment,
            created_at: value.created_at.to_rfc3339(),
        }
    }
}

/// Keyword summary with assignment counts.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordSummaryResponse {
    /// Keyword UUID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Optional icon: an image id or an emoji. Not a URL; use `icon_url` to
    /// show a picture.
    pub icon: Option<String>,
    /// The keyword's picture as a full URL, or `null` if it has none (some
    /// keywords are just an emoji `icon`).
    #[schema(
        example = "https://imagedelivery.net/abc123/0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0/public"
    )]
    pub icon_url: Option<String>,
    /// Optional category UUID.
    pub category_id: Option<String>,
    /// Optional category name.
    pub category_name: Option<String>,
    /// Assigned active stores.
    pub total_stores: u64,
    /// Assigned active products.
    pub total_products: u64,
    /// Exact popularity score.
    pub popularity_score: String,
}

impl From<KeywordSummary> for KeywordSummaryResponse {
    fn from(value: KeywordSummary) -> Self {
        let (category_id, category_name) = value.category.map_or((None, None), |category| {
            (Some(category.id.to_string()), Some(category.name))
        });
        Self {
            id: value.keyword.id.to_string(),
            name: value.keyword.name,
            description: value.keyword.description,
            icon: value.keyword.icon,
            icon_url: value.keyword.image_url,
            category_id,
            category_name,
            total_stores: value.total_stores,
            total_products: value.total_products,
            popularity_score: value.popularity_score.to_string(),
        }
    }
}

/// One category's keyword group.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordGroupResponse {
    /// Optional category UUID.
    pub category_id: Option<String>,
    /// Optional category name.
    pub category_name: Option<String>,
    /// Keywords in the group.
    pub keywords: Vec<KeywordSummaryResponse>,
}

impl From<KeywordGroup> for KeywordGroupResponse {
    fn from(value: KeywordGroup) -> Self {
        let (category_id, category_name) = value.category.map_or((None, None), |category| {
            (Some(category.id.to_string()), Some(category.name))
        });
        Self {
            category_id,
            category_name,
            keywords: value.keywords.into_iter().map(Into::into).collect(),
        }
    }
}

macro_rules! page_response {
    ($name:ident, $item:ty) => {
        #[doc = concat!("A paginated collection of `", stringify!($item), "` rows.")]
        #[derive(Debug, Serialize, ToSchema)]
        pub struct $name {
            /// Current page rows.
            pub items: Vec<$item>,
            /// Pagination metadata.
            pub meta: PageMetaResponse,
        }
    };
}

page_response!(StorePageResponse, StoreDiscoveryResponse);
page_response!(ProductPageResponse, ProductDiscoveryResponse);
page_response!(ServicePageResponse, ServiceDiscoveryResponse);
page_response!(ReviewPageResponse, ReviewDiscoveryResponse);

impl From<OffsetPage<StoreDiscoveryItem>> for StorePageResponse {
    fn from(v: OffsetPage<StoreDiscoveryItem>) -> Self {
        Self {
            items: v.items.into_iter().map(Into::into).collect(),
            meta: v.meta.into(),
        }
    }
}
impl From<OffsetPage<ProductDiscoveryItem>> for ProductPageResponse {
    fn from(v: OffsetPage<ProductDiscoveryItem>) -> Self {
        Self {
            items: v.items.into_iter().map(Into::into).collect(),
            meta: v.meta.into(),
        }
    }
}
impl From<OffsetPage<ServiceDiscoveryItem>> for ServicePageResponse {
    fn from(v: OffsetPage<ServiceDiscoveryItem>) -> Self {
        Self {
            items: v.items.into_iter().map(Into::into).collect(),
            meta: v.meta.into(),
        }
    }
}
impl From<OffsetPage<ReviewDiscoveryItem>> for ReviewPageResponse {
    fn from(v: OffsetPage<ReviewDiscoveryItem>) -> Self {
        Self {
            items: v.items.into_iter().map(Into::into).collect(),
            meta: v.meta.into(),
        }
    }
}

/// Grouped keyword browse response.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordGroupsResponse {
    /// Category groups.
    pub groups: Vec<KeywordGroupResponse>,
}

/// Combined keyword detail response.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordDetailResponse {
    /// Keyword summary.
    pub keyword: KeywordSummaryResponse,
    /// Store tab.
    pub stores: StorePageResponse,
    /// Product tab.
    pub products: ProductPageResponse,
    /// Service tab.
    pub services: ServicePageResponse,
    /// Review tab.
    pub reviews: ReviewPageResponse,
}

impl From<KeywordDetail> for KeywordDetailResponse {
    fn from(value: KeywordDetail) -> Self {
        Self {
            keyword: value.keyword.into(),
            stores: value.stores.into(),
            products: value.products.into(),
            services: value.services.into(),
            reviews: value.reviews.into(),
        }
    }
}

/// Non-paginated store search response.
#[derive(Debug, Serialize, ToSchema)]
pub struct StoreListResponse {
    /// Matching stores.
    pub stores: Vec<StoreDiscoveryResponse>,
}
/// Non-paginated product search response.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductListDiscoveryResponse {
    /// Matching products.
    pub products: Vec<ProductDiscoveryResponse>,
}
/// Popular keyword response.
#[derive(Debug, Serialize, ToSchema)]
pub struct PopularKeywordsResponse {
    /// Ranked keywords.
    pub keywords: Vec<KeywordSummaryResponse>,
}
/// Mutation acknowledgement.
#[derive(Debug, Serialize, ToSchema)]
pub struct DiscoveryAck {
    /// Human-readable outcome.
    pub message: String,
}
/// Keyword favourite state.
#[derive(Debug, Serialize, ToSchema)]
pub struct KeywordFavouriteResponse {
    /// Keyword UUID.
    pub keyword_id: String,
    /// Current state.
    pub is_favourited: bool,
}

/// Favourite store-category response row.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteCategoryResponse {
    /// Category UUID.
    pub id: String,
    /// Category name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Optional public icon URL.
    pub icon_url: Option<String>,
    /// Favourite timestamp.
    pub favourited_at: String,
    /// Active stores currently within configured hours.
    pub store_count: u64,
    /// Every active assigned store.
    pub total_stores: u64,
}

impl From<FavouriteCategory> for FavouriteCategoryResponse {
    fn from(value: FavouriteCategory) -> Self {
        Self {
            id: value.id.to_string(),
            name: value.name,
            description: value.description,
            icon_url: value.icon_url,
            favourited_at: value.favourited_at.to_rfc3339(),
            store_count: value.available_store_count,
            total_stores: value.total_store_count,
        }
    }
}

/// Favourite store-category collection.
#[derive(Debug, Serialize, ToSchema)]
pub struct FavouriteCategoriesResponse {
    /// Favourite categories.
    pub categories: Vec<FavouriteCategoryResponse>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product_request() -> ProductSearchRequest {
        ProductSearchRequest {
            keyword: None,
            natural_query: None,
            category_id: None,
            store_id: None,
            min_price: None,
            max_price: None,
            sort: None,
            page: None,
            limit: None,
            latitude: None,
            longitude: None,
            radius_km: None,
        }
    }

    #[test]
    fn product_price_filters_are_exact_decimal_money() {
        let mut request = product_request();
        request.min_price = Some("1200.50".to_string());
        request.max_price = Some("1500.00".to_string());

        let query = request.domain().expect("valid prices");
        assert_eq!(
            query.min_price.expect("minimum").amount().to_string(),
            "1200.50"
        );
        assert_eq!(
            query.max_price.expect("maximum").amount().to_string(),
            "1500.00"
        );
    }

    #[test]
    fn incomplete_locations_are_rejected() {
        let mut request = product_request();
        request.latitude = Some("6.5244".to_string());
        assert!(request.domain().is_err());
    }

    #[test]
    fn legacy_recommendation_offset_is_preserved() {
        let request = RecommendationRequest {
            labels: None,
            max_price: None,
            page: None,
            limit: Some(20),
            offset: Some(40),
            latitude: None,
            longitude: None,
            radius_km: None,
        };
        let query = request
            .domain(RecommendationKind::Trending, None)
            .expect("valid query");
        assert_eq!(query.offset, 40);
        assert_eq!(query.page.page, 3);
    }

    #[test]
    fn under_price_keeps_the_legacy_default_as_money() {
        let request = RecommendationRequest {
            labels: None,
            max_price: None,
            page: None,
            limit: None,
            offset: None,
            latitude: None,
            longitude: None,
            radius_km: None,
        };
        let query = request
            .domain(RecommendationKind::UnderPrice, None)
            .expect("valid query");
        assert_eq!(
            query.max_price.expect("default ceiling").amount(),
            Decimal::from(9999)
        );
    }

    #[test]
    fn a_keyword_summary_shows_its_picture_as_icon_url_and_keeps_icon_as_is() {
        use chrono::{TimeZone, Utc};
        use kudicall_common::KeywordId;
        use kudicall_domain::catalog::Keyword;
        let mut keyword = Keyword::new(
            KeywordId::generate(),
            "PPE".to_string(),
            None,
            Some("78a352d3-1e50-49f5-6f08-c4df3e43f000".to_string()),
            true,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        keyword.image_url = Some("https://img.test/ppe".to_string());
        let summary = KeywordSummary {
            keyword,
            category: None,
            total_stores: 0,
            total_products: 0,
            popularity_score: rust_decimal::Decimal::ZERO,
        };
        let json = serde_json::to_value(KeywordSummaryResponse::from(summary)).unwrap();
        assert_eq!(json["icon"], "78a352d3-1e50-49f5-6f08-c4df3e43f000");
        assert_eq!(json["icon_url"], "https://img.test/ppe");
    }
}

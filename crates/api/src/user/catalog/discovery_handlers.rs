//! Client keyword discovery, product search, and recommendation handlers.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::catalog::{
    BrowseCatalog, KeywordPreferences, ListFavouriteKeywords, RecommendStores, RecordKeywordClick,
    SearchProducts, SuggestKeyword,
};
use kudicall_common::{KeywordId, StoreCategoryId, StoreId, UserId};
use kudicall_domain::catalog::{KeywordListQuery, KeywordSuggestion, RecommendationKind};

use crate::authz::{Authorized, UseCatalog};
use crate::error::ApiError;
use crate::extractor::{ValidatedJson, ValidatedQuery};
use crate::openapi::tags;

use super::discovery_dto::*;
use super::dto::{KeywordResponse, ListKeywordsResponse};

/// Browse active keywords grouped by store category.
#[utoipa::path(get, path = "/v1/keywords", tag = tags::CATALOG,
    params(KeywordListRequest),
    responses((status = 200, description = "Grouped active keywords", body = KeywordGroupsResponse), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn browse_keywords_handler(
    query: ValidatedQuery<KeywordListRequest>,
    use_case: web::Data<Arc<BrowseCatalog>>,
) -> Result<web::Json<KeywordGroupsResponse>, ApiError> {
    let query = query.into_inner();
    let groups = use_case
        .list_keywords(KeywordListQuery {
            search: query.search,
            category_id: if query.all.unwrap_or(false) {
                None
            } else {
                query
                    .category_id
                    .as_deref()
                    .map(parse_uuid)
                    .transpose()?
                    .map(StoreCategoryId::from_uuid)
            },
            limit: query.limit.unwrap_or(50),
            offset: query.offset.unwrap_or(0),
            sort_by_stores: query.sort_by_stores.unwrap_or(false),
        })
        .await?;
    Ok(web::Json(KeywordGroupsResponse {
        groups: groups.into_iter().map(Into::into).collect(),
    }))
}

/// Toggle a keyword in the authenticated caller's favourites.
#[utoipa::path(post, path = "/v1/keyword/{keyword_id}/favourite", tag = tags::CATALOG,
    params(("keyword_id" = String, Path)), responses((status = 200, description = "Current favourite state", body = KeywordFavouriteResponse), (status = 401, description = "Authentication required", body = ApiError), (status = 404, description = "Keyword not found", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn toggle_keyword_favourite_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    use_case: web::Data<Arc<KeywordPreferences>>,
) -> Result<web::Json<KeywordFavouriteResponse>, ApiError> {
    let keyword_id = KeywordId::from_uuid(path.into_inner());
    let is_favourited = use_case.toggle(actor.user_id(), keyword_id).await?;
    Ok(web::Json(KeywordFavouriteResponse {
        keyword_id: keyword_id.to_string(),
        is_favourited,
    }))
}

/// Return whether the authenticated caller favourites a keyword.
#[utoipa::path(get, path = "/v1/keyword/{keyword_id}/favourite-status", tag = tags::CATALOG,
    params(("keyword_id" = String, Path)), responses((status = 200, description = "Current favourite state", body = KeywordFavouriteResponse), (status = 401, description = "Authentication required", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn keyword_favourite_status_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    use_case: web::Data<Arc<KeywordPreferences>>,
) -> Result<web::Json<KeywordFavouriteResponse>, ApiError> {
    let keyword_id = KeywordId::from_uuid(path.into_inner());
    let is_favourited = use_case.status(actor.user_id(), keyword_id).await?;
    Ok(web::Json(KeywordFavouriteResponse {
        keyword_id: keyword_id.to_string(),
        is_favourited,
    }))
}

/// Submit a keyword proposal for later curation.
#[utoipa::path(post, path = "/v1/keywords/suggest", tag = tags::CATALOG, request_body = SuggestKeywordRequest,
    responses((status = 200, description = "Suggestion queued", body = DiscoveryAck), (status = 401, description = "Authentication required", body = ApiError), (status = 404, description = "Category not found", body = ApiError), (status = 422, description = "Invalid body", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn suggest_keyword_handler(
    actor: Authorized<UseCatalog>,
    body: ValidatedJson<SuggestKeywordRequest>,
    use_case: web::Data<Arc<SuggestKeyword>>,
) -> Result<web::Json<DiscoveryAck>, ApiError> {
    let body = body.into_inner();
    let category_id = StoreCategoryId::from_uuid(parse_uuid(&body.category_id)?);
    let suggested_vendors = body
        .suggested_vendor_ids
        .iter()
        .map(|id| parse_uuid(id).map(StoreId::from_uuid))
        .collect::<Result<Vec<_>, ApiError>>()?;
    use_case
        .execute(KeywordSuggestion {
            user_id: actor.user_id(),
            name: body.name.trim().to_string(),
            description: body.description.trim().to_string(),
            category_id,
            suggested_vendors,
        })
        .await?;
    Ok(web::Json(DiscoveryAck {
        message: "Keyword suggestion submitted.".to_string(),
    }))
}

/// Load a keyword's combined discovery screen.
#[utoipa::path(get, path = "/v1/keywords/{keyword_id}", tag = tags::CATALOG,
    params(("keyword_id" = String, Path), KeywordDetailRequest), responses((status = 200, description = "Keyword detail", body = KeywordDetailResponse), (status = 404, description = "Keyword not found", body = ApiError), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn keyword_detail_handler(
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<KeywordDetailRequest>,
    use_case: web::Data<Arc<BrowseCatalog>>,
) -> Result<web::Json<KeywordDetailResponse>, ApiError> {
    Ok(web::Json(
        use_case
            .keyword_detail(
                KeywordId::from_uuid(path.into_inner()),
                query.into_inner().domain()?,
            )
            .await?
            .into(),
    ))
}

macro_rules! keyword_page_handler {
    ($name:ident, $method:ident, $path:literal, $response:ty) => {
        #[doc = concat!("Load the keyword discovery tab at `", $path, "`.")]
        #[utoipa::path(get, path = $path, tag = tags::CATALOG,
            params(("keyword_id" = String, Path), DiscoveryPageRequest), responses((status = 200, description = "Paginated discovery results", body = $response), (status = 422, description = "Invalid query", body = ApiError)))]
        pub async fn $name(path: web::Path<uuid::Uuid>, query: ValidatedQuery<DiscoveryPageRequest>, use_case: web::Data<Arc<BrowseCatalog>>) -> Result<web::Json<$response>, ApiError> {
            Ok(web::Json(use_case.$method(KeywordId::from_uuid(path.into_inner()), query.into_inner().domain()?).await?.into()))
        }
    };
}
keyword_page_handler!(
    keyword_products_handler,
    keyword_products,
    "/v1/keywords/{keyword_id}/products",
    ProductPageResponse
);
keyword_page_handler!(
    keyword_services_handler,
    keyword_services,
    "/v1/keywords/{keyword_id}/services",
    ServicePageResponse
);
keyword_page_handler!(
    keyword_reviews_handler,
    keyword_reviews,
    "/v1/keywords/{keyword_id}/reviews",
    ReviewPageResponse
);

/// Record one keyword click for ranking analytics.
#[utoipa::path(post, path = "/v1/keywords/{keyword_id}/track-click", tag = tags::CATALOG,
    params(("keyword_id" = String, Path)), responses((status = 200, description = "Click recorded", body = DiscoveryAck), (status = 404, description = "Keyword not found", body = ApiError)))]
pub async fn track_keyword_click_handler(
    path: web::Path<uuid::Uuid>,
    use_case: web::Data<Arc<RecordKeywordClick>>,
) -> Result<web::Json<DiscoveryAck>, ApiError> {
    use_case
        .execute(KeywordId::from_uuid(path.into_inner()))
        .await?;
    Ok(web::Json(DiscoveryAck {
        message: "Keyword click recorded.".to_string(),
    }))
}

/// Search active stores by keyword and optional location.
#[utoipa::path(get, path = "/v1/keywords/search/stores", tag = tags::CATALOG,
    params(KeywordSearchRequest), responses((status = 200, description = "Matching stores", body = StoreListResponse), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn search_keyword_stores_handler(
    query: ValidatedQuery<KeywordSearchRequest>,
    use_case: web::Data<Arc<BrowseCatalog>>,
) -> Result<web::Json<StoreListResponse>, ApiError> {
    let stores = use_case.search_stores(query.into_inner().domain()?).await?;
    Ok(web::Json(StoreListResponse {
        stores: stores.into_iter().map(Into::into).collect(),
    }))
}

/// Search active products by keyword and optional location.
#[utoipa::path(get, path = "/v1/keywords/search/products", tag = tags::CATALOG,
    params(KeywordSearchRequest), responses((status = 200, description = "Matching products", body = ProductListDiscoveryResponse), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn search_keyword_products_handler(
    query: ValidatedQuery<KeywordSearchRequest>,
    use_case: web::Data<Arc<BrowseCatalog>>,
) -> Result<web::Json<ProductListDiscoveryResponse>, ApiError> {
    let products = use_case
        .search_keyword_products(query.into_inner().domain()?)
        .await?;
    Ok(web::Json(ProductListDiscoveryResponse {
        products: products.into_iter().map(Into::into).collect(),
    }))
}

/// Return keywords ranked by recent interactions.
#[utoipa::path(get, path = "/v1/keywords/popular", tag = tags::CATALOG,
    params(("limit" = Option<u32>, Query)), responses((status = 200, description = "Popular keywords", body = PopularKeywordsResponse)))]
pub async fn popular_keywords_handler(
    query: ValidatedQuery<PopularRequest>,
    use_case: web::Data<Arc<BrowseCatalog>>,
) -> Result<web::Json<PopularKeywordsResponse>, ApiError> {
    let keywords = use_case
        .popular_keywords(query.into_inner().limit.unwrap_or(20))
        .await?;
    Ok(web::Json(PopularKeywordsResponse {
        keywords: keywords.into_iter().map(Into::into).collect(),
    }))
}

/// Query parameters for the popular-keyword route.
#[derive(Debug, serde::Deserialize, validator::Validate, utoipa::ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PopularRequest {
    /// Maximum rows.
    #[validate(range(min = 1, max = 50))]
    pub limit: Option<u32>,
}

/// List the authenticated caller's favourite keywords at the legacy client path.
#[utoipa::path(get, path = "/v1/user/favourite/keywords", tag = tags::CATALOG,
    responses((status = 200, description = "Favourite keywords", body = ListKeywordsResponse), (status = 401, description = "Authentication required", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn user_favourite_keywords_handler(
    actor: Authorized<UseCatalog>,
    use_case: web::Data<Arc<ListFavouriteKeywords>>,
) -> Result<web::Json<ListKeywordsResponse>, ApiError> {
    Ok(web::Json(ListKeywordsResponse {
        keywords: use_case
            .execute(actor.user_id())
            .await?
            .into_iter()
            .map(KeywordResponse::from)
            .collect(),
    }))
}

/// List the authenticated caller's favourite store categories.
#[utoipa::path(get, path = "/v1/user/favourite/categories", tag = tags::CATALOG,
    responses((status = 200, description = "Favourite categories", body = FavouriteCategoriesResponse), (status = 401, description = "Authentication required", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn user_favourite_categories_handler(
    actor: Authorized<UseCatalog>,
    use_case: web::Data<Arc<KeywordPreferences>>,
) -> Result<web::Json<FavouriteCategoriesResponse>, ApiError> {
    Ok(web::Json(FavouriteCategoriesResponse {
        categories: use_case
            .categories(actor.user_id())
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    }))
}

/// Search products with canonical filters.
#[utoipa::path(get, path = "/v1/search/products", tag = tags::CATALOG,
    params(ProductSearchRequest), responses((status = 200, description = "Product search results", body = ProductPageResponse), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn search_products_handler(
    query: ValidatedQuery<ProductSearchRequest>,
    use_case: web::Data<Arc<SearchProducts>>,
) -> Result<web::Json<ProductPageResponse>, ApiError> {
    Ok(web::Json(
        use_case.execute(query.into_inner().domain()?).await?.into(),
    ))
}

/// Search products by image when visual-search infrastructure is available.
#[utoipa::path(post, path = "/v1/search/products/by-image", tag = tags::CATALOG, request_body = ImageSearchRequest,
    responses((status = 200, description = "Visually similar products", body = ProductListDiscoveryResponse), (status = 422, description = "Invalid image request", body = ApiError), (status = 503, description = "Visual search is not configured", body = ApiError)))]
pub async fn search_products_by_image_handler(
    body: ValidatedJson<ImageSearchRequest>,
    use_case: web::Data<Arc<SearchProducts>>,
) -> Result<web::Json<ProductListDiscoveryResponse>, ApiError> {
    let products = use_case.by_image(body.into_inner().domain()?).await?;
    Ok(web::Json(ProductListDiscoveryResponse {
        products: products.into_iter().map(Into::into).collect(),
    }))
}

/// Search products using the natural-language query field.
#[utoipa::path(get, path = "/v1/search/products/enhanced", tag = tags::CATALOG,
    params(ProductSearchRequest), responses((status = 200, description = "Enhanced product results", body = ProductPageResponse), (status = 422, description = "Invalid query", body = ApiError)))]
pub async fn enhanced_product_search_handler(
    query: ValidatedQuery<ProductSearchRequest>,
    use_case: web::Data<Arc<SearchProducts>>,
) -> Result<web::Json<ProductPageResponse>, ApiError> {
    Ok(web::Json(
        use_case.execute(query.into_inner().domain()?).await?.into(),
    ))
}

async fn public_recommendation(
    query: RecommendationRequest,
    kind: RecommendationKind,
    use_case: web::Data<Arc<RecommendStores>>,
) -> Result<web::Json<StorePageResponse>, ApiError> {
    let kind = if matches!(kind, RecommendationKind::Labels(_)) {
        let labels = query
            .labels
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if labels.is_empty() {
            return Err(ApiError::validation(vec![crate::error::FieldError {
                field: "labels".to_string(),
                message: "must contain at least one label".to_string(),
            }]));
        }
        RecommendationKind::Labels(labels)
    } else {
        kind
    };
    if matches!(kind, RecommendationKind::Nearby)
        && (query.latitude.is_none() || query.longitude.is_none())
    {
        return Err(ApiError::validation(vec![crate::error::FieldError {
            field: "location".to_string(),
            message: "latitude and longitude are required".to_string(),
        }]));
    }
    Ok(web::Json(
        use_case
            .execute(None, query.domain(kind, None)?)
            .await?
            .into(),
    ))
}

macro_rules! public_recommendation_handler {
    ($name:ident, $path:literal, $kind:expr) => {
        #[doc = concat!("Return client store recommendations from `", $path, "`.")]
        #[utoipa::path(get, path = $path, tag = tags::CATALOG,
            params(RecommendationRequest), responses((status = 200, description = "Recommended stores", body = StorePageResponse), (status = 422, description = "Invalid query", body = ApiError)))]
        pub async fn $name(query: ValidatedQuery<RecommendationRequest>, use_case: web::Data<Arc<RecommendStores>>) -> Result<web::Json<StorePageResponse>, ApiError> {
            public_recommendation(query.into_inner(), $kind, use_case).await
        }
    };
}
public_recommendation_handler!(
    label_recommendations_handler,
    "/v1/recommendations/vendors/labels",
    RecommendationKind::Labels(Vec::new())
);
public_recommendation_handler!(
    nearby_recommendations_handler,
    "/v1/recommendations/vendors/nearby",
    RecommendationKind::Nearby
);
public_recommendation_handler!(
    under_price_recommendations_handler,
    "/v1/recommendations/vendors/under-price",
    RecommendationKind::UnderPrice
);
public_recommendation_handler!(
    new_arrival_recommendations_handler,
    "/v1/recommendations/vendors/new-arrivals",
    RecommendationKind::NewArrivals
);
public_recommendation_handler!(
    trending_recommendations_handler,
    "/v1/recommendations/vendors/trending",
    RecommendationKind::Trending
);
public_recommendation_handler!(
    flash_sale_recommendations_handler,
    "/v1/recommendations/vendors/flash-sales",
    RecommendationKind::FlashSales
);
public_recommendation_handler!(
    fast_selling_recommendations_handler,
    "/v1/recommendations/vendors/fast-selling",
    RecommendationKind::FastSelling
);
public_recommendation_handler!(
    spotlight_recommendations_handler,
    "/v1/recommendations/vendors/spotlight",
    RecommendationKind::Spotlight
);

/// Return personalized recommendations only for the authenticated path owner.
#[utoipa::path(get, path = "/v1/recommendations/users/{user_id}/personalized", tag = tags::CATALOG,
    params(("user_id" = String, Path), RecommendationRequest), responses((status = 200, description = "Personalized stores", body = StorePageResponse), (status = 401, description = "Authentication required", body = ApiError), (status = 403, description = "Path belongs to another user", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn personalized_recommendations_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<RecommendationRequest>,
    use_case: web::Data<Arc<RecommendStores>>,
) -> Result<web::Json<StorePageResponse>, ApiError> {
    let user_id = UserId::from_uuid(path.into_inner());
    Ok(web::Json(
        use_case
            .execute(
                Some(actor.user_id()),
                query
                    .into_inner()
                    .domain(RecommendationKind::Personalized, Some(user_id))?,
            )
            .await?
            .into(),
    ))
}

/// Return prior-purchase stores only for the authenticated path owner.
#[utoipa::path(get, path = "/v1/recommendations/users/{user_id}/buy-again", tag = tags::CATALOG,
    params(("user_id" = String, Path), RecommendationRequest), responses((status = 200, description = "Prior-purchase stores", body = StorePageResponse), (status = 401, description = "Authentication required", body = ApiError), (status = 403, description = "Path belongs to another user", body = ApiError)), security(("bearer_auth" = [])))]
pub async fn buy_again_recommendations_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    query: ValidatedQuery<RecommendationRequest>,
    use_case: web::Data<Arc<RecommendStores>>,
) -> Result<web::Json<StorePageResponse>, ApiError> {
    let user_id = UserId::from_uuid(path.into_inner());
    Ok(web::Json(
        use_case
            .execute(
                Some(actor.user_id()),
                query
                    .into_inner()
                    .domain(RecommendationKind::BuyAgain, Some(user_id))?,
            )
            .await?
            .into(),
    ))
}

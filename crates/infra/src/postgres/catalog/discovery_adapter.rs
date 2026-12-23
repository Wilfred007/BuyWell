//! PostgreSQL catalog discovery projection and interaction adapter.

use std::collections::HashMap;

use async_trait::async_trait;
use kudicall_common::{
    Currency, KeywordId, Money, ProductId, ServiceId, StoreCategoryId, StoreId, StoreReviewId,
    UserId,
};
use kudicall_domain::catalog::{
    CatalogDiscoveryPort, FavouriteCategory, ImageSearchQuery, Keyword, KeywordCategory,
    KeywordDetail, KeywordDetailQuery, KeywordGroup, KeywordListQuery, KeywordPageQuery,
    KeywordSearchQuery, KeywordSuggestion, KeywordSummary, OffsetPage, PageMeta,
    ProductDiscoveryItem, ProductSearchQuery, ProductSort, RecommendationKind, RecommendationQuery,
    ReviewDiscoveryItem, ServiceDiscoveryItem, StoreDiscoveryItem,
};
use kudicall_domain::error::DomainError;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use crate::postgres::map_sqlx;

fn location_parameters(
    location: Option<&kudicall_domain::catalog::LocationFilter>,
) -> (Option<Decimal>, Option<Decimal>, Option<Decimal>) {
    location.map_or((None, None, None), |location| {
        (
            Some(location.latitude),
            Some(location.longitude),
            Some(location.radius_km),
        )
    })
}

/// Postgres-backed client catalog discovery adapter.
pub struct PgCatalogDiscoveryAdapter {
    pool: PgPool,
}

impl PgCatalogDiscoveryAdapter {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn limit(limit: u32) -> i64 {
        i64::from(limit.clamp(1, 50))
    }

    fn offset(offset: u64) -> Result<i64, DomainError> {
        i64::try_from(offset).map_err(|error| DomainError::Storage(error.to_string()))
    }

    fn count(value: i64) -> Result<u64, DomainError> {
        u64::try_from(value).map_err(|error| DomainError::Storage(error.to_string()))
    }

    fn distance(
        location: Option<&kudicall_domain::catalog::LocationFilter>,
        latitude: Option<Decimal>,
        longitude: Option<Decimal>,
    ) -> Option<Decimal> {
        let (location, latitude, longitude) = (location?, latitude?, longitude?);
        let lat1 = location.latitude.to_f64()?;
        let lon1 = location.longitude.to_f64()?;
        let lat2 = latitude.to_f64()?;
        let lon2 = longitude.to_f64()?;
        let lat_delta = (lat2 - lat1).to_radians();
        let lon_delta = (lon2 - lon1).to_radians();
        let a = (lat_delta / 2.0).sin().powi(2)
            + lat1.to_radians().cos() * lat2.to_radians().cos() * (lon_delta / 2.0).sin().powi(2);
        Decimal::from_f64(6_371.0 * 2.0 * a.clamp(0.0, 1.0).sqrt().asin())
    }

    async fn load_stores(
        &self,
        ids: &[Uuid],
        location: Option<&kudicall_domain::catalog::LocationFilter>,
    ) -> Result<Vec<StoreDiscoveryItem>, DomainError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        // `AVG(p.price_amount)` is monetary data: keep this a checked SQLx
        // macro even though the surrounding projection is read-only.
        let rows = sqlx::query!(
            r#"
            SELECT s.id, s.owner_user_id, s.name, s.description, s.status,
                   s.latitude, s.longitude, s.created_at,
                   AVG(sr.rating)::NUMERIC AS rating,
                   COUNT(DISTINCT sr.id) AS "review_count!",
                   COUNT(DISTINCT p.id) AS "product_count!",
                   ROUND(AVG(p.price_amount), 4)::NUMERIC AS average_price,
                   COALESCE(
                       array_agg(DISTINCT k.name) FILTER (WHERE k.name IS NOT NULL),
                       ARRAY[]::TEXT[]
                   ) AS "labels!"
            FROM stores s
            LEFT JOIN store_reviews sr ON sr.store_id = s.id
            LEFT JOIN products p ON p.store_id = s.id AND p.is_active
            LEFT JOIN keyword_store_assignments ksa ON ksa.store_id = s.id
            LEFT JOIN keywords k ON k.id = ksa.keyword_id AND k.is_active
            WHERE s.id = ANY($1)
            GROUP BY s.id
            "#,
            ids,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let mut by_id = HashMap::with_capacity(rows.len());
        for row in rows {
            let average_price = row
                .average_price
                .map(|amount| Money::new(amount, Currency::Ngn))
                .transpose()?;
            let item = StoreDiscoveryItem {
                id: StoreId::from_uuid(row.id),
                owner_user_id: UserId::from_uuid(row.owner_user_id),
                name: row.name,
                description: row.description,
                is_active: row.status == "active",
                rating: row.rating,
                review_count: Self::count(row.review_count)?,
                distance_km: Self::distance(location, row.latitude, row.longitude),
                labels: row.labels,
                product_count: Self::count(row.product_count)?,
                average_price,
                created_at: row.created_at,
            };
            by_id.insert(row.id, item);
        }
        Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    async fn keyword_summary(
        &self,
        keyword_id: KeywordId,
    ) -> Result<Option<KeywordSummary>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT k.id, k.name, k.description, k.icon, k.image_url, k.is_active, k.created_at,
                   sc.id AS "category_id?", sc.name AS "category_name?",
                   (SELECT COUNT(*) FROM keyword_store_assignments ksax
                    JOIN stores sx ON sx.id = ksax.store_id AND sx.status = 'active'
                    WHERE ksax.keyword_id = k.id) AS "total_stores!",
                   (SELECT COUNT(*) FROM keyword_product_assignments kpax
                    JOIN products px ON px.id = kpax.product_id AND px.is_active
                    WHERE kpax.keyword_id = k.id) AS "total_products!",
                   COALESCE((SELECT SUM(kax.view_count + kax.search_count + kax.click_count * 2 +
                                               kax.conversion_count * 5)
                             FROM keyword_analytics kax
                             WHERE kax.keyword_id = k.id
                               AND kax.recorded_on >= CURRENT_DATE - 30), 0)::NUMERIC
                       AS "popularity_score!"
            FROM keywords k
            LEFT JOIN store_categories sc ON sc.id = k.store_category_id
            WHERE k.id = $1 AND k.is_active
            "#,
            keyword_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(|row| {
            Ok(KeywordSummary {
                keyword: Keyword {
                    id: KeywordId::from_uuid(row.id),
                    name: row.name,
                    description: row.description,
                    icon: row.icon,
                    image_url: row.image_url,
                    is_active: row.is_active,
                    created_at: row.created_at,
                },
                category: row.category_id.zip(row.category_name).map(|(id, name)| {
                    KeywordCategory {
                        id: StoreCategoryId::from_uuid(id),
                        name,
                    }
                }),
                total_stores: Self::count(row.total_stores)?,
                total_products: Self::count(row.total_products)?,
                popularity_score: row.popularity_score,
            })
        })
        .transpose()
    }

    async fn keyword_store_page(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<StoreDiscoveryItem>, DomainError> {
        let offset = Self::offset(query.page.offset())?;
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let rows = sqlx::query!(
            r#"
            SELECT s.id, COUNT(*) OVER() AS "total!"
            FROM stores s
            JOIN keyword_store_assignments ksa ON ksa.store_id = s.id
            WHERE ksa.keyword_id = $1 AND s.status = 'active'
              AND ($4::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $4)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($4::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $5)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $6::NUMERIC))
            ORDER BY ksa.relevance_score DESC, s.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            keyword_id.as_uuid(),
            Self::limit(query.page.limit),
            offset,
            latitude,
            longitude,
            radius,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let ids = rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        Ok(OffsetPage {
            items: self.load_stores(&ids, query.location.as_ref()).await?,
            meta: PageMeta::new(query.page, total),
        })
    }

    async fn product_rows(
        &self,
        query: &ProductSearchQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, DomainError> {
        let term = query
            .natural_query
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .or(query.keyword.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let min_price = query.min_price.as_ref().map(Money::amount);
        let max_price = query.max_price.as_ref().map(Money::amount);
        let (latitude, longitude, radius) =
            query
                .location
                .as_ref()
                .map_or((None, None, None), |location| {
                    (
                        Some(location.latitude),
                        Some(location.longitude),
                        Some(location.radius_km),
                    )
                });
        let sort = match query.sort {
            ProductSort::Newest => "newest",
            ProductSort::PriceAscending => "price_asc",
            ProductSort::PriceDescending => "price_desc",
            ProductSort::Popularity => "popularity",
        };
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.store_id, s.name AS store_name, p.name, p.description,
                   p.price_amount, p.is_active, p.created_at, s.latitude, s.longitude,
                   (SELECT COUNT(*) FROM order_items oi
                    JOIN orders o ON o.id = oi.order_id
                    WHERE oi.product_id = p.id AND o.status = 'completed') AS "purchase_count!",
                   COUNT(*) OVER() AS "total!"
            FROM products p
            JOIN stores s ON s.id = p.store_id
            WHERE p.is_active AND s.status = 'active'
              AND ($1::TEXT IS NULL OR p.name ILIKE '%' || $1 || '%'
                   OR COALESCE(p.description, '') ILIKE '%' || $1 || '%'
                   OR s.name ILIKE '%' || $1 || '%')
              AND ($2::UUID IS NULL OR EXISTS (
                    SELECT 1 FROM store_category_assignments sca
                    WHERE sca.store_id = s.id AND sca.category_id = $2))
              AND ($3::UUID IS NULL OR p.store_id = $3)
              AND ($4::NUMERIC IS NULL OR p.price_amount >= $4)
              AND ($5::NUMERIC IS NULL OR p.price_amount <= $5)
              AND ($6::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $6)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($6::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $7)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $8::NUMERIC))
            ORDER BY
              CASE WHEN $9 = 'price_asc' THEN p.price_amount END ASC,
              CASE WHEN $9 = 'price_desc' THEN p.price_amount END DESC,
              CASE WHEN $9 = 'popularity' THEN (SELECT COUNT(*) FROM order_items oi
                    JOIN orders o ON o.id = oi.order_id
                    WHERE oi.product_id = p.id AND o.status = 'completed') END DESC,
              p.created_at DESC
            LIMIT $10 OFFSET $11
            "#,
            term,
            query.category_id.map(|id| id.as_uuid()),
            query.store_id.map(|id| id.as_uuid()),
            min_price,
            max_price,
            latitude,
            longitude,
            radius,
            sort,
            Self::limit(query.page.limit),
            Self::offset(query.page.offset())?,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(ProductDiscoveryItem {
                id: ProductId::from_uuid(row.id),
                store_id: StoreId::from_uuid(row.store_id),
                store_name: row.store_name,
                name: row.name,
                description: row.description,
                price: Money::new(row.price_amount, Currency::Ngn)?,
                is_active: row.is_active,
                created_at: row.created_at,
                distance_km: Self::distance(query.location.as_ref(), row.latitude, row.longitude),
                purchase_count: Self::count(row.purchase_count)?,
            });
        }
        Ok(OffsetPage {
            items,
            meta: PageMeta::new(query.page, total),
        })
    }
}

#[async_trait]
impl CatalogDiscoveryPort for PgCatalogDiscoveryAdapter {
    async fn list_keywords(
        &self,
        query: &KeywordListQuery,
    ) -> Result<Vec<KeywordGroup>, DomainError> {
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let rows = sqlx::query!(
            r#"
            SELECT k.id, k.name, k.description, k.icon, k.image_url, k.is_active, k.created_at,
                   sc.id AS "category_id?", sc.name AS "category_name?",
                   COUNT(DISTINCT CASE WHEN s.status = 'active' THEN s.id END) AS "total_stores!",
                   COUNT(DISTINCT CASE WHEN p.is_active THEN p.id END) AS "total_products!",
                   COALESCE((SELECT SUM(ka.view_count + ka.search_count + ka.click_count * 2 +
                                               ka.conversion_count * 5)
                             FROM keyword_analytics ka
                             WHERE ka.keyword_id = k.id
                               AND ka.recorded_on >= CURRENT_DATE - 30), 0)::NUMERIC
                       AS "popularity_score!"
            FROM keywords k
            LEFT JOIN store_categories sc ON sc.id = k.store_category_id
            LEFT JOIN keyword_store_assignments ksa ON ksa.keyword_id = k.id
            LEFT JOIN stores s ON s.id = ksa.store_id
            LEFT JOIN keyword_product_assignments kpa ON kpa.keyword_id = k.id
            LEFT JOIN products p ON p.id = kpa.product_id
            WHERE k.is_active
              AND ($1::TEXT IS NULL OR k.name ILIKE '%' || $1 || '%'
                   OR COALESCE(k.description, '') ILIKE '%' || $1 || '%')
              AND ($2::UUID IS NULL OR k.store_category_id = $2)
            GROUP BY k.id, sc.id, sc.name
            ORDER BY
              CASE WHEN $3 THEN COUNT(DISTINCT CASE WHEN s.status = 'active' THEN s.id END) END DESC,
              k.name
            LIMIT $4 OFFSET $5
            "#,
            search,
            query.category_id.map(|id| id.as_uuid()),
            query.sort_by_stores,
            Self::limit(query.limit),
            i64::from(query.offset),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let mut groups: Vec<KeywordGroup> = Vec::new();
        for row in rows {
            let category =
                row.category_id
                    .zip(row.category_name)
                    .map(|(id, name)| KeywordCategory {
                        id: StoreCategoryId::from_uuid(id),
                        name,
                    });
            let summary = KeywordSummary {
                keyword: Keyword {
                    id: KeywordId::from_uuid(row.id),
                    name: row.name,
                    description: row.description,
                    icon: row.icon,
                    image_url: row.image_url,
                    is_active: row.is_active,
                    created_at: row.created_at,
                },
                category: category.clone(),
                total_stores: Self::count(row.total_stores)?,
                total_products: Self::count(row.total_products)?,
                popularity_score: row.popularity_score,
            };
            if let Some(group) = groups.iter_mut().find(|group| group.category == category) {
                group.keywords.push(summary);
            } else {
                groups.push(KeywordGroup {
                    category,
                    keywords: vec![summary],
                });
            }
        }
        Ok(groups)
    }

    async fn keyword_detail(
        &self,
        keyword_id: KeywordId,
        query: &KeywordDetailQuery,
    ) -> Result<Option<KeywordDetail>, DomainError> {
        let Some(keyword) = self.keyword_summary(keyword_id).await? else {
            return Ok(None);
        };
        Ok(Some(KeywordDetail {
            keyword,
            stores: self.keyword_store_page(keyword_id, &query.stores).await?,
            products: self.keyword_products(keyword_id, &query.products).await?,
            services: self.keyword_services(keyword_id, &query.services).await?,
            reviews: self.keyword_reviews(keyword_id, &query.reviews).await?,
        }))
    }

    async fn keyword_products(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, DomainError> {
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.store_id, s.name AS store_name, p.name, p.description,
                   p.price_amount, p.is_active, p.created_at, s.latitude, s.longitude,
                   (SELECT COUNT(*) FROM order_items oi JOIN orders o ON o.id = oi.order_id
                    WHERE oi.product_id = p.id AND o.status = 'completed') AS "purchase_count!",
                   COUNT(*) OVER() AS "total!"
            FROM products p
            JOIN stores s ON s.id = p.store_id
            JOIN keyword_product_assignments kpa ON kpa.product_id = p.id
            WHERE kpa.keyword_id = $1 AND p.is_active AND s.status = 'active'
              AND ($4::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $4)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($4::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $5)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $6::NUMERIC))
            ORDER BY kpa.relevance_score DESC, p.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            keyword_id.as_uuid(),
            Self::limit(query.page.limit),
            Self::offset(query.page.offset())?,
            latitude,
            longitude,
            radius,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(ProductDiscoveryItem {
                id: ProductId::from_uuid(row.id),
                store_id: StoreId::from_uuid(row.store_id),
                store_name: row.store_name,
                name: row.name,
                description: row.description,
                price: Money::new(row.price_amount, Currency::Ngn)?,
                is_active: row.is_active,
                created_at: row.created_at,
                distance_km: Self::distance(query.location.as_ref(), row.latitude, row.longitude),
                purchase_count: Self::count(row.purchase_count)?,
            });
        }
        Ok(OffsetPage {
            items,
            meta: PageMeta::new(query.page, total),
        })
    }

    async fn keyword_services(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ServiceDiscoveryItem>, DomainError> {
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let rows = sqlx::query!(
            r#"
            SELECT sv.id, sv.store_id, s.name AS store_name, sv.name, sv.description,
                   sv.price_amount, sv.is_active, s.latitude, s.longitude,
                   COUNT(*) OVER() AS "total!"
            FROM services sv
            JOIN stores s ON s.id = sv.store_id
            JOIN keyword_store_assignments ksa ON ksa.store_id = s.id
            WHERE ksa.keyword_id = $1 AND sv.is_active AND s.status = 'active'
              AND ($4::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $4)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($4::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $5)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $6::NUMERIC))
            ORDER BY ksa.relevance_score DESC, sv.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            keyword_id.as_uuid(),
            Self::limit(query.page.limit),
            Self::offset(query.page.offset())?,
            latitude,
            longitude,
            radius,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(ServiceDiscoveryItem {
                id: ServiceId::from_uuid(row.id),
                store_id: StoreId::from_uuid(row.store_id),
                store_name: row.store_name,
                name: row.name,
                description: row.description,
                price: Money::new(row.price_amount, Currency::Ngn)?,
                is_active: row.is_active,
                distance_km: Self::distance(query.location.as_ref(), row.latitude, row.longitude),
            });
        }
        Ok(OffsetPage {
            items,
            meta: PageMeta::new(query.page, total),
        })
    }

    async fn keyword_reviews(
        &self,
        keyword_id: KeywordId,
        query: &KeywordPageQuery,
    ) -> Result<OffsetPage<ReviewDiscoveryItem>, DomainError> {
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let rows = sqlx::query!(
            r#"
            SELECT sr.id, sr.store_id, s.name AS store_name, sr.rating,
                   sr.review_text, sr.created_at, COUNT(*) OVER() AS "total!"
            FROM store_reviews sr
            JOIN stores s ON s.id = sr.store_id
            JOIN keyword_store_assignments ksa ON ksa.store_id = s.id
            WHERE ksa.keyword_id = $1 AND s.status = 'active'
              AND ($4::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $4)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($4::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $5)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $6::NUMERIC))
            ORDER BY sr.created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            keyword_id.as_uuid(),
            Self::limit(query.page.limit),
            Self::offset(query.page.offset())?,
            latitude,
            longitude,
            radius,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let items = rows
            .into_iter()
            .map(|row| {
                Ok(ReviewDiscoveryItem {
                    id: StoreReviewId::from_uuid(row.id),
                    store_id: StoreId::from_uuid(row.store_id),
                    store_name: row.store_name,
                    rating: u8::try_from(row.rating)
                        .map_err(|error| DomainError::Storage(error.to_string()))?,
                    comment: row.review_text,
                    created_at: row.created_at,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        Ok(OffsetPage {
            items,
            meta: PageMeta::new(query.page, total),
        })
    }

    async fn search_stores(
        &self,
        query: &KeywordSearchQuery,
    ) -> Result<Vec<StoreDiscoveryItem>, DomainError> {
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let rows = sqlx::query!(
            r#"
            SELECT DISTINCT s.id
            FROM stores s
            LEFT JOIN keyword_store_assignments ksa ON ksa.store_id = s.id
            LEFT JOIN keywords k ON k.id = ksa.keyword_id AND k.is_active
            WHERE s.status = 'active'
              AND (s.name ILIKE '%' || $1 || '%'
                   OR COALESCE(s.description, '') ILIKE '%' || $1 || '%'
                   OR k.name ILIKE '%' || $1 || '%')
              AND ($3::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND
                   (6371 * 2 * asin(sqrt(
                       power(sin(radians((s.latitude - $3)::DOUBLE PRECISION) / 2), 2) +
                       cos(radians($3::DOUBLE PRECISION)) *
                       cos(radians(s.latitude::DOUBLE PRECISION)) *
                       power(sin(radians((s.longitude - $4)::DOUBLE PRECISION) / 2), 2)
                   )))::NUMERIC <= $5::NUMERIC))
            ORDER BY s.id
            LIMIT $2
            "#,
            query.keyword.trim(),
            Self::limit(query.limit),
            latitude,
            longitude,
            radius,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        self.load_stores(
            &rows.into_iter().map(|row| row.id).collect::<Vec<_>>(),
            query.location.as_ref(),
        )
        .await
    }

    async fn search_keyword_products(
        &self,
        query: &KeywordSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, DomainError> {
        let search = ProductSearchQuery {
            keyword: Some(query.keyword.clone()),
            natural_query: None,
            category_id: None,
            store_id: None,
            min_price: None,
            max_price: None,
            location: query.location,
            page: kudicall_domain::catalog::OffsetPageRequest::bounded(
                Some(1),
                Some(query.limit),
                query.limit,
            ),
            sort: ProductSort::Popularity,
        };
        Ok(self.product_rows(&search).await?.items)
    }

    async fn popular_keywords(&self, limit: u32) -> Result<Vec<KeywordSummary>, DomainError> {
        let ids = sqlx::query!(
            r#"
            SELECT k.id
            FROM keywords k
            LEFT JOIN keyword_analytics ka ON ka.keyword_id = k.id
                 AND ka.recorded_on >= CURRENT_DATE - 30
            WHERE k.is_active
            GROUP BY k.id
            ORDER BY COALESCE(SUM(ka.view_count + ka.search_count + ka.click_count * 2 +
                                  ka.conversion_count * 5), 0) DESC, k.name
            LIMIT $1
            "#,
            Self::limit(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let mut summaries = Vec::with_capacity(ids.len());
        for row in ids {
            if let Some(summary) = self.keyword_summary(KeywordId::from_uuid(row.id)).await? {
                summaries.push(summary);
            }
        }
        Ok(summaries)
    }

    async fn track_keyword_click(&self, keyword_id: KeywordId) -> Result<(), DomainError> {
        let result = sqlx::query!(
            r#"
            INSERT INTO keyword_analytics (keyword_id, recorded_on, click_count)
            SELECT id, CURRENT_DATE, 1 FROM keywords WHERE id = $1 AND is_active
            ON CONFLICT (keyword_id, recorded_on)
            DO UPDATE SET click_count = keyword_analytics.click_count + 1
            "#,
            keyword_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::KeywordNotFound);
        }
        Ok(())
    }

    async fn suggest_keyword(&self, suggestion: &KeywordSuggestion) -> Result<(), DomainError> {
        let mut transaction = self.pool.begin().await.map_err(map_sqlx)?;
        let category_exists = sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM store_categories WHERE id = $1 AND is_active) AS \"exists!\"",
            suggestion.category_id.as_uuid(),
        )
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx)?;
        if !category_exists {
            return Err(DomainError::KeywordSuggestionCategoryNotFound);
        }
        let store_ids = suggestion
            .suggested_vendors
            .iter()
            .map(|id| id.as_uuid())
            .collect::<Vec<_>>();
        sqlx::query!(
            r#"
            INSERT INTO keyword_suggestions
                (id, user_id, name, description, store_category_id, suggested_store_ids)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
            Uuid::new_v4(),
            suggestion.user_id.as_uuid(),
            suggestion.name,
            suggestion.description,
            suggestion.category_id.as_uuid(),
            &store_ids,
        )
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx)?;
        transaction.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn favourite_status(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, DomainError> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM keyword_favourites
                WHERE user_id = $1 AND keyword_id = $2
            ) AS "exists!"
            "#,
            user_id.as_uuid(),
            keyword_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)
    }

    async fn toggle_keyword_favourite(
        &self,
        user_id: UserId,
        keyword_id: KeywordId,
    ) -> Result<bool, DomainError> {
        let mut transaction = self.pool.begin().await.map_err(map_sqlx)?;
        let exists = sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM keywords WHERE id = $1 AND is_active) AS \"exists!\"",
            keyword_id.as_uuid(),
        )
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx)?;
        if !exists {
            return Err(DomainError::KeywordNotFound);
        }
        let lock_key = format!("{}:{}", user_id, keyword_id);
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(lock_key)
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx)?;
        let deleted = sqlx::query!(
            "DELETE FROM keyword_favourites WHERE user_id = $1 AND keyword_id = $2",
            user_id.as_uuid(),
            keyword_id.as_uuid(),
        )
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx)?;
        let enabled = deleted.rows_affected() == 0;
        if enabled {
            sqlx::query!(
                "INSERT INTO keyword_favourites (user_id, keyword_id) VALUES ($1, $2)",
                user_id.as_uuid(),
                keyword_id.as_uuid(),
            )
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx)?;
        }
        transaction.commit().await.map_err(map_sqlx)?;
        Ok(enabled)
    }

    async fn favourite_categories(
        &self,
        user_id: UserId,
    ) -> Result<Vec<FavouriteCategory>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT sc.id, sc.name, sc.description,
                   COALESCE(m.url, sc.icon_url) AS icon_url, scf.created_at,
                   COUNT(DISTINCT CASE WHEN s.status = 'active'
                       AND sh.open_time IS NOT NULL
                       AND LOCALTIME BETWEEN sh.open_time AND sh.close_time
                       THEN s.id END) AS "available_store_count!",
                   COUNT(DISTINCT CASE WHEN s.status = 'active' THEN s.id END) AS "total_store_count!"
            FROM store_category_favourites scf
            JOIN store_categories sc ON sc.id = scf.category_id AND sc.is_active
            LEFT JOIN media m ON m.id = sc.icon_media_id AND m.status = 'ready'
            LEFT JOIN store_category_assignments sca ON sca.category_id = sc.id
            LEFT JOIN stores s ON s.id = sca.store_id
            LEFT JOIN store_hours sh ON sh.store_id = s.id
                 AND sh.day_of_week = EXTRACT(ISODOW FROM CURRENT_DATE)::SMALLINT - 1
            WHERE scf.user_id = $1
            GROUP BY sc.id, m.url, sc.icon_url, scf.created_at
            ORDER BY scf.created_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(FavouriteCategory {
                    id: StoreCategoryId::from_uuid(row.id),
                    name: row.name,
                    description: row.description,
                    icon_url: row.icon_url,
                    favourited_at: row.created_at,
                    available_store_count: Self::count(row.available_store_count)?,
                    total_store_count: Self::count(row.total_store_count)?,
                })
            })
            .collect()
    }

    async fn search_products(
        &self,
        query: &ProductSearchQuery,
    ) -> Result<OffsetPage<ProductDiscoveryItem>, DomainError> {
        self.product_rows(query).await
    }

    async fn search_products_by_image(
        &self,
        _query: &ImageSearchQuery,
    ) -> Result<Vec<ProductDiscoveryItem>, DomainError> {
        // Legacy's default build rejected this route, while its optional CLIP
        // build discarded the embedding and ran a wildcard text search. Do not
        // claim visual similarity until a real vector index is configured.
        Err(DomainError::ImageSearchUnavailable)
    }

    async fn recommend_stores(
        &self,
        query: &RecommendationQuery,
    ) -> Result<OffsetPage<StoreDiscoveryItem>, DomainError> {
        let limit = Self::limit(query.page.limit);
        let offset = i64::from(query.offset);
        let user_id = query.user_id.map(|id| id.as_uuid());
        let max_price = query.max_price.as_ref().map(Money::amount);
        let (latitude, longitude, radius) = location_parameters(query.location.as_ref());
        let labels = match &query.kind {
            RecommendationKind::Labels(labels) => labels.clone(),
            _ => Vec::new(),
        };
        let algorithm = match query.kind {
            RecommendationKind::Labels(_) => "labels",
            RecommendationKind::Nearby => "nearby",
            RecommendationKind::UnderPrice => "under_price",
            RecommendationKind::NewArrivals => "new_arrivals",
            RecommendationKind::Trending => "trending",
            RecommendationKind::FlashSales => "flash_sales",
            RecommendationKind::FastSelling => "fast_selling",
            RecommendationKind::Spotlight => "spotlight",
            RecommendationKind::Personalized => "personalized",
            RecommendationKind::BuyAgain => "buy_again",
        };
        let rows = sqlx::query!(
            r#"
            WITH candidates AS (
                SELECT s.id,
                  CASE
                    WHEN $1 = 'trending' THEN COUNT(DISTINCT o.id)::NUMERIC
                    WHEN $1 = 'fast_selling' THEN COUNT(oi.id)::NUMERIC
                    WHEN $1 = 'spotlight' THEN COALESCE(AVG(sr.rating), 0)::NUMERIC
                    WHEN $1 IN ('personalized', 'buy_again') THEN COUNT(DISTINCT o.id)::NUMERIC
                    WHEN $1 = 'new_arrivals' THEN COUNT(DISTINCT p.id)::NUMERIC
                    WHEN $1 = 'nearby' THEN -(
                       6371 * 2 * asin(sqrt(
                         power(sin(radians((s.latitude - $5)::DOUBLE PRECISION) / 2), 2) +
                         cos(radians($5::DOUBLE PRECISION)) *
                         cos(radians(s.latitude::DOUBLE PRECISION)) *
                         power(sin(radians((s.longitude - $6)::DOUBLE PRECISION) / 2), 2)
                       )))::NUMERIC
                    ELSE 0::NUMERIC
                  END AS score
                FROM stores s
                LEFT JOIN products p ON p.store_id = s.id AND p.is_active
                LEFT JOIN order_items oi ON oi.product_id = p.id
                LEFT JOIN orders o ON o.id = oi.order_id AND o.status = 'completed'
                LEFT JOIN store_reviews sr ON sr.store_id = s.id
                WHERE s.status = 'active'
                  AND $1 <> 'flash_sales'
                  AND ($5::NUMERIC IS NULL OR (s.latitude IS NOT NULL AND s.longitude IS NOT NULL
                       AND (6371 * 2 * asin(sqrt(
                         power(sin(radians((s.latitude - $5)::DOUBLE PRECISION) / 2), 2) +
                         cos(radians($5::DOUBLE PRECISION)) *
                         cos(radians(s.latitude::DOUBLE PRECISION)) *
                         power(sin(radians((s.longitude - $6)::DOUBLE PRECISION) / 2), 2)
                       )))::NUMERIC <= $7::NUMERIC))
                  AND ($1 <> 'labels' OR NOT EXISTS (
                        SELECT 1 FROM unnest($2::TEXT[]) wanted(label)
                        WHERE NOT EXISTS (
                          SELECT 1 FROM keyword_store_assignments ksa
                          JOIN keywords k ON k.id = ksa.keyword_id AND k.is_active
                          WHERE ksa.store_id = s.id AND lower(k.name) = lower(wanted.label))))
                  AND ($1 <> 'under_price' OR EXISTS (SELECT 1 FROM products px
                        WHERE px.store_id = s.id AND px.is_active)
                       AND (SELECT AVG(px.price_amount) FROM products px
                            WHERE px.store_id = s.id AND px.is_active) <= $3)
                  AND ($1 <> 'new_arrivals' OR EXISTS (SELECT 1 FROM products px
                        WHERE px.store_id = s.id AND px.is_active
                          AND px.created_at >= now() - interval '30 days'))
                  AND ($1 NOT IN ('trending', 'fast_selling') OR EXISTS (
                        SELECT 1 FROM orders ox WHERE ox.store_id = s.id
                          AND ox.status = 'completed' AND ox.created_at >= now() - interval '30 days'))
                  AND ($1 <> 'fast_selling' OR (SELECT COUNT(*) FROM order_items oix
                        JOIN orders ox ON ox.id = oix.order_id
                        WHERE ox.store_id = s.id AND ox.status = 'completed'
                          AND ox.created_at >= now() - interval '30 days') > 5)
                  AND ($1 <> 'spotlight' OR EXISTS (SELECT 1 FROM store_reviews srx
                        WHERE srx.store_id = s.id))
                  AND ($1 <> 'personalized' OR
                       EXISTS (SELECT 1 FROM orders ox WHERE ox.store_id = s.id
                               AND ox.buyer_user_id = $4 AND ox.status = 'completed') OR
                       EXISTS (SELECT 1 FROM keyword_store_assignments ksa
                               JOIN keyword_favourites kf ON kf.keyword_id = ksa.keyword_id
                               WHERE ksa.store_id = s.id AND kf.user_id = $4))
                  AND ($1 <> 'buy_again' OR EXISTS (SELECT 1 FROM orders ox
                       WHERE ox.store_id = s.id AND ox.buyer_user_id = $4
                         AND ox.status = 'completed'))
                GROUP BY s.id
            )
            SELECT id, score, COUNT(*) OVER() AS "total!"
            FROM candidates
            ORDER BY score DESC, id
            LIMIT $8 OFFSET $9
            "#,
            algorithm,
            &labels,
            max_price,
            user_id,
            latitude,
            longitude,
            radius,
            limit,
            offset,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let total = rows.first().map_or(Ok(0), |row| Self::count(row.total))?;
        let ids = rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        let items = self.load_stores(&ids, query.location.as_ref()).await?;
        Ok(OffsetPage {
            items,
            meta: PageMeta::new(query.page, total),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::catalog::OffsetPageRequest;
    use rust_decimal::dec;

    async fn seed_catalog(pool: &PgPool) -> (UserId, KeywordId, StoreId, ProductId) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        let store_id = StoreId::generate();
        let product_id = ProductId::generate();
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(user_id.as_uuid())
            .bind(format!("+234{}", &user_id.to_string()[..10]))
            .execute(pool)
            .await
            .expect("seed user");
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status) \
             VALUES ($1, $2, 'Lagos Textiles', 'product', 'active')",
        )
        .bind(store_id.as_uuid())
        .bind(user_id.as_uuid())
        .execute(pool)
        .await
        .expect("seed store");
        sqlx::query("INSERT INTO keywords (id, name) VALUES ($1, 'Ankara')")
            .bind(keyword_id.as_uuid())
            .execute(pool)
            .await
            .expect("seed keyword");
        sqlx::query(
            "INSERT INTO products (id, store_id, name, price_amount) \
             VALUES ($1, $2, 'Blue Ankara', $3)",
        )
        .bind(product_id.as_uuid())
        .bind(store_id.as_uuid())
        .bind(dec!(2500.0000))
        .execute(pool)
        .await
        .expect("seed product");
        sqlx::query("INSERT INTO keyword_store_assignments (keyword_id, store_id) VALUES ($1, $2)")
            .bind(keyword_id.as_uuid())
            .bind(store_id.as_uuid())
            .execute(pool)
            .await
            .expect("seed store assignment");
        sqlx::query(
            "INSERT INTO keyword_product_assignments (keyword_id, product_id) VALUES ($1, $2)",
        )
        .bind(keyword_id.as_uuid())
        .bind(product_id.as_uuid())
        .execute(pool)
        .await
        .expect("seed product assignment");
        (user_id, keyword_id, store_id, product_id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn keyword_detail_hydrates_exact_product_money(pool: PgPool) {
        let (_, keyword_id, _, product_id) = seed_catalog(&pool).await;
        let repository = PgCatalogDiscoveryAdapter::new(pool);
        let tab = KeywordPageQuery {
            page: OffsetPageRequest::bounded(None, None, 20),
            location: None,
        };
        let detail = repository
            .keyword_detail(
                keyword_id,
                &KeywordDetailQuery {
                    stores: tab,
                    products: tab,
                    services: tab,
                    reviews: tab,
                },
            )
            .await
            .expect("query succeeds")
            .expect("keyword exists");

        assert_eq!(detail.products.items[0].id, product_id);
        assert_eq!(detail.products.items[0].price.amount(), dec!(2500.0000));
        assert_eq!(detail.keyword.total_stores, 1);
        assert_eq!(detail.keyword.total_products, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn favourite_toggle_is_reversible(pool: PgPool) {
        let (user_id, keyword_id, _, _) = seed_catalog(&pool).await;
        let repository = PgCatalogDiscoveryAdapter::new(pool);

        assert!(repository
            .toggle_keyword_favourite(user_id, keyword_id)
            .await
            .expect("first toggle"));
        assert!(!repository
            .toggle_keyword_favourite(user_id, keyword_id)
            .await
            .expect("second toggle"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn image_search_never_claims_wildcard_results_are_visual_matches(pool: PgPool) {
        let repository = PgCatalogDiscoveryAdapter::new(pool);
        let error = repository
            .search_products_by_image(&ImageSearchQuery {
                image: vec![1, 2, 3],
                store_id: None,
                location: None,
                limit: 20,
            })
            .await
            .expect_err("visual adapter is not configured");
        assert_eq!(error, DomainError::ImageSearchUnavailable);
    }
}

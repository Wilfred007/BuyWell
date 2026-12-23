//! Postgres adapter for vendor price quotes.
//!
//! Every query touches `quoted_price`, so all SQL uses SQLx macros.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{Currency, Money, ServiceId, ServiceQuoteId, StoreId, UserId};
use kudicall_domain::commerce::{Price, ServiceQuote, ServiceQuoteRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ServiceQuoteRepository`].
pub struct PgServiceQuoteRepository {
    pool: PgPool,
}

impl PgServiceQuoteRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct QuoteRow {
    id: uuid::Uuid,
    service_id: uuid::Uuid,
    store_id: uuid::Uuid,
    vendor_user_id: uuid::Uuid,
    customer_user_id: uuid::Uuid,
    quoted_price: rust_decimal::Decimal,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl QuoteRow {
    fn into_quote(self) -> Result<ServiceQuote, DomainError> {
        Ok(ServiceQuote {
            id: ServiceQuoteId::from_uuid(self.id),
            service_id: ServiceId::from_uuid(self.service_id),
            store_id: StoreId::from_uuid(self.store_id),
            vendor_user_id: UserId::from_uuid(self.vendor_user_id),
            customer_user_id: UserId::from_uuid(self.customer_user_id),
            quoted_price: Price::new(Money::new(self.quoted_price, Currency::Ngn)?)?,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

#[async_trait]
impl ServiceQuoteRepository for PgServiceQuoteRepository {
    async fn upsert(&self, quote: &ServiceQuote) -> Result<ServiceQuote, DomainError> {
        let row = sqlx::query_as!(
            QuoteRow,
            r#"
            INSERT INTO service_quotes
                (id, service_id, store_id, vendor_user_id, customer_user_id, quoted_price, expires_at, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
            ON CONFLICT (service_id, customer_user_id) DO UPDATE SET
                store_id = EXCLUDED.store_id,
                vendor_user_id = EXCLUDED.vendor_user_id,
                quoted_price = EXCLUDED.quoted_price,
                expires_at = EXCLUDED.expires_at,
                updated_at = EXCLUDED.updated_at
            RETURNING id, service_id, store_id, vendor_user_id, customer_user_id, quoted_price, expires_at, created_at, updated_at
            "#,
            quote.id.as_uuid(),
            quote.service_id.as_uuid(),
            quote.store_id.as_uuid(),
            quote.vendor_user_id.as_uuid(),
            quote.customer_user_id.as_uuid(),
            quote.quoted_price.money().amount(),
            quote.expires_at,
            quote.updated_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.into_quote()
    }

    async fn list_active_for_customer(
        &self,
        customer_user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ServiceQuote>, DomainError> {
        let rows = sqlx::query_as!(
            QuoteRow,
            r#"
            SELECT id, service_id, store_id, vendor_user_id, customer_user_id, quoted_price, expires_at, created_at, updated_at
            FROM service_quotes
            WHERE customer_user_id = $1 AND expires_at > $2
            ORDER BY updated_at DESC, id
            "#,
            customer_user_id.as_uuid(),
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(QuoteRow::into_quote).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::Price;
    use rust_decimal::dec;

    async fn seed(pool: &PgPool) -> (StoreId, ServiceId, UserId, UserId) {
        let vendor = UserId::generate();
        let customer = UserId::generate();
        let store_id = StoreId::generate();
        let service_id = ServiceId::generate();
        let category_id = kudicall_common::CatalogCategoryId::generate();
        for user_id in [vendor, customer] {
            sqlx::query!(
                "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
                user_id.as_uuid(),
                format!("+234{}", &user_id.to_string()[..10])
            )
            .execute(pool)
            .await
            .unwrap();
        }
        sqlx::query!(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status) VALUES ($1,$2,'Salon','service','active')",
            store_id.as_uuid(),
            vendor.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO catalog_categories (id, name) VALUES ($1,'Beauty')",
            category_id.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO services (id, store_id, category_id, name, price_amount) VALUES ($1,$2,$3,'Bridal styling',20000.00)",
            service_id.as_uuid(),
            store_id.as_uuid(),
            category_id.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        (store_id, service_id, vendor, customer)
    }

    fn quote(
        store_id: StoreId,
        service_id: ServiceId,
        vendor: UserId,
        customer: UserId,
        price: rust_decimal::Decimal,
        now: DateTime<Utc>,
    ) -> ServiceQuote {
        ServiceQuote::new(
            ServiceQuoteId::generate(),
            service_id,
            store_id,
            vendor,
            customer,
            Price::new(Money::new(price, Currency::Ngn).unwrap()).unwrap(),
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn upsert_inserts_a_fresh_quote(pool: PgPool) {
        let (store_id, service_id, vendor, customer) = seed(&pool).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let repo = PgServiceQuoteRepository::new(pool);
        let saved = repo
            .upsert(&quote(
                store_id,
                service_id,
                vendor,
                customer,
                dec!(25000.00),
                now,
            ))
            .await
            .unwrap();
        assert_eq!(saved.quoted_price.money().amount(), dec!(25000.00));
        assert_eq!(saved.store_id, store_id);
        assert_eq!(saved.vendor_user_id, vendor);
        assert_eq!(saved.customer_user_id, customer);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_resubmission_updates_the_same_row_in_place(pool: PgPool) {
        let (store_id, service_id, vendor, customer) = seed(&pool).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let repo = PgServiceQuoteRepository::new(pool);
        let first = repo
            .upsert(&quote(
                store_id,
                service_id,
                vendor,
                customer,
                dec!(25000.00),
                now,
            ))
            .await
            .unwrap();
        let later = now + chrono::Duration::hours(1);
        let second = repo
            .upsert(&quote(
                store_id,
                service_id,
                vendor,
                customer,
                dec!(30000.00),
                later,
            ))
            .await
            .unwrap();

        assert_eq!(first.id, second.id, "same row, not a second one");
        assert_eq!(second.quoted_price.money().amount(), dec!(30000.00));
        assert_eq!(second.created_at, first.created_at);
        assert_eq!(second.updated_at, later);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_active_for_customer_excludes_expired_and_other_customers(pool: PgPool) {
        let (store_id, service_id, vendor, customer) = seed(&pool).await;
        let other_customer = UserId::generate();
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            other_customer.as_uuid(),
            format!("+234{}", &other_customer.to_string()[..10])
        )
        .execute(&pool)
        .await
        .unwrap();

        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let repo = PgServiceQuoteRepository::new(pool);

        // Active, for our customer.
        repo.upsert(&quote(
            store_id,
            service_id,
            vendor,
            customer,
            dec!(25000.00),
            now,
        ))
        .await
        .unwrap();
        // For a different customer — must not show up.
        repo.upsert(&quote(
            store_id,
            service_id,
            vendor,
            other_customer,
            dec!(15000.00),
            now,
        ))
        .await
        .unwrap();

        let active = repo.list_active_for_customer(customer, now).await.unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].customer_user_id, customer);

        // Past the quote's own expiry, the same query returns nothing.
        let after_expiry = active[0].expires_at + chrono::Duration::seconds(1);
        let expired = repo
            .list_active_for_customer(customer, after_expiry)
            .await
            .unwrap();
        assert!(expired.is_empty());
    }
}

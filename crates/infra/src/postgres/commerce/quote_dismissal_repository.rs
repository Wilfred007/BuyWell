//! Customer-bound quote expiration preserving the negotiated record.

use crate::postgres::map_sqlx;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ServiceQuoteId, StoreId, UserId};
use kudicall_domain::commerce::port::quote_dismissal_repository::QuoteDismissalRepository;
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

/// Postgres adapter for customer-owned quote dismissal.
pub struct PgQuoteDismissalRepository {
    pool: PgPool,
}

impl PgQuoteDismissalRepository {
    /// Use the application's shared connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl QuoteDismissalRepository for PgQuoteDismissalRepository {
    async fn dismiss(
        &self,
        customer: UserId,
        quote_id: ServiceQuoteId,
        now: DateTime<Utc>,
    ) -> Result<StoreId, DomainError> {
        // A single statement checks ownership and expires the row atomically.
        // A dismissed row has expiry at its update time; keep it stable even if
        // a later retry observes an earlier clock. Fresh vendor submissions renew it.
        let row = sqlx::query!(
            r#"
            UPDATE service_quotes
            SET expires_at = CASE WHEN expires_at > $3 AND expires_at > updated_at THEN $3 ELSE expires_at END,
                updated_at = CASE WHEN expires_at > $3 AND expires_at > updated_at THEN $3 ELSE updated_at END
            WHERE id = $1 AND customer_user_id = $2
            RETURNING store_id
            "#,
            quote_id.as_uuid(),
            customer.as_uuid(),
            now,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(|row| StoreId::from_uuid(row.store_id))
            .ok_or(DomainError::NotAuthorizedForStore)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::commerce::service_quote_repository::PgServiceQuoteRepository;
    use chrono::TimeZone;
    use kudicall_common::{Currency, Money, ServiceId};
    use kudicall_domain::commerce::{Price, ServiceQuote, ServiceQuoteRepository};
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

    #[sqlx::test(migrations = "../../migrations")]
    async fn dismissal_is_owner_bound_idempotent_and_retains_history(pool: PgPool) {
        let (store, service, vendor, customer) = seed(&pool).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let quote = ServiceQuote::new(
            ServiceQuoteId::generate(),
            service,
            store,
            vendor,
            customer,
            Price::new(Money::new(rust_decimal::dec!(25000.1234), Currency::Ngn).unwrap()).unwrap(),
            now,
        );
        let quotes = PgServiceQuoteRepository::new(pool.clone());
        let saved = quotes.upsert(&quote).await.unwrap();
        let dismissals = PgQuoteDismissalRepository::new(pool.clone());
        for (actor, id) in [(vendor, saved.id), (customer, ServiceQuoteId::generate())] {
            assert!(matches!(
                dismissals.dismiss(actor, id, now).await,
                Err(DomainError::NotAuthorizedForStore)
            ));
        }
        assert_eq!(
            quotes
                .list_active_for_customer(customer, now)
                .await
                .unwrap()
                .len(),
            1
        );
        let dismissed_at = now + chrono::Duration::hours(1);
        assert_eq!(
            dismissals
                .dismiss(customer, saved.id, dismissed_at)
                .await
                .unwrap(),
            store
        );
        assert!(quotes
            .list_active_for_customer(customer, dismissed_at)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            dismissals
                .dismiss(
                    customer,
                    saved.id,
                    dismissed_at + chrono::Duration::hours(1)
                )
                .await
                .unwrap(),
            store
        );
        assert_eq!(
            dismissals.dismiss(customer, saved.id, now).await.unwrap(),
            store
        );
        let retained = sqlx::query!(
            "SELECT id, quoted_price, created_at, updated_at, expires_at FROM service_quotes WHERE id = $1",
            saved.id.as_uuid()
        ).fetch_one(&pool).await.unwrap();
        assert_eq!(retained.id, saved.id.as_uuid());
        assert_eq!(retained.quoted_price, saved.quoted_price.money().amount());
        assert_eq!(retained.created_at, saved.created_at);
        assert_eq!(retained.updated_at, dismissed_at);
        assert_eq!(retained.expires_at, dismissed_at);
        assert!(quotes
            .list_active_for_customer(customer, dismissed_at)
            .await
            .unwrap()
            .is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn dismissing_an_already_expired_quote_never_extends_validity(pool: PgPool) {
        let (store, service, vendor, customer) = seed(&pool).await;
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let quote = ServiceQuote::new(
            ServiceQuoteId::generate(),
            service,
            store,
            vendor,
            customer,
            Price::new(Money::new(rust_decimal::dec!(25000), Currency::Ngn).unwrap()).unwrap(),
            now,
        );
        let saved = PgServiceQuoteRepository::new(pool.clone())
            .upsert(&quote)
            .await
            .unwrap();
        PgQuoteDismissalRepository::new(pool.clone())
            .dismiss(
                customer,
                saved.id,
                saved.expires_at + chrono::Duration::hours(1),
            )
            .await
            .unwrap();
        let row = sqlx::query!(
            "SELECT expires_at, updated_at FROM service_quotes WHERE id = $1",
            saved.id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.expires_at, saved.expires_at);
        assert_eq!(row.updated_at, saved.updated_at);
    }
}

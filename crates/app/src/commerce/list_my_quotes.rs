//! [`ListMyQuotes`]: a customer's own currently active price quotes.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::commerce::{ServiceQuote, ServiceQuoteRepository};

use crate::error::UseCaseError;

/// Lists the authenticated customer's currently active price quotes,
/// most-recently-updated first.
pub struct ListMyQuotes {
    quotes: Arc<dyn ServiceQuoteRepository>,
    clock: Arc<dyn Clock>,
}

impl ListMyQuotes {
    /// Build the use case.
    pub fn new(quotes: Arc<dyn ServiceQuoteRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { quotes, clock }
    }

    /// List `customer_user_id`'s active quotes as of now.
    pub async fn execute(
        &self,
        customer_user_id: UserId,
    ) -> Result<Vec<ServiceQuote>, UseCaseError> {
        Ok(self
            .quotes
            .list_active_for_customer(customer_user_id, self.clock.now())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryServiceQuoteRepository};
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, ServiceId, ServiceQuoteId, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, ServiceQuote};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn quote(customer: UserId, at: chrono::DateTime<Utc>) -> ServiceQuote {
        ServiceQuote::new(
            ServiceQuoteId::generate(),
            ServiceId::generate(),
            StoreId::generate(),
            UserId::generate(),
            customer,
            Price::new(Money::new(dec!(25000.00), Currency::Ngn).unwrap()).unwrap(),
            at,
        )
    }

    #[tokio::test]
    async fn lists_only_the_customers_own_active_quotes() {
        let customer = UserId::generate();
        let other = UserId::generate();
        let db = Arc::new(Mutex::new(Db::default()));
        {
            let mut db = db.lock().unwrap();
            db.service_quotes.push(quote(customer, now()));
            db.service_quotes.push(quote(other, now()));
            // Expired well before `now()` — must not be returned.
            let mut expired = quote(customer, now() - chrono::Duration::days(2));
            expired.expires_at = now() - chrono::Duration::hours(1);
            db.service_quotes.push(expired);
        }

        let quotes = ListMyQuotes::new(
            Arc::new(InMemoryServiceQuoteRepository { db }),
            Arc::new(TestClock::new(now())),
        )
        .execute(customer)
        .await
        .unwrap();

        assert_eq!(quotes.len(), 1);
        assert_eq!(quotes[0].customer_user_id, customer);
    }
}

//! Public service-listing and category reads.

use std::sync::Arc;

use kudicall_common::ServiceId;
use kudicall_domain::commerce::{CatalogCategory, Service, ServiceRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Fetches an active listing at its current authoritative price.
pub struct GetService {
    services: Arc<dyn ServiceRepository>,
}

impl GetService {
    /// Build the query use case.
    pub fn new(services: Arc<dyn ServiceRepository>) -> Self {
        Self { services }
    }

    /// Return an active listing or the same not-found response used for an unknown id.
    pub async fn execute(&self, id: ServiceId) -> Result<Service, UseCaseError> {
        self.services
            .find_by_id(id)
            .await?
            .filter(|service| service.is_active)
            .ok_or_else(|| DomainError::ServiceNotFound.into())
    }
}

/// Lists active platform-managed categories for catalog selectors.
pub struct ListServiceCategories {
    services: Arc<dyn ServiceRepository>,
}

impl ListServiceCategories {
    /// Build the query use case.
    pub fn new(services: Arc<dyn ServiceRepository>) -> Self {
        Self { services }
    }

    /// Return categories in stable name order.
    pub async fn execute(&self) -> Result<Vec<CatalogCategory>, UseCaseError> {
        Ok(self.services.list_categories().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryServiceRepository};
    use chrono::TimeZone;
    use kudicall_common::{CatalogCategoryId, Currency, Money, ServiceId, StoreId};
    use kudicall_domain::commerce::{NewService, Price};
    use rust_decimal::dec;
    use std::sync::Mutex;

    #[tokio::test]
    async fn every_read_returns_the_repositorys_current_authoritative_price() {
        let now = chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let service = Service::new(NewService {
            id: ServiceId::generate(),
            store_id: StoreId::generate(),
            category_id: CatalogCategoryId::generate(),
            name: "Consultation".to_string(),
            description: None,
            price: Price::new(Money::new(dec!(5000.00), Currency::Ngn).unwrap()).unwrap(),
            images: vec![],
            now,
        })
        .unwrap();
        let id = service.id;
        let db = Arc::new(Mutex::new(Db::default()));
        db.lock().unwrap().services.push(service);
        let get = GetService::new(Arc::new(InMemoryServiceRepository { db: db.clone() }));

        assert_eq!(
            get.execute(id).await.unwrap().price.money().amount(),
            dec!(5000.00)
        );
        db.lock().unwrap().services[0].price =
            Price::new(Money::new(dec!(7500.00), Currency::Ngn).unwrap()).unwrap();
        assert_eq!(
            get.execute(id).await.unwrap().price.money().amount(),
            dec!(7500.00)
        );
    }
}

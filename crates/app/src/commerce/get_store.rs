//! [`GetStore`]: look up a store by id.

use std::sync::Arc;

use kudicall_common::StoreId;
use kudicall_domain::commerce::{Store, StoreRepository};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// Looks up a store by id. No authorization check — any authenticated user
/// may browse any store (spec §4).
pub struct GetStore {
    stores: Arc<dyn StoreRepository>,
}

impl GetStore {
    /// Build the use case over the given repository.
    pub fn new(stores: Arc<dyn StoreRepository>) -> Self {
        Self { stores }
    }

    /// # Errors
    /// [`DomainError::StoreNotFound`] if `store_id` doesn't exist.
    pub async fn execute(&self, store_id: StoreId) -> Result<Store, UseCaseError> {
        self.stores
            .find_by_id(store_id)
            .await?
            .ok_or_else(|| DomainError::StoreNotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::testing::{Db, InMemoryStoreRepository};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::UserId;
    use kudicall_domain::commerce::{DayHours, Store, StoreHours, StoreType};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn closed_week() -> StoreHours {
        StoreHours::new(
            [
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ]
            .into_iter()
            .map(|day_of_week| DayHours {
                day_of_week,
                open_time: None,
                close_time: None,
            })
            .collect(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn finds_an_existing_store() {
        let store = Store::new(
            StoreId::generate(),
            UserId::generate(),
            "Ada's Fabrics".to_string(),
            None,
            StoreType::Product,
            closed_week(),
            t0(),
        );
        let db = Arc::new(Mutex::new(Db {
            stores: vec![store.clone()],
            ..Default::default()
        }));
        let uc = GetStore::new(Arc::new(InMemoryStoreRepository { db }));
        let found = uc.execute(store.id).await.unwrap();
        assert_eq!(found.id, store.id);
    }

    #[tokio::test]
    async fn an_unknown_store_is_not_found() {
        let db = Arc::new(Mutex::new(Db::default()));
        let uc = GetStore::new(Arc::new(InMemoryStoreRepository { db }));
        let err = uc.execute(StoreId::generate()).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::StoreNotFound)
        ));
    }
}

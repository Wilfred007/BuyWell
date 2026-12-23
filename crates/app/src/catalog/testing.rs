//! In-memory fakes implementing the catalog ports, for use-case unit tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kudicall_common::{KeywordId, UserId};
use kudicall_domain::catalog::{Keyword, KeywordFavouriteRepository, KeywordRepository};
use kudicall_domain::error::DomainError;

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Every known keyword, active or not.
    pub keywords: Vec<Keyword>,
    /// `(user_id, keyword_id)` favourite pairs.
    pub favourites: Vec<(UserId, KeywordId)>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`KeywordRepository`]. Test setup seeds `store.keywords`
/// directly — this slice has no `create` use case to seed through.
pub struct FakeKeywordRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl KeywordRepository for FakeKeywordRepository {
    async fn list_active(&self) -> Result<Vec<Keyword>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .keywords
            .iter()
            .filter(|k| k.is_active)
            .cloned()
            .collect())
    }

    async fn find_by_id(&self, id: KeywordId) -> Result<Option<Keyword>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store.keywords.iter().find(|k| k.id == id).cloned())
    }
}

/// In-memory [`KeywordFavouriteRepository`].
pub struct FakeKeywordFavouriteRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl KeywordFavouriteRepository for FakeKeywordFavouriteRepository {
    async fn add(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if !store.favourites.contains(&(user_id, keyword_id)) {
            store.favourites.push((user_id, keyword_id));
        }
        Ok(())
    }

    async fn remove(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store.favourites.retain(|f| *f != (user_id, keyword_id));
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Keyword>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .favourites
            .iter()
            .filter(|(u, _)| *u == user_id)
            .filter_map(|(_, kid)| store.keywords.iter().find(|k| k.id == *kid).cloned())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fakes_are_object_safe() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let _keywords: &dyn KeywordRepository = &FakeKeywordRepository {
            store: store.clone(),
        };
        let _favourites: &dyn KeywordFavouriteRepository =
            &FakeKeywordFavouriteRepository { store };
    }
}

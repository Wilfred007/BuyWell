//! The [`StoreRepository`] port: read-only store lookups.
//!
//! Store *creation* goes through [`crate::commerce::port::CommerceTx`], not
//! this trait — creating a store must atomically also insert its first
//! `Owner` team membership (spec §3).

use kudicall_common::{StoreId, UserId};

use crate::commerce::entity::Store;
use crate::error::DomainError;

/// Read-only store lookups.
#[async_trait::async_trait]
pub trait StoreRepository: Send + Sync {
    /// Find a store by id.
    async fn find_by_id(&self, id: StoreId) -> Result<Option<Store>, DomainError>;

    /// List every store owned by `owner`. A user may own more than one store
    /// (spec §2) — this is not scoped to "the" store.
    async fn list_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError>;

    /// List the active root stores owned by `owner`.
    async fn list_masters_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError>;

    /// List the active clone stores owned by `owner`.
    async fn list_clones_by_owner(&self, owner: UserId) -> Result<Vec<Store>, DomainError>;

    /// List the active clones belonging directly to `master_store_id`.
    async fn list_clones_by_master(
        &self,
        master_store_id: StoreId,
    ) -> Result<Vec<Store>, DomainError>;
}

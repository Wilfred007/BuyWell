//! The [`ProductRepository`] port: product lookups and persistence.
//!
//! Unlike stores and team members, a product's create/update/deactivate does
//! **not** need cross-row atomicity with anything else, so it is a plain
//! `save` on this repository rather than a `CommerceTx` method.

use kudicall_common::{ProductId, StoreId};

use crate::commerce::entity::Product;
use crate::error::DomainError;

/// Product lookups and persistence.
#[async_trait::async_trait]
pub trait ProductRepository: Send + Sync {
    /// Find a product by id.
    async fn find_by_id(&self, id: ProductId) -> Result<Option<Product>, DomainError>;

    /// List every product belonging to a store, active and inactive alike.
    /// Visibility filtering (strangers see only `is_active` products;
    /// members see everything) is an app-layer concern, not this
    /// repository's — see spec §4, `ListStoreProducts`.
    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<Product>, DomainError>;

    /// Insert a new product, or update an existing one with the same `id`.
    async fn save(&self, product: &Product) -> Result<(), DomainError>;
}

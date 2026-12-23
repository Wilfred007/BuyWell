//! Authorized store-scoped customer cart projections.

use crate::{
    commerce::{Price, ServiceQuote},
    error::DomainError,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ProductId, StoreId, UserId};

/// A canonical customer cart line belonging to the requested store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorCartLine {
    /// Catalog product identity.
    pub product_id: ProductId,
    /// Current catalog display name.
    pub product_name: String,
    /// Exact current catalog price.
    pub unit_price: Price,
    /// Persisted customer-selected quantity.
    pub quantity: u32,
}

/// Customer selection visible to an authorized store team member.
#[derive(Debug, Clone)]
pub struct VendorCartView {
    /// Active products from this store only.
    pub products: Vec<VendorCartLine>,
    /// Unexpired quotes for active services from this store only.
    pub quotes: Vec<ServiceQuote>,
}

/// Projects customer selections after checking a current store relationship.
#[async_trait]
pub trait VendorCartRepository: Send + Sync {
    /// Check store authorization and relationship in the same snapshot as the data.
    /// Unauthorized callers receive [`DomainError::NotAuthorizedForStore`].
    async fn read(
        &self,
        actor: UserId,
        store: StoreId,
        customer: UserId,
        now: DateTime<Utc>,
    ) -> Result<VendorCartView, DomainError>;
    /// Current owner/manager recipients with a valid store/customer relationship.
    async fn audience(&self, store: StoreId, customer: UserId) -> Result<Vec<UserId>, DomainError>;
}

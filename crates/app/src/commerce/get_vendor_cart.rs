//! Canonical store-scoped cart sync for an authorized vendor.

use crate::error::UseCaseError;
use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::commerce::{VendorCartRepository, VendorCartView};
use std::sync::Arc;

/// Reads current product selections and active service quotes for one store.
///
/// # Transaction boundary
/// The adapter authorizes the actor and customer relationship in the same
/// database snapshot as the projection. This operation has no external effects.
pub struct GetVendorCart {
    repository: Arc<dyn VendorCartRepository>,
    clock: Arc<dyn Clock>,
}

impl GetVendorCart {
    /// Build the canonical projection use case.
    pub fn new(repository: Arc<dyn VendorCartRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    /// Refetch a customer's store projection after a vendor invalidation event.
    pub async fn execute(
        &self,
        actor: UserId,
        store: StoreId,
        customer: UserId,
    ) -> Result<VendorCartView, UseCaseError> {
        Ok(self
            .repository
            .read(actor, store, customer, self.clock.now())
            .await?)
    }
}

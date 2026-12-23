//! The [`ServicePackageRepository`] port.

use kudicall_common::{ServiceId, ServicePackageId};

use crate::commerce::entity::ServicePackage;
use crate::error::DomainError;

/// Reads and writes a service's priced packages.
#[async_trait::async_trait]
pub trait ServicePackageRepository: Send + Sync {
    /// Insert a new package row.
    async fn create(&self, package: &ServicePackage) -> Result<ServicePackage, DomainError>;

    /// Find one package by id.
    async fn find_by_id(&self, id: ServicePackageId)
        -> Result<Option<ServicePackage>, DomainError>;

    /// Every package a service offers, active or not, in creation order.
    async fn list_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServicePackage>, DomainError>;

    /// Full-row overwrite by `package.id`.
    async fn save(&self, package: &ServicePackage) -> Result<(), DomainError>;

    /// Hard-delete a package.
    async fn delete(&self, id: ServicePackageId) -> Result<(), DomainError>;
}

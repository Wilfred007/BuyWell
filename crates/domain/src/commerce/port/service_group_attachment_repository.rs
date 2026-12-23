//! The [`ServiceGroupAttachmentRepository`] port: which
//! [`ProductGroup`](crate::commerce::entity::ProductGroup)s are attached to a
//! service as a required complimentary selection or an optional extras
//! add-on. Mirrors [`ProductGroupAttachmentRepository`](super::ProductGroupAttachmentRepository).

use kudicall_common::{ProductGroupId, ServiceId};

use crate::commerce::entity::{ServiceComplimentaryGroup, ServiceExtrasGroup};
use crate::error::DomainError;

/// Reads and writes a service's complimentary and extras group attachments.
#[async_trait::async_trait]
pub trait ServiceGroupAttachmentRepository: Send + Sync {
    /// Attach `group_id` to `service_id` as a required selection.
    /// Re-attaching the same pair overwrites the selection range.
    async fn attach_complimentary(
        &self,
        attachment: &ServiceComplimentaryGroup,
    ) -> Result<(), DomainError>;

    /// Detach a complimentary attachment. Not-currently-attached is a no-op.
    async fn detach_complimentary(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Every complimentary attachment on a service.
    async fn list_complimentary_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceComplimentaryGroup>, DomainError>;

    /// Attach `group_id` to `service_id` as an optional add-on.
    /// Already-attached is a no-op.
    async fn attach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Detach an extras attachment. Not-currently-attached is a no-op.
    async fn detach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Every extras attachment on a service.
    async fn list_extras_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceExtrasGroup>, DomainError>;
}

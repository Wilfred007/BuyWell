//! Attaching a [`ProductGroup`] to a service as a required complimentary
//! selection or an optional extras add-on. Mirrors
//! `commerce::product_group_attachment` — a service's complimentary/extras
//! selections still pick from a group of products (legacy's own schema
//! reuses the same `groups`/`group_products` tables for both).

use std::sync::Arc;

use kudicall_common::{Clock, ProductGroupId, ServiceId, UserId};
use kudicall_domain::commerce::{
    ProductGroup, ProductGroupRepository, ServiceComplimentaryGroup, ServiceExtrasGroup,
    ServiceGroupAttachmentRepository, ServiceRepository,
};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;
use kudicall_domain::commerce::StoreTeamMemberRepository;

async fn authorize(
    members: &Arc<dyn StoreTeamMemberRepository>,
    groups: &Arc<dyn ProductGroupRepository>,
    services: &Arc<dyn ServiceRepository>,
    group_id: ProductGroupId,
    service_id: ServiceId,
    actor_user_id: UserId,
) -> Result<ProductGroup, UseCaseError> {
    let group = groups
        .find_by_id(group_id)
        .await?
        .ok_or(DomainError::ProductGroupNotFound)?;
    let service = services
        .find_by_id(service_id)
        .await?
        .ok_or(DomainError::ServiceNotFound)?;
    if service.store_id != group.store_id {
        return Err(DomainError::ProductGroupNotFound.into());
    }
    require_manager(members, group.store_id, actor_user_id).await?;
    Ok(group)
}

/// Input for attaching a required complimentary selection.
#[derive(Debug)]
pub struct AttachServiceComplimentaryGroupCommand {
    /// Authenticated caller, who must manage the service's store.
    pub actor_user_id: UserId,
    /// The service to attach the selection to.
    pub service_id: ServiceId,
    /// The group the caller picks from.
    pub group_id: ProductGroupId,
    /// Minimum number of picks required.
    pub min_selections: u32,
    /// Maximum number of picks allowed.
    pub max_selections: u32,
}

/// Attaches (or replaces) a service's complimentary-group selection.
pub struct AttachServiceComplimentaryGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    services: Arc<dyn ServiceRepository>,
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
    clock: Arc<dyn Clock>,
}

impl AttachServiceComplimentaryGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        services: Arc<dyn ServiceRepository>,
        attachments: Arc<dyn ServiceGroupAttachmentRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            groups,
            services,
            attachments,
            clock,
        }
    }

    /// Authorize and attach.
    pub async fn execute(
        &self,
        cmd: AttachServiceComplimentaryGroupCommand,
    ) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.services,
            cmd.group_id,
            cmd.service_id,
            cmd.actor_user_id,
        )
        .await?;
        let attachment = ServiceComplimentaryGroup::new(
            cmd.service_id,
            cmd.group_id,
            cmd.min_selections,
            cmd.max_selections,
            self.clock.now(),
        )?;
        self.attachments.attach_complimentary(&attachment).await?;
        Ok(())
    }
}

/// Input for detaching a complimentary selection.
#[derive(Debug)]
pub struct DetachServiceComplimentaryGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The service to detach from.
    pub service_id: ServiceId,
    /// The group to detach.
    pub group_id: ProductGroupId,
}

/// Detaches a service's complimentary-group selection. Idempotent.
pub struct DetachServiceComplimentaryGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    services: Arc<dyn ServiceRepository>,
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
}

impl DetachServiceComplimentaryGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        services: Arc<dyn ServiceRepository>,
        attachments: Arc<dyn ServiceGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            services,
            attachments,
        }
    }

    /// Authorize and detach.
    pub async fn execute(
        &self,
        cmd: DetachServiceComplimentaryGroupCommand,
    ) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.services,
            cmd.group_id,
            cmd.service_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .detach_complimentary(cmd.service_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Lists a service's complimentary-group selections. Read-only, no
/// ownership gate — buyer-facing.
pub struct ListServiceComplimentaryGroups {
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
}

impl ListServiceComplimentaryGroups {
    /// Build the query use case.
    pub fn new(attachments: Arc<dyn ServiceGroupAttachmentRepository>) -> Self {
        Self { attachments }
    }

    /// Every complimentary attachment on `service_id`.
    pub async fn execute(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceComplimentaryGroup>, UseCaseError> {
        Ok(self
            .attachments
            .list_complimentary_for_service(service_id)
            .await?)
    }
}

/// Input for attaching an optional extras add-on.
#[derive(Debug)]
pub struct AttachServiceExtrasGroupCommand {
    /// Authenticated caller, who must manage the service's store.
    pub actor_user_id: UserId,
    /// The service to attach the add-on to.
    pub service_id: ServiceId,
    /// The group the caller may add from.
    pub group_id: ProductGroupId,
}

/// Attaches a service's extras add-on. Already-attached is a no-op.
pub struct AttachServiceExtrasGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    services: Arc<dyn ServiceRepository>,
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
}

impl AttachServiceExtrasGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        services: Arc<dyn ServiceRepository>,
        attachments: Arc<dyn ServiceGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            services,
            attachments,
        }
    }

    /// Authorize and attach.
    pub async fn execute(&self, cmd: AttachServiceExtrasGroupCommand) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.services,
            cmd.group_id,
            cmd.service_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .attach_extras(cmd.service_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Input for detaching an extras add-on.
#[derive(Debug)]
pub struct DetachServiceExtrasGroupCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The service to detach from.
    pub service_id: ServiceId,
    /// The group to detach.
    pub group_id: ProductGroupId,
}

/// Detaches a service's extras add-on. Idempotent.
pub struct DetachServiceExtrasGroup {
    members: Arc<dyn StoreTeamMemberRepository>,
    groups: Arc<dyn ProductGroupRepository>,
    services: Arc<dyn ServiceRepository>,
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
}

impl DetachServiceExtrasGroup {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        groups: Arc<dyn ProductGroupRepository>,
        services: Arc<dyn ServiceRepository>,
        attachments: Arc<dyn ServiceGroupAttachmentRepository>,
    ) -> Self {
        Self {
            members,
            groups,
            services,
            attachments,
        }
    }

    /// Authorize and detach.
    pub async fn execute(&self, cmd: DetachServiceExtrasGroupCommand) -> Result<(), UseCaseError> {
        authorize(
            &self.members,
            &self.groups,
            &self.services,
            cmd.group_id,
            cmd.service_id,
            cmd.actor_user_id,
        )
        .await?;
        self.attachments
            .detach_extras(cmd.service_id, cmd.group_id)
            .await?;
        Ok(())
    }
}

/// Lists a service's extras add-ons. Read-only, buyer-facing.
pub struct ListServiceExtrasGroups {
    attachments: Arc<dyn ServiceGroupAttachmentRepository>,
}

impl ListServiceExtrasGroups {
    /// Build the query use case.
    pub fn new(attachments: Arc<dyn ServiceGroupAttachmentRepository>) -> Self {
        Self { attachments }
    }

    /// Every extras attachment on `service_id`.
    pub async fn execute(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceExtrasGroup>, UseCaseError> {
        Ok(self.attachments.list_extras_for_service(service_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CatalogCategoryId, Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{NewService, Price, Service, StoreTeamMember, TeamRole};

    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryProductGroupRepository, InMemoryServiceGroupAttachmentRepository,
        InMemoryServiceRepository,
    };

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, UserId, StoreId, ServiceId, ProductGroupId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let service_id = ServiceId::generate();
        let group = ProductGroup::new(
            ProductGroupId::generate(),
            store_id,
            "Add-ons".to_string(),
            now(),
        );
        let db = Arc::new(Mutex::new(Db {
            team_members: vec![StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            )],
            services: vec![Service::new(NewService {
                id: service_id,
                store_id,
                category_id: CatalogCategoryId::generate(),
                name: "Haircut".to_string(),
                description: None,
                price: Price::new(
                    Money::new(rust_decimal::Decimal::from(3000), Currency::Ngn).unwrap(),
                )
                .unwrap(),
                images: Vec::new(),
                now: now(),
            })
            .unwrap()],
            product_groups: vec![group.clone()],
            ..Default::default()
        }));
        (db, owner, store_id, service_id, group.id)
    }

    fn members(db: Arc<Mutex<Db>>) -> Arc<dyn StoreTeamMemberRepository> {
        Arc::new(crate::commerce::testing::InMemoryStoreTeamMemberRepository { db })
    }

    fn groups(db: Arc<Mutex<Db>>) -> Arc<dyn ProductGroupRepository> {
        Arc::new(InMemoryProductGroupRepository { db })
    }

    fn services(db: Arc<Mutex<Db>>) -> Arc<dyn ServiceRepository> {
        Arc::new(InMemoryServiceRepository { db })
    }

    fn attachments(db: Arc<Mutex<Db>>) -> Arc<dyn ServiceGroupAttachmentRepository> {
        Arc::new(InMemoryServiceGroupAttachmentRepository { db })
    }

    #[tokio::test]
    async fn attaches_and_lists_a_complimentary_selection() {
        let (db, owner, _store, service_id, group_id) = setup();
        let uc = AttachServiceComplimentaryGroup::new(
            members(db.clone()),
            groups(db.clone()),
            services(db.clone()),
            attachments(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        uc.execute(AttachServiceComplimentaryGroupCommand {
            actor_user_id: owner,
            service_id,
            group_id,
            min_selections: 1,
            max_selections: 1,
        })
        .await
        .unwrap();

        let list = ListServiceComplimentaryGroups::new(attachments(db))
            .execute(service_id)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
    }

    #[tokio::test]
    async fn a_non_manager_cannot_attach() {
        let (db, _owner, _store, service_id, group_id) = setup();
        let uc = AttachServiceExtrasGroup::new(
            members(db.clone()),
            groups(db.clone()),
            services(db.clone()),
            attachments(db),
        );
        let err = uc
            .execute(AttachServiceExtrasGroupCommand {
                actor_user_id: UserId::generate(),
                service_id,
                group_id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn detach_extras_is_idempotent() {
        let (db, owner, _store, service_id, group_id) = setup();
        let uc = DetachServiceExtrasGroup::new(
            members(db.clone()),
            groups(db.clone()),
            services(db.clone()),
            attachments(db),
        );
        uc.execute(DetachServiceExtrasGroupCommand {
            actor_user_id: owner,
            service_id,
            group_id,
        })
        .await
        .unwrap();
    }
}

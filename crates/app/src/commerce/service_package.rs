//! Managing a service's priced packages: create, update, delete, list.

use std::sync::Arc;

use kudicall_common::{Clock, MediaId, ServiceId, ServicePackageId, UserId};
use kudicall_domain::commerce::{
    Price, ServicePackage, ServicePackageRepository, ServiceRepository, StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;

use crate::commerce::service_support::require_manager;
use crate::error::UseCaseError;

async fn authorize_service(
    members: &Arc<dyn StoreTeamMemberRepository>,
    services: &Arc<dyn ServiceRepository>,
    service_id: ServiceId,
    actor_user_id: UserId,
) -> Result<(), UseCaseError> {
    let service = services
        .find_by_id(service_id)
        .await?
        .ok_or(DomainError::ServiceNotFound)?;
    require_manager(members, service.store_id, actor_user_id).await?;
    Ok(())
}

/// Input for creating a package.
#[derive(Debug)]
pub struct CreateServicePackageCommand {
    /// Authenticated caller, who must manage the service's store.
    pub actor_user_id: UserId,
    /// The service this package belongs to.
    pub service_id: ServiceId,
    /// Display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The package's price.
    pub price: Price,
    /// Optional package image.
    pub image_media_id: Option<MediaId>,
}

/// Creates a priced package for a service.
pub struct CreateServicePackage {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    packages: Arc<dyn ServicePackageRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateServicePackage {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        packages: Arc<dyn ServicePackageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            services,
            packages,
            clock,
        }
    }

    /// Authorize and persist a new package.
    pub async fn execute(
        &self,
        cmd: CreateServicePackageCommand,
    ) -> Result<ServicePackage, UseCaseError> {
        authorize_service(
            &self.members,
            &self.services,
            cmd.service_id,
            cmd.actor_user_id,
        )
        .await?;
        let now = self.clock.now();
        let package = ServicePackage::new(
            ServicePackageId::generate(),
            cmd.service_id,
            cmd.name,
            cmd.description,
            cmd.price,
            cmd.image_media_id,
            now,
        );
        Ok(self.packages.create(&package).await?)
    }
}

/// Input for updating a package.
#[derive(Debug)]
pub struct UpdateServicePackageCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The package to update.
    pub package_id: ServicePackageId,
    /// Replacement name.
    pub name: Option<String>,
    /// Replacement description (`Some(None)` clears it).
    pub description: Option<Option<String>>,
    /// Replacement price.
    pub price: Option<Price>,
    /// Replacement active flag.
    pub is_active: Option<bool>,
}

/// Updates one or more fields of a package after checking store ownership.
pub struct UpdateServicePackage {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    packages: Arc<dyn ServicePackageRepository>,
    clock: Arc<dyn Clock>,
}

impl UpdateServicePackage {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        packages: Arc<dyn ServicePackageRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            members,
            services,
            packages,
            clock,
        }
    }

    /// Authorize and apply the partial update.
    pub async fn execute(
        &self,
        cmd: UpdateServicePackageCommand,
    ) -> Result<ServicePackage, UseCaseError> {
        let mut package = self
            .packages
            .find_by_id(cmd.package_id)
            .await?
            .ok_or(DomainError::ServicePackageNotFound)?;
        authorize_service(
            &self.members,
            &self.services,
            package.service_id,
            cmd.actor_user_id,
        )
        .await?;
        if let Some(name) = cmd.name {
            package.name = name;
        }
        if let Some(description) = cmd.description {
            package.description = description;
        }
        if let Some(price) = cmd.price {
            package.price = price;
        }
        if let Some(is_active) = cmd.is_active {
            package.is_active = is_active;
        }
        package.updated_at = self.clock.now();
        self.packages.save(&package).await?;
        Ok(package)
    }
}

/// Input for deleting a package.
#[derive(Debug)]
pub struct DeleteServicePackageCommand {
    /// Authenticated caller.
    pub actor_user_id: UserId,
    /// The package to delete.
    pub package_id: ServicePackageId,
}

/// Deletes a package after checking store ownership.
pub struct DeleteServicePackage {
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    packages: Arc<dyn ServicePackageRepository>,
}

impl DeleteServicePackage {
    /// Build the use case over its ports.
    pub fn new(
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        packages: Arc<dyn ServicePackageRepository>,
    ) -> Self {
        Self {
            members,
            services,
            packages,
        }
    }

    /// Authorize and delete.
    pub async fn execute(&self, cmd: DeleteServicePackageCommand) -> Result<(), UseCaseError> {
        let package = self
            .packages
            .find_by_id(cmd.package_id)
            .await?
            .ok_or(DomainError::ServicePackageNotFound)?;
        authorize_service(
            &self.members,
            &self.services,
            package.service_id,
            cmd.actor_user_id,
        )
        .await?;
        self.packages.delete(cmd.package_id).await?;
        Ok(())
    }
}

/// Lists a service's packages. Read-only, buyer-facing.
pub struct ListServicePackages {
    packages: Arc<dyn ServicePackageRepository>,
}

impl ListServicePackages {
    /// Build the query use case.
    pub fn new(packages: Arc<dyn ServicePackageRepository>) -> Self {
        Self { packages }
    }

    /// Every package `service_id` offers.
    pub async fn execute(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServicePackage>, UseCaseError> {
        Ok(self.packages.list_for_service(service_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CatalogCategoryId, Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{NewService, Service, StoreTeamMember, TeamRole};

    use super::*;
    use crate::commerce::testing::{
        Db, InMemoryServicePackageRepository, InMemoryServiceRepository,
        InMemoryStoreTeamMemberRepository,
    };

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn price(amount: i64) -> Price {
        Price::new(Money::new(rust_decimal::Decimal::from(amount), Currency::Ngn).unwrap()).unwrap()
    }

    fn setup() -> (Arc<Mutex<Db>>, UserId, ServiceId) {
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let service_id = ServiceId::generate();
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
                price: price(3000),
                images: Vec::new(),
                now: now(),
            })
            .unwrap()],
            ..Default::default()
        }));
        (db, owner, service_id)
    }

    fn members(db: Arc<Mutex<Db>>) -> Arc<dyn StoreTeamMemberRepository> {
        Arc::new(InMemoryStoreTeamMemberRepository { db })
    }

    fn services(db: Arc<Mutex<Db>>) -> Arc<dyn ServiceRepository> {
        Arc::new(InMemoryServiceRepository { db })
    }

    fn packages(db: Arc<Mutex<Db>>) -> Arc<dyn ServicePackageRepository> {
        Arc::new(InMemoryServicePackageRepository { db })
    }

    #[tokio::test]
    async fn creates_updates_and_lists_a_package() {
        let (db, owner, service_id) = setup();
        let create = CreateServicePackage::new(
            members(db.clone()),
            services(db.clone()),
            packages(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        let created = create
            .execute(CreateServicePackageCommand {
                actor_user_id: owner,
                service_id,
                name: "Basic wash".to_string(),
                description: None,
                price: price(5000),
                image_media_id: None,
            })
            .await
            .unwrap();
        assert!(created.is_active);

        let update = UpdateServicePackage::new(
            members(db.clone()),
            services(db.clone()),
            packages(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        let updated = update
            .execute(UpdateServicePackageCommand {
                actor_user_id: owner,
                package_id: created.id,
                name: None,
                description: None,
                price: None,
                is_active: Some(false),
            })
            .await
            .unwrap();
        assert!(!updated.is_active);

        let list = ListServicePackages::new(packages(db))
            .execute(service_id)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
    }

    #[tokio::test]
    async fn a_non_manager_cannot_create() {
        let (db, _owner, service_id) = setup();
        let create = CreateServicePackage::new(
            members(db.clone()),
            services(db.clone()),
            packages(db),
            Arc::new(TestClock::new(now())),
        );
        let err = create
            .execute(CreateServicePackageCommand {
                actor_user_id: UserId::generate(),
                service_id,
                name: "Basic wash".to_string(),
                description: None,
                price: price(5000),
                image_media_id: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }

    #[tokio::test]
    async fn deletes_a_package() {
        let (db, owner, service_id) = setup();
        let create = CreateServicePackage::new(
            members(db.clone()),
            services(db.clone()),
            packages(db.clone()),
            Arc::new(TestClock::new(now())),
        );
        let created = create
            .execute(CreateServicePackageCommand {
                actor_user_id: owner,
                service_id,
                name: "Basic wash".to_string(),
                description: None,
                price: price(5000),
                image_media_id: None,
            })
            .await
            .unwrap();

        let delete = DeleteServicePackage::new(
            members(db.clone()),
            services(db.clone()),
            packages(db.clone()),
        );
        delete
            .execute(DeleteServicePackageCommand {
                actor_user_id: owner,
                package_id: created.id,
            })
            .await
            .unwrap();

        assert!(ListServicePackages::new(packages(db))
            .execute(service_id)
            .await
            .unwrap()
            .is_empty());
    }
}

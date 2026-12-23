//! [`CreateService`]: publish a service listing in an active store.

use std::sync::Arc;

use kudicall_common::{CatalogCategoryId, Clock, MediaId, Money, ServiceId, StoreId, UserId};
use kudicall_domain::commerce::{
    NewService, Price, Service, ServiceRepository, StoreRepository, StoreStatus,
    StoreTeamMemberRepository,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::media::MediaRepository;
use kudicall_domain::promotion::ActivityActionType;

use crate::commerce::service_support::{load_images, require_manager};
use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// Input for creating a service listing.
#[derive(Debug)]
pub struct CreateServiceCommand {
    /// Authenticated caller, who must manage the store.
    pub actor_user_id: UserId,
    /// Store offering the service.
    pub store_id: StoreId,
    /// Shared catalog category.
    pub category_id: CatalogCategoryId,
    /// Display name.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Current authoritative price.
    pub price: Money,
    /// Up to five confirmed image-media ids owned by the caller.
    pub image_ids: Vec<MediaId>,
}

/// Creates one service listing after store, category, price, and media checks.
///
/// # Transaction boundary
///
/// The repository atomically saves the listing and its attachment rows. Media
/// is only read here; uploads are confirmed through the media context before
/// this use case runs, so no provider call occurs in the database transaction.
pub struct CreateService {
    stores: Arc<dyn StoreRepository>,
    members: Arc<dyn StoreTeamMemberRepository>,
    services: Arc<dyn ServiceRepository>,
    media: Arc<dyn MediaRepository>,
    clock: Arc<dyn Clock>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl CreateService {
    /// Build the use case over its domain ports.
    pub fn new(
        stores: Arc<dyn StoreRepository>,
        members: Arc<dyn StoreTeamMemberRepository>,
        services: Arc<dyn ServiceRepository>,
        media: Arc<dyn MediaRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            stores,
            members,
            services,
            media,
            clock,
            activity: None,
        }
    }

    /// Also record an `ItemListed` activity event for the actor.
    /// Additive and optional so existing callers/tests are unaffected
    /// until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// Validate and persist a new listing.
    pub async fn execute(&self, cmd: CreateServiceCommand) -> Result<Service, UseCaseError> {
        let store = self
            .stores
            .find_by_id(cmd.store_id)
            .await?
            .ok_or(DomainError::StoreNotFound)?;
        if store.status != StoreStatus::Active {
            return Err(DomainError::StoreInactive.into());
        }
        require_manager(&self.members, cmd.store_id, cmd.actor_user_id).await?;
        let category = self
            .services
            .find_category(cmd.category_id)
            .await?
            .filter(|category| category.is_active)
            .ok_or(DomainError::CatalogCategoryNotFound)?;
        let images = load_images(&self.media, cmd.actor_user_id, cmd.image_ids).await?;
        let listing = Service::new(NewService {
            id: ServiceId::generate(),
            store_id: cmd.store_id,
            category_id: category.id,
            name: cmd.name,
            description: cmd.description,
            price: Price::new(cmd.price)?,
            images,
            now: self.clock.now(),
        })?;
        self.services.save(&listing).await?;

        if let Some(activity) = &self.activity {
            activity
                .record(cmd.actor_user_id, ActivityActionType::ItemListed)
                .await;
        }

        Ok(listing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::delete_service::{DeleteService, DeleteServiceCommand};
    use crate::commerce::testing::{
        Db, InMemoryServiceRepository, InMemoryStoreRepository, InMemoryStoreTeamMemberRepository,
    };
    use crate::commerce::update_service::{UpdateService, UpdateServiceCommand};
    use crate::media::testing::{FakeMediaRepository, SharedStore as MediaStore, Store as MediaDb};
    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{Currency, TestClock};
    use kudicall_domain::commerce::{
        CatalogCategory, DayHours, Store, StoreHours, StoreTeamMember, StoreType, TeamRole,
    };
    use kudicall_domain::media::{ContentType, Media, MediaKind};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn setup() -> (
        Arc<Mutex<Db>>,
        MediaStore,
        UserId,
        UserId,
        StoreId,
        CatalogCategoryId,
        MediaId,
    ) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let store_id = StoreId::generate();
        let category_id = CatalogCategoryId::generate();
        let hours = StoreHours::new(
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
        .unwrap();
        let store = Store::new(
            store_id,
            owner,
            "Ada Services".to_string(),
            None,
            StoreType::Service,
            hours,
            now(),
        );
        let db = Arc::new(Mutex::new(Db::default()));
        {
            let mut db = db.lock().unwrap();
            db.stores.push(store);
            db.team_members.push(StoreTeamMember::new(
                store_id,
                owner,
                TeamRole::Owner,
                now(),
            ));
            db.categories.push(CatalogCategory {
                id: category_id,
                name: "Beauty".to_string(),
                description: None,
                icon_media_id: None,
                is_active: true,
            });
        }
        let media_id = MediaId::generate();
        let mut image = Media::new_pending(
            media_id,
            owner,
            MediaKind::Image,
            ContentType::parse(MediaKind::Image, "image/jpeg").unwrap(),
            "provider-ref".to_string(),
            now(),
        );
        image
            .mark_ready("https://images.test/provider-ref".to_string())
            .unwrap();
        let media = Arc::new(Mutex::new(MediaDb::default()));
        media.lock().unwrap().media.push(image);
        (db, media, owner, attacker, store_id, category_id, media_id)
    }

    fn create_uc(db: Arc<Mutex<Db>>, media: MediaStore) -> CreateService {
        CreateService::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryServiceRepository { db }),
            Arc::new(FakeMediaRepository { store: media }),
            Arc::new(TestClock::new(now())),
        )
    }

    fn command(
        actor_user_id: UserId,
        store_id: StoreId,
        category_id: CatalogCategoryId,
        media_id: MediaId,
    ) -> CreateServiceCommand {
        CreateServiceCommand {
            actor_user_id,
            store_id,
            category_id,
            name: "Bridal styling".to_string(),
            description: Some("At your venue".to_string()),
            price: Money::new(dec!(25000.00), Currency::Ngn).unwrap(),
            image_ids: vec![media_id],
        }
    }

    #[tokio::test]
    async fn owner_creates_listing_with_confirmed_media() {
        let (db, media, owner, _, store_id, category_id, media_id) = setup();
        let service = create_uc(db, media)
            .execute(command(owner, store_id, category_id, media_id))
            .await
            .unwrap();
        assert_eq!(service.price.money().amount(), dec!(25000.00));
        assert_eq!(service.images[0].media_id, media_id);
    }

    #[tokio::test]
    async fn create_rejects_non_owner_and_foreign_media() {
        let (db, media, owner, attacker, store_id, category_id, media_id) = setup();
        let err = create_uc(db.clone(), media.clone())
            .execute(command(attacker, store_id, category_id, media_id))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
        db.lock().unwrap().team_members.push(StoreTeamMember::new(
            store_id,
            attacker,
            TeamRole::Manager,
            now(),
        ));
        let err = create_uc(db, media)
            .execute(command(attacker, store_id, category_id, media_id))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidServiceImage)
        ));
        assert_ne!(owner, attacker);
    }

    #[tokio::test]
    async fn create_rejects_an_unconfirmed_media_upload() {
        let (db, media, owner, _, store_id, category_id, media_id) = setup();
        media.lock().unwrap().media[0].status = kudicall_domain::media::MediaStatus::Pending;
        let err = create_uc(db, media)
            .execute(command(owner, store_id, category_id, media_id))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidServiceImage)
        ));
    }

    #[tokio::test]
    async fn update_and_delete_reject_cross_store_actor() {
        let (db, media, owner, attacker, store_id, category_id, media_id) = setup();
        let service = create_uc(db.clone(), media.clone())
            .execute(command(owner, store_id, category_id, media_id))
            .await
            .unwrap();
        let update = UpdateService::new(
            Arc::new(InMemoryStoreRepository { db: db.clone() }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryServiceRepository { db: db.clone() }),
            Arc::new(FakeMediaRepository { store: media }),
            Arc::new(TestClock::new(now())),
        );
        let err = update
            .execute(UpdateServiceCommand {
                actor_user_id: attacker,
                service_id: service.id,
                category_id: None,
                name: Some("Hijacked".to_string()),
                description: None,
                price: None,
                image_ids: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
        let delete = DeleteService::new(
            Arc::new(InMemoryStoreTeamMemberRepository { db: db.clone() }),
            Arc::new(InMemoryServiceRepository { db }),
            Arc::new(TestClock::new(now())),
        );
        let err = delete
            .execute(DeleteServiceCommand {
                actor_user_id: attacker,
                service_id: service.id,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}
